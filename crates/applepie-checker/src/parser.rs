//! Recursive-descent parser for the checked Python 3.15 subset (M8).
//!
//! Consumes the shared lexer's token stream and produces the checker AST.
//! Mirrors the runtime parser's structure but adds annotations, classes,
//! imports, unions, and generics.

#![forbid(unsafe_code)]

use std::fmt;

use applepie_lexer::lex;
use applepie_token::{Span, Token, TokenKind};

use crate::ast::{
    Base, BinOp, BoolOpKind, CallArg, CmpOp, CompClause, Decorator, ExceptHandler, Expr, LitVal,
    LoopTarget, Module, Param, ParamKind, Stmt, TargetPattern, TypeExpr, TypeParam, UnaryOp,
    WithItem,
};
use crate::diagnostics::{Diagnostic, DiagnosticCode};

/// A parse failure in the checked subset.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckParseError {
    pub span: Span,
    pub message: String,
}

impl CheckParseError {
    pub fn into_diagnostic(self) -> Diagnostic {
        Diagnostic::new(DiagnosticCode::Ap0001, self.message, self.span)
    }
}

impl fmt::Display for CheckParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

/// Internal limits shared by every source-based checker entry point.
/// Keep the defaults fixed: the small-stack regression calibrates these caps
/// for embedded callers, rather than relying on the desktop main stack.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ParseLimits {
    pub max_nesting: usize,
    pub max_ast_depth: usize,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            max_nesting: 16,
            max_ast_depth: 32,
        }
    }
}

/// Parse `source` into the checked-subset AST with conservative depth limits.
/// Excessive nesting or expression/type tree depth produces AP0001 before
/// recursive parsing, later traversal, or tree destruction can exhaust the
/// host stack. These limits do not bound total source size or analysis work.
pub fn parse_checked(source: &str) -> Result<Module, CheckParseError> {
    parse_checked_with_limits(source, ParseLimits::default())
}

pub(crate) fn parse_checked_with_limits(
    source: &str,
    limits: ParseLimits,
) -> Result<Module, CheckParseError> {
    let tokens = lex(source).map_err(|e| CheckParseError {
        span: e.span,
        message: e.kind.to_string(),
    })?;
    parse_checked_tokens_with_limits(tokens, limits)
}

pub(crate) fn parse_checked_tokens(tokens: Vec<Token>) -> Result<Module, CheckParseError> {
    parse_checked_tokens_with_limits(tokens, ParseLimits::default())
}

fn parse_checked_tokens_with_limits(
    tokens: Vec<Token>,
    limits: ParseLimits,
) -> Result<Module, CheckParseError> {
    // Reject excessive delimiter nesting before recursive descent enters its
    // deepest frame. This keeps the fixed limit safe on embedded stacks even
    // as individual expression parsers gain new local state.
    let mut delimiter_depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                delimiter_depth += 1;
                if delimiter_depth >= limits.max_nesting {
                    return Err(CheckParseError {
                        span: tokens.get(index + 1).map_or(token.span, |next| next.span),
                        message: format!(
                            "parser depth limit exceeded: syntax nesting exceeds {}",
                            limits.max_nesting
                        ),
                    });
                }
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                delimiter_depth = delimiter_depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    Parser::new(tokens, limits).parse_module()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    limits: ParseLimits,
    nesting: usize,
}

impl Parser {
    // Later checker passes recursively visit both suites and expression/type
    // trees. Separate caps do not protect a deeply nested suite containing a
    // nearly full-depth expression on a small embedded stack.
    const MAX_COMBINED_DEPTH: usize = 40;

    fn new(tokens: Vec<Token>, limits: ParseLimits) -> Self {
        Parser {
            tokens,
            pos: 0,
            limits,
            nesting: 0,
        }
    }

