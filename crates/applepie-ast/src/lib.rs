//! AST node types for ApplePie (P2, extended in M2).
//!
//! Node types follow DESIGN_DOC.md ("M1 Detailed Design → AST"): every node
//! carries a `Span`, statements are the units of suites, and expressions are
//! binary forms throughout.
//!
//! M2 additions (see M2.md): `and`/`or` are now source-level operators with
//! Python operand-yielding semantics, so `Expr::BoolOp` is no longer
//! internal-only; `Expr::IfExp` is Python's conditional expression
//! (`a if cond else b`); `Expr::Name` and `def` parameters carry source
//! spans so the analyser can point diagnostics at name uses and duplicate
//! parameter declarations.

#![forbid(unsafe_code)]

use std::fmt;

use applepie_token::Span;

/// Compiler-generated loop helpers. The NUL prefix cannot occur in a parsed
/// Python identifier, so user bindings cannot shadow these globals.
pub const INTRINSIC_LEN: &str = "\0len";
pub const INTRINSIC_KEYS: &str = "\0keys";

/// A whole source file.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub stmts: Vec<Stmt>,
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

/// The left-hand side of an assignment: a plain name binding, a subscript
/// store (`a[i] = x`), or a tuple target (`a, b = ...`, recursively nestable).
/// Subscripting never binds a name — it mutates an existing container.
#[derive(Debug, Clone, PartialEq)]
pub enum AssignTarget {
    Name(String),
    Subscript {
        obj: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    /// `a, b = ...` — unpacking assignment. Each item is itself an
    /// `AssignTarget`, so nested targets like `a, (b, c) = ...` work.
    Tuple {
        items: Vec<AssignTarget>,
        span: Span,
    },
}

/// A statement. `For` is the pre-lowering form; the parser crate's
/// `lower_for_loops` rewrites it into temporaries + a `While` loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `name = value` or `a[i] = value`
    Assign {
        target: AssignTarget,
        value: Expr,
        span: Span,
    },
    /// A bare expression, e.g. `print(1)`.
    ExprStmt { expr: Expr, span: Span },
    /// `nonlocal x, y` — declares `x`, `y` as bindings of enclosing function
    /// scopes (readable and writable from here). Module level is a parse error.
    Nonlocal { names: Vec<String>, span: Span },
    /// `global x, y` — declares `x`, `y` as module-level bindings from within
    /// a function (writes go to the module, not a local). A no-op at module
    /// level, mirroring Python.
    Global { names: Vec<String>, span: Span },
    /// `return` / `return value` (valid only inside a function body).
    Return { value: Option<Expr>, span: Span },
    /// `if cond: then_body` plus any `elif` arms and an optional `else`.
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
        span: Span,
    },
    /// `for name in range(start, stop, step): body` — parser-validated shape.
    /// The target is a plain name (`AssignTarget::Name`); a tuple target with
    /// `range` is a parse error.
    For {
        target: AssignTarget,
        start: Expr,
        stop: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
        span: Span,
    },
    /// `for name in <expr>: body` — general container iteration. The parser
    /// lowers it (via `lower_for_loops`) to a `While` loop over `keys()`. The
    /// target may be a tuple pattern (`for a, b in pairs`).
    ForIn {
        target: AssignTarget,
        iterable: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    FunctionDef {
        name: String,
        /// Each parameter with the span of its declaration (for `E1002`
        /// duplicate-parameter diagnostics).
        params: Vec<(String, Span)>,
        body: Vec<Stmt>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    None_,
    /// A name load; the span is the use site, the analyser's `E1001`/`E1003`
    /// primary span.
    Name {
        name: String,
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
    /// `and` / `or`. Source-level since M2, with Python operand-yielding
    /// short-circuit semantics; also produced by `for`-loop lowering.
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
    /// `then if cond else else_` — Python's conditional expression (M2).
    IfExp {
        cond: Box<Expr>,
        then: Box<Expr>,
        else_: Box<Expr>,
        span: Span,
    },
    /// `[e1, e2, ...]` — a list literal (M5).
    List {
        elements: Vec<Expr>,
        span: Span,
    },
    /// `(e1, e2, ...)` or bare `e1, e2` — a tuple literal (M6). A parenthesized
    /// single expression `(x)` is *not* a tuple; only `(x,)` is a 1-tuple.
    Tuple {
        elements: Vec<Expr>,
        span: Span,
    },
    /// `{k1: v1, k2: v2, ...}` — a dict literal with arbitrary key expressions
    /// (M5). Duplicate keys: last write wins.
    Dict {
        entries: Vec<(Expr, Expr)>,
        span: Span,
    },
    /// `obj[index]` — a subscript read (M5).
    Subscript {
        obj: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    /// Name-only calls, per the M1 grammar (`range` is restricted to `for`).
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    /// `lambda params: expr` (M3). The body is a single expression whose value
    /// is the implicit return. Params carry their declaration spans for `E1002`.
    Lambda {
        params: Vec<(String, Span)>,
        body: Box<Expr>,
        span: Span,
    },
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
    /// `x in xs` — membership (M7).
    In,
    /// `x not in xs` — negated membership (M7).
    NotIn,
}

impl fmt::Display for UnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "not",
        };
        write!(f, "{s}")
    }
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
        };
        write!(f, "{s}")
    }
}

impl fmt::Display for BoolOpKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            BoolOpKind::And => "and",
            BoolOpKind::Or => "or",
        };
        write!(f, "{s}")
    }
}

impl fmt::Display for CmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            CmpOp::Eq => "==",
            CmpOp::NotEq => "!=",
            CmpOp::Is => "is",
            CmpOp::IsNot => "is not",
            CmpOp::Lt => "<",
            CmpOp::LtEq => "<=",
            CmpOp::Gt => ">",
            CmpOp::GtEq => ">=",
            CmpOp::In => "in",
            CmpOp::NotIn => "not in",
        };
        write!(f, "{s}")
    }
}

