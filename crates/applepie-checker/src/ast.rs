//! Checker AST for ApplePie M8 — the restricted Python 3.15 subset checked by
//! the static type checker (STATIC_ANALYSER.md).
//!
//! The checked subset is a *superset* of the runtime grammar: annotations,
//! classes, imports, unions, and generics appear in checked source but not in
//! runnable programs, so this AST is separate from `applepie-ast`.

#![forbid(unsafe_code)]

use std::fmt;

use applepie_token::Span;

/// A whole checked source file.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub stmts: Vec<Stmt>,
}

/// One context expression and optional target bound to its `__enter__` result.
#[derive(Debug, Clone, PartialEq)]
pub struct WithItem {
    pub context: Expr,
    pub target: Option<TargetPattern>,
}

/// A checked exception handler. `types` is empty for a final bare `except`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExceptHandler {
    pub types: Vec<(String, Span)>,
    pub target: Option<(String, Span)>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// The module portion of a `from ... import ...` statement. Relative level
/// is kept separate from the optional dotted suffix so project resolution can
/// interpret it against the importing package without losing source intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRef {
    pub level: u16,
    pub module: Option<String>,
}

impl fmt::Display for ImportRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for _ in 0..self.level {
            write!(f, ".")?;
        }
        if let Some(module) = &self.module {
            write!(f, "{module}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Module {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, stmt) in self.stmts.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{stmt}")?;
        }
        Ok(())
    }
}

/// A type expression in an annotation: `int`, `list[int]`, `int | str`,
/// `Callable[..., int]`.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Name {
        name: String,
        span: Span,
    },
    /// `list[int]` / `Callable[..., int]` — generic instantiation.
    Subscript {
        obj: Box<TypeExpr>,
        args: Vec<TypeExpr>,
        span: Span,
    },
    /// `int | str` — union.
    Union {
        left: Box<TypeExpr>,
        right: Box<TypeExpr>,
        span: Span,
    },
    /// `...` inside a generic (`Callable[..., int]`).
    Ellipsis {
        span: Span,
    },
    /// `[T, U]` — a parameter-list literal inside `Callable[...]`.
    Params {
        params: Vec<TypeExpr>,
        span: Span,
    },
    /// A constant value inside `Literal[...]` (`1`, `"a"`, `True`; `-1`).
    Lit {
        value: LitVal,
        span: Span,
    },
    /// An enum singleton inside `Literal[...]` (`Color.RED`).
    EnumMember {
        owner: String,
        member: String,
        span: Span,
    },
}

/// A constant allowed as a `Literal[...]` parameter (typing spec,
/// "specialtypes": int, str, bytes, bool, enum members, None; ApplePie's
/// subset carries int, str, and bool; enum members retain their nominal owner.
#[derive(Debug, Clone, PartialEq)]
pub enum LitVal {
    Int(i64),
    Str(String),
    Bool(bool),
    /// Parsed but never valid: the validator rejects it (`AP1009`).
    Float(f64),
}

impl fmt::Display for LitVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LitVal::Int(n) => write!(f, "{n}"),
            LitVal::Str(s) => write!(f, "{s:?}"),
            LitVal::Bool(b) => write!(f, "{b}"),
            LitVal::Float(x) => write!(f, "{x}"),
        }
    }
}

impl TypeExpr {
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Name { span, .. }
            | TypeExpr::Subscript { span, .. }
            | TypeExpr::Union { span, .. }
            | TypeExpr::Ellipsis { span }
            | TypeExpr::Params { span, .. }
            | TypeExpr::Lit { span, .. }
            | TypeExpr::EnumMember { span, .. } => *span,
        }
    }

    /// Is this a constant that may appear as a `Literal[...]` parameter?
    /// `None` counts (the parser spells it `Name("None")`, like annotations
    /// everywhere else); floats parse as `Lit` so the validator can reject
    /// them with a targeted message instead of a parse error.
    pub fn is_literal_arg(&self) -> bool {
        match self {
            TypeExpr::Lit { .. } => true,
            TypeExpr::EnumMember { .. } => true,
            TypeExpr::Name { name, .. } if name == "None" => true,
            _ => false,
        }
    }
}

impl fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeExpr::Name { name, .. } => write!(f, "{name}"),
            TypeExpr::Subscript { obj, args, .. } => {
                write!(f, "{obj}[{}]", fmt_list(args))
            }
            TypeExpr::Union { left, right, .. } => write!(f, "{left} | {right}"),
            TypeExpr::Ellipsis { .. } => write!(f, "..."),
            TypeExpr::Params { params, .. } => write!(f, "[{}]", fmt_list(params)),
            TypeExpr::Lit { value, .. } => write!(f, "{value}"),
            TypeExpr::EnumMember { owner, member, .. } => write!(f, "{owner}.{member}"),
        }
    }
}

