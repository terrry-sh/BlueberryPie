//! Immutable checked execution input and lexical binding plan.
use crate::ast::{self, Expr, Stmt};
use crate::{CheckedSourceAnalysis, ModuleId, MonomorphizedTypes, TypeMap};
use applepie_token::Span;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug)]
pub enum ExecutionInputError {
    NotAdmitted,
    TooManyBindings { span: Span },
    UnresolvedSpecialization,
}

#[derive(Debug)]
pub struct ExecutionParam {
    pub name: String,
    pub kind: ast::ParamKind,
    pub has_default: bool,
}

/// Compiler-owned comprehension slots; the NUL prefix cannot occur in a
/// source identifier.
pub const COMP_ITER: &str = "\0comprehension_iter";
pub const COMP_RESULT: &str = "\0comprehension_result";

/// Constructed only from successful analysis of the exact retained tree.
/// The AST, types, plan, and concrete inventory remain borrowed or owned by
/// this immutable input throughout compilation.
#[derive(Debug)]
pub struct ExecutionInput<'a> {
    module: &'a ast::Module,
    types: &'a TypeMap,
    bindings: BindingPlan,
    concrete: Cow<'a, MonomorphizedTypes>,
    project: Option<ProjectScope<'a>>,
}

#[derive(Debug)]
struct ProjectScope<'a> {
    package: Option<&'a str>,
    type_only_exports: &'a BTreeMap<ModuleId, BTreeSet<String>>,
}

impl<'a> ExecutionInput<'a> {
    pub(crate) fn for_project_module(
        module: &'a ast::Module,
        types: &'a TypeMap,
        package: Option<&'a str>,
        type_only_exports: &'a BTreeMap<ModuleId, BTreeSet<String>>,
        concrete: &'a MonomorphizedTypes,
    ) -> Result<Self, ExecutionInputError> {
        Ok(Self {
            module,
            types,
            bindings: BindingPlan::new(module)?,
            concrete: Cow::Borrowed(concrete),
            project: Some(ProjectScope {
                package,
                type_only_exports,
            }),
        })
    }

    /// Resolve an import in the same package context the checker used.
    pub fn resolve_project_import(&self, import: &ast::ImportRef) -> Option<String> {
        crate::project::resolve_import_ref(import, self.project.as_ref()?.package).ok()
    }

    pub fn is_type_only_export(&self, module: &str, name: &str) -> bool {
        self.project.as_ref().is_some_and(|project| {
            project
                .type_only_exports
                .get(&ModuleId::new(module))
                .is_some_and(|exports| exports.contains(name))
        })
    }

    pub fn module(&self) -> &ast::Module {
        self.module
    }
    pub fn types(&self) -> &TypeMap {
        self.types
    }
    pub fn bindings(&self) -> &BindingPlan {
        &self.bindings
    }
    pub fn concrete(&self) -> &MonomorphizedTypes {
        &self.concrete
    }
}

impl CheckedSourceAnalysis {
    pub fn execution_input(&self) -> Result<ExecutionInput<'_>, ExecutionInputError> {
        if !self.analysis.diagnostics.is_empty() {
            return Err(ExecutionInputError::NotAdmitted);
        }
        let module = self
            .module
            .as_ref()
            .ok_or(ExecutionInputError::NotAdmitted)?;
        let concrete = self
            .analysis
            .monomorphized_types()
            .map_err(|_| ExecutionInputError::UnresolvedSpecialization)?;
        Ok(ExecutionInput {
            module,
            types: &self.analysis.types,
            bindings: BindingPlan::new(module)?,
            concrete: Cow::Owned(concrete),
            project: None,
        })
    }
}

#[derive(Debug, Default)]
pub struct Scope {
    pub name: String,
    pub parent: Option<usize>,
    pub params: Vec<String>,
    pub signature: Option<Vec<ExecutionParam>>,
    pub locals: Vec<String>,
    pub globals: Vec<String>,
    pub nonlocals: Vec<String>,
    pub declarations: Vec<(String, Span)>,
    pub references: Vec<(String, Span)>,
    pub uses: Vec<String>,
    pub upvalues: Vec<String>,
    pub children: HashMap<u32, usize>,
    pub span: Option<Span>,
    pub storage: HashMap<String, Storage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Local(u8),
    Upvalue(u8),
    Global(u32),
}

