//! Subset-conformance validation (AP1xxx): rejects constructs outside the
//! ApplePie checked subset before type semantics are assigned
//! (STATIC_ANALYSER.md, "Analysis pipeline" step 3).

#![forbid(unsafe_code)]

use applepie_token::Span;

use crate::ast::{
    dataclass_field_options_with_aliases, dataclass_options, CallArg, Expr, LitVal, LoopTarget,
    Module, ParamKind, Stmt, TargetPattern, TypeExpr,
};
use crate::control::WorkControl;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::typecheck::{collect_type_aliases, collect_type_aliases_controlled};

/// The syntactic context a statement appears in. Module (`Public`) and
/// function (`Function`) scopes allow inferred variables; class bodies
/// (`Class`) require annotated fields (dataclass-style records stay explicit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Public,
    Class,
    Function,
}

/// Annotation-resolution context: which type-parameter names are in scope,
/// and which declared classes are user generics (name → parameter count).
#[derive(Clone, Copy)]
struct Scope<'a> {
    tparams: &'a [String],
    generics: &'a std::collections::HashMap<String, GenericArity>,
    /// `typing` import aliases (`Literal as L`): local spelling → canonical
    /// name. Every spec-form comparison runs through the canonical spelling.
    typing_aliases: &'a std::collections::HashMap<String, String>,
    /// Explicit direct-import spellings for statically resolved module types.
    module_aliases: &'a std::collections::HashSet<String>,
    /// Class declarations that are direct or transitive TypedDicts.
    typed_dicts: &'a std::collections::HashSet<String>,
    dataclass_imported: bool,
    dataclass_field_imported: bool,
    dataclass_initvar_imported: bool,
    dataclass_kw_only_imported: bool,
    enum_imported: bool,
    protocol_body: bool,
    work: Option<&'a WorkControl>,
}

#[derive(Debug, Clone, Copy)]
struct GenericArity {
    required: usize,
    total: usize,
}

/// The canonical `typing` name for a written spelling (`L` → `Literal`).
fn canon<'a>(scope: &Scope<'a>, n: &'a str) -> &'a str {
    scope.typing_aliases.get(n).map(|s| s.as_str()).unwrap_or(n)
}

fn checkpoint(scope: &Scope<'_>) -> bool {
    scope.work.is_none_or(|work| work.checkpoint(1).is_ok())
}

/// Walk the module and report every `AP1xxx` subset violation.
pub fn validate(module: &Module) -> Vec<Diagnostic> {
    validate_inner(module, None)
}

pub(crate) fn validate_controlled(module: &Module, work: &WorkControl) -> Vec<Diagnostic> {
    validate_inner(module, Some(work))
}

fn validate_inner(module: &Module, work: Option<&WorkControl>) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let mut declared = std::collections::HashSet::new();
    // Pre-collect declared names (annotated assigns and defs at module level)
    // so a plain reassignment of a typed name is not an AP1005, plus the
    // user-generic table (class name → type-parameter count) for arity rules.
    let mut generics: std::collections::HashMap<String, GenericArity> =
        std::collections::HashMap::new();
    for stmt in &module.stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return diags;
        }
        match stmt {
            Stmt::AnnotatedAssign { target, .. } => {
                declared.insert(target.clone());
            }
            Stmt::TypeAlias { name, .. }
            | Stmt::FunctionDef { name, .. }
            | Stmt::ClassDef { name, .. } => {
                declared.insert(name.clone());
            }
            _ => {}
        }
        if let Stmt::ClassDef {
            name,
            type_params,
            type_param_specs,
            ..
        } = stmt
        {
            generics.insert(
                name.clone(),
                GenericArity {
                    required: type_param_specs
                        .iter()
                        .filter(|param| param.default.is_none())
                        .count(),
                    total: type_params.len(),
                },
            );
        }
        if let Stmt::TypeAlias {
            name,
            type_params,
            type_param_specs,
            ..
        } = stmt
        {
            generics.insert(
                name.clone(),
                GenericArity {
                    required: type_param_specs
                        .iter()
                        .filter(|param| param.default.is_none())
                        .count(),
                    total: type_params.len(),
                },
            );
        }
    }
    let no_tparams: Vec<String> = Vec::new();
    let typing_aliases = work.map_or_else(
        || collect_type_aliases(module),
        |work| collect_type_aliases_controlled(module, work),
    );
    let mut typed_dicts = std::collections::HashSet::new();
    loop {
        let before = typed_dicts.len();
        for stmt in &module.stmts {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return diags;
            }
            let Stmt::ClassDef { name, bases, .. } = stmt else {
                continue;
            };
            if bases.iter().any(|base| {
                typing_aliases
                    .get(&base.name)
                    .map(String::as_str)
                    .unwrap_or(&base.name)
                    == "TypedDict"
                    || typed_dicts.contains(&base.name)
            }) {
                typed_dicts.insert(name.clone());
            }
        }
        if typed_dicts.len() == before {
            break;
        }
    }
    let dataclass_imported = module.stmts.iter().any(|stmt| {
        matches!(
            stmt,
            Stmt::FromImport { import, names, .. }
                if import.level == 0 && import.module.as_deref() == Some("dataclasses")
                    && names.iter().any(|(name, _alias)| name == "dataclass")
        )
    });
    let dataclass_name_imported = |wanted: &str| {
        module.stmts.iter().any(|stmt| {
            matches!(
                stmt,
                Stmt::FromImport { import, names, .. }
                    if import.level == 0 && import.module.as_deref() == Some("dataclasses")
                        && names.iter().any(|(name, _alias)| name == wanted)
            )
        })
    };
    let enum_imported = module.stmts.iter().any(|stmt| {
        matches!(
            stmt,
            Stmt::FromImport { import, names, .. }
                if import.level == 0 && import.module.as_deref() == Some("enum")
                    && names.iter().any(|(name, _alias)| name == "Enum")
        )
    });
    let module_aliases: std::collections::HashSet<String> = module
        .stmts
        .iter()
        .filter_map(|stmt| {
            if let Stmt::Import { names, .. } = stmt {
                Some(names)
            } else {
                None
            }
        })
        .flat_map(|names| {
            names.iter().map(|(module, alias)| {
                alias
                    .clone()
                    .unwrap_or_else(|| module.split('.').next().unwrap_or(module).to_string())
            })
        })
        .collect();
    let top_scope = Scope {
        tparams: &no_tparams,
        generics: &generics,
        typing_aliases: &typing_aliases,
        module_aliases: &module_aliases,
        typed_dicts: &typed_dicts,
        dataclass_imported,
        dataclass_field_imported: dataclass_name_imported("field"),
        dataclass_initvar_imported: dataclass_name_imported("InitVar"),
        dataclass_kw_only_imported: dataclass_name_imported("KW_ONLY"),
        enum_imported,
        protocol_body: false,
        work,
    };
    for stmt in &module.stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return diags;
        }
        // AP1011: duplicate type-parameter names make the declaration's
        // layout ambiguous.
        if let Stmt::ClassDef {
            name,
            type_params,
            span,
            ..
        } = stmt
        {
            let mut seen: std::collections::HashSet<&str> = Default::default();
            for tp in type_params {
                if !seen.insert(tp.as_str()) {
                    push(
                        &mut diags,
                        DiagnosticCode::Ap1011,
                        format!("duplicate type parameter '{tp}' on class '{name}'"),
                        *span,
                    );
                }
            }
        }
        if let Stmt::FunctionDef {
            name,
            type_params,
            span,
            ..
        } = stmt
        {
            let mut seen: std::collections::HashSet<&str> = Default::default();
            for tp in type_params {
                if !seen.insert(tp.as_str()) {
                    push(
                        &mut diags,
                        DiagnosticCode::Ap1011,
                        format!("duplicate type parameter '{tp}' on function '{name}'"),
                        *span,
                    );
                }
            }
        }
        validate_stmt(
            stmt,
            Ctx::Public,
            false,
            &top_scope,
            &mut declared,
            &mut diags,
        );
    }
    validate_raise_context(&module.stmts, false, &mut diags, work);
    diags
}

fn validate_raise_context(
    stmts: &[Stmt],
    in_handler: bool,
    diags: &mut Vec<Diagnostic>,
    work: Option<&WorkControl>,
) {
    for stmt in stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        match stmt {
            Stmt::Raise {
                value: None, span, ..
            } if !in_handler => push(
                diags,
                DiagnosticCode::Ap0001,
                "bare raise requires an active except handler".into(),
                *span,
            ),
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                validate_raise_context(then_body, in_handler, diags, work);
                for (_, body) in elifs {
                    validate_raise_context(body, in_handler, diags, work);
                }
                if let Some(body) = else_body {
                    validate_raise_context(body, in_handler, diags, work);
                }
            }
            Stmt::While {
                body, else_body, ..
            }
            | Stmt::For {
                body, else_body, ..
            } => {
                validate_raise_context(body, in_handler, diags, work);
                if let Some(body) = else_body {
                    validate_raise_context(body, in_handler, diags, work);
                }
            }
            Stmt::With { body, .. } => validate_raise_context(body, in_handler, diags, work),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                validate_raise_context(body, in_handler, diags, work);
                for handler in handlers {
                    validate_raise_context(&handler.body, true, diags, work);
                }
                for suite in [else_body, finally_body].into_iter().flatten() {
                    validate_raise_context(suite, in_handler, diags, work);
                }
            }
            Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
                validate_raise_context(body, false, diags, work)
            }
            _ => {}
        }
    }
}