/// The five parameter kinds defined by Python's callable model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    PositionalOnly,
    PositionalOrKeyword,
    VarPositional,
    KeywordOnly,
    VarKeyword,
}

/// One PEP 695 type parameter. `name` is also mirrored into the declaration's
/// `type_params` name list so the pre-M19 substitution machinery remains
/// source-compatible while semantic metadata is introduced.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub name: String,
    pub bound: Option<TypeExpr>,
    pub constraints: Vec<TypeExpr>,
    pub default: Option<TypeExpr>,
    pub span: Span,
}

/// A parameter of a function or lambda. The annotation is optional in the
/// grammar; the subset validator requires it (`AP1002`) at public boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub annotation: Option<TypeExpr>,
    pub kind: ParamKind,
    pub default: Option<Expr>,
    pub span: Span,
}

/// One argument in a call. Starred forms are retained so the checker can
/// expand only fixed tuples and statically known TypedDict shapes.
#[derive(Debug, Clone, PartialEq)]
pub enum CallArg {
    Positional {
        value: Expr,
        span: Span,
    },
    Keyword {
        name: String,
        value: Expr,
        span: Span,
    },
    Starred {
        value: Expr,
        span: Span,
    },
    KwStarred {
        value: Expr,
        span: Span,
    },
}

impl CallArg {
    pub fn value(&self) -> &Expr {
        match self {
            Self::Positional { value, .. }
            | Self::Keyword { value, .. }
            | Self::Starred { value, .. }
            | Self::KwStarred { value, .. } => value,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Self::Positional { span, .. }
            | Self::Keyword { span, .. }
            | Self::Starred { span, .. }
            | Self::KwStarred { span, .. } => *span,
        }
    }
}

/// One declared base of a class (M15): `Protocol`, `Readable`, or
/// `Container[int]`. Order in `Stmt::ClassDef::bases` follows the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    pub name: String,
    /// Type arguments (`[int]` of `(Container[int])`); empty for bare bases.
    pub args: Vec<TypeExpr>,
}

/// A checked decorator spelling. M24 parses the narrow `@name` and
/// `@name(...)` surface so validation can allow exactly a bare `@dataclass`
/// while diagnosing every other decorator deterministically.
#[derive(Debug, Clone, PartialEq)]
pub struct Decorator {
    pub name: String,
    pub called: bool,
    pub args: Vec<CallArg>,
    pub span: Span,
}

/// Statically modeled options accepted by the standard-library dataclass
/// decorator.  ApplePie deliberately keeps this to literal booleans so the
/// generated class surface is fixed at analysis time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataclassOptions {
    pub init: bool,
    pub repr: bool,
    pub eq: bool,
    pub frozen: bool,
    pub kw_only: bool,
    pub order: bool,
    pub unsafe_hash: bool,
    pub match_args: bool,
    pub slots: bool,
}

impl Default for DataclassOptions {
    fn default() -> Self {
        Self {
            init: true,
            repr: true,
            eq: true,
            frozen: false,
            kw_only: false,
            order: false,
            unsafe_hash: false,
            match_args: true,
            slots: false,
        }
    }
}

/// Decode the finite dataclass option surface.  Empty parentheses are
/// equivalent to a bare decorator; positional, expanded, unknown, duplicate,
/// and non-boolean arguments are rejected by the caller as subset errors.
pub fn dataclass_options(decorator: &Decorator) -> Result<DataclassOptions, String> {
    // Callers resolve the decorator's imported identity before decoding.
    let mut options = DataclassOptions::default();
    let mut seen = std::collections::HashSet::new();
    for argument in &decorator.args {
        let CallArg::Keyword { name, value, .. } = argument else {
            return Err("`@dataclass` accepts only named literal-boolean options".into());
        };
        if !seen.insert(name.as_str()) {
            return Err(format!("`@dataclass` option '{name}' is repeated"));
        }
        let Expr::Bool { value, .. } = value else {
            return Err(format!(
                "`@dataclass` option '{name}' must be the literal True or False"
            ));
        };
        match name.as_str() {
            "init" => options.init = *value,
            "repr" => options.repr = *value,
            "eq" => options.eq = *value,
            "frozen" => options.frozen = *value,
            "kw_only" => options.kw_only = *value,
            "order" => options.order = *value,
            "unsafe_hash" => options.unsafe_hash = *value,
            "match_args" => options.match_args = *value,
            "slots" => options.slots = *value,
            _ => return Err(format!("unsupported `@dataclass` option '{name}'")),
        }
    }
    if options.order && !options.eq {
        return Err("`@dataclass(order=True)` requires `eq=True`".into());
    }
    Ok(options)
}