/// Its index in `BindingPlan::occurrences` is the stable identity within this
/// execution input. Declaration and reference occurrences retain their scope,
/// exact source location, and the storage chosen before compilation.
#[derive(Debug)]
pub struct BindingOccurrence {
    pub scope: usize,
    pub name: String,
    pub span: Span,
    pub declaration: bool,
    pub storage: Storage,
}

impl Scope {
    fn local(&mut self, name: &str, span: Span) {
        self.declarations.push((name.to_owned(), span));
        if self.parent.is_some() && !self.locals.iter().any(|existing| existing == name) {
            self.locals.push(name.to_owned());
        }
    }

    fn use_name(&mut self, name: &str, span: Span) {
        self.references.push((name.to_owned(), span));
        if !self.uses.iter().any(|existing| existing == name) {
            self.uses.push(name.to_owned());
        }
    }
}

#[derive(Debug)]
pub struct BindingPlan {
    pub scopes: Vec<Scope>,
    pub occurrences: Vec<BindingOccurrence>,
}

impl BindingPlan {
    fn new(module: &ast::Module) -> Result<Self, ExecutionInputError> {
        let mut plan = Self {
            scopes: vec![Scope {
                name: "module".into(),
                ..Scope::default()
            }],
            occurrences: Vec::new(),
        };
        plan.scan_stmts(0, &module.stmts);
        for scope in &mut plan.scopes {
            scope
                .locals
                .retain(|name| !scope.globals.contains(name) && !scope.nonlocals.contains(name));
        }
        for id in 1..plan.scopes.len() {
            let uses = plan.scopes[id].uses.clone();
            for name in uses {
                if plan.scopes[id].globals.contains(&name) {
                    continue;
                }
                if plan.scopes[id].locals.contains(&name) {
                    continue;
                }
                let mut chain = Vec::new();
                let mut cursor = id;
                while let Some(parent) = plan.scopes[cursor].parent {
                    if parent == 0 {
                        break;
                    }
                    if plan.scopes[parent].globals.contains(&name) {
                        break;
                    }
                    chain.push(cursor);
                    if plan.scopes[parent].locals.contains(&name) {
                        for scope_id in chain {
                            let scope = &mut plan.scopes[scope_id];
                            if !scope.upvalues.contains(&name) {
                                scope.upvalues.push(name.clone());
                            }
                        }
                        break;
                    }
                    cursor = parent;
                }
            }
        }
        for scope in &mut plan.scopes {
            for name in scope
                .uses
                .iter()
                .chain(scope.declarations.iter().map(|(name, _)| name))
            {
                if !scope.locals.contains(name)
                    && !scope.upvalues.contains(name)
                    && !scope.globals.contains(name)
                {
                    scope.globals.push(name.clone());
                }
            }
        }
        for (id, scope) in plan.scopes.iter_mut().enumerate() {
            if scope.locals.len() > 256 || scope.upvalues.len() > 256 {
                return Err(ExecutionInputError::TooManyBindings {
                    span: scope.span.unwrap_or(Span::new(1, 1, 0)),
                });
            }
            for (slot, name) in scope.locals.iter().enumerate() {
                scope
                    .storage
                    .insert(name.clone(), Storage::Local(slot as u8));
            }
            for (slot, name) in scope.upvalues.iter().enumerate() {
                scope
                    .storage
                    .insert(name.clone(), Storage::Upvalue(slot as u8));
            }
            for (slot, name) in scope.globals.iter().enumerate() {
                let slot =
                    u32::try_from(slot).map_err(|_| ExecutionInputError::TooManyBindings {
                        span: scope.span.unwrap_or(Span::new(1, 1, 0)),
                    })?;
                scope.storage.insert(name.clone(), Storage::Global(slot));
            }
            for (declaration, entries) in [(true, &scope.declarations), (false, &scope.references)]
            {
                for (name, span) in entries {
                    plan.occurrences.push(BindingOccurrence {
                        scope: id,
                        name: name.clone(),
                        span: *span,
                        declaration,
                        storage: scope.storage[name],
                    });
                }
            }
        }
        Ok(plan)
    }