fn push(diags: &mut Vec<Diagnostic>, code: DiagnosticCode, message: String, span: Span) {
    diags.push(Diagnostic::new(code, message, span));
}

fn validate_loop_target(target: &LoopTarget, diags: &mut Vec<Diagnostic>) {
    if let LoopTarget::Pattern(pattern) = target {
        let mut names = std::collections::HashSet::new();
        validate_target_pattern(pattern, &mut names, diags);
        return;
    }
    let mut seen = std::collections::HashSet::new();
    for (name, span) in target.names() {
        if !seen.insert(name) {
            push(
                diags,
                DiagnosticCode::Ap0001,
                format!("duplicate loop target '{name}'"),
                span,
            );
        }
    }
}

fn validate_target_pattern<'a>(
    pattern: &'a TargetPattern,
    seen: &mut std::collections::HashSet<&'a str>,
    diags: &mut Vec<Diagnostic>,
) {
    match pattern {
        TargetPattern::Name(name, span) | TargetPattern::Starred(name, span) => {
            if name == "__all__" {
                push(
                    diags,
                    DiagnosticCode::Ap1008,
                    "__all__ must be assigned a constant list or tuple directly".into(),
                    *span,
                );
            }
            if !seen.insert(name) {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    format!("unpacking target '{name}' is repeated"),
                    *span,
                );
            }
        }
        TargetPattern::Sequence(items, _) => {
            let mut starred = false;
            for item in items {
                if let TargetPattern::Starred(_, span) = item {
                    if starred {
                        push(
                            diags,
                            DiagnosticCode::Ap0001,
                            "multiple starred targets in one sequence".into(),
                            *span,
                        );
                    }
                    starred = true;
                }
                validate_target_pattern(item, seen, diags);
            }
        }
    }
}

fn contains_named_expr(expr: &Expr) -> bool {
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::NamedExpr { .. } => return true,
            Expr::Attribute { obj, .. } | Expr::Unary { expr: obj, .. } => pending.push(obj),
            Expr::Call { callee, args, .. } => {
                pending.push(callee);
                pending.extend(args.iter().map(CallArg::value));
            }
            Expr::Subscript { obj, index, .. } => pending.extend([obj.as_ref(), index.as_ref()]),
            Expr::Slice {
                start, stop, step, ..
            } => pending.extend([start, stop, step].into_iter().flatten().map(Box::as_ref)),
            Expr::List { elements, .. }
            | Expr::Set { elements, .. }
            | Expr::Tuple { elements, .. } => pending.extend(elements),
            Expr::ListComp {
                element, clauses, ..
            }
            | Expr::SetComp {
                element, clauses, ..
            } => {
                pending.push(element);
                for clause in clauses {
                    pending.push(&clause.iterable);
                    pending.extend(&clause.filters);
                }
            }
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => {
                pending.extend([key.as_ref(), value.as_ref()]);
                for clause in clauses {
                    pending.push(&clause.iterable);
                    pending.extend(&clause.filters);
                }
            }
            Expr::Dict { entries, .. } => {
                for (key, value) in entries {
                    pending.extend([key, value]);
                }
            }
            Expr::Binary { left, right, .. }
            | Expr::BoolOp { left, right, .. }
            | Expr::Compare { left, right, .. } => pending.extend([left.as_ref(), right.as_ref()]),
            Expr::CompareChain { first, rest, .. } => {
                pending.push(first);
                pending.extend(rest.iter().map(|(_, value)| value));
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                pending.extend([cond.as_ref(), then.as_ref(), else_.as_ref()]);
            }
            Expr::Lambda { params, body, .. } => {
                pending.push(body);
                pending.extend(params.iter().filter_map(|param| param.default.as_ref()));
            }
            Expr::Name { .. }
            | Expr::Int { .. }
            | Expr::Float { .. }
            | Expr::Str { .. }
            | Expr::Bool { .. }
            | Expr::None_ { .. }
            | Expr::Ellipsis { .. } => {}
        }
    }
    false
}