/// Static metadata carried by `dataclasses.field(...)`.  Expressions are
/// retained so the normal checker can validate defaults and factories in the
/// declaration scope.
#[derive(Debug, Clone, PartialEq)]
pub struct DataclassFieldOptions {
    pub init: bool,
    pub kw_only: Option<bool>,
    pub default: Option<Expr>,
    pub default_factory: Option<Expr>,
}

/// Decode a direct `field(...)` call, returning `None` for an ordinary value.
/// The import resolver and validator ensure the direct spelling denotes the
/// standard-library helper.
pub fn dataclass_field_options(expr: &Expr) -> Result<Option<DataclassFieldOptions>, String> {
    dataclass_field_options_with_aliases(expr, &std::collections::HashMap::new())
}

pub fn dataclass_field_options_with_aliases(
    expr: &Expr,
    aliases: &std::collections::HashMap<String, String>,
) -> Result<Option<DataclassFieldOptions>, String> {
    let Expr::Call { callee, args, .. } = expr else {
        return Ok(None);
    };
    let Expr::Name { name, .. } = callee.as_ref() else {
        return Ok(None);
    };
    if aliases.get(name).map_or(name.as_str(), String::as_str) != "field" {
        return Ok(None);
    }
    let mut options = DataclassFieldOptions {
        init: true,
        kw_only: None,
        default: None,
        default_factory: None,
    };
    let mut seen = std::collections::HashSet::new();
    for argument in args {
        let CallArg::Keyword { name, value, .. } = argument else {
            return Err("`field(...)` accepts only named arguments".into());
        };
        if !seen.insert(name.as_str()) {
            return Err(format!("`field(...)` argument '{name}' is repeated"));
        }
        match name.as_str() {
            "init" | "kw_only" => {
                let Expr::Bool { value, .. } = value else {
                    return Err(format!(
                        "`field(...)` argument '{name}' must be the literal True or False"
                    ));
                };
                if name == "init" {
                    options.init = *value;
                } else {
                    options.kw_only = Some(*value);
                }
            }
            "default" => options.default = Some(value.clone()),
            "default_factory" => options.default_factory = Some(value.clone()),
            _ => return Err(format!("unsupported `field(...)` argument '{name}'")),
        }
    }
    if options.default.is_some() && options.default_factory.is_some() {
        return Err("`field(...)` cannot specify both default and default_factory".into());
    }
    Ok(Some(options))
}

impl fmt::Display for Base {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.args.is_empty() {
            write!(f, "{}", self.name)
        } else {
            write!(f, "{}[{}]", self.name, fmt_list(&self.args))
        }
    }
}