    fn child(&mut self, parent: usize, name: &str, params: &[ast::Param], span: Span) -> usize {
        let id = self.scopes.len();
        let mut scope = Scope {
            name: name.into(),
            parent: Some(parent),
            span: Some(span),
            ..Scope::default()
        };
        for param in params {
            scope.params.push(param.name.clone());
            scope.local(&param.name, param.span);
        }
        scope.signature = Some(
            params
                .iter()
                .map(|param| ExecutionParam {
                    name: param.name.clone(),
                    kind: param.kind,
                    has_default: param.default.is_some(),
                })
                .collect(),
        );
        self.scopes.push(scope);
        self.scopes[parent].children.insert(span.offset, id);
        id
    }

    fn comprehension_child(&mut self, parent: usize, span: Span) -> usize {
        let id = self.scopes.len();
        let mut scope = Scope {
            name: "<comprehension>".into(),
            parent: Some(parent),
            span: Some(span),
            ..Scope::default()
        };
        scope.params.push(COMP_ITER.into());
        scope.signature = Some(vec![ExecutionParam {
            name: COMP_ITER.into(),
            kind: ast::ParamKind::PositionalOnly,
            has_default: false,
        }]);
        scope.locals.push(COMP_ITER.into());
        scope.locals.push(COMP_RESULT.into());
        self.scopes.push(scope);
        self.scopes[parent].children.insert(span.offset, id);
        id
    }

    fn scan_comprehension(&mut self, id: usize, clauses: &[ast::CompClause], span: Span) -> usize {
        let first = &clauses[0];
        self.scan_expr(id, &first.iterable);
        let child = self.comprehension_child(id, span);
        for (index, clause) in clauses.iter().enumerate() {
            if index != 0 {
                self.scan_expr(child, &clause.iterable);
            }
            for (name, target_span) in clause.target.names() {
                self.scopes[child].local(name, target_span);
            }
            for filter in &clause.filters {
                self.scan_expr(child, filter);
            }
        }
        child
    }