fn validate_stmt(
    stmt: &Stmt,
    ctx: Ctx,
    in_loop: bool,
    scope: &Scope,
    declared: &mut std::collections::HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    if !checkpoint(scope) {
        return;
    }
    if ctx == Ctx::Class && stmt.direct_exprs().into_iter().any(contains_named_expr) {
        push(
            diags,
            DiagnosticCode::Ap0001,
            "assignment expressions in class bodies are outside the checked field model".into(),
            stmt_span(stmt),
        );
    }
    match stmt {
        Stmt::TypeAlias {
            name,
            type_params,
            type_param_specs,
            value,
            span,
        } => {
            if ctx != Ctx::Public {
                push(
                    diags,
                    DiagnosticCode::Ap1010,
                    format!("type alias '{name}' may only be declared at module scope"),
                    *span,
                );
            }
            let mut seen = std::collections::HashSet::new();
            for param in type_params {
                if !seen.insert(param) {
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        format!("duplicate type parameter '{param}' on alias '{name}'"),
                        *span,
                    );
                }
            }
            let alias_scope = Scope {
                tparams: type_params,
                generics: scope.generics,
                typing_aliases: scope.typing_aliases,
                module_aliases: scope.module_aliases,
                typed_dicts: scope.typed_dicts,
                dataclass_imported: scope.dataclass_imported,
                dataclass_field_imported: scope.dataclass_field_imported,
                dataclass_initvar_imported: scope.dataclass_initvar_imported,
                dataclass_kw_only_imported: scope.dataclass_kw_only_imported,
                enum_imported: scope.enum_imported,
                protocol_body: false,
                work: scope.work,
            };
            validate_type_params(type_param_specs, &alias_scope, name, diags);
            if mentions_typing_wrapper(value, "Unpack", &alias_scope) {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Unpack` is allowed only as the direct annotation of `**kwargs`".into(),
                    *span,
                );
            }
            if mentions_typing_wrapper(value, "Required", &alias_scope)
                || mentions_typing_wrapper(value, "NotRequired", &alias_scope)
            {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Required` and `NotRequired` are allowed only on TypedDict fields".into(),
                    *span,
                );
            }
            validate_type(value, &alias_scope, diags);
            declared.insert(name.clone());
        }
        Stmt::AnnotatedAssign {
            target,
            annotation,
            value,
            span,
        } => {
            // `ClassVar` marks class-level state: outside a class body it has
            // no meaning, so the subset rejects the misapplication.
            if ctx != Ctx::Class && mentions_classvar(annotation, scope) {
                push(
                    diags,
                    DiagnosticCode::Ap1011,
                    "`ClassVar` is only allowed on fields declared in a class body".into(),
                    *span,
                );
            }
            if ctx != Ctx::Class
                && (mentions_typing_wrapper(annotation, "Required", scope)
                    || mentions_typing_wrapper(annotation, "NotRequired", scope))
            {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Required` and `NotRequired` are allowed only on TypedDict fields".into(),
                    *span,
                );
            }
            if mentions_typing_wrapper(annotation, "Unpack", scope) {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Unpack` is allowed only as the direct annotation of `**kwargs`".into(),
                    *span,
                );
            }
            validate_type(annotation, scope, diags);
            declared.insert(target.clone());
            if let Some(v) = value {
                validate_expr(v, scope, diags);
            }
        }
        Stmt::Assign {
            target,
            value,
            span,
        } => {
            // AP1005: an unannotated *fresh* class field (dataclass-style
            // record member) must still declare its type. Module-level and
            // function-local variables are inferred by the type checker
            // instead (AP2012 when the inference is ambiguous), so plain
            // assignment there is not a subset violation.
            if ctx == Ctx::Class && !declared.contains(target) {
                push(
                    diags,
                    DiagnosticCode::Ap1005,
                    format!(
                        "class field '{target}' must have a type annotation; declare it as `{target}: Type = ...`"
                    ),
                    *span,
                );
            }
            validate_expr(value, scope, diags);
        }
        Stmt::ChainAssign { targets, value, .. } => {
            for (target, target_span) in targets {
                if target == "__all__" {
                    push(
                        diags,
                        DiagnosticCode::Ap1008,
                        "__all__ must be assigned a constant list or tuple directly".into(),
                        *target_span,
                    );
                }
                if ctx == Ctx::Class && !declared.contains(target) {
                    push(
                        diags,
                        DiagnosticCode::Ap1005,
                        format!("class field '{target}' must have a type annotation"),
                        *target_span,
                    );
                }
            }
            validate_expr(value, scope, diags);
        }
        Stmt::AugAssign {
            target,
            value,
            span,
            ..
        } => {
            if target == "__all__" {
                push(
                    diags,
                    DiagnosticCode::Ap1008,
                    "__all__ must be assigned a constant list or tuple directly".into(),
                    *span,
                );
            }
            if ctx == Ctx::Class && !declared.contains(target) {
                push(
                    diags,
                    DiagnosticCode::Ap1005,
                    format!("class field '{target}' must have a type annotation"),
                    *span,
                );
            }
            validate_expr(value, scope, diags);
        }
        Stmt::AugTargetAssign { target, value, .. } => {
            validate_expr(target, scope, diags);
            validate_expr(value, scope, diags);
        }
        Stmt::UnpackAssign { targets, value, .. } => {
            let mut seen = std::collections::HashSet::new();
            for (target, target_span) in targets {
                if target == "__all__" {
                    push(
                        diags,
                        DiagnosticCode::Ap1008,
                        "__all__ must be assigned a constant list or tuple directly".into(),
                        *target_span,
                    );
                }
                if !seen.insert(target) {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("unpacking target '{target}' is repeated"),
                        *target_span,
                    );
                }
            }
            validate_expr(value, scope, diags);
        }
        Stmt::PatternAssign { target, value, .. } => {
            let mut seen = std::collections::HashSet::new();
            validate_target_pattern(target, &mut seen, diags);
            validate_expr(value, scope, diags);
        }
        Stmt::Pass { .. } => {}
        Stmt::Raise { value, cause, .. } => {
            if let Some(value) = value {
                validate_expr(value, scope, diags);
            }
            if let Some(cause) = cause {
                validate_expr(cause, scope, diags);
            }
        }
        Stmt::Assert { cond, message, .. } => {
            validate_expr(cond, scope, diags);
            if let Some(message) = message {
                validate_expr(message, scope, diags);
            }
        }
        Stmt::With { items, body, .. } => {
            for item in items {
                validate_expr(&item.context, scope, diags);
                if let Some(target) = &item.target {
                    validate_target_pattern(target, &mut std::collections::HashSet::new(), diags);
                }
            }
            for s in body {
                validate_stmt(s, ctx, in_loop, scope, declared, diags);
            }
        }
        Stmt::Try {
            body,
            handlers,
            else_body,
            finally_body,
            ..
        } => {
            for s in body {
                validate_stmt(s, ctx, in_loop, scope, declared, diags);
            }
            for handler in handlers {
                for s in &handler.body {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
            if let Some(body) = else_body {
                for s in body {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
            if let Some(body) = finally_body {
                for s in body {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
        }
        Stmt::Break { span } | Stmt::Continue { span } => {
            if !in_loop {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    "loop control outside loop".into(),
                    *span,
                );
            }
        }
        Stmt::AttrAssign { value, .. } => {
            validate_expr(value, scope, diags);
        }
        Stmt::SubscriptAssign {
            obj, index, value, ..
        } => {
            validate_expr(obj, scope, diags);
            validate_expr(index, scope, diags);
            validate_expr(value, scope, diags);
        }
        Stmt::ExprStmt { expr, .. } => validate_expr(expr, scope, diags),
        // `return` is a function-body statement: at module or class scope it
        // is not valid Python at all (CPython: SyntaxError), so it is an
        // AP0001 subset failure rather than a type error.
        Stmt::Return { value, span } => {
            if ctx != Ctx::Function {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    "return outside function".into(),
                    *span,
                );
            }
            if let Some(v) = value {
                validate_expr(v, scope, diags);
            }
        }
        Stmt::If {
            cond,
            then_body,
            elifs,
            else_body,
            ..
        } => {
            validate_expr(cond, scope, diags);
            for b in then_body {
                validate_stmt(b, ctx, in_loop, scope, declared, diags);
            }
            for (c, b) in elifs {
                validate_expr(c, scope, diags);
                for s in b {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
            if let Some(b) = else_body {
                for s in b {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
        }
        Stmt::While {
            cond,
            body,
            else_body,
            ..
        } => {
            validate_expr(cond, scope, diags);
            for s in body {
                validate_stmt(s, ctx, true, scope, declared, diags);
            }
            if let Some(else_body) = else_body {
                for s in else_body {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
        }
        Stmt::For {
            target,
            iterable,
            body,
            else_body,
            ..
        } => {
            validate_loop_target(target, diags);
            validate_expr(iterable, scope, diags);
            // The loop variable is inferred from the iterable's element type
            // by the type checker (bound only for `list[T]` iterables in M8),
            // so no annotation is required here.
            for s in body {
                validate_stmt(s, ctx, true, scope, declared, diags);
            }
            if let Some(else_body) = else_body {
                for s in else_body {
                    validate_stmt(s, ctx, in_loop, scope, declared, diags);
                }
            }
        }
        Stmt::FunctionDef {
            name,
            decorators,
            type_params,
            params,
            return_type,
            body,
            span,
            type_param_specs,
        } => {
            for decorator in decorators {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    format!(
                        "decorator '@{}' is not supported on functions",
                        decorator.name
                    ),
                    decorator.span,
                );
            }
            declared.insert(name.clone());
            // The signature (and body) resolve with the enclosing scope's
            // type parameters plus this function's own; shadowing an outer
            // parameter is rejected (AP1011). Methods additionally cannot
            // declare *any* type parameter of their own (STATIC_ANALYSER.md,
            // "Generic type parameters"): call sites have no syntax to bind
            // them, so accepting one would defer failure to confusing spots.
            let mut scoped: Vec<String> = scope.tparams.to_vec();
            if ctx == Ctx::Class && !type_params.is_empty() {
                push(
                    diags,
                    DiagnosticCode::Ap1011,
                    format!(
                        "method '{name}' cannot declare type parameters; only the class's are in scope"
                    ),
                    *span,
                );
            } else {
                for tp in type_params {
                    // Only the *enclosing* scope counts for shadowing;
                    // duplicates within this list are reported once by the
                    // prescan above.
                    if scope.tparams.contains(tp) {
                        push(
                            diags,
                            DiagnosticCode::Ap1011,
                            format!(
                                "type parameter '{tp}' of '{name}' shadows an enclosing type parameter"
                            ),
                            *span,
                        );
                    } else if !scoped.contains(tp) {
                        scoped.push(tp.clone());
                    }
                }
            }
            let fn_scope = Scope {
                tparams: &scoped,
                generics: scope.generics,
                typing_aliases: scope.typing_aliases,
                module_aliases: scope.module_aliases,
                typed_dicts: scope.typed_dicts,
                dataclass_imported: scope.dataclass_imported,
                dataclass_field_imported: scope.dataclass_field_imported,
                dataclass_initvar_imported: scope.dataclass_initvar_imported,
                dataclass_kw_only_imported: scope.dataclass_kw_only_imported,
                enum_imported: scope.enum_imported,
                protocol_body: scope.protocol_body,
                work: scope.work,
            };
            validate_type_params(type_param_specs, &fn_scope, name, diags);
            // AP1002: every parameter must carry an annotation, except `self`
            // in a method. Duplicate parameter names are not valid Python at
            // all (CPython: SyntaxError), so they are an AP0001 failure.
            let mut seen_params: std::collections::HashSet<String> = Default::default();
            let mut positional_default_seen = false;
            for p in params {
                if !seen_params.insert(p.name.clone()) {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("duplicate argument '{}' in definition of '{name}'", p.name),
                        p.span,
                    );
                }
                if let Some(annotation) = &p.annotation {
                    let valid_unpack = p.kind == ParamKind::VarKeyword
                        && is_outer_typing_wrapper(annotation, "Unpack", &fn_scope);
                    if mentions_typing_wrapper(annotation, "Unpack", &fn_scope) && !valid_unpack {
                        push(
                            diags,
                            DiagnosticCode::Ap1009,
                            "`Unpack` is allowed only as the direct annotation of `**kwargs`"
                                .into(),
                            p.span,
                        );
                    }
                    if mentions_typing_wrapper(annotation, "Required", &fn_scope)
                        || mentions_typing_wrapper(annotation, "NotRequired", &fn_scope)
                    {
                        push(
                            diags,
                            DiagnosticCode::Ap1009,
                            "`Required` and `NotRequired` are allowed only on TypedDict fields"
                                .into(),
                            p.span,
                        );
                    }
                }
                if p.name == "self" {
                    if let Some(t) = &p.annotation {
                        validate_type(t, &fn_scope, diags);
                    }
                } else {
                    match &p.annotation {
                        Some(t) => validate_type(t, &fn_scope, diags),
                        None => push(
                            diags,
                            DiagnosticCode::Ap1002,
                            format!("parameter '{}' must have a type annotation", p.name),
                            p.span,
                        ),
                    }
                }

                if matches!(
                    p.kind,
                    ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                ) {
                    if p.default.is_some() {
                        positional_default_seen = true;
                    } else if positional_default_seen {
                        push(
                            diags,
                            DiagnosticCode::Ap0001,
                            format!(
                                "non-default parameter '{}' follows a default parameter",
                                p.name
                            ),
                            p.span,
                        );
                    }
                }
                if let Some(default) = &p.default {
                    if contains_named_expr(default) {
                        push(
                            diags,
                            DiagnosticCode::Ap0001,
                            "assignment expressions in parameter defaults are outside this profile"
                                .into(),
                            p.span,
                        );
                    }
                    if matches!(default, Expr::Ellipsis { .. }) {
                        if !(ctx == Ctx::Class && scope.protocol_body) {
                            push(
                                diags,
                                DiagnosticCode::Ap0001,
                                "`...` parameter defaults are allowed only on protocol methods"
                                    .into(),
                                p.span,
                            );
                        }
                    } else {
                        validate_expr(default, &fn_scope, diags);
                    }
                }
                if matches!(p.kind, ParamKind::VarPositional | ParamKind::VarKeyword)
                    && p.default.is_some()
                {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("variadic parameter '{}' cannot have a default", p.name),
                        p.span,
                    );
                }
            }
            // AP1003 is reserved/unemitted: a missing return type is now
            // inferred from the body (ambiguous inference is AP2022). When an
            // annotation is present it is still validated below.
            if let Some(t) = return_type {
                if mentions_typing_wrapper(t, "Unpack", &fn_scope) {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`Unpack` is allowed only as the direct annotation of `**kwargs`".into(),
                        *span,
                    );
                }
                if mentions_typing_wrapper(t, "Required", &fn_scope)
                    || mentions_typing_wrapper(t, "NotRequired", &fn_scope)
                {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`Required` and `NotRequired` are allowed only on TypedDict fields".into(),
                        *span,
                    );
                }
                validate_type(t, &fn_scope, diags);
            }
            for s in body {
                validate_stmt(s, Ctx::Function, false, &fn_scope, declared, diags);
            }
        }
        Stmt::ClassDef {
            name,
            decorators,
            type_params,
            bases,
            keywords,
            body,
            span,
            type_param_specs,
        } => {
            declared.insert(name.clone());
            // AP1010: classes are module-scope declarations; a nested class
            // body is never collected and its name never resolves.
            if ctx != Ctx::Public {
                push(
                    diags,
                    DiagnosticCode::Ap1010,
                    format!("class '{name}' may only be declared at module scope"),
                    *span,
                );
            }
            let dataclass_config = (decorators.len() == 1
                && canon(scope, &decorators[0].name) == "dataclass"
                && scope.dataclass_imported)
                .then(|| dataclass_options(&decorators[0]).ok())
                .flatten();
            let is_dataclass = dataclass_config.is_some();
            let dataclass_config = dataclass_config.unwrap_or_default();
            let is_protocol_decl = bases
                .iter()
                .any(|base| canon(scope, &base.name) == "Protocol");
            for decorator in decorators {
                let canonical_decorator = canon(scope, &decorator.name);
                if canonical_decorator == "runtime_checkable" {
                    if decorator.called || !decorator.args.is_empty() || !is_protocol_decl {
                        push(
                            diags,
                            DiagnosticCode::Ap0001,
                            "`@runtime_checkable` must be applied bare to a Protocol declaration"
                                .into(),
                            decorator.span,
                        );
                    }
                } else if canonical_decorator != "dataclass" {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("decorator '@{}' is not supported", decorator.name),
                        decorator.span,
                    );
                } else if !scope.dataclass_imported {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        "`@dataclass` requires `from dataclasses import dataclass`".into(),
                        decorator.span,
                    );
                } else if let Err(message) = dataclass_options(decorator) {
                    push(diags, DiagnosticCode::Ap0001, message, decorator.span);
                }
            }
            // Base validation (AP1001) and protocol conformance (AP2101–AP2104)
            // need the class table, so they run in the type checker's
            // conformance pass — not here. Arity rules for instantiated bases
            // mirror the annotation rules (M14), applied per base of the
            // list (M15).
            let is_typed_dict = scope.typed_dicts.contains(name);
            let is_named_tuple = bases
                .iter()
                .any(|base| canon(scope, &base.name) == "NamedTuple");
            let is_enum = bases.iter().any(|base| canon(scope, &base.name) == "Enum");
            if is_enum {
                if !scope.enum_imported {
                    push(
                        diags,
                        DiagnosticCode::Ap1001,
                        "`Enum` requires `from enum import Enum`".into(),
                        *span,
                    );
                }
                if bases.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap2104,
                        format!("enum '{name}' must derive only from `Enum`"),
                        *span,
                    );
                }
                if !type_params.is_empty() {
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        format!("enum '{name}' cannot declare type parameters in M25"),
                        *span,
                    );
                }
                if !decorators.is_empty() {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("enum '{name}' cannot use decorators"),
                        *span,
                    );
                }
            }
            if is_typed_dict {
                if bases.iter().any(|base| {
                    canon(scope, &base.name) != "TypedDict"
                        && !scope.typed_dicts.contains(&base.name)
                }) {
                    push(
                        diags,
                        DiagnosticCode::Ap2104,
                        format!("TypedDict '{name}' may derive only from other TypedDicts"),
                        *span,
                    );
                }
                if !type_params.is_empty() {
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        format!("TypedDict '{name}' cannot declare type parameters in M22"),
                        *span,
                    );
                }
            }
            let mut class_keywords = std::collections::HashSet::new();
            for (keyword, value, keyword_span) in keywords {
                if !class_keywords.insert(keyword.as_str()) {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("class keyword '{keyword}' is repeated"),
                        *keyword_span,
                    );
                } else if !is_typed_dict || keyword != "total" {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("unsupported class keyword '{keyword}'"),
                        *keyword_span,
                    );
                } else if !matches!(value, Expr::Bool { .. }) {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        "TypedDict `total` must be the literal True or False".into(),
                        *keyword_span,
                    );
                }
            }
            if is_named_tuple {
                if bases.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap2104,
                        format!("NamedTuple '{name}' must derive only from `NamedTuple`"),
                        *span,
                    );
                }
                if !type_params.is_empty() {
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        format!("NamedTuple '{name}' cannot declare type parameters in M23"),
                        *span,
                    );
                }
            }
            let class_scope = Scope {
                tparams: type_params,
                generics: scope.generics,
                typing_aliases: scope.typing_aliases,
                module_aliases: scope.module_aliases,
                typed_dicts: scope.typed_dicts,
                dataclass_imported: scope.dataclass_imported,
                dataclass_field_imported: scope.dataclass_field_imported,
                dataclass_initvar_imported: scope.dataclass_initvar_imported,
                dataclass_kw_only_imported: scope.dataclass_kw_only_imported,
                enum_imported: scope.enum_imported,
                protocol_body: bases.iter().any(|b| canon(scope, &b.name) == "Protocol"),
                work: scope.work,
            };
            validate_type_params(type_param_specs, &class_scope, name, diags);
            for base in bases {
                match canon(scope, &base.name) {
                    "Protocol" => {
                        if !base.args.is_empty() {
                            push(
                                diags,
                                DiagnosticCode::Ap1011,
                                "`Protocol` is not generic and takes no type parameters".into(),
                                *span,
                            );
                        }
                    }
                    "TypedDict" => {
                        if !base.args.is_empty() {
                            push(
                                diags,
                                DiagnosticCode::Ap1011,
                                "`TypedDict` is not generic and takes no type parameters".into(),
                                *span,
                            );
                        }
                    }
                    "NamedTuple" => {
                        if !base.args.is_empty() {
                            push(
                                diags,
                                DiagnosticCode::Ap1011,
                                "`NamedTuple` is not generic and takes no type parameters".into(),
                                *span,
                            );
                        }
                    }
                    "Enum" if is_enum => {
                        if !base.args.is_empty() {
                            push(
                                diags,
                                DiagnosticCode::Ap1011,
                                "`Enum` is not generic and takes no type parameters".into(),
                                *span,
                            );
                        }
                    }
                    b => {
                        // Arity rules mirror annotations (M14): a bare generic
                        // base omits required parameters (`AP1009`); an explicit
                        // argument list on a non-generic one is meaningless
                        // (`AP1011`). A bare non-generic base stays legal.
                        let arity = scope.generics.get(b).copied();
                        match (arity, base.args.is_empty()) {
                            (None, _)
                            | (Some(GenericArity { total: 0, .. }), true)
                            | (Some(GenericArity { required: 0, .. }), true) => {
                                for a in &base.args {
                                    validate_type(a, &class_scope, diags);
                                }
                            }
                            (Some(GenericArity { total: 0, .. }), false) => {
                                push(
                                    diags,
                                    DiagnosticCode::Ap1011,
                                    format!(
                                        "class '{b}' is not generic and takes no type parameters"
                                    ),
                                    *span,
                                );
                            }
                            (Some(GenericArity { required, .. }), true) => {
                                push(
                                    diags,
                                    DiagnosticCode::Ap1009,
                                    format!(
                                        "generic class '{b}' requires at least {required} type parameter(s)"
                                    ),
                                    *span,
                                );
                            }
                            (Some(GenericArity { required, total }), false)
                                if base.args.len() < required || base.args.len() > total =>
                            {
                                push(
                                    diags,
                                    DiagnosticCode::Ap1009,
                                    format!(
                                        "class '{b}' expects {required}..={total} type parameter(s), got {}",
                                        base.args.len()
                                    ),
                                    *span,
                                );
                            }
                            (Some(_), false) => {
                                for a in &base.args {
                                    validate_type(a, &class_scope, diags);
                                }
                            }
                        }
                    }
                }
            }
            //
            // AP2103: a class body — protocol or concrete — is a record
            // declaration plus methods. Control flow, expression statements,
            // and plain assignments have no meaning there (and fields declared
            // under a condition would never reach the class's field table).
            // Offending statements are reported once and not validated
            // further; declarations additionally get their member-duplicate
            // check (AP2205) before normal validation.
            let mut members: std::collections::HashSet<String> = Default::default();
            let mut named_tuple_default_seen = false;
            let mut dataclass_default_seen = false;
            let mut dataclass_kw_only = dataclass_config.kw_only;
            let has_explicit_init = body
                .iter()
                .any(|stmt| matches!(stmt, Stmt::FunctionDef { name, .. } if name == "__init__"));
            for s in body {
                if is_enum {
                    let (Stmt::Assign {
                        target,
                        value,
                        span: member_span,
                    }
                    | Stmt::AnnotatedAssign {
                        target,
                        value: Some(value),
                        span: member_span,
                        ..
                    }) = s
                    else {
                        push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!("enum '{name}' body may contain only member assignments"),
                            stmt_span(s),
                        );
                        continue;
                    };
                    if !members.insert(target.clone()) {
                        push(
                            diags,
                            DiagnosticCode::Ap2205,
                            format!("enum '{name}' declares member '{target}' more than once"),
                            *member_span,
                        );
                    }
                    if !is_enum_value(value) {
                        push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!(
                                "enum member '{target}' value must be a constant int, str, bool, or tuple"
                            ),
                            *member_span,
                        );
                    }
                    validate_expr(value, &class_scope, diags);
                    continue;
                }
                if is_typed_dict && !matches!(s, Stmt::AnnotatedAssign { value: None, .. }) {
                    push(
                        diags,
                        DiagnosticCode::Ap2103,
                        format!(
                            "TypedDict '{name}' body may contain only required annotated fields"
                        ),
                        stmt_span(s),
                    );
                    continue;
                }
                if is_typed_dict {
                    if let Stmt::AnnotatedAssign {
                        annotation, span, ..
                    } = s
                    {
                        if typed_dict_qualifier_count(annotation, &class_scope) > 1 {
                            push(
                                diags,
                                DiagnosticCode::Ap1009,
                                "TypedDict Required and NotRequired qualifiers cannot be nested"
                                    .into(),
                                *span,
                            );
                        }
                    }
                }
                if is_named_tuple {
                    let Stmt::AnnotatedAssign { target, value, .. } = s else {
                        push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!("NamedTuple '{name}' body may contain only annotated fields"),
                            stmt_span(s),
                        );
                        continue;
                    };
                    if target.starts_with('_') {
                        push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!("NamedTuple field '{target}' cannot start with an underscore"),
                            stmt_span(s),
                        );
                    }
                    match value {
                        Some(default) => {
                            named_tuple_default_seen = true;
                            if !is_synthesized_record_default(default) {
                                push(
                                    diags,
                                    DiagnosticCode::Ap2103,
                                    format!(
                                        "default for NamedTuple field '{target}' must be a constant"
                                    ),
                                    stmt_span(s),
                                );
                            }
                        }
                        None if named_tuple_default_seen => push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!(
                                "required NamedTuple field '{target}' cannot follow a defaulted field"
                            ),
                            stmt_span(s),
                        ),
                        None => {}
                    }
                }
                if is_dataclass {
                    if let Stmt::AnnotatedAssign {
                        target,
                        annotation,
                        value,
                        ..
                    } = s
                    {
                        if is_dataclass_kw_only_marker(annotation) {
                            if !scope.dataclass_kw_only_imported {
                                push(
                                    diags,
                                    DiagnosticCode::Ap2103,
                                    "dataclass KW_ONLY marker requires `from dataclasses import KW_ONLY`"
                                        .into(),
                                    stmt_span(s),
                                );
                            }
                            if value.is_some() || dataclass_kw_only {
                                push(
                                    diags,
                                    DiagnosticCode::Ap2103,
                                    "dataclass may declare at most one valueless KW_ONLY marker"
                                        .into(),
                                    stmt_span(s),
                                );
                            }
                            dataclass_kw_only = true;
                        }
                        if is_dataclass_initvar(annotation) && !scope.dataclass_initvar_imported {
                            push(
                                diags,
                                DiagnosticCode::Ap2103,
                                "InitVar field requires `from dataclasses import InitVar`".into(),
                                stmt_span(s),
                            );
                        }
                        // ClassVar is class-level state, never a dataclass
                        // instance field or constructor parameter.
                        if !mentions_classvar(annotation, &class_scope)
                            && !is_dataclass_kw_only_marker(annotation)
                        {
                            if target == "__init__" && !has_explicit_init {
                                push(
                                    diags,
                                    DiagnosticCode::Ap2205,
                                    "dataclass field '__init__' conflicts with the synthesized constructor"
                                        .into(),
                                    stmt_span(s),
                                );
                            }
                            let field_options = value.as_ref().and_then(|default| {
                                match dataclass_field_options_with_aliases(default, scope.typing_aliases) {
                                    Ok(Some(options)) if scope.dataclass_field_imported => {
                                        Some(options)
                                    }
                                    Ok(Some(_)) => {
                                        push(
                                            diags,
                                            DiagnosticCode::Ap2103,
                                            "field specifier requires `from dataclasses import field`"
                                                .into(),
                                            stmt_span(s),
                                        );
                                        None
                                    }
                                    Ok(None) => None,
                                    Err(message) => {
                                        push(
                                            diags,
                                            DiagnosticCode::Ap2103,
                                            message,
                                            stmt_span(s),
                                        );
                                        None
                                    }
                                }
                            });
                            let participates_in_init =
                                field_options.as_ref().is_none_or(|options| options.init);
                            let keyword_only = field_options
                                .as_ref()
                                .and_then(|options| options.kw_only)
                                .unwrap_or(dataclass_kw_only);
                            let has_default = field_options.as_ref().is_some_and(|options| {
                                options.default.is_some() || options.default_factory.is_some()
                            }) || value.is_some() && field_options.is_none();
                            if participates_in_init && !keyword_only {
                                if has_default {
                                    dataclass_default_seen = true;
                                } else if dataclass_default_seen {
                                    push(
                                        diags,
                                        DiagnosticCode::Ap2103,
                                        format!(
                                            "required dataclass field '{target}' cannot follow a defaulted field"
                                        ),
                                        stmt_span(s),
                                    );
                                }
                            }
                            if let Some(default) = value {
                                if field_options.is_none()
                                    && !is_synthesized_record_default(default)
                                {
                                    push(
                                        diags,
                                        DiagnosticCode::Ap2103,
                                        format!(
                                            "default for dataclass field '{target}' must be a constant or field(...)"
                                        ),
                                        stmt_span(s),
                                    );
                                }
                            }
                        }
                    }
                }
                if !is_typed_dict {
                    if let Stmt::AnnotatedAssign {
                        annotation, span, ..
                    } = s
                    {
                        if mentions_typing_wrapper(annotation, "Required", &class_scope)
                            || mentions_typing_wrapper(annotation, "NotRequired", &class_scope)
                        {
                            push(
                                diags,
                                DiagnosticCode::Ap1009,
                                "`Required` and `NotRequired` are allowed only on TypedDict fields"
                                    .into(),
                                *span,
                            );
                        }
                    }
                }
                match s {
                    // Plain assigns are unannotated fields (AP1005 below);
                    // nested classes keep their specific AP1010 diagnostic;
                    // `return` keeps its invalid-Python AP0001 diagnostic.
                    Stmt::AnnotatedAssign { .. }
                    | Stmt::Assign { .. }
                    | Stmt::Pass { .. }
                    | Stmt::FunctionDef { .. }
                    | Stmt::ClassDef { .. }
                    | Stmt::Return { .. } => {}
                    _ => {
                        push(
                            diags,
                            DiagnosticCode::Ap2103,
                            format!(
                                "class '{name}' body may contain only field and method declarations"
                            ),
                            stmt_span(s),
                        );
                        continue;
                    }
                }
                let member = match s {
                    Stmt::AnnotatedAssign { target, span, .. }
                    | Stmt::Assign { target, span, .. }
                    | Stmt::FunctionDef {
                        name: target, span, ..
                    } => Some((target, span)),
                    _ => None,
                };
                if let Some((member, member_span)) = member {
                    if !members.insert(member.clone()) {
                        push(
                            diags,
                            DiagnosticCode::Ap2205,
                            format!("class '{name}' declares '{member}' more than once"),
                            *member_span,
                        );
                    }
                }
                // The class body resolves with the class's own type
                // parameters in scope (`value: T` inside `class Box[T]`).
                validate_stmt(s, Ctx::Class, false, &class_scope, declared, diags);
            }
        }
        Stmt::Import { .. } => {}
        Stmt::ScopeDecl { nonlocal, span, .. } => {
            if *nonlocal && ctx != Ctx::Function {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    "nonlocal requires an enclosing function binding".into(),
                    *span,
                );
            }
        }
        Stmt::FromImport { names, span, .. } => {
            // AP1008: star imports are prohibited.
            if names.iter().any(|(n, _)| n == "__star__") {
                push(
                    diags,
                    DiagnosticCode::Ap1008,
                    "star imports are not allowed in the ApplePie subset".into(),
                    *span,
                );
            }
        }
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::TypeAlias { span, .. }
        | Stmt::AnnotatedAssign { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::ChainAssign { span, .. }
        | Stmt::AugAssign { span, .. }
        | Stmt::AugTargetAssign { span, .. }
        | Stmt::UnpackAssign { span, .. }
        | Stmt::PatternAssign { span, .. }
        | Stmt::Pass { span }
        | Stmt::ScopeDecl { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Raise { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::With { span, .. }
        | Stmt::Try { span, .. }
        | Stmt::AttrAssign { span, .. }
        | Stmt::SubscriptAssign { span, .. }
        | Stmt::ExprStmt { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::FunctionDef { span, .. }
        | Stmt::ClassDef { span, .. }
        | Stmt::Import { span, .. }
        | Stmt::FromImport { span, .. } => *span,
    }
}

/// Synthesized record constructors keep defaults deterministic:
/// only scalar constants (and a unary minus applied to a numeric constant)
/// are admitted in NamedTuple and dataclass declarations.
fn is_synthesized_record_default(expr: &Expr) -> bool {
    match expr {
        Expr::Int { .. }
        | Expr::Float { .. }
        | Expr::Str { .. }
        | Expr::Bool { .. }
        | Expr::None_ { .. } => true,
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            expr,
            ..
        } => matches!(expr.as_ref(), Expr::Int { .. } | Expr::Float { .. }),
        _ => false,
    }
}

/// M25 enum values are fully static. Tuple constants may nest, while floats,
/// None, calls, names, and container literals are deliberately excluded.
fn is_enum_value(expr: &Expr) -> bool {
    match expr {
        Expr::Int { .. } | Expr::Str { .. } | Expr::Bool { .. } => true,
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            expr,
            ..
        } => matches!(expr.as_ref(), Expr::Int { .. }),
        Expr::Tuple { elements, .. } => elements.iter().all(is_enum_value),
        _ => false,
    }
}