/// A checked statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// PEP 695 `type Alias[T] = value`.
    TypeAlias {
        name: String,
        type_params: Vec<String>,
        type_param_specs: Vec<TypeParam>,
        value: TypeExpr,
        span: Span,
    },
    /// `x: int = 0` or `x: int` — annotated assignment/declaration.
    AnnotatedAssign {
        target: String,
        annotation: TypeExpr,
        value: Option<Expr>,
        span: Span,
    },
    /// `x = value` — plain assignment (target type resolved from context).
    Assign {
        target: String,
        value: Expr,
        span: Span,
    },
    ChainAssign {
        targets: Vec<(String, Span)>,
        value: Expr,
        span: Span,
    },
    AugAssign {
        target: String,
        op: BinOp,
        value: Expr,
        span: Span,
    },
    AugTargetAssign {
        target: Expr,
        op: BinOp,
        value: Expr,
        span: Span,
    },
    /// `a, b = pair` (also parenthesized or bracketed targets).
    UnpackAssign {
        targets: Vec<(String, Span)>,
        value: Expr,
        span: Span,
    },
    /// A nested or starred assignment target with a finite source shape.
    PatternAssign {
        target: TargetPattern,
        value: Expr,
        span: Span,
    },
    Pass {
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    Raise {
        value: Option<Expr>,
        cause: Option<Expr>,
        span: Span,
    },
    Assert {
        cond: Expr,
        message: Option<Expr>,
        span: Span,
    },
    With {
        items: Vec<WithItem>,
        body: Vec<Stmt>,
        span: Span,
    },
    Try {
        body: Vec<Stmt>,
        handlers: Vec<ExceptHandler>,
        else_body: Option<Vec<Stmt>>,
        finally_body: Option<Vec<Stmt>>,
        span: Span,
    },
    /// `self.value = value` / `p.value = value` — attribute assignment.
    AttrAssign {
        obj: String,
        name: String,
        value: Expr,
        span: Span,
    },
    /// `obj[index] = value` — checked list/dict/TypedDict item assignment.
    SubscriptAssign {
        obj: Expr,
        index: Expr,
        value: Expr,
        span: Span,
    },
    ExprStmt {
        expr: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        elifs: Vec<(Expr, Vec<Stmt>)>,
        else_body: Option<Vec<Stmt>>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
        span: Span,
    },
    For {
        target: LoopTarget,
        iterable: Expr,
        body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
        span: Span,
    },
    FunctionDef {
        name: String,
        decorators: Vec<Decorator>,
        /// Declared type-parameter names (`[T, U]`); empty = non-generic.
        type_params: Vec<String>,
        type_param_specs: Vec<TypeParam>,
        params: Vec<Param>,
        /// The declared return type; `None` means the annotation was omitted
        /// (an `AP1003` subset violation at public boundaries).
        return_type: Option<TypeExpr>,
        body: Vec<Stmt>,
        span: Span,
    },
    ScopeDecl {
        names: Vec<(String, Span)>,
        nonlocal: bool,
        span: Span,
    },
    ClassDef {
        name: String,
        decorators: Vec<Decorator>,
        /// Declared type-parameter names (`[T]`); empty = non-generic.
        type_params: Vec<String>,
        type_param_specs: Vec<TypeParam>,
        /// Declared bases in written order (M15); empty = no bases. A class
        /// is a protocol iff any base is the literal `Protocol`.
        bases: Vec<Base>,
        /// Literal keyword options from the class header. The checked subset
        /// currently uses this for TypedDict's `total=` option.
        keywords: Vec<(String, Expr, Span)>,
        body: Vec<Stmt>,
        span: Span,
    },
    Import {
        names: Vec<(String, Option<String>)>,
        span: Span,
    },
    /// `from module import a as b, c`.
    FromImport {
        import: ImportRef,
        names: Vec<(String, Option<String>)>,
        span: Span,
    },
}