    fn scan_stmts(&mut self, id: usize, stmts: &[Stmt]) {
        for stmt in stmts {
            match stmt {
                Stmt::Import { names, span } => {
                    for (module, alias) in names {
                        let name = alias.as_deref().unwrap_or_else(|| {
                            module.split('.').next().expect("nonempty module name")
                        });
                        self.scopes[id].local(name, *span);
                    }
                }
                Stmt::FromImport {
                    import,
                    names,
                    span,
                } if import.level != 0
                    || !matches!(
                        import.module.as_deref(),
                        Some("typing" | "enum" | "dataclasses")
                    ) =>
                {
                    for (name, alias) in names {
                        self.scopes[id].local(alias.as_ref().unwrap_or(name), *span);
                    }
                }
                Stmt::ScopeDecl {
                    names, nonlocal, ..
                } => {
                    for (name, span) in names {
                        let declarations = if *nonlocal {
                            &mut self.scopes[id].nonlocals
                        } else {
                            &mut self.scopes[id].globals
                        };
                        if !declarations.contains(name) {
                            declarations.push(name.clone());
                        }
                        self.scopes[id].use_name(name, *span);
                    }
                }
                Stmt::AnnotatedAssign {
                    target,
                    value,
                    span,
                    ..
                } => {
                    self.scopes[id].local(target, *span);
                    if let Some(value) = value {
                        self.scan_expr(id, value);
                    }
                }
                Stmt::Assign {
                    target,
                    value,
                    span,
                }
                | Stmt::AugAssign {
                    target,
                    value,
                    span,
                    ..
                } => {
                    self.scopes[id].local(target, *span);
                    self.scan_expr(id, value);
                }
                Stmt::ChainAssign { targets, value, .. }
                | Stmt::UnpackAssign { targets, value, .. } => {
                    for (name, span) in targets {
                        self.scopes[id].local(name, *span);
                    }
                    self.scan_expr(id, value);
                }
                Stmt::PatternAssign { target, value, .. } => {
                    for (name, span) in target.names() {
                        self.scopes[id].local(name, span);
                    }
                    self.scan_expr(id, value);
                }
                Stmt::SubscriptAssign {
                    obj, index, value, ..
                } => {
                    self.scan_expr(id, value);
                    self.scan_expr(id, obj);
                    self.scan_expr(id, index);
                }
                Stmt::AttrAssign {
                    obj, value, span, ..
                } => {
                    self.scan_expr(id, value);
                    self.scopes[id].use_name(obj, *span);
                }
                Stmt::ExprStmt { expr, .. } => self.scan_expr(id, expr),
                Stmt::Return { value, .. } => {
                    if let Some(value) = value {
                        self.scan_expr(id, value);
                    }
                }
                Stmt::If {
                    cond,
                    then_body,
                    elifs,
                    else_body,
                    ..
                } => {
                    self.scan_expr(id, cond);
                    self.scan_stmts(id, then_body);
                    for (cond, body) in elifs {
                        self.scan_expr(id, cond);
                        self.scan_stmts(id, body);
                    }
                    if let Some(body) = else_body {
                        self.scan_stmts(id, body);
                    }
                }
                Stmt::While {
                    cond,
                    body,
                    else_body,
                    ..
                } => {
                    self.scan_expr(id, cond);
                    self.scan_stmts(id, body);
                    if let Some(body) = else_body {
                        self.scan_stmts(id, body);
                    }
                }
                Stmt::For {
                    target,
                    iterable,
                    body,
                    else_body,
                    ..
                } => {
                    self.scan_expr(id, iterable);
                    for (name, span) in target.names() {
                        self.scopes[id].local(name, span);
                    }
                    self.scan_stmts(id, body);
                    if let Some(body) = else_body {
                        self.scan_stmts(id, body);
                    }
                }
                Stmt::FunctionDef {
                    name,
                    params,
                    body,
                    span,
                    ..
                } => {
                    self.scopes[id].local(name, *span);
                    for param in params {
                        if let Some(default) = &param.default {
                            self.scan_expr(id, default);
                        }
                    }
                    let child = self.child(id, name, params, *span);
                    self.scan_stmts(child, body);
                }
                Stmt::ClassDef {
                    name,
                    bases,
                    body,
                    span,
                    ..
                } => {
                    self.scopes[id].local(name, *span);
                    for base in bases {
                        self.scopes[id].use_name(&base.name, *span);
                    }
                    for member in body {
                        match member {
                            Stmt::FunctionDef {
                                name,
                                params,
                                body,
                                span,
                                ..
                            } => {
                                for param in params {
                                    if let Some(default) = &param.default {
                                        self.scan_expr(id, default);
                                    }
                                }
                                let child = self.child(id, name, params, *span);
                                self.scan_stmts(child, body);
                            }
                            Stmt::Assign { value, .. }
                            | Stmt::AnnotatedAssign {
                                value: Some(value), ..
                            } => {
                                self.scan_expr(id, value);
                            }
                            _ => {}
                        }
                    }
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                    ..
                } => {
                    self.scan_stmts(id, body);
                    for handler in handlers {
                        if let Some((name, span)) = &handler.target {
                            self.scopes[id].local(name, *span);
                        }
                        self.scan_stmts(id, &handler.body);
                    }
                    if let Some(body) = else_body {
                        self.scan_stmts(id, body);
                    }
                    if let Some(body) = finally_body {
                        self.scan_stmts(id, body);
                    }
                }
                Stmt::With { items, body, .. } => {
                    for item in items {
                        self.scan_expr(id, &item.context);
                        if let Some(target) = &item.target {
                            for (name, span) in target.names() {
                                self.scopes[id].local(name, span);
                            }
                        }
                    }
                    self.scan_stmts(id, body);
                }
                _ => {
                    for expr in stmt.direct_exprs() {
                        self.scan_expr(id, expr);
                    }
                }
            }
        }
    }