fn validate_expr(expr: &Expr, scope: &Scope, diags: &mut Vec<Diagnostic>) {
    if !checkpoint(scope) {
        return;
    }
    match expr {
        Expr::NamedExpr {
            target,
            target_span,
            value,
            ..
        } => {
            if target == "__all__" {
                push(
                    diags,
                    DiagnosticCode::Ap1008,
                    "__all__ must be assigned a constant list or tuple directly".into(),
                    *target_span,
                );
            }
            validate_expr(value, scope, diags);
        }
        Expr::Name { .. }
        | Expr::Int { .. }
        | Expr::Float { .. }
        | Expr::Str { .. }
        | Expr::Bool { .. } => {}
        Expr::None_ { .. } => {}
        Expr::Attribute { obj, .. } => validate_expr(obj, scope, diags),
        Expr::Call { callee, args, .. } => {
            let functional_typed_dict = match callee.as_ref() {
                Expr::Name { name, .. } => canon(scope, name) == "TypedDict",
                Expr::Attribute { obj, name, .. } => {
                    name == "TypedDict"
                        && matches!(obj.as_ref(), Expr::Name { name, .. } if name == "typing")
                }
                _ => false,
            };
            if functional_typed_dict {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "functional TypedDict construction is excluded; declare a TypedDict class"
                        .into(),
                    expr_span(expr),
                );
            }
            // AP1007: dynamic attribute mutation is prohibited.
            if let Expr::Name { name, .. } = callee.as_ref() {
                if matches!(name.as_str(), "setattr" | "getattr" | "delattr") {
                    push(
                        diags,
                        DiagnosticCode::Ap1007,
                        format!("dynamic attribute mutation is prohibited: '{name}'"),
                        expr_span(expr),
                    );
                }
            }
            validate_expr(callee, scope, diags);
            let mut saw_keyword = false;
            let mut saw_keyword_unpack = false;
            let mut keyword_names = std::collections::HashSet::new();
            for a in args {
                match a {
                    CallArg::Positional { value, span } => {
                        if saw_keyword {
                            push(
                                diags,
                                DiagnosticCode::Ap0001,
                                "positional argument follows keyword argument".into(),
                                *span,
                            );
                        }
                        validate_expr(value, scope, diags);
                    }
                    CallArg::Keyword { name, value, span } => {
                        saw_keyword = true;
                        if !keyword_names.insert(name.clone()) {
                            push(
                                diags,
                                DiagnosticCode::Ap0001,
                                format!("keyword argument '{name}' is repeated"),
                                *span,
                            );
                        }
                        validate_expr(value, scope, diags);
                    }
                    CallArg::Starred { value, span } => {
                        if saw_keyword_unpack {
                            push(
                                diags,
                                DiagnosticCode::Ap0001,
                                "positional expansion follows keyword expansion".into(),
                                *span,
                            );
                        }
                        validate_expr(value, scope, diags);
                    }
                    CallArg::KwStarred { value, .. } => {
                        saw_keyword = true;
                        saw_keyword_unpack = true;
                        validate_expr(value, scope, diags);
                    }
                }
            }
        }
        Expr::Subscript { obj, index, .. } => {
            validate_expr(obj, scope, diags);
            validate_expr(index, scope, diags);
        }
        Expr::Slice {
            start, stop, step, ..
        } => {
            for part in [start, stop, step].into_iter().flatten() {
                validate_expr(part, scope, diags);
            }
        }
        Expr::List { elements, .. } | Expr::Set { elements, .. } => {
            for e in elements {
                validate_expr(e, scope, diags);
            }
        }
        Expr::ListComp {
            element, clauses, ..
        }
        | Expr::SetComp {
            element, clauses, ..
        } => {
            if contains_named_expr(expr) {
                push(diags, DiagnosticCode::Ap0001, "assignment expressions in comprehensions require enclosing-scope binding and are outside this profile".into(), expr_span(expr));
            }
            for clause in clauses {
                validate_loop_target(&clause.target, diags);
                validate_expr(&clause.iterable, scope, diags);
                for filter in &clause.filters {
                    validate_expr(filter, scope, diags);
                }
            }
            validate_expr(element, scope, diags);
        }
        Expr::DictComp {
            key,
            value,
            clauses,
            ..
        } => {
            if contains_named_expr(expr) {
                push(diags, DiagnosticCode::Ap0001, "assignment expressions in comprehensions require enclosing-scope binding and are outside this profile".into(), expr_span(expr));
            }
            for clause in clauses {
                validate_loop_target(&clause.target, diags);
                validate_expr(&clause.iterable, scope, diags);
                for filter in &clause.filters {
                    validate_expr(filter, scope, diags);
                }
            }
            validate_expr(key, scope, diags);
            validate_expr(value, scope, diags);
        }
        Expr::Tuple { elements, .. } => {
            for e in elements {
                validate_expr(e, scope, diags);
            }
        }
        Expr::Dict { entries, .. } => {
            for (k, v) in entries {
                validate_expr(k, scope, diags);
                validate_expr(v, scope, diags);
            }
        }
        Expr::Unary { expr: inner, .. } => validate_expr(inner, scope, diags),
        Expr::Binary { left, right, .. } | Expr::BoolOp { left, right, .. } => {
            validate_expr(left, scope, diags);
            validate_expr(right, scope, diags);
        }
        Expr::Compare { left, right, .. } => {
            validate_expr(left, scope, diags);
            validate_expr(right, scope, diags);
        }
        Expr::CompareChain { first, rest, .. } => {
            validate_expr(first, scope, diags);
            for (_, right) in rest {
                validate_expr(right, scope, diags);
            }
        }
        Expr::IfExp {
            cond, then, else_, ..
        } => {
            validate_expr(cond, scope, diags);
            validate_expr(then, scope, diags);
            validate_expr(else_, scope, diags);
        }
        Expr::Lambda { params, body, .. } => {
            if contains_named_expr(expr) {
                push(
                    diags,
                    DiagnosticCode::Ap0001,
                    "assignment expressions in lambda expressions are outside this profile".into(),
                    expr_span(expr),
                );
            }
            let mut names = std::collections::HashSet::new();
            let mut positional_default_seen = false;
            for p in params {
                if !names.insert(p.name.clone()) {
                    push(
                        diags,
                        DiagnosticCode::Ap0001,
                        format!("duplicate lambda parameter '{}'", p.name),
                        p.span,
                    );
                }
                if let Some(t) = &p.annotation {
                    validate_type(t, scope, diags);
                }
                if matches!(
                    p.kind,
                    ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                ) {
                    if p.default.is_some() {
                        positional_default_seen = true;
                    } else if positional_default_seen {
                        push(
                            diags,
                            DiagnosticCode::Ap0001,
                            format!(
                                "non-default lambda parameter '{}' follows a default",
                                p.name
                            ),
                            p.span,
                        );
                    }
                }
                if let Some(default) = &p.default {
                    validate_expr(default, scope, diags);
                }
            }
            validate_expr(body, scope, diags);
        }
        Expr::Ellipsis { span } => push(
            diags,
            DiagnosticCode::Ap0001,
            "ellipsis values are outside the ApplePie profile".into(),
            *span,
        ),
    }
}