impl fmt::Display for AssignTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssignTarget::Name(name) => write!(f, "{name}"),
            AssignTarget::Subscript { obj, index, .. } => write!(f, "{obj}[{index}]"),
            AssignTarget::Tuple { items, .. } => write!(
                f,
                "({})",
                items
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stmt::Assign { target, value, .. } => write!(f, "Assign({target}, {value})"),
            Stmt::ExprStmt { expr, .. } => write!(f, "ExprStmt({expr})"),
            Stmt::Nonlocal { names, .. } => write!(f, "Nonlocal([{}])", names.join(", ")),
            Stmt::Global { names, .. } => write!(f, "Global([{}])", names.join(", ")),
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
            Stmt::While { cond, body, .. } => write!(f, "While({cond}, [{}])", fmt_stmts(body)),
            Stmt::For {
                target,
                start,
                stop,
                step,
                body,
                ..
            } => match step {
                Some(step) => write!(
                    f,
                    "For({target}, {start}, {stop}, {step}, [{}])",
                    fmt_stmts(body)
                ),
                None => write!(f, "For({target}, {start}, {stop}, [{}])", fmt_stmts(body)),
            },
            Stmt::ForIn {
                target,
                iterable,
                body,
                ..
            } => write!(f, "ForIn({target}, {iterable}, [{}])", fmt_stmts(body)),
            Stmt::FunctionDef {
                name, params, body, ..
            } => write!(
                f,
                "Def({name}, [{}], [{}])",
                params
                    .iter()
                    .map(|(p, _)| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                fmt_stmts(body)
            ),
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Int(n) => write!(f, "Int({n})"),
            Expr::Float(x) => write!(f, "Float({x})"),
            Expr::Str(s) => write!(f, "Str({s:?})"),
            Expr::Bool(b) => write!(f, "Bool({b})"),
            Expr::None_ => write!(f, "None"),
            Expr::Name { name, .. } => write!(f, "Name({name})"),
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                ..
            } => write!(f, "Neg({expr})"),
            Expr::Unary {
                op: UnaryOp::Not,
                expr,
                ..
            } => write!(f, "Not({expr})"),
            Expr::Binary {
                op, left, right, ..
            } => {
                write!(f, "{op:?}({left}, {right})")
            }
            Expr::BoolOp {
                op: BoolOpKind::And,
                left,
                right,
                ..
            } => write!(f, "And({left}, {right})"),
            Expr::BoolOp {
                op: BoolOpKind::Or,
                left,
                right,
                ..
            } => write!(f, "Or({left}, {right})"),
            Expr::Compare {
                op, left, right, ..
            } => {
                write!(f, "{op:?}({left}, {right})")
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => write!(f, "IfExp({cond}, {then}, {else_})"),
            Expr::List { elements, .. } => write!(f, "List([{}])", fmt_list(elements)),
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
            Expr::Subscript { obj, index, .. } => write!(f, "Subscript({obj}, {index})"),
            Expr::Call { name, args, .. } => {
                write!(f, "Call({name}, [{}])", fmt_list(args))
            }
            Expr::Lambda { params, body, .. } => write!(
                f,
                "Lambda([{}], {body})",
                params
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

fn fmt_stmts(stmts: &[Stmt]) -> String {
    stmts
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_list<T: fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_span() -> Span {
        Span::new(1, 1, 0)
    }

    #[test]
    fn operator_display() {
        assert_eq!(UnaryOp::Neg.to_string(), "-");
        assert_eq!(UnaryOp::Not.to_string(), "not");
        assert_eq!(BoolOpKind::And.to_string(), "and");
        assert_eq!(BoolOpKind::Or.to_string(), "or");
        assert_eq!(BinOp::Add.to_string(), "+");
        assert_eq!(CmpOp::NotEq.to_string(), "!=");
    }

    #[test]
    fn if_exp_display_shows_all_three_branches() {
        let e = Expr::IfExp {
            cond: Box::new(Expr::Name {
                name: "c".into(),
                span: dummy_span(),
            }),
            then: Box::new(Expr::Int(1)),
            else_: Box::new(Expr::Int(2)),
            span: dummy_span(),
        };
        assert_eq!(e.to_string(), "IfExp(Name(c), Int(1), Int(2))");
    }

    #[test]
    fn name_and_param_spans_are_preserved() {
        let use_span = Span::new(3, 7, 21);
        let name = Expr::Name {
            name: "x".into(),
            span: use_span,
        };
        let Expr::Name { span, .. } = name else {
            panic!("expected Name")
        };
        assert_eq!(span, use_span);

        let def = Stmt::FunctionDef {
            name: "f".into(),
            params: vec![
                ("a".into(), Span::new(1, 7, 6)),
                ("b".into(), Span::new(1, 10, 9)),
            ],
            body: Vec::new(),
            span: dummy_span(),
        };
        let Stmt::FunctionDef { params, .. } = def else {
            panic!("expected FunctionDef")
        };
        assert_eq!(params[0].1, Span::new(1, 7, 6));
        assert_eq!(params[1].1, Span::new(1, 10, 9));
    }

    #[test]
    fn function_def_display_lists_param_names_only() {
        let def = Stmt::FunctionDef {
            name: "f".into(),
            params: vec![("a".into(), dummy_span()), ("b".into(), dummy_span())],
            body: vec![Stmt::Return {
                value: None,
                span: dummy_span(),
            }],
            span: dummy_span(),
        };
        assert_eq!(def.to_string(), "Def(f, [a, b], [Return()])");
    }
}
