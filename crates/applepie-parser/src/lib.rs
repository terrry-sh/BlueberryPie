//! Hand-rolled recursive-descent parser for ApplePie (P2, extended in M2).
//!
//! Consumes the lexer's flat token stream (NEWLINE/INDENT/DEDENT already
//! resolved) and produces the AST from DESIGN_DOC.md. Also owns the
//! `for ... in range(...)` lowering pass.
//!
//! Precedence (Python semantics, loosest to tightest): conditional
//! expression `a if c else b` < `or` < `and` < `not` < comparison < `+`/`-`
//! < `*`/`/` < unary `-` < primary. M2 made `and`/`or` source-level
//! operators (`Expr::BoolOp`) and added `Expr::IfExp`; chained comparisons
//! stay rejected with a dedicated error.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::fmt;

use applepie_ast::{AssignTarget, BinOp, BoolOpKind, CmpOp, Expr, Module, Stmt, UnaryOp};
use applepie_token::{Span, Token, TokenKind};

/// Errors produced by the parser stage, each carrying a source span.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub span: Span,
    pub kind: ParseErrorKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseErrorKind {
    UnexpectedToken {
        expected: String,
        found: TokenKind,
    },
    UnexpectedEof {
        expected: String,
    },
    ReturnOutsideFunction,
    /// `nonlocal` is a parse-time error at module level (mirroring Python's
    /// "nonlocal declaration not allowed at module level").
    NonlocalAtModuleLevel,
    ChainedComparison,
    BadRangeArguments,
    /// A tuple target (`for a, b in ...`) with `range(...)`, which yields
    /// single values — Python would raise at runtime; we reject it at parse.
    TupleRangeTarget,
    /// A subscript target inside a tuple target (`a, b[0] = ...`) — deferred;
    /// requires ROT-style stack manipulation.
    SubscriptInTupleTarget,
}

impl fmt::Display for ParseErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseErrorKind::UnexpectedToken { expected, found } => {
                write!(f, "expected {expected}, found {found}")
            }
            ParseErrorKind::UnexpectedEof { expected } => {
                write!(f, "unexpected end of file, expected {expected}")
            }
            ParseErrorKind::ReturnOutsideFunction => {
                write!(f, "'return' outside function")
            }
            ParseErrorKind::NonlocalAtModuleLevel => {
                write!(f, "'nonlocal' declaration not allowed at module level")
            }
            ParseErrorKind::ChainedComparison => {
                write!(f, "chained comparisons are not supported in M1")
            }
            ParseErrorKind::BadRangeArguments => {
                write!(f, "range() expects 1 to 3 arguments")
            }
            ParseErrorKind::TupleRangeTarget => {
                write!(f, "a tuple target requires a general iterable, not range()")
            }
            ParseErrorKind::SubscriptInTupleTarget => {
                write!(
                    f,
                    "subscript targets inside a tuple target are not supported"
                )
            }
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.span.line, self.span.col, self.kind)
    }
}

impl std::error::Error for ParseError {}

/// Parse a token stream into a `Module`.
pub fn parse(tokens: Vec<Token>) -> Result<Module, ParseError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        func_depth: 0,
    };

    let mut stmts = Vec::new();
    while !matches!(parser.peek(), TokenKind::Eof) {
        if matches!(parser.peek(), TokenKind::Newline | TokenKind::Dedent(_)) {
            parser.consume();
            continue;
        }
        stmts.push(parser.parse_statement()?);
    }
    Ok(Module { stmts })
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    func_depth: usize,
}