/// Built-in generic annotations that carry no checkable type when written
/// bare (STATIC_ANALYSER.md: "no generic type with omitted parameters").
const BARE_GENERICS: &[&str] = &[
    "list", "dict", "set", "tuple", "type", "List", "Dict", "Set", "Tuple", "Optional", "Union",
];

fn validate_type_params(
    params: &[crate::ast::TypeParam],
    scope: &Scope<'_>,
    owner: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if !checkpoint(scope) {
        return;
    }
    let mut saw_default = false;
    for param in params {
        if !param.constraints.is_empty() && param.constraints.len() < 2 {
            push(
                diags,
                DiagnosticCode::Ap1011,
                format!(
                    "constrained type parameter '{}' on '{owner}' needs at least two constraints",
                    param.name
                ),
                param.span,
            );
        }
        if let Some(bound) = &param.bound {
            validate_type(bound, scope, diags);
        }
        for constraint in &param.constraints {
            validate_type(constraint, scope, diags);
        }
        if let Some(default) = &param.default {
            saw_default = true;
            validate_type(default, scope, diags);
        } else if saw_default {
            push(
                diags,
                DiagnosticCode::Ap1011,
                format!(
                    "type parameter '{}' without a default follows a defaulted parameter on '{owner}'",
                    param.name
                ),
                param.span,
            );
        }
    }
}