    fn with_nesting<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, CheckParseError>,
    ) -> Result<T, CheckParseError> {
        if self.nesting >= self.limits.max_nesting {
            return Err(self.depth_error(
                self.current().span,
                "syntax nesting",
                self.limits.max_nesting,
            ));
        }
        self.nesting += 1;
        let result = parse(self);
        // Restore the budget on every ordinary error path as well as success.
        self.nesting -= 1;
        result
    }

    fn depth_error(&self, span: Span, kind: &str, limit: usize) -> CheckParseError {
        CheckParseError {
            span,
            message: format!("parser depth limit exceeded: {kind} exceeds {limit}"),
        }
    }

    /// Check the proposed parent's children before allocating that parent.
    /// An iterative walk also handles loop-built chains without recursion.
    /// Each existing subtree has already passed this check; the fixed depth
    /// cap bounds repeated visits independently of the input chain length.
    fn check_expr_parent<'a>(
        &self,
        span: Span,
        children: impl IntoIterator<Item = &'a Expr>,
    ) -> Result<(), CheckParseError> {
        let mut pending: Vec<_> = children.into_iter().map(|child| (child, 2)).collect();
        while let Some((expr, depth)) = pending.pop() {
            if depth + 2 * self.nesting > Self::MAX_COMBINED_DEPTH {
                return Err(self.depth_error(
                    span,
                    "combined syntax/expression AST depth",
                    Self::MAX_COMBINED_DEPTH,
                ));
            }
            if depth > self.limits.max_ast_depth {
                return Err(self.depth_error(
                    span,
                    "expression AST depth",
                    self.limits.max_ast_depth,
                ));
            }
            let next = depth + 1;
            match expr {
                Expr::Attribute { obj, .. }
                | Expr::Unary { expr: obj, .. }
                | Expr::NamedExpr { value: obj, .. } => {
                    pending.push((obj, next));
                }
                Expr::Call { callee, args, .. } => {
                    pending.push((callee, next));
                    pending.extend(args.iter().map(|arg| (arg.value(), next)));
                }
                Expr::Subscript { obj, index, .. } => {
                    pending.extend([(obj.as_ref(), next), (index.as_ref(), next)]);
                }
                Expr::Slice {
                    start, stop, step, ..
                } => {
                    pending.extend(
                        [start, stop, step]
                            .into_iter()
                            .flatten()
                            .map(|part| (part.as_ref(), next)),
                    );
                }
                Expr::List { elements, .. }
                | Expr::Set { elements, .. }
                | Expr::Tuple { elements, .. } => {
                    pending.extend(elements.iter().map(|element| (element, next)));
                }
                Expr::ListComp {
                    element, clauses, ..
                }
                | Expr::SetComp {
                    element, clauses, ..
                } => {
                    pending.push((element, next));
                    for clause in clauses {
                        pending.push((&clause.iterable, next));
                        pending.extend(clause.filters.iter().map(|filter| (filter, next)));
                    }
                }
                Expr::DictComp {
                    key,
                    value,
                    clauses,
                    ..
                } => {
                    pending.extend([(key.as_ref(), next), (value.as_ref(), next)]);
                    for clause in clauses {
                        pending.push((&clause.iterable, next));
                        pending.extend(clause.filters.iter().map(|filter| (filter, next)));
                    }
                }
                Expr::Dict { entries, .. } => {
                    pending.extend(
                        entries
                            .iter()
                            .flat_map(|(key, value)| [(key, next), (value, next)]),
                    );
                }
                Expr::Binary { left, right, .. }
                | Expr::BoolOp { left, right, .. }
                | Expr::Compare { left, right, .. } => {
                    pending.extend([(left.as_ref(), next), (right.as_ref(), next)]);
                }
                Expr::CompareChain { first, rest, .. } => {
                    pending.push((first, next));
                    pending.extend(rest.iter().map(|(_, value)| (value, next)));
                }
                Expr::IfExp {
                    cond, then, else_, ..
                } => {
                    pending.extend([
                        (cond.as_ref(), next),
                        (then.as_ref(), next),
                        (else_.as_ref(), next),
                    ]);
                }
                Expr::Lambda { params, body, .. } => {
                    pending.push((body, next));
                    // Lambda parameters in this grammar have no annotations.
                    pending.extend(
                        params
                            .iter()
                            .filter_map(|param| param.default.as_ref())
                            .map(|default| (default, next)),
                    );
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
        Ok(())
    }

    fn check_type_parent<'a>(
        &self,
        span: Span,
        children: impl IntoIterator<Item = &'a TypeExpr>,
    ) -> Result<(), CheckParseError> {
        let mut pending: Vec<_> = children.into_iter().map(|child| (child, 2)).collect();
        while let Some((ty, depth)) = pending.pop() {
            if depth + 2 * self.nesting > Self::MAX_COMBINED_DEPTH {
                return Err(self.depth_error(
                    span,
                    "combined syntax/type AST depth",
                    Self::MAX_COMBINED_DEPTH,
                ));
            }
            if depth > self.limits.max_ast_depth {
                return Err(self.depth_error(span, "type AST depth", self.limits.max_ast_depth));
            }
            let next = depth + 1;
            match ty {
                TypeExpr::Subscript { obj, args, .. } => {
                    pending.push((obj, next));
                    pending.extend(args.iter().map(|arg| (arg, next)));
                }
                TypeExpr::Union { left, right, .. } => {
                    pending.extend([(left.as_ref(), next), (right.as_ref(), next)]);
                }
                TypeExpr::Params { params, .. } => {
                    pending.extend(params.iter().map(|param| (param, next)));
                }
                TypeExpr::Name { .. }
                | TypeExpr::Lit { .. }
                | TypeExpr::EnumMember { .. }
                | TypeExpr::Ellipsis { .. } => {}
            }
        }
        Ok(())
    }

    fn current(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn peek(&self) -> &TokenKind {
        &self.current().kind
    }

    fn peek_n(&self, n: usize) -> Option<&TokenKind> {
        self.tokens.get(self.pos + n).map(|t| &t.kind)
    }

    fn consume(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if !matches!(self.peek(), TokenKind::Eof) {
            self.pos += 1;
        }
        token
    }

    fn expect(&mut self, kind: TokenKind) -> Result<Token, CheckParseError> {
        if self.peek() == &kind {
            Ok(self.consume())
        } else {
            Err(self.err(&format!("expected {kind}")))
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), CheckParseError> {
        match self.peek() {
            TokenKind::Ident(name) if name != "pass" => {
                let name = name.clone();
                let span = self.current().span;
                self.consume();
                Ok((name, span))
            }
            _ => Err(self.err("expected identifier")),
        }
    }

    fn err(&self, message: &str) -> CheckParseError {
        CheckParseError {
            span: self.current().span,
            message: format!("{message}, found {}", self.peek()),
        }
    }

    fn parse_module(&mut self) -> Result<Module, CheckParseError> {
        let mut stmts = Vec::new();
        while !matches!(self.peek(), TokenKind::Eof) {
            if matches!(self.peek(), TokenKind::Newline) {
                self.consume();
                continue;
            }
            stmts.push(self.parse_statement()?);
        }
        Ok(Module { stmts })
    }

    fn parse_statement(&mut self) -> Result<Stmt, CheckParseError> {
        match self.peek() {
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::With => self.parse_with(),
            TokenKind::Try => self.parse_try(),
            TokenKind::Def => self.parse_def(Vec::new()),
            TokenKind::Class => self.parse_class(Vec::new()),
            TokenKind::At => self.parse_decorated(),
            TokenKind::Import => self.parse_import(),
            TokenKind::From => self.parse_from_import(),
            _ => {
                let stmt = self.parse_simple_stmt()?;
                self.expect_line_end()?;
                Ok(stmt)
            }
        }
    }

    /// Parse one or more decorator lines followed by a function or class.
    /// The grammar intentionally stays narrow; semantic validation admits
    /// only an uncalled `@dataclass` on a class.
    fn parse_decorated(&mut self) -> Result<Stmt, CheckParseError> {
        let mut decorators = Vec::new();
        while matches!(self.peek(), TokenKind::At) {
            let span = self.current().span;
            self.consume();
            let (name, _) = self.expect_ident()?;
            let mut called = false;
            let mut args = Vec::new();
            if matches!(self.peek(), TokenKind::LParen) {
                called = true;
                self.consume();
                if !matches!(self.peek(), TokenKind::RParen) {
                    args.push(self.parse_call_arg()?);
                    while matches!(self.peek(), TokenKind::Comma) {
                        self.consume();
                        if matches!(self.peek(), TokenKind::RParen) {
                            break;
                        }
                        args.push(self.parse_call_arg()?);
                    }
                }
                self.expect(TokenKind::RParen)?;
            }
            self.expect(TokenKind::Newline)?;
            decorators.push(Decorator {
                name,
                called,
                args,
                span,
            });
        }
        match self.peek() {
            TokenKind::Def => self.parse_def(decorators),
            TokenKind::Class => self.parse_class(decorators),
            _ => Err(self.err("decorator must be followed by a function or class declaration")),
        }
    }

    fn parse_simple_stmt(&mut self) -> Result<Stmt, CheckParseError> {
        if let Some((targets, eq_pos)) = self.unpack_targets() {
            let span = self.current().span;
            self.pos = eq_pos + 1;
            let value = self.parse_unpack_value()?;
            return Ok(Stmt::UnpackAssign {
                targets,
                value,
                span,
            });
        }
        let start = self.pos;
        if let Ok(target) = self.parse_target_pattern() {
            if matches!(self.peek(), TokenKind::Eq)
                && (matches!(target, TargetPattern::Sequence(..))
                    || matches!(self.tokens[start].kind, TokenKind::LParen))
            {
                let span = self.tokens[start].span;
                self.consume();
                let value = self.parse_unpack_value()?;
                return Ok(match target {
                    TargetPattern::Name(name, _) => Stmt::Assign {
                        target: name,
                        value,
                        span,
                    },
                    target => Stmt::PatternAssign {
                        target,
                        value,
                        span,
                    },
                });
            }
        }
        self.pos = start;
        match self.peek() {
            TokenKind::Global | TokenKind::Nonlocal => {
                let token = self.consume().clone();
                let nonlocal = matches!(token.kind, TokenKind::Nonlocal);
                let mut names = vec![self.expect_ident()?];
                while matches!(self.peek(), TokenKind::Comma) {
                    self.consume();
                    names.push(self.expect_ident()?);
                }
                Ok(Stmt::ScopeDecl {
                    names,
                    nonlocal,
                    span: token.span,
                })
            }
            TokenKind::Return => self.parse_return(),
            TokenKind::Raise => self.parse_raise(),
            TokenKind::Assert => self.parse_assert(),
            TokenKind::Break => {
                let span = self.consume().span;
                Ok(Stmt::Break { span })
            }
            TokenKind::Continue => {
                let span = self.consume().span;
                Ok(Stmt::Continue { span })
            }
            TokenKind::Ident(word) if word == "pass" => {
                if !matches!(
                    self.peek_n(1),
                    Some(TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof)
                ) {
                    return Err(self.err("pass must stand alone as a statement"));
                }
                let span = self.consume().span;
                Ok(Stmt::Pass { span })
            }
            TokenKind::Ident(word)
                if word == "type" && matches!(self.peek_n(1), Some(TokenKind::Ident(_))) =>
            {
                self.parse_type_alias()
            }
            // `self.value = expr` — attribute assignment (`Ident Dot Ident Eq`).
            TokenKind::Ident(_)
                if matches!(self.peek_n(1), Some(TokenKind::Dot))
                    && matches!(self.peek_n(3), Some(TokenKind::Eq)) =>
            {
                self.parse_attr_assign()
            }
            // `items[index] = value` and list slice assignment.
            TokenKind::Ident(_) if matches!(self.peek_n(1), Some(TokenKind::LBracket)) => {
                self.parse_subscript_assign_or_expr()
            }
            // Also admit writes through a declared field, such as
            // `self.items[:] = replacement`.
            TokenKind::Ident(_) if matches!(self.peek_n(1), Some(TokenKind::Dot)) => {
                self.parse_subscript_assign_or_expr()
            }
            TokenKind::Ident(_) if matches!(self.peek_n(1), Some(TokenKind::Colon)) => {
                self.parse_annotated_assign()
            }
            TokenKind::Ident(_) if matches!(self.peek_n(1), Some(TokenKind::Eq)) => {
                self.parse_assign()
            }
            TokenKind::Ident(_)
                if matches!(
                    self.peek_n(1),
                    Some(
                        TokenKind::PlusEq
                            | TokenKind::MinusEq
                            | TokenKind::StarEq
                            | TokenKind::SlashEq
                            | TokenKind::PipeEq
                            | TokenKind::AmpEq
                            | TokenKind::CaretEq
                    )
                ) =>
            {
                self.parse_aug_assign()
            }
            _ => {
                let span = self.current().span;
                let expr = self.parse_expression()?;
                Ok(Stmt::ExprStmt { expr, span })
            }
        }
    }

    /// Recognize only finite, flat name targets. Other Python unpacking forms
    /// remain outside this profile and fail in the ordinary parser path.
    fn unpack_targets(&self) -> Option<(Vec<(String, Span)>, usize)> {
        let mut at = self.pos;
        let closing = match self.tokens.get(at)?.kind {
            TokenKind::LParen => {
                at += 1;
                Some(TokenKind::RParen)
            }
            TokenKind::LBracket => {
                at += 1;
                Some(TokenKind::RBracket)
            }
            _ => None,
        };
        let mut targets = Vec::new();
        let mut saw_comma = false;
        loop {
            let TokenKind::Ident(name) = &self.tokens.get(at)?.kind else {
                return None;
            };
            if name == "pass" {
                return None;
            }
            targets.push((name.clone(), self.tokens[at].span));
            at += 1;
            if !matches!(self.tokens.get(at)?.kind, TokenKind::Comma) {
                break;
            }
            saw_comma = true;
            at += 1;
            if closing
                .as_ref()
                .is_some_and(|kind| self.tokens.get(at).is_some_and(|token| &token.kind == kind))
            {
                break;
            }
            if matches!(self.tokens.get(at)?.kind, TokenKind::Eq) {
                break;
            }
        }
        if !saw_comma {
            return None;
        }
        if let Some(kind) = closing {
            if self.tokens.get(at)?.kind != kind {
                return None;
            }
            at += 1;
        }
        matches!(self.tokens.get(at)?.kind, TokenKind::Eq).then_some((targets, at))
    }

    fn parse_unpack_value(&mut self) -> Result<Expr, CheckParseError> {
        let span = self.current().span;
        let first = self.parse_expression()?;
        if !matches!(self.peek(), TokenKind::Comma) {
            return Ok(first);
        }
        let mut elements = vec![first];
        while matches!(self.peek(), TokenKind::Comma) {
            self.consume();
            if matches!(
                self.peek(),
                TokenKind::Newline | TokenKind::Eof | TokenKind::Dedent(_)
            ) {
                break;
            }
            elements.push(self.parse_expression()?);
        }
        self.check_expr_parent(span, &elements)?;
        Ok(Expr::Tuple { elements, span })
    }

    fn parse_target_pattern(&mut self) -> Result<TargetPattern, CheckParseError> {
        self.with_nesting(|parser| {
            let span = parser.current().span;
            let first = parser.parse_target_atom()?;
            if !matches!(parser.peek(), TokenKind::Comma) {
                return Ok(first);
            }
            let mut items = vec![first];
            while matches!(parser.peek(), TokenKind::Comma) {
                parser.consume();
                if matches!(
                    parser.peek(),
                    TokenKind::Eq | TokenKind::In | TokenKind::RParen | TokenKind::RBracket
                ) {
                    break;
                }
                items.push(parser.parse_target_atom()?);
            }
            Ok(TargetPattern::Sequence(items, span))
        })
    }

    fn parse_target_atom(&mut self) -> Result<TargetPattern, CheckParseError> {
        let span = self.current().span;
        match self.peek() {
            TokenKind::Star => {
                self.consume();
                let (name, _) = self.expect_ident()?;
                Ok(TargetPattern::Starred(name, span))
            }
            TokenKind::Ident(_) => {
                let (name, span) = self.expect_ident()?;
                Ok(TargetPattern::Name(name, span))
            }
            TokenKind::LParen | TokenKind::LBracket => {
                let is_list = matches!(self.peek(), TokenKind::LBracket);
                let closing = if !is_list {
                    TokenKind::RParen
                } else {
                    TokenKind::RBracket
                };
                self.consume();
                let target = self.parse_target_pattern()?;
                self.expect(closing)?;
                Ok(match target {
                    TargetPattern::Sequence(..) => target,
                    other if is_list => TargetPattern::Sequence(vec![other], span),
                    other => other,
                })
            }
            _ => Err(self.err("expected assignment target")),
        }
    }

    /// `obj.value = expr` — attribute assignment. Resolution (which objects
    /// are assignable) happens in the type checker.
    fn parse_attr_assign(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        let (obj, _) = self.expect_ident()?;
        self.expect(TokenKind::Dot)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::Eq)?;
        let value = self.parse_expression()?;
        Ok(Stmt::AttrAssign {
            obj,
            name,
            value,
            span,
        })
    }

    /// Parse a name-led expression, then recognize the subscript assignment
    /// form when `=` follows. Non-assignment expressions retain the ordinary
    /// expression-statement path.
    fn parse_subscript_assign_or_expr(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        let expr = self.parse_expression()?;
        if is_aug_assign_op(self.peek()) {
            let valid = matches!(
                &expr,
                Expr::Subscript { index, .. } if !matches!(index.as_ref(), Expr::Slice { .. })
            ) || matches!(
                &expr,
                Expr::Attribute { obj, .. } if matches!(obj.as_ref(), Expr::Name { .. })
            );
            if !valid {
                return Err(self.err("augmented assignment target must be a field or item"));
            }
            let op = self.parse_aug_op();
            let value = self.parse_expression()?;
            return Ok(Stmt::AugTargetAssign {
                target: expr,
                op,
                value,
                span,
            });
        }
        if !matches!(self.peek(), TokenKind::Eq) {
            return Ok(Stmt::ExprStmt { expr, span });
        }
        self.consume();
        let Expr::Subscript { obj, index, .. } = expr else {
            return Err(self.err("assignment target must be a subscript"));
        };
        let value = self.parse_expression()?;
        Ok(Stmt::SubscriptAssign {
            obj: *obj,
            index: *index,
            value,
            span,
        })
    }

    /// `x: T` or `x: T = value`.
    fn parse_annotated_assign(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        let (target, _) = self.expect_ident()?;
        self.expect(TokenKind::Colon)?;
        let annotation = self.parse_type_expr()?;
        let value = if matches!(self.peek(), TokenKind::Eq) {
            self.consume();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(Stmt::AnnotatedAssign {
            target,
            annotation,
            value,
            span,
        })
    }

    /// `x = value` (single-name assignment in the checked subset).
    fn parse_assign(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        let (target, target_span) = self.expect_ident()?;
        self.expect(TokenKind::Eq)?;
        let mut targets = vec![(target, target_span)];
        while matches!(self.peek(), TokenKind::Ident(_))
            && matches!(self.peek_n(1), Some(TokenKind::Eq))
        {
            targets.push(self.expect_ident()?);
            self.expect(TokenKind::Eq)?;
        }
        let value = self.parse_expression()?;
        if targets.len() == 1 {
            Ok(Stmt::Assign {
                target: targets.remove(0).0,
                value,
                span,
            })
        } else {
            Ok(Stmt::ChainAssign {
                targets,
                value,
                span,
            })
        }
    }

    fn parse_aug_assign(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        let (target, _) = self.expect_ident()?;
        let op = self.parse_aug_op();
        let value = self.parse_expression()?;
        Ok(Stmt::AugAssign {
            target,
            op,
            value,
            span,
        })
    }

    fn parse_aug_op(&mut self) -> BinOp {
        match self.consume().kind {
            TokenKind::PlusEq => BinOp::Add,
            TokenKind::MinusEq => BinOp::Sub,
            TokenKind::StarEq => BinOp::Mul,
            TokenKind::SlashEq => BinOp::Div,
            TokenKind::PipeEq => BinOp::BitOr,
            TokenKind::AmpEq => BinOp::BitAnd,
            TokenKind::CaretEq => BinOp::BitXor,
            _ => unreachable!("augmented assignment dispatch"),
        }
    }

    /// PEP 695 `type Name[T, U] = type-expression`.
    fn parse_type_alias(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume(); // contextual `type` keyword
        let (name, _) = self.expect_ident()?;
        let type_param_specs = self.parse_type_params()?;
        let type_params = type_param_specs.iter().map(|p| p.name.clone()).collect();
        self.expect(TokenKind::Eq)?;
        let value = self.parse_type_expr()?;
        Ok(Stmt::TypeAlias {
            name,
            type_params,
            type_param_specs,
            value,
            span,
        })
    }

    fn parse_return(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let value = match self.peek() {
            TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof => None,
            _ => Some(self.parse_expression()?),
        };
        Ok(Stmt::Return { value, span })
    }

    fn parse_raise(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.consume().span;
        let value = if matches!(
            self.peek(),
            TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof
        ) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        let cause = if matches!(self.peek(), TokenKind::From) {
            if value.is_none() {
                return Err(self.err("raise from requires an exception value"));
            }
            self.consume();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(Stmt::Raise { value, cause, span })
    }

    fn parse_assert(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.consume().span;
        let cond = self.parse_expression()?;
        let message = if matches!(self.peek(), TokenKind::Comma) {
            self.consume();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(Stmt::Assert {
            cond,
            message,
            span,
        })
    }

    fn parse_with(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.consume().span;
        let mut items = Vec::new();
        loop {
            let context = self.parse_expression()?;
            let target = if matches!(self.peek(), TokenKind::As) {
                self.consume();
                let target = match self.peek() {
                    TokenKind::Ident(_) | TokenKind::LParen | TokenKind::LBracket => {
                        self.parse_target_atom()?
                    }
                    _ => return Err(self.err("with target must be an assignment target")),
                };
                Some(target)
            } else {
                None
            };
            items.push(WithItem { context, target });
            if !matches!(self.peek(), TokenKind::Comma) {
                break;
            }
            self.consume();
        }
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        Ok(Stmt::With { items, body, span })
    }

    fn parse_try(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.consume().span;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        let mut handlers = Vec::new();
        let mut bare_seen = false;
        while matches!(self.peek(), TokenKind::Except) {
            if bare_seen {
                return Err(self.err("bare except must be the last handler"));
            }
            let handler_span = self.consume().span;
            let types = if matches!(self.peek(), TokenKind::Colon) {
                bare_seen = true;
                Vec::new()
            } else if matches!(self.peek(), TokenKind::LParen) {
                self.consume();
                let mut types = vec![self.expect_ident()?];
                while matches!(self.peek(), TokenKind::Comma) {
                    self.consume();
                    if matches!(self.peek(), TokenKind::RParen) {
                        break;
                    }
                    types.push(self.expect_ident()?);
                }
                self.expect(TokenKind::RParen)?;
                types
            } else {
                vec![self.expect_ident()?]
            };
            let target = if matches!(self.peek(), TokenKind::As) {
                if types.is_empty() {
                    return Err(self.err("bare except cannot bind a name"));
                }
                self.consume();
                Some(self.expect_ident()?)
            } else {
                None
            };
            self.expect(TokenKind::Colon)?;
            let body = self.parse_suite()?;
            handlers.push(ExceptHandler {
                types,
                target,
                body,
                span: handler_span,
            });
        }
        let else_body = if matches!(self.peek(), TokenKind::Else) {
            if handlers.is_empty() {
                return Err(self.err("try else requires an except handler"));
            }
            self.consume();
            self.expect(TokenKind::Colon)?;
            Some(self.parse_suite()?)
        } else {
            None
        };
        let finally_body = if matches!(self.peek(), TokenKind::Finally) {
            self.consume();
            self.expect(TokenKind::Colon)?;
            Some(self.parse_suite()?)
        } else {
            None
        };
        if handlers.is_empty() && finally_body.is_none() {
            return Err(self.err("try requires except or finally"));
        }
        Ok(Stmt::Try {
            body,
            handlers,
            else_body,
            finally_body,
            span,
        })
    }

    fn parse_if(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let cond = self.parse_expression()?;
        self.expect(TokenKind::Colon)?;
        let then_body = self.parse_suite()?;
        let mut elifs = Vec::new();
        while matches!(self.peek(), TokenKind::Elif) {
            self.consume();
            let c = self.parse_expression()?;
            self.expect(TokenKind::Colon)?;
            let body = self.parse_suite()?;
            elifs.push((c, body));
        }
        let else_body = if matches!(self.peek(), TokenKind::Else) {
            self.consume();
            self.expect(TokenKind::Colon)?;
            Some(self.parse_suite()?)
        } else {
            None
        };
        Ok(Stmt::If {
            cond,
            then_body,
            elifs,
            else_body,
            span,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let cond = self.parse_expression()?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        let else_body = self.parse_loop_else()?;
        Ok(Stmt::While {
            cond,
            body,
            else_body,
            span,
        })
    }

    /// `for x in <expr>:` (general iterable; the checker does not special-case
    /// `range`).
    fn parse_for(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let target = self.parse_loop_target()?;
        self.expect(TokenKind::In)?;
        let iterable = self.parse_expression()?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        let else_body = self.parse_loop_else()?;
        Ok(Stmt::For {
            target,
            iterable,
            body,
            else_body,
            span,
        })
    }

    fn parse_loop_else(&mut self) -> Result<Option<Vec<Stmt>>, CheckParseError> {
        if matches!(self.peek(), TokenKind::Else) {
            self.consume();
            self.expect(TokenKind::Colon)?;
            Ok(Some(self.parse_suite()?))
        } else {
            Ok(None)
        }
    }

    fn parse_loop_target(&mut self) -> Result<LoopTarget, CheckParseError> {
        match self.parse_target_pattern()? {
            TargetPattern::Name(name, span) => Ok(LoopTarget::Name(name, span)),
            TargetPattern::Sequence(items, span) => {
                Ok(LoopTarget::Pattern(TargetPattern::Sequence(items, span)))
            }
            TargetPattern::Starred(_, _) => {
                Err(self.err("starred loop target requires a sequence"))
            }
        }
    }

    /// `def name[T, U](params) -> ReturnType: suite`.
    fn parse_def(&mut self, decorators: Vec<Decorator>) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let (name, _) = self.expect_ident()?;
        let type_param_specs = self.parse_type_params()?;
        let type_params = type_param_specs.iter().map(|p| p.name.clone()).collect();
        self.expect(TokenKind::LParen)?;
        let params = self.parse_def_params()?;
        self.expect(TokenKind::RParen)?;
        let return_type = if matches!(self.peek(), TokenKind::Arrow) {
            self.consume();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        Ok(Stmt::FunctionDef {
            name,
            decorators,
            type_params,
            type_param_specs,
            params,
            return_type,
            body,
            span,
        })
    }

    /// Parse Python's five parameter kinds, including `/`, bare `*`, typed
    /// variadics, and default values.
    fn parse_def_params(&mut self) -> Result<Vec<Param>, CheckParseError> {
        let mut params: Vec<Param> = Vec::new();
        let mut keyword_only = false;
        let mut saw_slash = false;
        let mut saw_var_keyword = false;
        while !matches!(self.peek(), TokenKind::RParen) {
            if matches!(self.peek(), TokenKind::Slash) {
                if saw_slash
                    || keyword_only
                    || params.is_empty()
                    || params
                        .iter()
                        .any(|p| p.kind != ParamKind::PositionalOrKeyword)
                {
                    return Err(self.err("invalid positional-only '/' marker"));
                }
                for p in &mut params {
                    p.kind = ParamKind::PositionalOnly;
                }
                saw_slash = true;
                self.consume();
            } else if matches!(self.peek(), TokenKind::Star) {
                let star_span = self.current().span;
                self.consume();
                if matches!(self.peek(), TokenKind::Star) {
                    self.consume();
                    if saw_var_keyword {
                        return Err(self.err("duplicate variadic keyword parameter"));
                    }
                    params.push(self.parse_param(ParamKind::VarKeyword)?);
                    saw_var_keyword = true;
                    keyword_only = true;
                } else if matches!(self.peek(), TokenKind::Ident(_)) {
                    if keyword_only {
                        return Err(self.err("duplicate '*' parameter marker"));
                    }
                    params.push(self.parse_param(ParamKind::VarPositional)?);
                    keyword_only = true;
                } else {
                    if keyword_only {
                        return Err(CheckParseError {
                            span: star_span,
                            message: "duplicate '*' parameter marker".into(),
                        });
                    }
                    keyword_only = true;
                }
            } else {
                if saw_var_keyword {
                    return Err(self.err("no parameter may follow **kwargs"));
                }
                let kind = if keyword_only {
                    ParamKind::KeywordOnly
                } else {
                    ParamKind::PositionalOrKeyword
                };
                params.push(self.parse_param(kind)?);
            }

            if matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::RParen) {
                    break;
                }
            } else if !matches!(self.peek(), TokenKind::RParen) {
                return Err(self.err("expected ',' or ')' in parameter list"));
            }
        }
        if keyword_only
            && !params.iter().any(|p| {
                matches!(
                    p.kind,
                    ParamKind::VarPositional | ParamKind::KeywordOnly | ParamKind::VarKeyword
                )
            })
        {
            return Err(self.err("bare '*' must be followed by a keyword-only parameter"));
        }
        Ok(params)
    }

    /// `name: Type = value` — annotation optional in the grammar; validation
    /// requires it for every non-self parameter.
    fn parse_param(&mut self, kind: ParamKind) -> Result<Param, CheckParseError> {
        let span = self.current().span;
        let (name, _) = self.expect_ident()?;
        let annotation = if matches!(self.peek(), TokenKind::Colon) {
            self.consume();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        let default = if matches!(self.peek(), TokenKind::Eq) {
            if matches!(kind, ParamKind::VarPositional | ParamKind::VarKeyword) {
                return Err(self.err("variadic parameters cannot have default values"));
            }
            self.consume();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(Param {
            name,
            annotation,
            kind,
            default,
            span,
        })
    }

    /// `class Name[T]:`, `class Name[T](Base, Protocol):`, or
    /// `class Name(Base[int], total=False):` — a comma-separated base and
    /// keyword list. Class keywords are retained for subset validation.
    fn parse_class(&mut self, decorators: Vec<Decorator>) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let (name, _) = self.expect_ident()?;
        let type_param_specs = self.parse_type_params()?;
        let type_params = type_param_specs.iter().map(|p| p.name.clone()).collect();
        let mut bases = Vec::new();
        let mut keywords = Vec::new();
        if matches!(self.peek(), TokenKind::LParen) {
            self.consume();
            if !matches!(self.peek(), TokenKind::RParen) {
                loop {
                    let (bname, item_span) = self.expect_ident()?;
                    if matches!(self.peek(), TokenKind::Eq) {
                        self.consume();
                        let value = self.parse_expression()?;
                        keywords.push((bname, value, item_span));
                        if matches!(self.peek(), TokenKind::Comma) {
                            self.consume();
                            if matches!(self.peek(), TokenKind::RParen) {
                                break;
                            }
                            continue;
                        }
                        break;
                    }
                    if !keywords.is_empty() {
                        return Err(self.err("class bases cannot follow keyword options"));
                    }
                    // An instantiated base (`(P[int])`, M14): a bracketed
                    // comma-separated list of type arguments.
                    let mut args = Vec::new();
                    if matches!(self.peek(), TokenKind::LBracket) {
                        self.consume();
                        if !matches!(self.peek(), TokenKind::RBracket) {
                            args.push(self.parse_type_expr()?);
                            while matches!(self.peek(), TokenKind::Comma) {
                                self.consume();
                                if matches!(self.peek(), TokenKind::RBracket) {
                                    break;
                                }
                                args.push(self.parse_type_expr()?);
                            }
                        }
                        self.expect(TokenKind::RBracket)?;
                    }
                    bases.push(Base { name: bname, args });
                    if matches!(self.peek(), TokenKind::Comma) {
                        self.consume();
                        continue;
                    }
                    break;
                }
            }
            self.expect(TokenKind::RParen)?;
        }
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        Ok(Stmt::ClassDef {
            name,
            decorators,
            type_params,
            type_param_specs,
            bases,
            keywords,
            body,
            span,
        })
    }

    /// An optional bracketed type-parameter list: `[T, U]` (PEP 695). The
    /// names only need to be identifiers here; duplicate names and bounds
    /// clauses are rejected by the subset validator (`AP1011`).
    fn parse_type_params(&mut self) -> Result<Vec<TypeParam>, CheckParseError> {
        let mut params = Vec::new();
        if matches!(self.peek(), TokenKind::LBracket) {
            self.consume();
            loop {
                let (name, span) = self.expect_ident()?;
                let mut bound = None;
                let mut constraints = Vec::new();
                if matches!(self.peek(), TokenKind::Colon) {
                    self.consume();
                    if matches!(self.peek(), TokenKind::LParen) {
                        self.consume();
                        constraints.push(self.parse_type_expr()?);
                        while matches!(self.peek(), TokenKind::Comma) {
                            self.consume();
                            if matches!(self.peek(), TokenKind::RParen) {
                                break;
                            }
                            constraints.push(self.parse_type_expr()?);
                        }
                        self.expect(TokenKind::RParen)?;
                    } else {
                        bound = Some(self.parse_type_expr()?);
                    }
                }
                let default = if matches!(self.peek(), TokenKind::Eq) {
                    self.consume();
                    Some(self.parse_type_expr()?)
                } else {
                    None
                };
                params.push(TypeParam {
                    name,
                    bound,
                    constraints,
                    default,
                    span,
                });
                if matches!(self.peek(), TokenKind::Comma) {
                    self.consume();
                    if matches!(self.peek(), TokenKind::RBracket) {
                        break;
                    }
                    continue;
                }
                break;
            }
            self.expect(TokenKind::RBracket)?;
        }
        Ok(params)
    }

    /// `import module`, `import a.b`, or a comma-separated list of these.
    fn parse_import(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let mut names = Vec::new();
        loop {
            let module = self.parse_dotted_name()?;
            let alias = if matches!(self.peek(), TokenKind::As) {
                self.consume();
                Some(self.expect_ident()?.0)
            } else {
                None
            };
            names.push((module, alias));
            if !matches!(self.peek(), TokenKind::Comma) {
                break;
            }
            self.consume();
        }
        Ok(Stmt::Import { names, span })
    }

    /// `from module import a, b as c` or a package-relative import.
    fn parse_from_import(&mut self) -> Result<Stmt, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let mut level = 0u16;
        while matches!(self.peek(), TokenKind::Dot) {
            self.consume();
            level = level
                .checked_add(1)
                .ok_or_else(|| self.err("relative import level is too large"))?;
        }
        let module = if matches!(self.peek(), TokenKind::Import) {
            if level == 0 {
                return Err(self.err("expected module name after `from`"));
            }
            None
        } else {
            Some(self.parse_dotted_name()?)
        };
        self.expect(TokenKind::Import)?;
        let parenthesized = matches!(self.peek(), TokenKind::LParen);
        if parenthesized {
            self.consume();
        }
        let mut names = Vec::new();
        if matches!(self.peek(), TokenKind::Star) {
            if parenthesized {
                return Err(self.err("star imports cannot be parenthesized"));
            }
            self.consume();
            names.push(("__star__".into(), None));
        } else {
            let (name, _) = self.expect_ident()?;
            let alias = if matches!(self.peek(), TokenKind::As) {
                self.consume();
                Some(self.expect_ident()?.0)
            } else {
                None
            };
            names.push((name, alias));
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::Newline | TokenKind::RParen) {
                    break;
                }
                let (name, _) = self.expect_ident()?;
                let alias = if matches!(self.peek(), TokenKind::As) {
                    self.consume();
                    Some(self.expect_ident()?.0)
                } else {
                    None
                };
                names.push((name, alias));
            }
        }
        if parenthesized {
            self.expect(TokenKind::RParen)?;
        }
        Ok(Stmt::FromImport {
            import: crate::ast::ImportRef { level, module },
            names,
            span,
        })
    }

    fn parse_dotted_name(&mut self) -> Result<String, CheckParseError> {
        let (first, _) = self.expect_ident()?;
        let mut parts = vec![first];
        while matches!(self.peek(), TokenKind::Dot) {
            self.consume();
            parts.push(self.expect_ident()?.0);
        }
        Ok(parts.join("."))
    }

    fn parse_suite(&mut self) -> Result<Vec<Stmt>, CheckParseError> {
        self.with_nesting(Self::parse_suite_inner)
    }

    fn parse_suite_inner(&mut self) -> Result<Vec<Stmt>, CheckParseError> {
        if matches!(self.peek(), TokenKind::Newline) {
            self.consume();
            self.expect_indent()?;
            let mut stmts = Vec::new();
            while !matches!(self.peek(), TokenKind::Dedent(_)) {
                if matches!(self.peek(), TokenKind::Newline) {
                    self.consume();
                    continue;
                }
                if matches!(self.peek(), TokenKind::Eof) {
                    return Err(self.err("expected dedent"));
                }
                stmts.push(self.parse_statement()?);
            }
            self.expect_dedent()?;
            Ok(stmts)
        } else {
            let stmt = self.parse_simple_stmt()?;
            self.expect(TokenKind::Newline)?;
            Ok(vec![stmt])
        }
    }

    fn expect_indent(&mut self) -> Result<(), CheckParseError> {
        match self.peek() {
            TokenKind::Indent(_) => {
                self.consume();
                Ok(())
            }
            _ => Err(self.err("expected indented block")),
        }
    }

    fn expect_dedent(&mut self) -> Result<(), CheckParseError> {
        match self.peek() {
            TokenKind::Dedent(_) => {
                self.consume();
                Ok(())
            }
            _ => Err(self.err("expected dedent")),
        }
    }

    fn expect_line_end(&mut self) -> Result<(), CheckParseError> {
        match self.peek() {
            TokenKind::Newline => {
                self.consume();
                Ok(())
            }
            TokenKind::Dedent(_) | TokenKind::Eof => Ok(()),
            _ => Err(self.err("expected end of line")),
        }
    }

    // -- type expressions ------------------------------------------------------

    /// `type_expr := union`; `union := primary ('|' primary)*`.
    fn parse_type_expr(&mut self) -> Result<TypeExpr, CheckParseError> {
        self.with_nesting(Self::parse_type_expr_inner)
    }

    fn parse_type_expr_inner(&mut self) -> Result<TypeExpr, CheckParseError> {
        let left = self.parse_type_primary()?;
        if !matches!(self.peek(), TokenKind::Pipe) {
            return Ok(left);
        }
        let span = self.current().span;
        let mut left = left;
        while matches!(self.peek(), TokenKind::Pipe) {
            self.consume();
            let right = self.parse_type_primary()?;
            self.check_type_parent(span, [&left, &right])?;
            left = TypeExpr::Union {
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    /// `primary := Name ['[' type_args ']'] | 'None' | '...' | '(' type_expr ')'
    ///            | literal` — the literal forms exist so `Literal[...]`
    ///     arguments parse; the subset validator rejects them anywhere else.
    fn parse_type_primary(&mut self) -> Result<TypeExpr, CheckParseError> {
        match self.peek() {
            TokenKind::Ellipsis => {
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Ellipsis { span })
            }
            TokenKind::None => {
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Name {
                    name: "None".into(),
                    span,
                })
            }
            TokenKind::Int(v) => {
                let v = *v;
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Lit {
                    value: LitVal::Int(v),
                    span,
                })
            }
            TokenKind::Float(v) => {
                // Parsed only so the validator can reject it with a targeted
                // `AP1009` (the typing spec forbids `Literal[float]` members).
                let v = *v;
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Lit {
                    value: LitVal::Float(v),
                    span,
                })
            }
            TokenKind::Str(s) => {
                let s = s.clone();
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Lit {
                    value: LitVal::Str(s),
                    span,
                })
            }
            TokenKind::True => {
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Lit {
                    value: LitVal::Bool(true),
                    span,
                })
            }
            TokenKind::False => {
                let span = self.current().span;
                self.consume();
                Ok(TypeExpr::Lit {
                    value: LitVal::Bool(false),
                    span,
                })
            }
            TokenKind::Minus => {
                // A negative integer (`Literal[-1]`); anything else after the
                // minus stays a parse error.
                let span = self.current().span;
                self.consume();
                match self.peek() {
                    TokenKind::Int(v) => {
                        let v = -*v;
                        self.consume();
                        Ok(TypeExpr::Lit {
                            value: LitVal::Int(v),
                            span,
                        })
                    }
                    _ => Err(self.err("expected integer after '-' in type expression")),
                }
            }
            TokenKind::Ident(name) if name != "pass" => {
                let name_span = self.current().span;
                let mut parts = vec![name.clone()];
                self.consume();
                while matches!(self.peek(), TokenKind::Dot) {
                    self.consume();
                    let (member, _) = self.expect_ident()?;
                    parts.push(member);
                }
                let name = parts.join(".");
                if matches!(self.peek(), TokenKind::LBracket) {
                    self.consume();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), TokenKind::RBracket) {
                        args.push(self.parse_type_expr()?);
                        while matches!(self.peek(), TokenKind::Comma) {
                            self.consume();
                            if matches!(self.peek(), TokenKind::RBracket) {
                                break;
                            }
                            args.push(self.parse_type_expr()?);
                        }
                    }
                    self.expect(TokenKind::RBracket)?;
                    let span = self.tokens[self.pos - 1].span;
                    self.check_type_parent(span, &args)?;
                    Ok(TypeExpr::Subscript {
                        obj: Box::new(TypeExpr::Name {
                            name,
                            span: name_span,
                        }),
                        args,
                        span: self.tokens[self.pos - 1].span,
                    })
                } else if parts.len() == 2 {
                    Ok(TypeExpr::EnumMember {
                        owner: parts[0].clone(),
                        member: parts[1].clone(),
                        span: name_span,
                    })
                } else {
                    Ok(TypeExpr::Name {
                        name,
                        span: name_span,
                    })
                }
            }
            TokenKind::LParen => {
                self.consume();
                let inner = self.parse_type_expr()?;
                self.expect(TokenKind::RParen)?;
                Ok(inner)
            }
            // `[T, U]` — a parameter-list literal (`Callable[[int, str], R]`).
            TokenKind::LBracket => {
                let span = self.current().span;
                self.consume();
                let mut params = Vec::new();
                if !matches!(self.peek(), TokenKind::RBracket) {
                    params.push(self.parse_type_expr()?);
                    while matches!(self.peek(), TokenKind::Comma) {
                        self.consume();
                        if matches!(self.peek(), TokenKind::RBracket) {
                            break;
                        }
                        params.push(self.parse_type_expr()?);
                    }
                }
                self.expect(TokenKind::RBracket)?;
                self.check_type_parent(span, &params)?;
                Ok(TypeExpr::Params { params, span })
            }
            _ => Err(self.err("expected type expression")),
        }
    }

    // -- expressions (runtime subset + attribute access) ----------------------

    fn parse_expression(&mut self) -> Result<Expr, CheckParseError> {
        self.with_nesting(Self::parse_expression_inner)
    }

    fn parse_expression_inner(&mut self) -> Result<Expr, CheckParseError> {
        if matches!(self.peek(), TokenKind::Lambda) {
            return self.parse_lambda();
        }
        if matches!(self.peek(), TokenKind::Ident(_))
            && matches!(self.peek_n(1), Some(TokenKind::Walrus))
        {
            let (target, target_span) = self.expect_ident()?;
            self.consume();
            let value = self.parse_expression()?;
            self.check_expr_parent(target_span, [&value])?;
            return Ok(Expr::NamedExpr {
                target,
                target_span,
                value: Box::new(value),
                span: target_span,
            });
        }
        let then = self.parse_or()?;
        if matches!(self.peek(), TokenKind::If) {
            let span = self.current().span;
            self.consume();
            let cond = self.parse_or()?;
            self.expect(TokenKind::Else)?;
            let else_ = self.parse_expression()?;
            self.check_expr_parent(span, [&cond, &then, &else_])?;
            return Ok(Expr::IfExp {
                cond: Box::new(cond),
                then: Box::new(then),
                else_: Box::new(else_),
                span,
            });
        }
        Ok(then)
    }

    fn parse_lambda(&mut self) -> Result<Expr, CheckParseError> {
        let span = self.current().span;
        self.consume();
        let mut params: Vec<Param> = Vec::new();
        let mut keyword_only = false;
        let mut saw_slash = false;
        while !matches!(self.peek(), TokenKind::Colon) {
            if matches!(self.peek(), TokenKind::Slash) {
                if saw_slash
                    || keyword_only
                    || params.is_empty()
                    || params
                        .iter()
                        .any(|p| p.kind != ParamKind::PositionalOrKeyword)
                {
                    return Err(self.err("invalid positional-only '/' marker in lambda"));
                }
                for p in &mut params {
                    p.kind = ParamKind::PositionalOnly;
                }
                saw_slash = true;
                self.consume();
            } else if matches!(self.peek(), TokenKind::Star) {
                self.consume();
                if matches!(self.peek(), TokenKind::Star) {
                    self.consume();
                    params.push(self.parse_bare_param(ParamKind::VarKeyword)?);
                    keyword_only = true;
                } else if matches!(self.peek(), TokenKind::Ident(_)) {
                    params.push(self.parse_bare_param(ParamKind::VarPositional)?);
                    keyword_only = true;
                } else {
                    keyword_only = true;
                }
            } else {
                params.push(self.parse_bare_param(if keyword_only {
                    ParamKind::KeywordOnly
                } else {
                    ParamKind::PositionalOrKeyword
                })?);
            }
            if matches!(self.peek(), TokenKind::Comma) {
                self.consume();
            } else if !matches!(self.peek(), TokenKind::Colon) {
                return Err(self.err("expected ',' or ':' in lambda parameter list"));
            }
        }
        self.expect(TokenKind::Colon)?;
        let body = self.parse_expression()?;
        self.check_expr_parent(
            span,
            std::iter::once(&body).chain(params.iter().filter_map(|param| param.default.as_ref())),
        )?;
        Ok(Expr::Lambda {
            params,
            body: Box::new(body),
            span,
        })
    }

    /// A bare parameter name (no annotation), for lambdas.
    fn parse_bare_param(&mut self, kind: ParamKind) -> Result<Param, CheckParseError> {
        let span = self.current().span;
        let (name, _) = self.expect_ident()?;
        let default = if matches!(self.peek(), TokenKind::Eq) {
            if matches!(kind, ParamKind::VarPositional | ParamKind::VarKeyword) {
                return Err(self.err("variadic lambda parameters cannot have defaults"));
            }
            self.consume();
            Some(self.parse_expression()?)
        } else {
            None
        };
        Ok(Param {
            name,
            annotation: None,
            kind,
            default,
            span,
        })
    }

    fn parse_or(&mut self) -> Result<Expr, CheckParseError> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), TokenKind::Or) {
            let span = self.current().span;
            self.consume();
            let right = self.parse_and()?;
            self.check_expr_parent(span, [&left, &right])?;
            left = Expr::BoolOp {
                op: BoolOpKind::Or,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, CheckParseError> {
        let mut left = self.parse_not()?;
        while matches!(self.peek(), TokenKind::And) {
            let span = self.current().span;
            self.consume();
            let right = self.parse_not()?;
            self.check_expr_parent(span, [&left, &right])?;
            left = Expr::BoolOp {
                op: BoolOpKind::And,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<Expr, CheckParseError> {
        if matches!(self.peek(), TokenKind::Not) {
            let span = self.current().span;
            self.consume();
            let operand = self.with_nesting(Self::parse_not)?;
            self.check_expr_parent(span, [&operand])?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(operand),
                span,
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr, CheckParseError> {
        let left = self.parse_bitor()?;
        let span = self.current().span;
        let Some(op) = self.parse_cmp_op() else {
            return Ok(left);
        };
        let right = self.parse_bitor()?;
        self.check_expr_parent(span, [&left, &right])?;
        if self.parse_cmp_op_preview().is_none() {
            return Ok(Expr::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
                span,
            });
        }
        self.parse_comparison_tail(left, op, right, span)
    }

    #[inline(never)]
    fn parse_comparison_tail(
        &mut self,
        left: Expr,
        op: CmpOp,
        right: Expr,
        span: Span,
    ) -> Result<Expr, CheckParseError> {
        let mut rest = vec![(op, right)];
        while let Some(next_op) = self.parse_cmp_op() {
            let next = self.parse_bitor()?;
            self.check_expr_parent(span, [&next])?;
            rest.push((next_op, next));
        }
        Ok(Expr::CompareChain {
            first: Box::new(left),
            rest,
            span,
        })
    }

    fn parse_cmp_op_preview(&self) -> Option<CmpOp> {
        match self.peek() {
            TokenKind::Is => Some(CmpOp::Is),
            TokenKind::Not if matches!(self.peek_n(1), Some(TokenKind::In)) => Some(CmpOp::NotIn),
            other => cmp_op(other),
        }
    }

    /// Bitwise/set operators, with Python's `&` > `^` > `|` precedence.
    /// Reduce iteratively to keep the parser's bounded stack depth.
    fn parse_bitor(&mut self) -> Result<Expr, CheckParseError> {
        let first = self.parse_term()?;
        if matches!(
            self.peek(),
            TokenKind::Pipe | TokenKind::Caret | TokenKind::Amp
        ) {
            self.parse_bitwise_tail(first)
        } else {
            Ok(first)
        }
    }

    fn parse_bitwise_tail(&mut self, first: Expr) -> Result<Expr, CheckParseError> {
        let mut values = vec![first];
        let mut operators: Vec<(BinOp, Span)> = Vec::new();
        while let Some((op, priority)) = match self.peek() {
            TokenKind::Pipe => Some((BinOp::BitOr, 1)),
            TokenKind::Caret => Some((BinOp::BitXor, 2)),
            TokenKind::Amp => Some((BinOp::BitAnd, 3)),
            _ => None,
        } {
            while operators
                .last()
                .is_some_and(|(previous, _)| Self::bitwise_priority(*previous) >= priority)
            {
                Self::reduce_bitwise(&mut values, &mut operators, self)?;
            }
            let span = self.consume().span;
            operators.push((op, span));
            values.push(self.parse_term()?);
        }
        while !operators.is_empty() {
            Self::reduce_bitwise(&mut values, &mut operators, self)?;
        }
        Ok(values.pop().expect("one parsed term"))
    }

    fn bitwise_priority(op: BinOp) -> u8 {
        match op {
            BinOp::BitOr => 1,
            BinOp::BitXor => 2,
            BinOp::BitAnd => 3,
            _ => 0,
        }
    }

    fn reduce_bitwise(
        values: &mut Vec<Expr>,
        operators: &mut Vec<(BinOp, Span)>,
        parser: &mut Self,
    ) -> Result<(), CheckParseError> {
        let (op, span) = operators.pop().expect("pending operator");
        let right = values.pop().expect("right term");
        let left = values.pop().expect("left term");
        parser.check_expr_parent(span, [&left, &right])?;
        values.push(Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
            span,
        });
        Ok(())
    }

    fn parse_cmp_op(&mut self) -> Option<CmpOp> {
        if matches!(self.peek(), TokenKind::Is) {
            self.consume();
            if matches!(self.peek(), TokenKind::Not) {
                self.consume();
                return Some(CmpOp::IsNot);
            }
            return Some(CmpOp::Is);
        }
        if matches!(self.peek(), TokenKind::Not) && matches!(self.peek_n(1), Some(TokenKind::In)) {
            self.consume();
            self.consume();
            return Some(CmpOp::NotIn);
        }
        let op = cmp_op(self.peek())?;
        self.consume();
        Some(op)
    }

    fn parse_term(&mut self) -> Result<Expr, CheckParseError> {
        let mut left = self.parse_factor()?;
        while matches!(self.peek(), TokenKind::Plus | TokenKind::Minus) {
            let span = self.current().span;
            let op = match self.consume().kind {
                TokenKind::Plus => BinOp::Add,
                _ => BinOp::Sub,
            };
            let right = self.parse_factor()?;
            self.check_expr_parent(span, [&left, &right])?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> Result<Expr, CheckParseError> {
        let mut left = self.parse_unary()?;
        while matches!(
            self.peek(),
            TokenKind::Star | TokenKind::Slash | TokenKind::Percent
        ) {
            let span = self.current().span;
            let op = match self.consume().kind {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                _ => BinOp::Mod,
            };
            let right = self.parse_unary()?;
            self.check_expr_parent(span, [&left, &right])?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, CheckParseError> {
        if matches!(self.peek(), TokenKind::Minus) {
            let span = self.current().span;
            self.consume();
            let expr = self.with_nesting(Self::parse_unary)?;
            self.check_expr_parent(span, [&expr])?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
                span,
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, CheckParseError> {
        let mut expr = self.parse_atom()?;
        loop {
            match self.peek() {
                TokenKind::LBracket => {
                    let span = self.current().span;
                    self.consume();
                    let start = if matches!(self.peek(), TokenKind::Colon) {
                        None
                    } else {
                        Some(self.parse_expression()?)
                    };
                    let index = if matches!(self.peek(), TokenKind::Colon) {
                        self.consume();
                        let stop = if matches!(self.peek(), TokenKind::Colon | TokenKind::RBracket)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_expression()?))
                        };
                        let step = if matches!(self.peek(), TokenKind::Colon) {
                            self.consume();
                            if matches!(self.peek(), TokenKind::RBracket) {
                                None
                            } else {
                                Some(Box::new(self.parse_expression()?))
                            }
                        } else {
                            None
                        };
                        Expr::Slice {
                            start: start.map(Box::new),
                            stop,
                            step,
                            span,
                        }
                    } else {
                        start.ok_or_else(|| self.err("expected subscript index"))?
                    };
                    self.expect(TokenKind::RBracket)?;
                    self.check_expr_parent(span, [&expr, &index])?;
                    expr = Expr::Subscript {
                        obj: Box::new(expr),
                        index: Box::new(index),
                        span,
                    };
                }
                TokenKind::Dot => {
                    let span = self.current().span;
                    self.consume();
                    let (name, _) = self.expect_ident()?;
                    self.check_expr_parent(span, [&expr])?;
                    expr = Expr::Attribute {
                        obj: Box::new(expr),
                        name,
                        span,
                    };
                }
                // Call of any primary: `f(...)`, `self.method(...)`,
                // `p.method(...)`, `(expr)(...)`.
                TokenKind::LParen => {
                    let span = self.current().span;
                    self.consume();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), TokenKind::RParen) {
                        args.push(self.parse_call_arg()?);
                        while matches!(self.peek(), TokenKind::Comma) {
                            self.consume();
                            if matches!(self.peek(), TokenKind::RParen) {
                                break;
                            }
                            args.push(self.parse_call_arg()?);
                        }
                    }
                    self.expect(TokenKind::RParen)?;
                    self.check_expr_parent(
                        span,
                        std::iter::once(&expr).chain(args.iter().map(CallArg::value)),
                    )?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                        span,
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_call_arg(&mut self) -> Result<CallArg, CheckParseError> {
        let span = self.current().span;
        if matches!(self.peek(), TokenKind::Star) {
            self.consume();
            if matches!(self.peek(), TokenKind::Star) {
                self.consume();
                return Ok(CallArg::KwStarred {
                    value: self.parse_expression()?,
                    span,
                });
            }
            return Ok(CallArg::Starred {
                value: self.parse_expression()?,
                span,
            });
        }
        if let TokenKind::Ident(name) = self.peek().clone() {
            if matches!(self.peek_n(1), Some(TokenKind::Eq)) {
                self.consume();
                self.consume();
                return Ok(CallArg::Keyword {
                    name,
                    value: self.parse_expression()?,
                    span,
                });
            }
        }
        Ok(CallArg::Positional {
            value: self.parse_expression()?,
            span,
        })
    }

    fn parse_atom(&mut self) -> Result<Expr, CheckParseError> {
        // Redundant parentheses around one atom need no recursive expression
        // frames. The delimiter preflight above still enforces their depth.
        if matches!(self.peek(), TokenKind::LParen) {
            let mut wrappers = 0usize;
            while matches!(self.peek_n(wrappers), Some(TokenKind::LParen)) {
                wrappers += 1;
            }
            if wrappers > 1
                && matches!(
                    self.peek_n(wrappers),
                    Some(
                        TokenKind::Int(_)
                            | TokenKind::Float(_)
                            | TokenKind::Str(_)
                            | TokenKind::True
                            | TokenKind::False
                            | TokenKind::None
                            | TokenKind::Ident(_)
                    )
                )
                && (0..wrappers).all(|index| {
                    matches!(self.peek_n(wrappers + 1 + index), Some(TokenKind::RParen))
                })
            {
                if wrappers + self.nesting > self.limits.max_nesting {
                    return Err(self.depth_error(
                        self.tokens[self.pos + wrappers].span,
                        "syntax nesting",
                        self.limits.max_nesting,
                    ));
                }
                self.pos += wrappers;
                let atom = self.parse_atom()?;
                self.pos += wrappers;
                return Ok(atom);
            }
        }
        let token = self.current().clone();
        let span = token.span;
        match &token.kind {
            TokenKind::Int(n) => {
                self.consume();
                Ok(Expr::Int { value: *n, span })
            }
            TokenKind::Float(x) => {
                self.consume();
                Ok(Expr::Float { value: *x, span })
            }
            TokenKind::Str(s) => {
                let s = s.clone();
                self.consume();
                Ok(Expr::Str { value: s, span })
            }
            TokenKind::FStr(_) => self.parse_fstring_atom(span),
            TokenKind::True => {
                self.consume();
                Ok(Expr::Bool { value: true, span })
            }
            TokenKind::False => {
                self.consume();
                Ok(Expr::Bool { value: false, span })
            }
            TokenKind::None => {
                self.consume();
                Ok(Expr::None_ { span })
            }
            TokenKind::Ellipsis => {
                self.consume();
                Ok(Expr::Ellipsis { span })
            }
            TokenKind::Ident(name) if name != "pass" => {
                let name = name.clone();
                self.consume();
                // Calls are handled as a postfix in `parse_primary`.
                Ok(Expr::Name { name, span })
            }
            TokenKind::LParen => {
                let span = self.current().span;
                self.consume();
                if matches!(self.peek(), TokenKind::RParen) {
                    self.consume();
                    return Ok(Expr::Tuple {
                        elements: vec![],
                        span,
                    });
                }
                let first = self.parse_expression()?;
                if !matches!(self.peek(), TokenKind::Comma) {
                    self.expect(TokenKind::RParen)?;
                    return Ok(first);
                }
                let mut elements = vec![first];
                while matches!(self.peek(), TokenKind::Comma) {
                    self.consume();
                    if matches!(self.peek(), TokenKind::RParen) {
                        break;
                    }
                    elements.push(self.parse_expression()?);
                }
                self.expect(TokenKind::RParen)?;
                self.check_expr_parent(span, &elements)?;
                Ok(Expr::Tuple { elements, span })
            }
            TokenKind::LBracket => {
                let span = self.current().span;
                self.consume();
                let mut elements = Vec::new();
                if !matches!(self.peek(), TokenKind::RBracket) {
                    let first = self.parse_expression()?;
                    if matches!(self.peek(), TokenKind::For) {
                        let clauses = self.parse_comp_clauses()?;
                        self.expect(TokenKind::RBracket)?;
                        self.check_expr_parent(
                            span,
                            std::iter::once(&first).chain(clauses.iter().flat_map(|clause| {
                                std::iter::once(&clause.iterable).chain(clause.filters.iter())
                            })),
                        )?;
                        return Ok(Expr::ListComp {
                            element: Box::new(first),
                            clauses,
                            span,
                        });
                    }
                    elements.push(first);
                    while matches!(self.peek(), TokenKind::Comma) {
                        self.consume();
                        if matches!(self.peek(), TokenKind::RBracket) {
                            break;
                        }
                        elements.push(self.parse_expression()?);
                    }
                }
                self.expect(TokenKind::RBracket)?;
                self.check_expr_parent(span, &elements)?;
                Ok(Expr::List { elements, span })
            }
            TokenKind::LBrace => {
                let span = self.current().span;
                self.consume();
                let mut entries = Vec::new();
                if !matches!(self.peek(), TokenKind::RBrace) {
                    let key = self.parse_expression()?;
                    if !matches!(self.peek(), TokenKind::Colon) {
                        return self.parse_set_tail(span, key);
                    }
                    self.consume();
                    let value = self.parse_expression()?;
                    if matches!(self.peek(), TokenKind::For) {
                        let clauses = self.parse_comp_clauses()?;
                        self.expect(TokenKind::RBrace)?;
                        self.check_expr_parent(
                            span,
                            std::iter::once(&key).chain(std::iter::once(&value)).chain(
                                clauses.iter().flat_map(|clause| {
                                    std::iter::once(&clause.iterable).chain(clause.filters.iter())
                                }),
                            ),
                        )?;
                        return Ok(Expr::DictComp {
                            key: Box::new(key),
                            value: Box::new(value),
                            clauses,
                            span,
                        });
                    }
                    entries.push((key, value));
                    while matches!(self.peek(), TokenKind::Comma) {
                        self.consume();
                        if matches!(self.peek(), TokenKind::RBrace) {
                            break;
                        }
                        let key = self.parse_expression()?;
                        self.expect(TokenKind::Colon)?;
                        let value = self.parse_expression()?;
                        entries.push((key, value));
                    }
                }
                self.expect(TokenKind::RBrace)?;
                self.check_expr_parent(span, entries.iter().flat_map(|(key, value)| [key, value]))?;
                Ok(Expr::Dict { entries, span })
            }
            _ => Err(self.err("expected expression")),
        }
    }

    /// Lower finite f-string fields to ordinary checked string addition.
    /// The binary checker requires each field expression to have type `str`.
    fn parse_fstring_atom(&mut self, span: Span) -> Result<Expr, CheckParseError> {
        let TokenKind::FStr(body) = self.consume().kind else {
            unreachable!("f-string token changed during parsing")
        };
        self.parse_fstring(&body, span)
    }

    fn parse_fstring(&self, body: &str, span: Span) -> Result<Expr, CheckParseError> {
        let mut chars = body.chars().peekable();
        let mut literal = String::new();
        let mut parts = Vec::new();
        while let Some(ch) = chars.next() {
            match ch {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    literal.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    literal.push('}');
                }
                '{' => {
                    parts.push(Expr::Str {
                        value: std::mem::take(&mut literal),
                        span,
                    });
                    let mut field = String::new();
                    let mut closed = false;
                    let mut braces = 0usize;
                    let mut quote = None;
                    let mut escaped = false;
                    for next in chars.by_ref() {
                        if let Some(delimiter) = quote {
                            field.push(next);
                            if escaped {
                                escaped = false;
                            } else if next == '\\' {
                                escaped = true;
                            } else if next == delimiter {
                                quote = None;
                            }
                            continue;
                        }
                        match next {
                            '\'' | '"' => quote = Some(next),
                            '{' => braces += 1,
                            '}' if braces > 0 => braces -= 1,
                            '}' => {
                                closed = true;
                                break;
                            }
                            _ => {}
                        }
                        field.push(next);
                    }
                    if !closed || field.trim().is_empty() {
                        return Err(CheckParseError {
                            span,
                            message: "f-string field is empty or unterminated".into(),
                        });
                    }
                    parts.push(self.parse_fstring_field(field.trim(), span)?);
                }
                '}' => {
                    return Err(CheckParseError {
                        span,
                        message: "single '}' in f-string".into(),
                    });
                }
                _ => literal.push(ch),
            }
        }
        if parts.is_empty() {
            return Ok(Expr::Str {
                value: literal,
                span,
            });
        }
        if !literal.is_empty() {
            parts.push(Expr::Str {
                value: literal,
                span,
            });
        }
        let mut parts = parts.into_iter();
        let mut result = parts.next().expect("field contributes an initial literal");
        for part in parts {
            self.check_expr_parent(span, [&result, &part])?;
            result = Expr::Binary {
                op: BinOp::Add,
                left: Box::new(result),
                right: Box::new(part),
                span,
            };
        }
        Ok(result)
    }

    fn parse_fstring_field(&self, field: &str, span: Span) -> Result<Expr, CheckParseError> {
        // A conversion is part of the f-string field, not of its Python
        // expression. Only a top-level !s, !r, or !a is admitted; != inside
        // the expression and ! inside quoted strings are left untouched.
        let mut quote = None;
        let mut escaped = false;
        let mut depth = 0usize;
        let mut conversion = None;
        let mut chars = field.char_indices().peekable();
        while let Some((offset, ch)) = chars.next() {
            if let Some(delimiter) = quote {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == delimiter {
                    quote = None;
                }
                continue;
            }
            match ch {
                '\'' | '"' => quote = Some(ch),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                '!' if depth == 0 && chars.peek().is_some_and(|(_, next)| *next != '=') => {
                    conversion = Some(offset);
                    break;
                }
                _ => {}
            }
        }
        let expression = if let Some(offset) = conversion {
            let suffix = field[offset + 1..].trim_end();
            if !matches!(suffix, "s" | "r" | "a") {
                return Err(CheckParseError {
                    span,
                    message:
                        "only !s, !r, and !a conversions are admitted for checked string fields"
                            .into(),
                });
            }
            field[..offset].trim()
        } else {
            field
        };
        let mut tokens = lex(expression).map_err(|_| CheckParseError {
            span,
            message: "f-string field must be a checked expression without a conversion or format specification".into(),
        })?;
        for token in &mut tokens {
            token.span = span;
            token.end_offset = span.offset;
        }
        let mut parser = Parser::new(tokens, self.limits);
        let expr = parser.parse_expression().map_err(|_| CheckParseError {
            span,
            message: "f-string field must be a checked expression without a conversion or format specification".into(),
        })?;
        if !matches!(parser.peek(), TokenKind::Newline | TokenKind::Eof) {
            return Err(CheckParseError {
                span,
                message:
                    "f-string conversions and format specifications are outside the checked subset"
                        .into(),
            });
        }
        Ok(expr)
    }

    fn parse_set_tail(&mut self, span: Span, first: Expr) -> Result<Expr, CheckParseError> {
        if matches!(self.peek(), TokenKind::For) {
            let clauses = self.parse_comp_clauses()?;
            self.expect(TokenKind::RBrace)?;
            self.check_expr_parent(
                span,
                std::iter::once(&first).chain(clauses.iter().flat_map(|clause| {
                    std::iter::once(&clause.iterable).chain(clause.filters.iter())
                })),
            )?;
            return Ok(Expr::SetComp {
                element: Box::new(first),
                clauses,
                span,
            });
        }
        let mut elements = vec![first];
        while matches!(self.peek(), TokenKind::Comma) {
            self.consume();
            if matches!(self.peek(), TokenKind::RBrace) {
                break;
            }
            elements.push(self.parse_expression()?);
        }
        self.expect(TokenKind::RBrace)?;
        self.check_expr_parent(span, &elements)?;
        Ok(Expr::Set { elements, span })
    }

    fn parse_comp_clauses(&mut self) -> Result<Vec<CompClause>, CheckParseError> {
        let mut clauses = Vec::new();
        while matches!(self.peek(), TokenKind::For) {
            let span = self.consume().span;
            let target = self.parse_loop_target()?;
            self.expect(TokenKind::In)?;
            let iterable = self.parse_or()?;
            let mut filters = Vec::new();
            while matches!(self.peek(), TokenKind::If) {
                self.consume();
                filters.push(self.parse_or()?);
            }
            clauses.push(CompClause {
                target,
                iterable,
                filters,
                span,
            });
        }
        Ok(clauses)
    }
}

fn is_aug_assign_op(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::PlusEq
            | TokenKind::MinusEq
            | TokenKind::StarEq
            | TokenKind::SlashEq
            | TokenKind::PipeEq
            | TokenKind::AmpEq
            | TokenKind::CaretEq
    )
}

fn cmp_op(kind: &TokenKind) -> Option<CmpOp> {
    Some(match kind {
        TokenKind::EqEq => CmpOp::Eq,
        TokenKind::NotEq => CmpOp::NotEq,
        TokenKind::Lt => CmpOp::Lt,
        TokenKind::LtEq => CmpOp::LtEq,
        TokenKind::Gt => CmpOp::Gt,
        TokenKind::GtEq => CmpOp::GtEq,
        TokenKind::In => CmpOp::In,
        _ => return None,
    })
}

#[cfg(test)]
mod depth_tests {
    use super::*;

    #[test]
    fn nesting_limits_have_exact_boundaries_and_restore_on_errors() {
        let limits = ParseLimits {
            max_nesting: 4,
            max_ast_depth: 32,
        };
        for parentheses in [2, 3] {
            let source = format!("{}1{}", "(".repeat(parentheses), ")".repeat(parentheses));
            assert!(parse_checked_with_limits(&source, limits).is_ok());
        }
        let error = parse_checked_with_limits("((((1))))", limits).unwrap_err();
        assert_eq!(
            error.message,
            "parser depth limit exceeded: syntax nesting exceeds 4"
        );
        assert_eq!(error.span, Span::new(1, 5, 4));
        // Check restoration on the same parser, for ordinary syntax failures
        // as well as limit failures. A new parse must not inherit a budget.
        for source in ["((((1))))", "(((1 + )))"] {
            let mut parser = Parser::new(lex(source).unwrap(), limits);
            assert!(parser.parse_module().is_err());
            assert_eq!(parser.nesting, 0);
            parser.tokens = lex("1 + 2").unwrap();
            parser.pos = 0;
            assert!(parser.parse_module().is_ok());
            assert_eq!(parser.nesting, 0);
        }
    }

    #[test]
    fn ast_limits_cover_every_compound_expression_and_type_form() {
        let limits = ParseLimits {
            max_nesting: 16,
            max_ast_depth: 4,
        };
        let forms: &[(&str, &dyn Fn(usize) -> String)] = &[
            ("addition", &|n| vec!["1"; n].join(" + ")),
            ("multiplication", &|n| vec!["1"; n].join(" * ")),
            ("pipe", &|n| vec!["1"; n].join(" | ")),
            ("and", &|n| vec!["True"; n].join(" and ")),
            ("or", &|n| vec!["True"; n].join(" or ")),
            ("attribute", &|n| format!("x{}", ".value".repeat(n - 1))),
            ("call", &|n| format!("f{}", "()".repeat(n - 1))),
            ("call argument", &|n| {
                format!("{}1{}", "f(".repeat(n - 1), ")".repeat(n - 1))
            }),
            ("subscript", &|n| format!("x{}", "[0]".repeat(n - 1))),
            ("subscript index", &|n| {
                format!("{}0{}", "x[".repeat(n - 1), "]".repeat(n - 1))
            }),
            ("negation", &|n| format!("{}1", "-".repeat(n - 1))),
            ("not", &|n| format!("{}True", "not ".repeat(n - 1))),
            ("list", &|n| {
                format!("{}1{}", "[".repeat(n - 1), "]".repeat(n - 1))
            }),
            ("tuple", &|n| {
                format!("{}1{}", "(".repeat(n - 1), ",)".repeat(n - 1))
            }),
            ("dict value", &|n| {
                format!("{}1{}", "{'key': ".repeat(n - 1), "}".repeat(n - 1))
            }),
            ("dict key", &|n| {
                format!("{}1{}", "{".repeat(n - 1), ": 1}".repeat(n - 1))
            }),
            ("conditional", &|n| {
                format!("{}1", "1 if True else ".repeat(n - 1))
            }),
            ("lambda body", &|n| format!("{}1", "lambda: ".repeat(n - 1))),
            ("lambda default", &|n| {
                format!("{}1{}", "lambda x=(".repeat(n - 1), "): 1".repeat(n - 1))
            }),
            ("type union", &|n| {
                format!("x: {}", vec!["int"; n].join(" | "))
            }),
            ("type subscript", &|n| {
                format!("x: {}int{}", "list[".repeat(n - 1), "]".repeat(n - 1))
            }),
            ("type parameters", &|n| {
                format!("x: {}int{}", "[".repeat(n - 1), "]".repeat(n - 1))
            }),
        ];
        for (name, source) in forms {
            for depth in [3, 4] {
                let result = parse_checked_with_limits(&source(depth), limits);
                assert!(result.is_ok(), "{name} at depth {depth}: {result:?}");
            }
            let error = parse_checked_with_limits(&source(5), limits).unwrap_err();
            assert!(
                error.message.contains("AST depth exceeds 4"),
                "{name}: {error}"
            );
        }
        // A comparison or container around an already full-depth chain must
        // count the existing chain, rather than only its own parser recursion.
        for source in [
            "1 + 2 + 3 + 4 == 0",
            "[1 + 2 + 3 + 4]",
            "f(value=1 + 2 + 3 + 4)",
        ] {
            let error = parse_checked_with_limits(source, limits).unwrap_err();
            assert!(
                error.message.contains("expression AST depth exceeds 4"),
                "{source}: {error}"
            );
        }
    }
}