impl Stmt {
    /// Expressions evaluated by this statement itself, excluding nested suites.
    pub fn direct_exprs(&self) -> Vec<&Expr> {
        match self {
            Self::AnnotatedAssign {
                value: Some(value), ..
            }
            | Self::Assign { value, .. }
            | Self::ChainAssign { value, .. }
            | Self::AugAssign { value, .. }
            | Self::UnpackAssign { value, .. }
            | Self::PatternAssign { value, .. }
            | Self::AttrAssign { value, .. }
            | Self::ExprStmt { expr: value, .. }
            | Self::Return {
                value: Some(value), ..
            }
            | Self::While { cond: value, .. }
            | Self::For {
                iterable: value, ..
            } => vec![value],
            Self::Raise { value, cause, .. } => value.iter().chain(cause.iter()).collect(),
            Self::Assert { cond, message, .. } => {
                std::iter::once(cond).chain(message.iter()).collect()
            }
            Self::With { items, .. } => items.iter().map(|item| &item.context).collect(),
            Self::SubscriptAssign {
                obj, index, value, ..
            } => vec![obj, index, value],
            Self::AugTargetAssign { target, value, .. } => vec![target, value],
            Self::If { cond, elifs, .. } => std::iter::once(cond)
                .chain(elifs.iter().map(|(condition, _)| condition))
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stmt::TypeAlias {
                name,
                type_params,
                value,
                ..
            } => {
                let params = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", type_params.join(", "))
                };
                write!(f, "TypeAlias({name}{params} = {value})")
            }
            Stmt::AnnotatedAssign {
                target,
                annotation,
                value,
                ..
            } => match value {
                Some(v) => write!(f, "AnnAssign({target}: {annotation} = {v})"),
                None => write!(f, "AnnAssign({target}: {annotation})"),
            },
            Stmt::Assign { target, value, .. } => write!(f, "Assign({target}, {value})"),
            Stmt::ChainAssign { targets, value, .. } => write!(
                f,
                "ChainAssign([{}], {value})",
                targets
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Stmt::AugAssign {
                target, op, value, ..
            } => {
                write!(f, "AugAssign({target}, {op:?}, {value})")
            }
            Stmt::AugTargetAssign {
                target, op, value, ..
            } => write!(f, "AugTargetAssign({target}, {op:?}, {value})"),
            Stmt::UnpackAssign { targets, value, .. } => {
                write!(
                    f,
                    "UnpackAssign([{}], {value})",
                    targets
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            Stmt::PatternAssign { target, value, .. } => {
                write!(f, "PatternAssign({target}, {value})")
            }
            Stmt::Pass { .. } => write!(f, "Pass"),
            Stmt::ScopeDecl {
                names, nonlocal, ..
            } => write!(
                f,
                "{}({})",
                if *nonlocal { "Nonlocal" } else { "Global" },
                names
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Stmt::Break { .. } => write!(f, "Break"),
            Stmt::Continue { .. } => write!(f, "Continue"),
            Stmt::Raise { value, cause, .. } => {
                write!(f, "Raise(")?;
                if let Some(value) = value {
                    write!(f, "{value}")?;
                }
                if let Some(cause) = cause {
                    write!(f, ", From({cause})")?;
                }
                write!(f, ")")
            }
            Stmt::Assert { cond, message, .. } => {
                write!(f, "Assert({cond}")?;
                if let Some(message) = message {
                    write!(f, ", {message}")?;
                }
                write!(f, ")")
            }
            Stmt::With { items, body, .. } => {
                let items = items
                    .iter()
                    .map(|item| match &item.target {
                        Some(target) => format!("{} as {target}", item.context),
                        None => item.context.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "With({items}, [{}])", fmt_stmts(body))
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                write!(f, "Try([{}]", fmt_stmts(body))?;
                for handler in handlers {
                    let types = handler
                        .types
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(" | ");
                    write!(f, ", Except({types}, [{}])", fmt_stmts(&handler.body))?;
                }
                if let Some(else_body) = else_body {
                    write!(f, ", Else([{}])", fmt_stmts(else_body))?;
                }
                if let Some(finally_body) = finally_body {
                    write!(f, ", Finally([{}])", fmt_stmts(finally_body))?;
                }
                write!(f, ")")
            }
            Stmt::AttrAssign {
                obj, name, value, ..
            } => write!(f, "AttrAssign({obj}.{name} = {value})"),
            Stmt::SubscriptAssign {
                obj, index, value, ..
            } => write!(f, "SubscriptAssign({obj}[{index}] = {value})"),
            Stmt::ExprStmt { expr, .. } => write!(f, "ExprStmt({expr})"),
            Stmt::Return { value: Some(v), .. } => write!(f, "Return({v})"),
            Stmt::Return { value: None, .. } => write!(f, "Return()"),
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                write!(f, "If({cond}, [{}]", fmt_stmts(then_body))?;
                for (c, body) in elifs {
                    write!(f, ", Elif({c}, [{}])", fmt_stmts(body))?;
                }
                if let Some(body) = else_body {
                    write!(f, ", Else([{}])", fmt_stmts(body))?;
                }
                write!(f, ")")
            }
            Stmt::While {
                cond,
                body,
                else_body,
                ..
            } => {
                write!(f, "While({cond}, [{}]", fmt_stmts(body))?;
                if let Some(else_body) = else_body {
                    write!(f, ", Else([{}])", fmt_stmts(else_body))?;
                }
                write!(f, ")")
            }
            Stmt::For {
                target,
                iterable,
                body,
                else_body,
                ..
            } => {
                write!(f, "For({target}, {iterable}, [{}]", fmt_stmts(body))?;
                if let Some(else_body) = else_body {
                    write!(f, ", Else([{}])", fmt_stmts(else_body))?;
                }
                write!(f, ")")
            }
            Stmt::FunctionDef {
                name,
                decorators,
                type_params,
                params,
                return_type,
                body,
                ..
            } => {
                let ps = params
                    .iter()
                    .map(|p| match &p.annotation {
                        Some(t) => format!("{}: {t}", p.name),
                        None => p.name.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let rt = match return_type {
                    Some(t) => format!(" -> {t}"),
                    None => String::new(),
                };
                let tp = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", type_params.join(", "))
                };
                for decorator in decorators {
                    write!(f, "@{} ", decorator.name)?;
                }
                write!(f, "Def({name}{tp}, [{ps}]){rt} [{}]", fmt_stmts(body))
            }
            Stmt::ClassDef {
                name,
                decorators,
                type_params,
                bases,
                keywords,
                body,
                ..
            } => {
                let tp = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", type_params.join(", "))
                };
                for decorator in decorators {
                    write!(f, "@{} ", decorator.name)?;
                }
                if bases.is_empty() && keywords.is_empty() {
                    write!(f, "Class({name}{tp}, [{}])", fmt_stmts(body))
                } else {
                    let mut bs = bases.iter().map(ToString::to_string).collect::<Vec<_>>();
                    bs.extend(keywords.iter().map(|(name, _, _)| format!("{name}=...")));
                    write!(
                        f,
                        "Class({name}{tp}({}), [{}])",
                        bs.join(", "),
                        fmt_stmts(body)
                    )
                }
            }
            Stmt::Import { names, .. } => {
                let names = names
                    .iter()
                    .map(|(module, alias)| match alias {
                        Some(alias) => format!("{module} as {alias}"),
                        None => module.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "Import({names})")
            }
            Stmt::FromImport { import, names, .. } => {
                let ns = names
                    .iter()
                    .map(|(n, a)| match a {
                        Some(a) => format!("{n} as {a}"),
                        None => n.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "FromImport({import}, [{ns}])")
            }
        }
    }
}

/// A checked expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Name {
        name: String,
        span: Span,
    },
    NamedExpr {
        target: String,
        target_span: Span,
        value: Box<Expr>,
        span: Span,
    },
    Int {
        value: i64,
        span: Span,
    },
    Float {
        value: f64,
        span: Span,
    },
    Str {
        value: String,
        span: Span,
    },
    Bool {
        value: bool,
        span: Span,
    },
    None_ {
        span: Span,
    },
    /// `obj.name` — attribute access (`self.value`, `typing.X`).
    Attribute {
        obj: Box<Expr>,
        name: String,
        span: Span,
    },
    /// `f(args)` — call (callee is any primary: a name or attribute).
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
        span: Span,
    },
    Subscript {
        obj: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    /// A slice index, valid only inside a subscript.
    Slice {
        start: Option<Box<Expr>>,
        stop: Option<Box<Expr>>,
        step: Option<Box<Expr>>,
        span: Span,
    },
    List {
        elements: Vec<Expr>,
        span: Span,
    },
    Set {
        elements: Vec<Expr>,
        span: Span,
    },
    SetComp {
        element: Box<Expr>,
        clauses: Vec<CompClause>,
        span: Span,
    },
    ListComp {
        element: Box<Expr>,
        clauses: Vec<CompClause>,
        span: Span,
    },
    DictComp {
        key: Box<Expr>,
        value: Box<Expr>,
        clauses: Vec<CompClause>,
        span: Span,
    },
    Tuple {
        elements: Vec<Expr>,
        span: Span,
    },
    Dict {
        entries: Vec<(Expr, Expr)>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    BoolOp {
        op: BoolOpKind,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    Compare {
        op: CmpOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    CompareChain {
        first: Box<Expr>,
        rest: Vec<(CmpOp, Expr)>,
        span: Span,
    },
    IfExp {
        cond: Box<Expr>,
        then: Box<Expr>,
        else_: Box<Expr>,
        span: Span,
    },
    Lambda {
        params: Vec<Param>,
        body: Box<Expr>,
        span: Span,
    },
    Ellipsis {
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompClause {
    pub target: LoopTarget,
    pub iterable: Expr,
    pub filters: Vec<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoopTarget {
    Name(String, Span),
    Unpack(Vec<(String, Span)>),
    Pattern(TargetPattern),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TargetPattern {
    Name(String, Span),
    Starred(String, Span),
    Sequence(Vec<TargetPattern>, Span),
}

impl TargetPattern {
    pub fn names(&self) -> Vec<(&str, Span)> {
        match self {
            Self::Name(name, span) | Self::Starred(name, span) => vec![(name, *span)],
            Self::Sequence(items, _) => items.iter().flat_map(Self::names).collect(),
        }
    }
}

impl fmt::Display for TargetPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name, _) => write!(f, "{name}"),
            Self::Starred(name, _) => write!(f, "*{name}"),
            Self::Sequence(items, _) => write!(f, "({})", fmt_list(items)),
        }
    }
}

impl LoopTarget {
    pub fn names(&self) -> Vec<(&str, Span)> {
        match self {
            Self::Name(name, span) => vec![(name, *span)],
            Self::Unpack(names) => names
                .iter()
                .map(|(name, span)| (name.as_str(), *span))
                .collect(),
            Self::Pattern(pattern) => pattern.names(),
        }
    }
}

impl fmt::Display for LoopTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name, _) => write!(f, "{name}"),
            Self::Unpack(names) => write!(
                f,
                "({})",
                names
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Pattern(pattern) => write!(f, "{pattern}"),
        }
    }
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Self::Name { span, .. }
            | Self::NamedExpr { span, .. }
            | Self::Int { span, .. }
            | Self::Float { span, .. }
            | Self::Str { span, .. }
            | Self::Bool { span, .. }
            | Self::None_ { span }
            | Self::Attribute { span, .. }
            | Self::Call { span, .. }
            | Self::Subscript { span, .. }
            | Self::Slice { span, .. }
            | Self::List { span, .. }
            | Self::Set { span, .. }
            | Self::SetComp { span, .. }
            | Self::ListComp { span, .. }
            | Self::DictComp { span, .. }
            | Self::Tuple { span, .. }
            | Self::Dict { span, .. }
            | Self::Unary { span, .. }
            | Self::Binary { span, .. }
            | Self::BoolOp { span, .. }
            | Self::Compare { span, .. }
            | Self::CompareChain { span, .. }
            | Self::IfExp { span, .. }
            | Self::Lambda { span, .. }
            | Self::Ellipsis { span } => *span,
        }
    }

    /// Bindings created by assignment expressions in this expression's
    /// containing scope. Comprehensions and lambdas have separate scope rules
    /// and are rejected when they contain assignment expressions.
    pub fn named_bindings(&self) -> Vec<(&str, Span)> {
        let mut found = Vec::new();
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            match expr {
                Self::NamedExpr {
                    target,
                    target_span,
                    value,
                    ..
                } => {
                    found.push((target.as_str(), *target_span));
                    pending.push(value);
                }
                Self::Attribute { obj, .. } | Self::Unary { expr: obj, .. } => pending.push(obj),
                Self::Call { callee, args, .. } => {
                    pending.push(callee);
                    pending.extend(args.iter().map(CallArg::value));
                }
                Self::Subscript { obj, index, .. } => {
                    pending.extend([obj.as_ref(), index.as_ref()])
                }
                Self::Slice {
                    start, stop, step, ..
                } => pending.extend([start, stop, step].into_iter().flatten().map(Box::as_ref)),
                Self::List { elements, .. }
                | Self::Set { elements, .. }
                | Self::Tuple { elements, .. } => pending.extend(elements),
                Self::Dict { entries, .. } => {
                    for (key, value) in entries {
                        pending.extend([key, value]);
                    }
                }
                Self::Binary { left, right, .. }
                | Self::BoolOp { left, right, .. }
                | Self::Compare { left, right, .. } => {
                    pending.extend([left.as_ref(), right.as_ref()])
                }
                Self::CompareChain { first, rest, .. } => {
                    pending.push(first);
                    pending.extend(rest.iter().map(|(_, value)| value));
                }
                Self::IfExp {
                    cond, then, else_, ..
                } => {
                    pending.extend([cond.as_ref(), then.as_ref(), else_.as_ref()]);
                }
                Self::Lambda { .. }
                | Self::ListComp { .. }
                | Self::SetComp { .. }
                | Self::DictComp { .. }
                | Self::Name { .. }
                | Self::Int { .. }
                | Self::Float { .. }
                | Self::Str { .. }
                | Self::Bool { .. }
                | Self::None_ { .. }
                | Self::Ellipsis { .. } => {}
            }
        }
        found
    }