    fn scan_expr(&mut self, id: usize, expr: &Expr) {
        match expr {
            Expr::Name { name, span } => self.scopes[id].use_name(name, *span),
            Expr::NamedExpr {
                target,
                value,
                span,
                ..
            } => {
                self.scopes[id].local(target, *span);
                self.scan_expr(id, value);
            }
            Expr::Unary { expr, .. } => self.scan_expr(id, expr),
            Expr::Binary { left, right, .. }
            | Expr::BoolOp { left, right, .. }
            | Expr::Compare { left, right, .. } => {
                self.scan_expr(id, left);
                self.scan_expr(id, right);
            }
            Expr::CompareChain { first, rest, .. } => {
                self.scan_expr(id, first);
                for (_, value) in rest {
                    self.scan_expr(id, value);
                }
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.scan_expr(id, cond);
                self.scan_expr(id, then);
                self.scan_expr(id, else_);
            }
            Expr::Call { callee, args, .. } => {
                self.scan_expr(id, callee);
                for arg in args {
                    self.scan_expr(id, arg.value());
                }
            }
            Expr::List { elements, .. }
            | Expr::Set { elements, .. }
            | Expr::Tuple { elements, .. } => {
                for value in elements {
                    self.scan_expr(id, value);
                }
            }
            Expr::Dict { entries, .. } => {
                for (key, value) in entries {
                    self.scan_expr(id, key);
                    self.scan_expr(id, value);
                }
            }
            Expr::Subscript { obj, index, .. } => {
                self.scan_expr(id, obj);
                self.scan_expr(id, index);
            }
            Expr::Slice {
                start, stop, step, ..
            } => {
                for value in start.iter().chain(stop.iter()).chain(step.iter()) {
                    self.scan_expr(id, value);
                }
            }
            Expr::Attribute { obj, .. } => self.scan_expr(id, obj),
            Expr::Lambda { params, body, span } => {
                for param in params {
                    if let Some(default) = &param.default {
                        self.scan_expr(id, default);
                    }
                }
                let child = self.child(id, "<lambda>", params, *span);
                self.scan_expr(child, body);
            }
            Expr::ListComp {
                element,
                clauses,
                span,
            }
            | Expr::SetComp {
                element,
                clauses,
                span,
            } => {
                let child = self.scan_comprehension(id, clauses, *span);
                self.scan_expr(child, element);
            }
            Expr::DictComp {
                key,
                value,
                clauses,
                span,
            } => {
                let child = self.scan_comprehension(id, clauses, *span);
                self.scan_expr(child, key);
                self.scan_expr(child, value);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_use_defining_scope_and_captures_cross_intermediate_scopes() {
        let source = "\
from typing import Callable
value: int = 4
def capture(x: int) -> Callable[[], Callable[[], int]]:
    return lambda: lambda: x
def saved(value: int = value) -> int:
    return value
";
        let checked = crate::analyze_for_execution(source);
        assert!(
            checked.analysis.diagnostics.is_empty(),
            "{:?}",
            checked.analysis.diagnostics
        );
        let input = checked.execution_input().unwrap();
        let plan = input.bindings();
        assert_eq!(plan.scopes.len(), 5);
        assert_eq!(plan.scopes[1].storage["x"], Storage::Local(0));
        assert_eq!(plan.scopes[2].storage["x"], Storage::Upvalue(0));
        assert_eq!(plan.scopes[3].storage["x"], Storage::Upvalue(0));
        let default_offset = source.find("value) ->").unwrap() as u32;
        let default = plan
            .occurrences
            .iter()
            .find(|binding| binding.span.offset == default_offset)
            .unwrap();
        assert_eq!(default.scope, 0);
        assert!(!default.declaration);
        assert!(matches!(default.storage, Storage::Global(_)));
        let body = plan
            .occurrences
            .iter()
            .find(|binding| binding.span.offset == source.rfind("value").unwrap() as u32)
            .unwrap();
        assert_eq!(body.scope, 4);
        assert_eq!(body.storage, Storage::Local(0));
    }

    #[test]
    fn rejection_has_no_execution_input() {
        let checked = crate::analyze_for_execution("value: int = 'wrong'\n");
        assert!(matches!(
            checked.execution_input(),
            Err(ExecutionInputError::NotAdmitted)
        ));
    }
}