impl Parser {
    // -- token helpers ------------------------------------------------------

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
        self.pos += 1;
        token
    }

    fn expect(&mut self, kind: TokenKind) -> Result<Token, ParseError> {
        if self.peek() == &kind {
            Ok(self.consume())
        } else {
            Err(self.err(&format!("{kind}"), false))
        }
    }

    fn expect_ident(&mut self) -> Result<String, ParseError> {
        match self.peek() {
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.consume();
                Ok(name)
            }
            _ => Err(self.err("identifier", false)),
        }
    }

    fn expect_indent(&mut self) -> Result<(), ParseError> {
        match self.peek() {
            TokenKind::Indent(_) => {
                self.consume();
                Ok(())
            }
            _ => Err(self.err("indented block", false)),
        }
    }

    fn expect_dedent(&mut self) -> Result<(), ParseError> {
        match self.peek() {
            TokenKind::Dedent(_) => {
                self.consume();
                Ok(())
            }
            _ => Err(self.err("dedent", false)),
        }
    }

    fn err(&self, expected: &str, eof: bool) -> ParseError {
        let kind = if eof || matches!(self.peek(), TokenKind::Eof) {
            ParseErrorKind::UnexpectedEof {
                expected: expected.to_string(),
            }
        } else {
            ParseErrorKind::UnexpectedToken {
                expected: expected.to_string(),
                found: self.peek().clone(),
            }
        };
        ParseError {
            span: self.current().span,
            kind,
        }
    }

    // -- statements ----------------------------------------------------------

    fn parse_statement(&mut self) -> Result<Stmt, ParseError> {
        match self.peek() {
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Def => self.parse_def(),
            _ => {
                let stmt = self.parse_simple_stmt()?;
                self.expect_line_end()?;
                Ok(stmt)
            }
        }
    }

    fn parse_simple_stmt(&mut self) -> Result<Stmt, ParseError> {
        match self.peek() {
            TokenKind::Return => self.parse_return(),
            TokenKind::Nonlocal => self.parse_nonlocal(),
            TokenKind::Global => self.parse_global(),
            TokenKind::Ident(_)
                if matches!(self.peek_n(1), Some(TokenKind::Eq))
                    || matches!(self.peek_n(1), Some(TokenKind::LBracket))
                    || matches!(self.peek_n(1), Some(TokenKind::Comma)) =>
            {
                self.parse_assign()
            }
            TokenKind::Ident(_) if matches!(self.peek_n(1), Some(TokenKind::Colon)) => {
                self.parse_annotated_assign()
            }
            TokenKind::LParen if self.paren_is_assign_target() => self.parse_assign(),
            _ => self.parse_expr_stmt(),
        }
    }

    /// Lookahead: does `(` at the current position start an assignment target
    /// (a parenthesized target group or a tuple target) rather than a
    /// parenthesized expression? Scans to the matching close paren, allows
    /// trailing subscript chains and further comma-separated targets, and
    /// returns true when a `=` follows.
    fn paren_is_assign_target(&self) -> bool {
        let mut depth: i32 = 0;
        let mut i = 0;
        loop {
            match self.tokens.get(self.pos + i).map(|t| &t.kind) {
                Some(TokenKind::LParen) | Some(TokenKind::LBracket) | Some(TokenKind::LBrace) => {
                    depth += 1;
                }
                Some(TokenKind::RParen) | Some(TokenKind::RBracket) | Some(TokenKind::RBrace) => {
                    depth -= 1;
                    if depth == 0 {
                        // Allow trailing subscript chains after the close paren.
                        let mut j = i + 1;
                        while matches!(
                            self.tokens.get(self.pos + j).map(|t| &t.kind),
                            Some(TokenKind::LBracket)
                        ) {
                            j += 1;
                        }
                        return matches!(
                            self.tokens.get(self.pos + j).map(|t| &t.kind),
                            Some(TokenKind::Eq) | Some(TokenKind::Comma)
                        );
                    }
                }
                Some(TokenKind::Newline) | Some(TokenKind::Dedent(_)) | Some(TokenKind::Eof) => {
                    return false;
                }
                Some(_) => {}
                None => return false,
            }
            i += 1;
        }
    }

    /// `nonlocal x, y` — one or more comma-separated names. Only legal inside
    /// a function body (module level is Python's syntax error).
    fn parse_nonlocal(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.consume();
        if self.func_depth == 0 {
            return Err(ParseError {
                span,
                kind: ParseErrorKind::NonlocalAtModuleLevel,
            });
        }
        let names = self.parse_decl_names()?;
        Ok(Stmt::Nonlocal { names, span })
    }

    /// `global x, y` — one or more comma-separated names. Legal anywhere; at
    /// module level it is a no-op (mirroring Python).
    fn parse_global(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.consume();
        let names = self.parse_decl_names()?;
        Ok(Stmt::Global { names, span })
    }

    fn parse_decl_names(&mut self) -> Result<Vec<String>, ParseError> {
        let mut names = vec![self.expect_ident()?];
        while matches!(self.peek(), TokenKind::Comma) {
            self.consume();
            names.push(self.expect_ident()?);
        }
        Ok(names)
    }

    fn expect_line_end(&mut self) -> Result<(), ParseError> {
        match self.peek() {
            TokenKind::Newline => {
                self.consume();
                Ok(())
            }
            TokenKind::Dedent(_) | TokenKind::Eof => Ok(()),
            _ => Err(self.err("end of line", false)),
        }
    }

    fn parse_assign(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        let target = self.parse_assign_target()?;
        self.expect(TokenKind::Eq)?;
        let value = self.parse_expression_list()?;
        Ok(Stmt::Assign {
            target,
            value,
            span,
        })
    }

    /// The runtime erases an annotation after the checked frontend has
    /// validated it. Keep the initializer as an ordinary assignment.
    fn parse_annotated_assign(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        let name = self.expect_ident()?;
        self.expect(TokenKind::Colon)?;
        self.skip_annotation_until(&[TokenKind::Eq])?;
        self.expect(TokenKind::Eq)?;
        let value = self.parse_expression_list()?;
        Ok(Stmt::Assign {
            target: AssignTarget::Name(name),
            value,
            span,
        })
    }

    /// An lvalue: a plain name, a subscript chain (`a[i]`, `m[0][1]`), a
    /// parenthesized group, or a comma-separated tuple target (`a, b = ...`).
    fn parse_assign_target(&mut self) -> Result<AssignTarget, ParseError> {
        let span = self.current().span;
        let mut items = vec![self.parse_single_target()?];
        while matches!(self.peek(), TokenKind::Comma) {
            self.consume();
            if self.at_target_end() {
                break;
            }
            items.push(self.parse_single_target()?);
        }
        if items.len() == 1 {
            Ok(items.pop().unwrap())
        } else {
            if items
                .iter()
                .any(|t| matches!(t, AssignTarget::Subscript { .. }))
            {
                return Err(ParseError {
                    span,
                    kind: ParseErrorKind::SubscriptInTupleTarget,
                });
            }
            Ok(AssignTarget::Tuple { items, span })
        }
    }

    /// A single target item: a name, a subscript chain, or a parenthesized
    /// (possibly nested) target group.
    fn parse_single_target(&mut self) -> Result<AssignTarget, ParseError> {
        if matches!(self.peek(), TokenKind::LParen) {
            self.consume();
            let inner = self.parse_assign_target()?;
            self.expect(TokenKind::RParen)?;
            return Ok(inner);
        }
        let (name, name_span) = match self.peek() {
            TokenKind::Ident(name) => (name.clone(), self.current().span),
            _ => return Err(self.err("identifier", false)),
        };
        self.consume();
        let mut obj = Expr::Name {
            name,
            span: name_span,
        };
        while matches!(self.peek(), TokenKind::LBracket) {
            let span = self.current().span;
            self.consume();
            let index = self.parse_expression()?;
            self.expect(TokenKind::RBracket)?;
            obj = Expr::Subscript {
                obj: Box::new(obj),
                index: Box::new(index),
                span,
            };
        }
        match obj {
            Expr::Name { name, .. } => Ok(AssignTarget::Name(name)),
            Expr::Subscript { obj, index, span } => {
                Ok(AssignTarget::Subscript { obj, index, span })
            }
            _ => unreachable!("assignment target is a name or a subscript chain"),
        }
    }

    /// End of a target list: the token after the final target. Stops gathering
    /// comma-separated targets at the end of the line/block or at `=`.
    fn at_target_end(&self) -> bool {
        matches!(
            self.peek(),
            TokenKind::Newline
                | TokenKind::Dedent(_)
                | TokenKind::Eof
                | TokenKind::Eq
                | TokenKind::Colon
        )
    }

    fn parse_expr_stmt(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        let expr = self.parse_expression()?;
        Ok(Stmt::ExprStmt { expr, span })
    }

    fn parse_return(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.consume();
        if self.func_depth == 0 {
            return Err(ParseError {
                span,
                kind: ParseErrorKind::ReturnOutsideFunction,
            });
        }
        let value = match self.peek() {
            TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof => None,
            _ => Some(self.parse_expression_list()?),
        };
        Ok(Stmt::Return { value, span })
    }

    fn parse_if(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.expect(TokenKind::If)?;
        let cond = self.parse_expression()?;
        self.expect(TokenKind::Colon)?;
        let then_body = self.parse_suite()?;

        let mut elifs = Vec::new();
        while matches!(self.peek(), TokenKind::Elif) {
            self.consume();
            let cond = self.parse_expression()?;
            self.expect(TokenKind::Colon)?;
            let body = self.parse_suite()?;
            elifs.push((cond, body));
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

    fn parse_while(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.expect(TokenKind::While)?;
        let cond = self.parse_expression()?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;
        Ok(Stmt::While { cond, body, span })
    }

    fn parse_for(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.expect(TokenKind::For)?;
        let target = self.parse_assign_target()?;
        self.expect(TokenKind::In)?;
        if matches!(self.peek(), TokenKind::Range) {
            self.parse_range_for(target, span)
        } else {
            let iterable = self.parse_expression_list()?;
            self.expect(TokenKind::Colon)?;
            let body = self.parse_suite()?;
            Ok(Stmt::ForIn {
                target,
                iterable,
                body,
                span,
            })
        }
    }

    /// `for name in range(...)` — the parser-validated range form.
    fn parse_range_for(&mut self, target: AssignTarget, span: Span) -> Result<Stmt, ParseError> {
        // The range form yields single values; a tuple target is rejected at
        // parse time (Python raises at runtime).
        let AssignTarget::Name(target) = target else {
            return Err(ParseError {
                span,
                kind: ParseErrorKind::TupleRangeTarget,
            });
        };
        self.expect(TokenKind::Range)?;
        self.expect(TokenKind::LParen)?;

        let mut args = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            args.push(self.parse_expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::RParen) {
                    break;
                }
                args.push(self.parse_expression()?);
            }
        }
        self.expect(TokenKind::RParen)?;
        self.expect(TokenKind::Colon)?;
        let body = self.parse_suite()?;

        match args.as_slice() {
            [stop] => Ok(Stmt::For {
                target: AssignTarget::Name(target),
                start: Expr::Int(0),
                stop: stop.clone(),
                step: None,
                body,
                span,
            }),
            [start, stop] => Ok(Stmt::For {
                target: AssignTarget::Name(target),
                start: start.clone(),
                stop: stop.clone(),
                step: None,
                body,
                span,
            }),
            [start, stop, step] => Ok(Stmt::For {
                target: AssignTarget::Name(target),
                start: start.clone(),
                stop: stop.clone(),
                step: Some(step.clone()),
                body,
                span,
            }),
            _ => Err(ParseError {
                span,
                kind: ParseErrorKind::BadRangeArguments,
            }),
        }
    }

    fn parse_def(&mut self) -> Result<Stmt, ParseError> {
        let span = self.current().span;
        self.expect(TokenKind::Def)?;
        let name = self.expect_ident()?;
        self.expect(TokenKind::LParen)?;

        let mut params = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            params.push(self.parse_typed_param()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::RParen) {
                    break;
                }
                params.push(self.parse_typed_param()?);
            }
        }
        self.expect(TokenKind::RParen)?;
        if matches!(self.peek(), TokenKind::Arrow) {
            self.consume();
            self.skip_annotation_until(&[TokenKind::Colon])?;
        }
        self.expect(TokenKind::Colon)?;

        self.func_depth += 1;
        let body = self.parse_suite();
        self.func_depth -= 1;
        let body = body?;

        Ok(Stmt::FunctionDef {
            name,
            params,
            body,
            span,
        })
    }

    /// A parameter is an identifier plus the span of its declaration (the
    /// analyser's `E1002` duplicate-parameter primary span).
    fn parse_param(&mut self) -> Result<(String, Span), ParseError> {
        let span = self.current().span;
        let name = self.expect_ident()?;
        Ok((name, span))
    }

    fn parse_typed_param(&mut self) -> Result<(String, Span), ParseError> {
        let param = self.parse_param()?;
        if matches!(self.peek(), TokenKind::Colon) {
            self.consume();
            self.skip_annotation_until(&[TokenKind::Comma, TokenKind::RParen, TokenKind::Eq])?;
        }
        Ok(param)
    }

    /// Consume one balanced annotation without interpreting its type. The
    /// checked run path validates its meaning before this runtime parser runs.
    fn skip_annotation_until(&mut self, stops: &[TokenKind]) -> Result<(), ParseError> {
        let start = self.pos;
        let mut brackets = 0usize;
        let mut parens = 0usize;
        loop {
            let token = self.peek();
            if brackets == 0 && parens == 0 && stops.contains(token) {
                if self.pos == start {
                    return Err(self.err("type annotation", false));
                }
                return Ok(());
            }
            match token {
                TokenKind::LBracket => brackets += 1,
                TokenKind::RBracket if brackets > 0 => brackets -= 1,
                TokenKind::LParen => parens += 1,
                TokenKind::RParen if parens > 0 => parens -= 1,
                TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof => {
                    return Err(self.err("end of type annotation", false));
                }
                TokenKind::RBracket | TokenKind::RParen => {
                    return Err(self.err("balanced type annotation", false));
                }
                _ => {}
            }
            self.consume();
        }
    }

    /// A suite is either a same-line simple statement (`if x: y = 1`) or a
    /// NEWLINE INDENT statement+ DEDENT block.
    fn parse_suite(&mut self) -> Result<Vec<Stmt>, ParseError> {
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
                    return Err(self.err("dedent", true));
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

    // -- expressions ---------------------------------------------------------

    /// `expression := lambdef | or_test ('if' or_test 'else' expression)?`.
    /// Lambda is the loosest-binding expression: its body runs to the end of
    /// the expression (which may itself be a conditional or another lambda).
    fn parse_expression(&mut self) -> Result<Expr, ParseError> {
        if matches!(self.peek(), TokenKind::Lambda) {
            return self.parse_lambda();
        }
        let then = self.parse_or()?;
        if matches!(self.peek(), TokenKind::If) {
            let span = self.current().span;
            self.consume();
            let cond = self.parse_or()?;
            self.expect(TokenKind::Else)?;
            let else_ = self.parse_expression()?;
            return Ok(Expr::IfExp {
                cond: Box::new(cond),
                then: Box::new(then),
                else_: Box::new(else_),
                span,
            });
        }
        Ok(then)
    }

    /// One or more comma-separated expressions. A single expression with no
    /// comma is returned as-is; two or more (or a trailing comma) become an
    /// `Expr::Tuple`. Used for assignment RHS, `return`, and `for-in`
    /// iterables so `a, b = 1, 2` and `return 1, 2` build tuples.
    fn parse_expression_list(&mut self) -> Result<Expr, ParseError> {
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
                TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof | TokenKind::Colon
            ) {
                break;
            }
            elements.push(self.parse_expression()?);
        }
        Ok(Expr::Tuple { elements, span })
    }

    /// `lambda [params]: expression`. Parameters use the same rules as `def`
    /// (identifier plus declaration span, for `E1002`).
    fn parse_lambda(&mut self) -> Result<Expr, ParseError> {
        let span = self.current().span;
        self.expect(TokenKind::Lambda)?;
        let mut params = Vec::new();
        if !matches!(self.peek(), TokenKind::Colon) {
            params.push(self.parse_param()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::Colon) {
                    break;
                }
                params.push(self.parse_param()?);
            }
        }
        self.expect(TokenKind::Colon)?;
        let body = self.parse_expression()?;
        Ok(Expr::Lambda {
            params,
            body: Box::new(body),
            span,
        })
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), TokenKind::Or) {
            let span = self.current().span;
            self.consume();
            let right = self.parse_and()?;
            left = Expr::BoolOp {
                op: BoolOpKind::Or,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_not()?;
        while matches!(self.peek(), TokenKind::And) {
            let span = self.current().span;
            self.consume();
            let right = self.parse_not()?;
            left = Expr::BoolOp {
                op: BoolOpKind::And,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    /// `not` binds looser than comparison (Python semantics).
    fn parse_not(&mut self) -> Result<Expr, ParseError> {
        if matches!(self.peek(), TokenKind::Not) {
            let span = self.current().span;
            self.consume();
            let operand = self.parse_not()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(operand),
                span,
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let left = self.parse_term()?;
        let Some(op) = self.parse_cmp_op() else {
            return Ok(left);
        };
        let span = self.current().span;
        let right = self.parse_term()?;
        if self.parse_cmp_op().is_some() {
            return Err(ParseError {
                span,
                kind: ParseErrorKind::ChainedComparison,
            });
        }
        Ok(Expr::Compare {
            op,
            left: Box::new(left),
            right: Box::new(right),
            span,
        })
    }

    /// A comparison operator at the current token, consuming it. Handles the
    /// two-token `not in` form. Returns `None` when no comparison operator is
    /// present (without consuming anything).
    fn parse_cmp_op(&mut self) -> Option<CmpOp> {
        // `not in` is a single comparison operator (`x not in y`).
        if matches!(self.peek(), TokenKind::Not) && matches!(self.peek_n(1), Some(TokenKind::In)) {
            self.consume(); // `not`
            self.consume(); // `in`
            return Some(CmpOp::NotIn);
        }
        let op = cmp_op(self.peek())?;
        self.consume();
        Some(op)
    }

    fn parse_term(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.parse_factor()?;
        while matches!(self.peek(), TokenKind::Plus | TokenKind::Minus) {
            let span = self.current().span;
            let op = match self.consume().kind {
                TokenKind::Plus => BinOp::Add,
                _ => BinOp::Sub,
            };
            let right = self.parse_factor()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_factor(&mut self) -> Result<Expr, ParseError> {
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                span,
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if matches!(self.peek(), TokenKind::Minus) {
            let span = self.current().span;
            self.consume();
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
                span,
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_atom()?;
        while matches!(self.peek(), TokenKind::LBracket) {
            let span = self.current().span;
            self.consume();
            let index = self.parse_expression()?;
            self.expect(TokenKind::RBracket)?;
            expr = Expr::Subscript {
                obj: Box::new(expr),
                index: Box::new(index),
                span,
            };
        }
        Ok(expr)
    }

    fn parse_atom(&mut self) -> Result<Expr, ParseError> {
        let token = self.current().clone();
        match &token.kind {
            TokenKind::Int(n) => {
                self.consume();
                Ok(Expr::Int(*n))
            }
            TokenKind::Float(x) => {
                self.consume();
                Ok(Expr::Float(*x))
            }
            TokenKind::Str(s) => {
                let s = s.clone();
                self.consume();
                Ok(Expr::Str(s))
            }
            TokenKind::True => {
                self.consume();
                Ok(Expr::Bool(true))
            }
            TokenKind::False => {
                self.consume();
                Ok(Expr::Bool(false))
            }
            TokenKind::None => {
                self.consume();
                Ok(Expr::None_)
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.consume();
                if matches!(self.peek(), TokenKind::LParen) {
                    self.parse_call(name, token.span)
                } else {
                    Ok(Expr::Name {
                        name,
                        span: token.span,
                    })
                }
            }
            TokenKind::LParen => {
                let span = self.current().span;
                self.consume();
                // `()` — empty tuple.
                if matches!(self.peek(), TokenKind::RParen) {
                    self.consume();
                    return Ok(Expr::Tuple {
                        elements: vec![],
                        span,
                    });
                }
                let first = self.parse_expression()?;
                // `(x)` — parenthesized single expression, not a tuple.
                if !matches!(self.peek(), TokenKind::Comma) {
                    self.expect(TokenKind::RParen)?;
                    return Ok(first);
                }
                // `(x,)`, `(x, y)`, ... — tuple literal (trailing comma ok).
                let mut elements = vec![first];
                while matches!(self.peek(), TokenKind::Comma) {
                    self.consume();
                    if matches!(self.peek(), TokenKind::RParen) {
                        break;
                    }
                    elements.push(self.parse_expression()?);
                }
                self.expect(TokenKind::RParen)?;
                Ok(Expr::Tuple { elements, span })
            }
            TokenKind::LBracket => self.parse_list_literal(),
            TokenKind::LBrace => self.parse_dict_literal(),
            _ => Err(self.err("expression", false)),
        }
    }

    /// `[e1, e2, ...]` — possibly empty; a trailing comma is allowed.
    fn parse_list_literal(&mut self) -> Result<Expr, ParseError> {
        let span = self.current().span;
        self.consume(); // `[`
        let mut elements = Vec::new();
        if !matches!(self.peek(), TokenKind::RBracket) {
            elements.push(self.parse_expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::RBracket) {
                    break;
                }
                elements.push(self.parse_expression()?);
            }
        }
        self.expect(TokenKind::RBracket)?;
        Ok(Expr::List { elements, span })
    }

    /// `{k1: v1, k2: v2, ...}` — arbitrary key expressions; a trailing comma
    /// is allowed.
    fn parse_dict_literal(&mut self) -> Result<Expr, ParseError> {
        let span = self.current().span;
        self.consume(); // `{`
        let mut entries = Vec::new();
        if !matches!(self.peek(), TokenKind::RBrace) {
            let key = self.parse_expression()?;
            self.expect(TokenKind::Colon)?;
            let value = self.parse_expression()?;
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
        Ok(Expr::Dict { entries, span })
    }

    fn parse_call(&mut self, name: String, span: Span) -> Result<Expr, ParseError> {
        self.expect(TokenKind::LParen)?;
        let mut args = Vec::new();
        if !matches!(self.peek(), TokenKind::RParen) {
            args.push(self.parse_expression()?);
            while matches!(self.peek(), TokenKind::Comma) {
                self.consume();
                if matches!(self.peek(), TokenKind::RParen) {
                    break;
                }
                args.push(self.parse_expression()?);
            }
        }
        self.expect(TokenKind::RParen)?;
        Ok(Expr::Call { name, args, span })
    }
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

// -- `for ... in range(...)` lowering -----------------------------------------

/// Rewrite every `Stmt::For` into a `While` loop with fresh temporaries so the
/// range bounds are evaluated exactly once (see DESIGN_DOC.md, "AST").
pub fn lower_for_loops(module: Module) -> Module {
    lower_for_loops_with_helpers(module, "len", "keys")
}

/// Lower checked loops using unshadowable helper names. The checked CLI
/// registers these globals before analysis and the VM seeds their values.
pub fn lower_checked_for_loops(module: Module) -> Module {
    lower_for_loops_with_helpers(
        module,
        applepie_ast::INTRINSIC_LEN,
        applepie_ast::INTRINSIC_KEYS,
    )
}

fn lower_for_loops_with_helpers(module: Module, len_name: &str, keys_name: &str) -> Module {
    let mut names = HashSet::new();
    collect_stmt_names(&module.stmts, &mut names);
    Module {
        stmts: lower_stmts(module.stmts, &mut names, len_name, keys_name),
    }
}

fn lower_stmts(
    stmts: Vec<Stmt>,
    names: &mut HashSet<String>,
    len_name: &str,
    keys_name: &str,
) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(stmts.len());
    for stmt in stmts {
        match stmt {
            Stmt::For {
                target,
                start,
                stop,
                step,
                body,
                span,
            } => {
                let body = lower_stmts(body, names, len_name, keys_name);
                let t0 = fresh_name(names);
                let t1 = fresh_name(names);
                let t2 = fresh_name(names);
                // The range form always has a plain name target (the parser
                // rejects tuple targets with `range`).
                let AssignTarget::Name(target) = target else {
                    unreachable!("range-for target is a plain name");
                };

                out.push(Stmt::Assign {
                    target: AssignTarget::Name(t0.clone()),
                    value: start,
                    span,
                });
                out.push(Stmt::Assign {
                    target: AssignTarget::Name(t1.clone()),
                    value: stop,
                    span,
                });
                out.push(Stmt::Assign {
                    target: AssignTarget::Name(t2.clone()),
                    value: step.unwrap_or(Expr::Int(1)),
                    span,
                });
                out.push(Stmt::Assign {
                    target: AssignTarget::Name(target.clone()),
                    value: Expr::Name { name: t0, span },
                    span,
                });

                let mut body = body;
                body.push(Stmt::Assign {
                    target: AssignTarget::Name(target.clone()),
                    value: Expr::Binary {
                        op: BinOp::Add,
                        left: Box::new(Expr::Name {
                            name: target.clone(),
                            span,
                        }),
                        right: Box::new(Expr::Name {
                            name: t2.clone(),
                            span,
                        }),
                        span,
                    },
                    span,
                });

                // `(step >= 0 and i < stop) or (step < 0 and i > stop)`
                let step_non_negative = Expr::Compare {
                    op: CmpOp::GtEq,
                    left: Box::new(Expr::Name {
                        name: t2.clone(),
                        span,
                    }),
                    right: Box::new(Expr::Int(0)),
                    span,
                };
                let ascending = Expr::Compare {
                    op: CmpOp::Lt,
                    left: Box::new(Expr::Name {
                        name: target.clone(),
                        span,
                    }),
                    right: Box::new(Expr::Name {
                        name: t1.clone(),
                        span,
                    }),
                    span,
                };
                let step_negative = Expr::Compare {
                    op: CmpOp::Lt,
                    left: Box::new(Expr::Name {
                        name: t2.clone(),
                        span,
                    }),
                    right: Box::new(Expr::Int(0)),
                    span,
                };
                let descending = Expr::Compare {
                    op: CmpOp::Gt,
                    left: Box::new(Expr::Name {
                        name: target.clone(),
                        span,
                    }),
                    right: Box::new(Expr::Name {
                        name: t1.clone(),
                        span,
                    }),
                    span,
                };

                out.push(Stmt::While {
                    cond: Expr::BoolOp {
                        op: BoolOpKind::Or,
                        left: Box::new(Expr::BoolOp {
                            op: BoolOpKind::And,
                            left: Box::new(step_non_negative),
                            right: Box::new(ascending),
                            span,
                        }),
                        right: Box::new(Expr::BoolOp {
                            op: BoolOpKind::And,
                            left: Box::new(step_negative),
                            right: Box::new(descending),
                            span,
                        }),
                        span,
                    },
                    body,
                    span,
                });
            }
            Stmt::ForIn {
                target,
                iterable,
                body,
                span,
            } => {
                let body = lower_stmts(body, names, len_name, keys_name);
                let t_iter = fresh_name(names);
                let t_idx = fresh_name(names);

                // `for target in <iterable>:` lowers to:
                //   _t_iter = keys(<iterable>)
                //   _t_idx = 0
                //   while _t_idx < len(_t_iter):
                //       target = _t_iter[_t_idx]
                //       <body>
                //       _t_idx = _t_idx + 1
                out.push(Stmt::Assign {
                    target: AssignTarget::Name(t_iter.clone()),
                    value: Expr::Call {
                        name: keys_name.to_string(),
                        args: vec![iterable],
                        span,
                    },
                    span,
                });
                out.push(Stmt::Assign {
                    target: AssignTarget::Name(t_idx.clone()),
                    value: Expr::Int(0),
                    span,
                });

                let mut body = body;
                body.insert(
                    0,
                    Stmt::Assign {
                        target,
                        value: Expr::Subscript {
                            obj: Box::new(Expr::Name {
                                name: t_iter.clone(),
                                span,
                            }),
                            index: Box::new(Expr::Name {
                                name: t_idx.clone(),
                                span,
                            }),
                            span,
                        },
                        span,
                    },
                );
                body.push(Stmt::Assign {
                    target: AssignTarget::Name(t_idx.clone()),
                    value: Expr::Binary {
                        op: BinOp::Add,
                        left: Box::new(Expr::Name {
                            name: t_idx.clone(),
                            span,
                        }),
                        right: Box::new(Expr::Int(1)),
                        span,
                    },
                    span,
                });

                out.push(Stmt::While {
                    cond: Expr::Compare {
                        op: CmpOp::Lt,
                        left: Box::new(Expr::Name {
                            name: t_idx.clone(),
                            span,
                        }),
                        right: Box::new(Expr::Call {
                            name: len_name.to_string(),
                            args: vec![Expr::Name {
                                name: t_iter.clone(),
                                span,
                            }],
                            span,
                        }),
                        span,
                    },
                    body,
                    span,
                });
            }
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                span,
            } => out.push(Stmt::If {
                cond,
                then_body: lower_stmts(then_body, names, len_name, keys_name),
                elifs: elifs
                    .into_iter()
                    .map(|(c, b)| (c, lower_stmts(b, names, len_name, keys_name)))
                    .collect(),
                else_body: else_body.map(|b| lower_stmts(b, names, len_name, keys_name)),
                span,
            }),
            Stmt::While { cond, body, span } => out.push(Stmt::While {
                cond,
                body: lower_stmts(body, names, len_name, keys_name),
                span,
            }),
            Stmt::FunctionDef {
                name,
                params,
                body,
                span,
            } => out.push(Stmt::FunctionDef {
                name,
                params,
                body: lower_stmts(body, names, len_name, keys_name),
                span,
            }),
            other => out.push(other),
        }
    }
    out
}

/// Collect every name bound by a target pattern (names and tuple items;
/// subscript obj/index are not bound by an assignment target).
fn collect_target_names(target: &AssignTarget, names: &mut HashSet<String>) {
    match target {
        AssignTarget::Name(name) => {
            names.insert(name.clone());
        }
        AssignTarget::Subscript { .. } => {}
        AssignTarget::Tuple { items, .. } => {
            for item in items {
                collect_target_names(item, names);
            }
        }
    }
}

fn fresh_name(names: &mut HashSet<String>) -> String {
    let mut n = 0;
    loop {
        let candidate = format!("_t{n}");
        n += 1;
        if names.insert(candidate.clone()) {
            return candidate;
        }
    }
}

fn collect_stmt_names(stmts: &[Stmt], names: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Assign { target, value, .. } => {
                if let AssignTarget::Name(name) = target {
                    names.insert(name.clone());
                }
                collect_expr_names(value, names);
            }
            Stmt::ExprStmt { expr, .. } => collect_expr_names(expr, names),
            Stmt::Return { value: Some(v), .. } => collect_expr_names(v, names),
            Stmt::Return { value: None, .. } => {}
            Stmt::If {
                cond,
                then_body,
                elifs,
                else_body,
                ..
            } => {
                collect_expr_names(cond, names);
                collect_stmt_names(then_body, names);
                for (c, b) in elifs {
                    collect_expr_names(c, names);
                    collect_stmt_names(b, names);
                }
                if let Some(b) = else_body {
                    collect_stmt_names(b, names);
                }
            }
            Stmt::While { cond, body, .. } => {
                collect_expr_names(cond, names);
                collect_stmt_names(body, names);
            }
            Stmt::For {
                target,
                start,
                stop,
                step,
                body,
                ..
            } => {
                collect_target_names(target, names);
                collect_expr_names(start, names);
                collect_expr_names(stop, names);
                if let Some(s) = step {
                    collect_expr_names(s, names);
                }
                collect_stmt_names(body, names);
            }
            Stmt::ForIn {
                target,
                iterable,
                body,
                ..
            } => {
                collect_target_names(target, names);
                collect_expr_names(iterable, names);
                collect_stmt_names(body, names);
            }
            Stmt::FunctionDef {
                name, params, body, ..
            } => {
                names.insert(name.clone());
                for (p, _) in params {
                    names.insert(p.clone());
                }
                collect_stmt_names(body, names);
            }
            Stmt::Nonlocal {
                names: declared, ..
            }
            | Stmt::Global {
                names: declared, ..
            } => {
                for n in declared {
                    names.insert(n.clone());
                }
            }
        }
    }
}

fn collect_expr_names(expr: &Expr, names: &mut HashSet<String>) {
    match expr {
        Expr::Name { name, .. } => {
            names.insert(name.clone());
        }
        Expr::Unary { expr, .. } => collect_expr_names(expr, names),
        Expr::Binary { left, right, .. } | Expr::BoolOp { left, right, .. } => {
            collect_expr_names(left, names);
            collect_expr_names(right, names);
        }
        Expr::Compare { left, right, .. } => {
            collect_expr_names(left, names);
            collect_expr_names(right, names);
        }
        Expr::IfExp {
            cond, then, else_, ..
        } => {
            collect_expr_names(cond, names);
            collect_expr_names(then, names);
            collect_expr_names(else_, names);
        }
        Expr::Call { args, .. } => {
            for arg in args {
                collect_expr_names(arg, names);
            }
        }
        Expr::List { elements, .. } => {
            for el in elements {
                collect_expr_names(el, names);
            }
        }
        Expr::Tuple { elements, .. } => {
            for el in elements {
                collect_expr_names(el, names);
            }
        }
        Expr::Dict { entries, .. } => {
            for (k, v) in entries {
                collect_expr_names(k, names);
                collect_expr_names(v, names);
            }
        }
        Expr::Subscript { obj, index, .. } => {
            collect_expr_names(obj, names);
            collect_expr_names(index, names);
        }
        Expr::Lambda { params, body, .. } => {
            for (p, _) in params {
                names.insert(p.clone());
            }
            collect_expr_names(body, names);
        }
        Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Bool(_) | Expr::None_ => {}
    }
}