    /// Bindings that every normal evaluation of this expression performs.
    /// Used for public module exports, where a short-circuited binding cannot
    /// be promised to importers.
    pub fn guaranteed_named_bindings(&self) -> Vec<(&str, Span)> {
        let mut found = Vec::new();
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            match expr {
                Self::NamedExpr {
                    target,
                    target_span,
                    value,
                    ..
                } => {
                    found.push((target.as_str(), *target_span));
                    pending.push(value);
                }
                Self::Attribute { obj, .. } | Self::Unary { expr: obj, .. } => pending.push(obj),
                Self::Call { callee, args, .. } => {
                    pending.push(callee);
                    pending.extend(args.iter().map(CallArg::value));
                }
                Self::Subscript { obj, index, .. } => {
                    pending.extend([obj.as_ref(), index.as_ref()])
                }
                Self::Slice {
                    start, stop, step, ..
                } => pending.extend([start, stop, step].into_iter().flatten().map(Box::as_ref)),
                Self::List { elements, .. }
                | Self::Set { elements, .. }
                | Self::Tuple { elements, .. } => pending.extend(elements),
                Self::Dict { entries, .. } => {
                    for (key, value) in entries {
                        pending.extend([key, value]);
                    }
                }
                Self::Binary { left, right, .. } | Self::Compare { left, right, .. } => {
                    pending.extend([left.as_ref(), right.as_ref()]);
                }
                Self::CompareChain { first, .. } => pending.push(first),
                Self::BoolOp { left, .. } => pending.push(left),
                Self::IfExp { cond, .. } => pending.push(cond),
                Self::Lambda { .. }
                | Self::ListComp { .. }
                | Self::SetComp { .. }
                | Self::DictComp { .. }
                | Self::Name { .. }
                | Self::Int { .. }
                | Self::Float { .. }
                | Self::Str { .. }
                | Self::Bool { .. }
                | Self::None_ { .. }
                | Self::Ellipsis { .. } => {}
            }
        }
        found
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Name { name, .. } => write!(f, "{name}"),
            Expr::NamedExpr { target, value, .. } => write!(f, "NamedExpr({target}, {value})"),
            Expr::Int { value, .. } => write!(f, "Int({value})"),
            Expr::Float { value, .. } => write!(f, "Float({value})"),
            Expr::Str { value, .. } => write!(f, "Str({value:?})"),
            Expr::Bool { value, .. } => write!(f, "Bool({value})"),
            Expr::None_ { .. } => write!(f, "None"),
            Expr::Attribute { obj, name, .. } => write!(f, "Attr({obj}, {name})"),
            Expr::Call { callee, args, .. } => write!(
                f,
                "Call({callee}, [{}])",
                args.iter()
                    .map(|a| match a {
                        CallArg::Positional { value, .. } => value.to_string(),
                        CallArg::Keyword { name, value, .. } => format!("{name}={value}"),
                        CallArg::Starred { value, .. } => format!("*{value}"),
                        CallArg::KwStarred { value, .. } => format!("**{value}"),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Expr::Subscript { obj, index, .. } => write!(f, "Subscript({obj}, {index})"),
            Expr::Slice {
                start, stop, step, ..
            } => write!(
                f,
                "Slice({}:{}:{})",
                start.as_ref().map(ToString::to_string).unwrap_or_default(),
                stop.as_ref().map(ToString::to_string).unwrap_or_default(),
                step.as_ref().map(ToString::to_string).unwrap_or_default(),
            ),
            Expr::List { elements, .. } => write!(f, "List([{}])", fmt_list(elements)),
            Expr::Set { elements, .. } => write!(f, "Set({{{}}})", fmt_list(elements)),
            Expr::SetComp {
                element, clauses, ..
            } => {
                write!(f, "SetComp({element}")?;
                for clause in clauses {
                    write!(f, " for {} in {}", clause.target, clause.iterable)?;
                    for filter in &clause.filters {
                        write!(f, " if {filter}")?;
                    }
                }
                write!(f, ")")
            }
            Expr::ListComp {
                element, clauses, ..
            } => {
                write!(f, "ListComp({element}")?;
                for clause in clauses {
                    write!(f, " for {} in {}", clause.target, clause.iterable)?;
                    for filter in &clause.filters {
                        write!(f, " if {filter}")?;
                    }
                }
                write!(f, ")")
            }
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => {
                write!(f, "DictComp({key}: {value}")?;
                for clause in clauses {
                    write!(f, " for {} in {}", clause.target, clause.iterable)?;
                    for filter in &clause.filters {
                        write!(f, " if {filter}")?;
                    }
                }
                write!(f, ")")
            }
            Expr::Tuple { elements, .. } => write!(f, "Tuple([{}])", fmt_list(elements)),
            Expr::Dict { entries, .. } => write!(
                f,
                "Dict([{}])",
                entries
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Expr::Unary { op, expr, .. } => write!(f, "{op:?}({expr})"),
            Expr::Binary {
                op, left, right, ..
            } => write!(f, "{op:?}({left}, {right})"),
            Expr::BoolOp {
                op, left, right, ..
            } => write!(f, "{op:?}({left}, {right})"),
            Expr::Compare {
                op, left, right, ..
            } => write!(f, "{op:?}({left}, {right})"),
            Expr::CompareChain { first, rest, .. } => {
                write!(f, "CompareChain({first}")?;
                for (op, value) in rest {
                    write!(f, ", {op:?} {value}")?;
                }
                write!(f, ")")
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => write!(f, "IfExp({cond}, {then}, {else_})"),
            Expr::Lambda { params, body, .. } => {
                let ps = params
                    .iter()
                    .map(|p| match &p.annotation {
                        Some(t) => format!("{}: {t}", p.name),
                        None => p.name.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "Lambda([{ps}], {body})")
            }
            Expr::Ellipsis { .. } => write!(f, "..."),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    /// Bitwise / union pipe (`x | y`). Exists so type-shaped union
    /// expressions (`Opt = int | None`) parse as implicit-alias candidates;
    /// as a value operation only integer operands are meaningful.
    BitOr,
    BitAnd,
    BitXor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOpKind {
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Is,
    IsNot,
    Lt,
    LtEq,
    Gt,
    GtEq,
    In,
    NotIn,
}

fn fmt_list<T: fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_stmts(stmts: &[Stmt]) -> String {
    stmts
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}