fn validate_type(ty: &TypeExpr, scope: &Scope, diags: &mut Vec<Diagnostic>) {
    validate_type_at(ty, false, scope, diags);
}

/// `is_generic_base` marks the `list` of `list[int]`: a generic base is
/// *supposed* to be written bare there, so only its parameters are checked
/// against the bare-annotation rules.
fn validate_type_at(
    ty: &TypeExpr,
    is_generic_base: bool,
    scope: &Scope,
    diags: &mut Vec<Diagnostic>,
) {
    if !checkpoint(scope) {
        return;
    }
    match ty {
        TypeExpr::Name { name: n, span } => {
            let cn = canon(scope, n);
            if cn == "Any" {
                // AP1006: `Any` is rejected anywhere — even shadowed by a
                // type-parameter name.
                push(
                    diags,
                    DiagnosticCode::Ap1006,
                    "`Any` is not allowed: ApplePie requires fully resolved types".into(),
                    *span,
                );
            } else if scope.tparams.iter().any(|tp| tp == n) {
                // An in-scope type parameter (`T` of `class Box[T]`) needs no
                // further subset checks here; resolution is the checker's job.
            } else if !is_generic_base
                && scope
                    .generics
                    .get(n)
                    .is_some_and(|arity| arity.required > 0)
            {
                // AP1009: a bare user generic (`x: Box`) omits its parameters.
                let arity = scope.generics[n].required;
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    format!("generic class '{n}' requires {arity} type parameter(s)"),
                    *span,
                );
            } else if !is_generic_base && BARE_GENERICS.contains(&cn) {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    format!("generic type '{cn}' requires type parameters"),
                    *span,
                );
            } else if !is_generic_base && cn == "Final" {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Final` requires a type parameter: write `Final[T]`".into(),
                    *span,
                );
            } else if !is_generic_base && cn == "Callable" {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Callable` requires declared parameters and return type: write `Callable[[P], R]`"
                        .into(),
                    *span,
                );
            } else if !is_generic_base && cn == "ClassVar" {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`ClassVar` requires a type parameter: write `ClassVar[T]`".into(),
                    *span,
                );
            } else if !is_generic_base && cn == "Literal" {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Literal` requires at least one value: write `Literal[v, ...]`".into(),
                    *span,
                );
            } else if !is_generic_base && cn == "Annotated" {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "`Annotated` requires a type and metadata: write `Annotated[T, ...]`".into(),
                    *span,
                );
            } else if !is_generic_base && matches!(cn, "TypeGuard" | "TypeIs") {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    format!("`{cn}` requires exactly one narrowing target"),
                    *span,
                );
            }
        }
        TypeExpr::Subscript { obj, args, span } => {
            // AP1011: a type parameter cannot itself be parameterized
            // (`T[int]` has no meaning).
            if let TypeExpr::Name { name: base, .. } = obj.as_ref() {
                let cbase = canon(scope, base);
                if scope.tparams.iter().any(|tp| tp == base) {
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        format!("type parameter '{base}' cannot be parameterized"),
                        *span,
                    );
                } else if let Some(arity) = scope.generics.get(base) {
                    if arity.total == 0 {
                        push(
                            diags,
                            DiagnosticCode::Ap1011,
                            format!("class '{base}' is not generic and takes no type parameters"),
                            *span,
                        );
                    } else if (args.len() < arity.required || args.len() > arity.total)
                        && !args.is_empty()
                    {
                        // AP1009: wrong number of type arguments.
                        push(
                            diags,
                            DiagnosticCode::Ap1009,
                            format!(
                                "generic type '{base}' expects {}..={} type parameter(s), got {}",
                                arity.required,
                                arity.total,
                                args.len()
                            ),
                            *span,
                        );
                    }
                }
                // AP1009: `...` parameters (`Callable[..., R]`) leave part of
                // the signature unchecked, which the subset forbids.
                if cbase == "Callable" {
                    let ellipsis = args
                        .iter()
                        .find_map(|arg| find_ellipsis_span(arg, scope));
                    if let Some(span) = ellipsis {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`Callable` parameters must be declared; `...` is not allowed".into(),
                            span,
                    );
                    }
                }
                // `Literal[...]` shape rules (typing spec "special types"):
                // at least one parameter, each a constant int/str/bool/None.
                if cbase == "Literal" {
                    if args.is_empty() {
                        push(
                            diags,
                            DiagnosticCode::Ap1009,
                            "`Literal` requires at least one value: write `Literal[v, ...]`".into(),
                            *span,
                        );
                    }
                    for a in args {
                        match a {
                            TypeExpr::Lit {
                                value: LitVal::Float(_),
                                span: lspan,
                            } => push(
                                diags,
                                DiagnosticCode::Ap1009,
                                "floating-point values are not allowed in `Literal`".into(),
                                *lspan,
                            ),
                            TypeExpr::Lit { .. } => {}
                            TypeExpr::EnumMember { owner, span: lspan, .. }
                                if scope.module_aliases.contains(owner) => push(
                                diags,
                                DiagnosticCode::Ap1009,
                                "a qualified type is not a Literal value".into(),
                                *lspan,
                            ),
                            TypeExpr::EnumMember { .. } => {}
                            TypeExpr::Name { name: n, .. } if n == "None" => {}
                            _ => push(
                                diags,
                                DiagnosticCode::Ap1009,
                                "`Literal` parameters must be constant int, str, bool, or None values"
                                    .into(),
                                a.span(),
                            ),
                        }
                    }
                } else if matches!(cbase, "set" | "Set") && args.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`set` requires exactly one element type".into(),
                        *span,
                    );
                } else if cbase == "ClassVar" && args.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`ClassVar` requires exactly one type parameter".into(),
                        *span,
                    );
                } else if matches!(cbase, "Unpack" | "Required" | "NotRequired")
                    && args.len() != 1
                {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        format!("`{cbase}` requires exactly one type parameter"),
                        *span,
                    );
                } else if matches!(cbase, "TypeGuard" | "TypeIs") && args.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        format!("`{cbase}` requires exactly one narrowing target"),
                        *span,
                    );
                } else if cbase == "type" && args.len() != 1 {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`type` requires exactly one instance type parameter".into(),
                        *span,
                    );
                } else if cbase == "Annotated" && args.len() < 2 {
                    push(
                        diags,
                        DiagnosticCode::Ap1009,
                        "`Annotated` requires a type and metadata: write `Annotated[T, ...]`"
                            .into(),
                        *span,
                    );
                } else if cbase == "ClassVar"
                    && args.len() == 1
                    && contains_tparam(&args[0], scope)
                {
                    // A class variable is shared across every instantiation:
                    // its type may not depend on the class's own parameters
                    // (typing spec, "ClassVar").
                    push(
                        diags,
                        DiagnosticCode::Ap1011,
                        "`ClassVar` type cannot mention the class's own type parameters".into(),
                        *span,
                    );
                }
            }
            validate_type_at(obj, true, scope, diags);
            let literal_context = matches!(obj.as_ref(), TypeExpr::Name { name, .. } if canon(scope, name) == "Literal");
            let annotated_context = matches!(obj.as_ref(), TypeExpr::Name { name, .. } if canon(scope, name) == "Annotated");
            for (i, a) in args.iter().enumerate() {
                if literal_context {
                    // Constant arguments are fully checked by the shape
                    // rules above; recursing would re-report them as
                    // out-of-place constants.
                    continue;
                }
                if annotated_context && i > 0 {
                    // Metadata is runtime-only: any expression form is
                    // accepted unchecked (typing spec, "Annotated").
                    continue;
                }
                if let TypeExpr::Lit { value, span: lspan } = a {
                    // A quoted string argument is a deferred forward
                    // reference (`list["C"]`); other constants have no
                    // type meaning outside `Literal`.
                    if matches!(value, LitVal::Str(_)) {
                        push(
                            diags,
                            DiagnosticCode::Ap1012,
                            "quoted annotations are deferred to runtime and not allowed; declare the type directly"
                                .into(),
                            *lspan,
                        );
                    } else {
                        push(
                            diags,
                            DiagnosticCode::Ap1009,
                            "a constant value is only allowed inside `Literal[...]`".into(),
                            *lspan,
                        );
                    }
                    continue;
                }
                validate_type(a, scope, diags);
            }
        }
        TypeExpr::Union { left, right, .. } => {
            validate_type(left, scope, diags);
            validate_type(right, scope, diags);
        }
        TypeExpr::Ellipsis { .. } => {}
        TypeExpr::Params { params, .. } => {
            for p in params {
                validate_type(p, scope, diags);
            }
        }
        // A constant outside `Literal[...]`. A quoted string is a deferred
        // (runtime-evaluated) forward reference — an excluded dynamic
        // mechanism (`AP1012`); other constants simply have no type meaning.
        TypeExpr::Lit { value, span } => match value {
            LitVal::Str(_) => push(
                diags,
                DiagnosticCode::Ap1012,
                "quoted annotations are deferred to runtime and not allowed; declare the type directly"
                    .into(),
                *span,
            ),
            _ => push(
                diags,
                DiagnosticCode::Ap1009,
                "a constant value is only allowed inside `Literal[...]`".into(),
                *span,
            ),
        },
        TypeExpr::EnumMember { owner, member, span } => {
            let qualified = format!("{owner}.{member}");
            if scope.typing_aliases.contains_key(&qualified) {
                validate_type_at(
                    &TypeExpr::Name { name: qualified, span: *span },
                    is_generic_base,
                    scope,
                    diags,
                );
            } else if !scope.module_aliases.contains(owner) {
                push(
                    diags,
                    DiagnosticCode::Ap1009,
                    "an enum member is only allowed inside `Literal[...]`".into(),
                    *span,
                );
            }
        }
    }
}

/// Whether a generic argument list mentions `...`, directly or inside a
/// `[T, U]` parameter list.
fn find_ellipsis_span(arg: &TypeExpr, scope: &Scope<'_>) -> Option<Span> {
    if !checkpoint(scope) {
        return None;
    }
    match arg {
        TypeExpr::Ellipsis { span } => Some(*span),
        TypeExpr::Params { params, .. } => params
            .iter()
            .find_map(|param| find_ellipsis_span(param, scope)),
        _ => None,
    }
}

fn expr_span(expr: &Expr) -> Span {
    match expr {
        Expr::Name { span, .. }
        | Expr::NamedExpr { span, .. }
        | Expr::Int { span, .. }
        | Expr::Float { span, .. }
        | Expr::Str { span, .. }
        | Expr::Bool { span, .. }
        | Expr::None_ { span }
        | Expr::Attribute { span, .. }
        | Expr::Call { span, .. }
        | Expr::Subscript { span, .. }
        | Expr::Slice { span, .. }
        | Expr::List { span, .. }
        | Expr::Set { span, .. }
        | Expr::SetComp { span, .. }
        | Expr::ListComp { span, .. }
        | Expr::DictComp { span, .. }
        | Expr::Tuple { span, .. }
        | Expr::Dict { span, .. }
        | Expr::Unary { span, .. }
        | Expr::Binary { span, .. }
        | Expr::BoolOp { span, .. }
        | Expr::Compare { span, .. }
        | Expr::CompareChain { span, .. }
        | Expr::IfExp { span, .. }
        | Expr::Lambda { span, .. }
        | Expr::Ellipsis { span } => *span,
    }
}

/// Does this annotation mention `ClassVar` at any depth (`ClassVar[T]`,
/// `Final[ClassVar[T]]`, a union member)? Used to confine the qualifier to
/// class bodies. Import aliases are canonicalized first.
fn mentions_classvar(ty: &TypeExpr, scope: &Scope<'_>) -> bool {
    if !checkpoint(scope) {
        return true;
    }
    match ty {
        TypeExpr::Name { name, .. } => canon(scope, name) == "ClassVar",
        TypeExpr::Subscript { obj, args, .. } => {
            mentions_classvar(obj, scope) || args.iter().any(|a| mentions_classvar(a, scope))
        }
        TypeExpr::Union { left, right, .. } => {
            mentions_classvar(left, scope) || mentions_classvar(right, scope)
        }
        _ => false,
    }
}

fn is_dataclass_kw_only_marker(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Name { name, .. } if name == "KW_ONLY")
}

fn is_dataclass_initvar(ty: &TypeExpr) -> bool {
    matches!(
        ty,
        TypeExpr::Subscript { obj, args, .. }
            if args.len() == 1
                && matches!(obj.as_ref(), TypeExpr::Name { name, .. } if name == "InitVar")
    )
}

fn is_outer_typing_wrapper(ty: &TypeExpr, wrapper: &str, scope: &Scope<'_>) -> bool {
    matches!(
        ty,
        TypeExpr::Subscript { obj, args, .. }
            if args.len() == 1
                && matches!(obj.as_ref(), TypeExpr::Name { name, .. } if canon(scope, name) == wrapper)
    )
}

fn mentions_typing_wrapper(ty: &TypeExpr, wrapper: &str, scope: &Scope<'_>) -> bool {
    if !checkpoint(scope) {
        return true;
    }
    match ty {
        TypeExpr::Name { name, .. } => canon(scope, name) == wrapper,
        TypeExpr::Subscript { obj, args, .. } => {
            mentions_typing_wrapper(obj, wrapper, scope)
                || args
                    .iter()
                    .any(|arg| mentions_typing_wrapper(arg, wrapper, scope))
        }
        TypeExpr::Union { left, right, .. } => {
            mentions_typing_wrapper(left, wrapper, scope)
                || mentions_typing_wrapper(right, wrapper, scope)
        }
        _ => false,
    }
}

fn typed_dict_qualifier_count(ty: &TypeExpr, scope: &Scope<'_>) -> usize {
    if !checkpoint(scope) {
        return 0;
    }
    let TypeExpr::Subscript { obj, args, .. } = ty else {
        return 0;
    };
    let TypeExpr::Name { name, .. } = obj.as_ref() else {
        return 0;
    };
    let canonical = canon(scope, name);
    let nested = args
        .first()
        .map(|arg| typed_dict_qualifier_count(arg, scope))
        .unwrap_or(0);
    match canonical {
        "Required" | "NotRequired" => 1 + nested,
        "Annotated" => nested,
        _ => 0,
    }
}

/// Does this annotation mention any of the given type-parameter names at any
/// depth? Used to keep `ClassVar` types independent of the class's own
/// parameters (they are shared across all instantiations).
fn contains_tparam(ty: &TypeExpr, scope: &Scope<'_>) -> bool {
    if !checkpoint(scope) {
        return true;
    }
    match ty {
        TypeExpr::Name { name, .. } => scope.tparams.iter().any(|tp| tp == name),
        TypeExpr::Subscript { obj, args, .. } => {
            contains_tparam(obj, scope) || args.iter().any(|a| contains_tparam(a, scope))
        }
        TypeExpr::Union { left, right, .. } => {
            contains_tparam(left, scope) || contains_tparam(right, scope)
        }
        _ => false,
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    use crate::control::{AnalysisControl, AnalysisLimits, CancellationToken, ControlError};
    use crate::parser::parse_checked;

    #[test]
    fn validation_walk_uses_the_shared_work_control() {
        let module = parse_checked("value: int = 1\n").unwrap();
        let limits = AnalysisLimits {
            max_work_units: 0,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();

        assert!(validate_controlled(&module, &work).is_empty());
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("validation traversal bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 0);
        assert_eq!(limit.observed, 1);
    }
}
