//! `logos` DFA lexer plus a manual NEWLINE/INDENT/DEDENT post-pass (P1).
//!
//! Pipeline (per DESIGN_DOC.md, "M1 Detailed Design → Token set"):
//! 1. A `logos` DFA emits raw tokens over the source — literals, keywords,
//!    operators, whitespace runs, comments, and newlines.
//! 2. A post-pass groups logical lines, drops blank/comment-only lines,
//!    synthesizes NEWLINE, and converts leading-space runs into INDENT/DEDENT
//!    against a per-line indent stack.
//!
//! M1 decisions: tabs are rejected outright (no mixed tab/space ambiguity);
//! strings are single/double quoted with a fixed escape set; checked f-string
//! bodies have the same quote and escape boundary; triple-quoted f-strings
//! are one logical token, while general line continuation remains excluded.

#![forbid(unsafe_code)]

use std::fmt;
use std::ops::Range;

use applepie_token::{Span, Token, TokenKind};
use logos::Logos;

/// Errors produced by the lexer stage, each carrying a source span.
#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LexErrorKind {
    /// A character that matched no lexer rule.
    UnexpectedChar(char),
    /// A tab appeared outside a string literal.
    TabNotAllowed,
    /// A string literal was not closed before the end of the line.
    UnterminatedString,
    /// An unknown backslash escape inside a string literal.
    InvalidEscape(char),
    /// A numeric literal that did not fit its target type.
    InvalidNumber(String),
    /// A dedent that does not match any open indentation level.
    Indentation(String),
}

impl fmt::Display for LexErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LexErrorKind::UnexpectedChar(c) => write!(f, "unexpected character {c:?}"),
            LexErrorKind::TabNotAllowed => {
                write!(f, "tabs are not allowed (use spaces for indentation)")
            }
            LexErrorKind::UnterminatedString => write!(f, "unterminated string literal"),
            LexErrorKind::InvalidEscape(c) => write!(f, "invalid escape sequence \\{c}"),
            LexErrorKind::InvalidNumber(s) => write!(f, "invalid number literal {s:?}"),
            LexErrorKind::Indentation(msg) => write!(f, "{msg}"),
        }
    }
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.span.line, self.span.col, self.kind)
    }
}

impl std::error::Error for LexError {}

/// Raw token stream emitted by the `logos` DFA. Payloads are materialized in
/// the post-pass (which also owns unescaping and number parsing), keeping the
/// DFA itself trivial.
#[derive(Logos, Debug, Clone, Copy, PartialEq, Eq)]
enum RawToken {
    // Whitespace and comments.
    #[token("\t")]
    Tab,
    #[regex(r"[ ]+")]
    Space,
    #[regex(r"#[^\n]*", allow_greedy = true)]
    Comment,
    #[regex(r"\r\n|\n")]
    Newline,

    // Numeric literals. Integer forms follow Python's lexical grammar:
    // decimal (with `_` separators) and the `0x`/`0b`/`0o` radix prefixes.
    #[regex(r"0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|[0-9][0-9_]*")]
    Int,
    #[regex(r"([0-9]+\.[0-9]*|[0-9]*\.[0-9]+)([eE][+-]?[0-9]+)?|[0-9]+[eE][+-]?[0-9]+")]
    Float,

    // String literals (terminated and unterminated forms; longest match picks
    // the terminated form when present).
    #[regex(r#""([^"\\]|\\.)*""#)]
    DoubleStr,
    #[regex(r#"'([^'\\]|\\.)*'"#)]
    SingleStr,
    #[regex(r#"(?s:"""([^"\\]|"[^"\\]|""[^"\\]|\\.)*""")"#)]
    TripleDoubleStr,
    #[regex(r#"(?s:'''([^'\\]|'[^'\\]|''[^'\\]|\\.)*''')"#)]
    TripleSingleStr,
    #[regex(r#"[fF]"([^"\\]|\\.)*""#)]
    FDoubleStr,
    #[regex(r#"[fF]'([^'\\]|\\.)*'"#)]
    FSingleStr,
    #[regex(r#"(?s:[fF]"""([^"\\]|"[^"\\]|""[^"\\]|\\.)*""")"#)]
    FTripleDoubleStr,
    #[regex(r#"(?s:[fF]'''([^'\\]|'[^'\\]|''[^'\\]|\\.)*''')"#)]
    FTripleSingleStr,
    #[regex(r#""[^\n"]*"#)]
    UnterminatedDoubleStr,
    #[regex(r#"'[^\n']*"#)]
    UnterminatedSingleStr,

    // Keywords (declared before identifiers so ties go to the keyword).
    #[token("if")]
    If,
    #[token("elif")]
    Elif,
    #[token("else")]
    Else,
    #[token("while")]
    While,
    #[token("for")]
    For,
    #[token("with")]
    With,
    #[token("try")]
    Try,
    #[token("except")]
    Except,
    #[token("finally")]
    Finally,
    #[token("raise")]
    Raise,
    #[token("assert")]
    Assert,
    #[token("in")]
    In,
    #[token("is")]
    Is,
    #[token("def")]
    Def,
    #[token("return")]
    Return,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("lambda")]
    Lambda,
    #[token("nonlocal")]
    Nonlocal,
    #[token("global")]
    Global,
    #[token("not")]
    Not,
    #[token("and")]
    And,
    #[token("or")]
    Or,
    #[token("True")]
    True,
    #[token("False")]
    False,
    #[token("None")]
    None,
    #[token("range")]
    Range,
    #[token("class")]
    Class,
    #[token("import")]
    Import,
    #[token("from")]
    From,
    #[token("as")]
    As,

    // Identifiers.
    #[regex(r"[A-Za-z_][A-Za-z0-9_]*")]
    Ident,

    // Operators. Multi-character operators win over their single-character
    // prefixes by longest-match.
    #[token("+")]
    Plus,
    #[token("+=")]
    PlusEq,
    #[token("-")]
    Minus,
    #[token("-=")]
    MinusEq,
    #[token("*")]
    Star,
    #[token("*=")]
    StarEq,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("/=")]
    SlashEq,
    #[token("@")]
    At,
    #[token("==")]
    EqEq,
    #[token("!=")]
    NotEq,
    #[token("<=")]
    LtEq,
    #[token(">=")]
    GtEq,
    #[token("=")]
    Eq,
    #[token(":=")]
    Walrus,
    #[token("<")]
    Lt,
    #[token(">")]
    Gt,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token(",")]
    Comma,
    #[token(":")]
    Colon,
    #[token("->")]
    Arrow,
    #[token("|")]
    Pipe,
    #[token("|=")]
    PipeEq,
    #[token("&")]
    Amp,
    #[token("&=")]
    AmpEq,
    #[token("^")]
    Caret,
    #[token("^=")]
    CaretEq,
    #[token(".")]
    Dot,
    #[token("...")]
    Ellipsis,
}

/// Tokenize `source` into a flat token stream ending in `Eof`, with the
/// indentation structure resolved.
pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    let line_starts = line_starts(source);

    let mut out = Vec::new();
    let mut indent_stack: Vec<u32> = vec![0];
    let mut line: Vec<(RawToken, Range<usize>)> = Vec::new();

    for (result, range) in RawToken::lexer(source).spanned() {
        match result {
            Ok(RawToken::Newline) => {
                if !parenthesized_import_open(&line) {
                    flush_line(&line, &mut indent_stack, source, &line_starts, &mut out)?;
                    line.clear();
                }
            }
            Ok(RawToken::Tab) => {
                return Err(LexError {
                    kind: LexErrorKind::TabNotAllowed,
                    span: span_at(&line_starts, range.start),
                });
            }
            Ok(tok) => line.push((tok, range)),
            Err(()) => {
                let ch = source[range.clone()].chars().next().unwrap_or('\u{fffd}');
                return Err(LexError {
                    kind: LexErrorKind::UnexpectedChar(ch),
                    span: span_at(&line_starts, range.start),
                });
            }
        }
    }

    // Flush the final line if the source did not end with a newline.
    flush_line(&line, &mut indent_stack, source, &line_starts, &mut out)?;

    // Close every open block at EOF.
    let eof_span = span_at(&line_starts, source.len());
    while indent_stack.len() > 1 {
        let width = indent_stack.pop().unwrap();
        out.push(Token::new(TokenKind::Dedent(width), eof_span));
    }
    out.push(Token::new(TokenKind::Eof, eof_span));
    Ok(out)
}

/// Implicit line joining is admitted only inside a parenthesized from-import.
fn parenthesized_import_open(line: &[(RawToken, Range<usize>)]) -> bool {
    let mut tokens = line
        .iter()
        .map(|(kind, _)| *kind)
        .filter(|kind| !matches!(kind, RawToken::Space | RawToken::Comment));
    if tokens.next() != Some(RawToken::From) {
        return false;
    }
    let mut saw_import = false;
    let mut depth = 0usize;
    for token in tokens {
        if token == RawToken::Import {
            saw_import = true;
        } else if saw_import {
            match token {
                RawToken::LParen => depth += 1,
                RawToken::RParen => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    saw_import && depth > 0
}

/// Emit the pending logical line: measure its indentation, adjust the indent
/// stack, emit content tokens, then a NEWLINE. Blank/comment-only lines emit
/// nothing.
fn flush_line(
    line: &[(RawToken, Range<usize>)],
    indent_stack: &mut Vec<u32>,
    source: &str,
    line_starts: &[usize],
    out: &mut Vec<Token>,
) -> Result<(), LexError> {
    // Measure leading whitespace and locate the first content token.
    let mut indent: u32 = 0;
    let mut first_content = line.len();
    for (i, (tok, range)) in line.iter().enumerate() {
        match tok {
            RawToken::Space => indent += range.len() as u32,
            RawToken::Comment => {}
            _ => {
                first_content = i;
                break;
            }
        }
    }

    if first_content == line.len() {
        return Ok(()); // blank or comment-only line
    }

    let first_span = span_at(line_starts, line[first_content].1.start);

    let top = *indent_stack.last().unwrap();
    if indent > top {
        out.push(Token::new(TokenKind::Indent(indent), first_span));
        indent_stack.push(indent);
    } else if indent < top {
        loop {
            let level = *indent_stack.last().unwrap();
            if level <= indent {
                break;
            }
            indent_stack.pop();
            out.push(Token::new(TokenKind::Dedent(level), first_span));
        }
        if *indent_stack.last().unwrap() != indent {
            return Err(LexError {
                kind: LexErrorKind::Indentation(
                    "unindent does not match any outer indentation level".to_string(),
                ),
                span: first_span,
            });
        }
    }

    for (tok, range) in &line[first_content..] {
        match tok {
            RawToken::Space | RawToken::Comment => continue,
            _ => {
                let kind = map_token(*tok, range.clone(), source, line_starts)?;
                out.push(Token::with_end(
                    kind,
                    span_at(line_starts, range.start),
                    range.end as u32,
                ));
            }
        }
    }

    out.push(Token::new(
        TokenKind::Newline,
        span_at(
            line_starts,
            line.last().map_or(source.len(), |(_, r)| r.end),
        ),
    ));
    Ok(())
}

/// Convert a raw DFA token into a final `TokenKind`, parsing literals.
fn map_token(
    raw: RawToken,
    range: Range<usize>,
    source: &str,
    line_starts: &[usize],
) -> Result<TokenKind, LexError> {
    let slice = &source[range.clone()];
    let err = |kind: LexErrorKind| LexError {
        kind,
        span: span_at(line_starts, range.start),
    };

    match raw {
        RawToken::Int => parse_int(slice)
            .map(TokenKind::Int)
            .map_err(|_| err(LexErrorKind::InvalidNumber(slice.to_string()))),
        RawToken::Float => slice
            .parse::<f64>()
            .map(TokenKind::Float)
            .map_err(|_| err(LexErrorKind::InvalidNumber(slice.to_string()))),
        RawToken::DoubleStr | RawToken::SingleStr => {
            unescape_str(slice).map(TokenKind::Str).map_err(err)
        }
        RawToken::TripleDoubleStr | RawToken::TripleSingleStr => {
            unescape_inner(&slice[3..slice.len() - 3])
                .map(TokenKind::Str)
                .map_err(err)
        }
        RawToken::FDoubleStr | RawToken::FSingleStr => {
            unescape_str(&slice[1..]).map(TokenKind::FStr).map_err(err)
        }
        RawToken::FTripleDoubleStr | RawToken::FTripleSingleStr => {
            unescape_inner(&slice[4..slice.len() - 3])
                .map(TokenKind::FStr)
                .map_err(err)
        }
        RawToken::Ident => Ok(TokenKind::Ident(slice.to_string())),
        RawToken::If => Ok(TokenKind::If),
        RawToken::Elif => Ok(TokenKind::Elif),
        RawToken::Else => Ok(TokenKind::Else),
        RawToken::While => Ok(TokenKind::While),
        RawToken::For => Ok(TokenKind::For),
        RawToken::With => Ok(TokenKind::With),
        RawToken::Try => Ok(TokenKind::Try),
        RawToken::Except => Ok(TokenKind::Except),
        RawToken::Finally => Ok(TokenKind::Finally),
        RawToken::Raise => Ok(TokenKind::Raise),
        RawToken::Assert => Ok(TokenKind::Assert),
        RawToken::In => Ok(TokenKind::In),
        RawToken::Is => Ok(TokenKind::Is),
        RawToken::Def => Ok(TokenKind::Def),
        RawToken::Return => Ok(TokenKind::Return),
        RawToken::Break => Ok(TokenKind::Break),
        RawToken::Continue => Ok(TokenKind::Continue),
        RawToken::Lambda => Ok(TokenKind::Lambda),
        RawToken::Nonlocal => Ok(TokenKind::Nonlocal),
        RawToken::Global => Ok(TokenKind::Global),
        RawToken::Not => Ok(TokenKind::Not),
        RawToken::And => Ok(TokenKind::And),
        RawToken::Or => Ok(TokenKind::Or),
        RawToken::True => Ok(TokenKind::True),
        RawToken::False => Ok(TokenKind::False),
        RawToken::None => Ok(TokenKind::None),
        RawToken::Range => Ok(TokenKind::Range),
        RawToken::Class => Ok(TokenKind::Class),
        RawToken::Import => Ok(TokenKind::Import),
        RawToken::From => Ok(TokenKind::From),
        RawToken::As => Ok(TokenKind::As),
        RawToken::Plus => Ok(TokenKind::Plus),
        RawToken::Minus => Ok(TokenKind::Minus),
        RawToken::Star => Ok(TokenKind::Star),
        RawToken::Slash => Ok(TokenKind::Slash),
        RawToken::Percent => Ok(TokenKind::Percent),
        RawToken::PlusEq => Ok(TokenKind::PlusEq),
        RawToken::MinusEq => Ok(TokenKind::MinusEq),
        RawToken::StarEq => Ok(TokenKind::StarEq),
        RawToken::SlashEq => Ok(TokenKind::SlashEq),
        RawToken::PipeEq => Ok(TokenKind::PipeEq),
        RawToken::AmpEq => Ok(TokenKind::AmpEq),
        RawToken::CaretEq => Ok(TokenKind::CaretEq),
        RawToken::At => Ok(TokenKind::At),
        RawToken::EqEq => Ok(TokenKind::EqEq),
        RawToken::NotEq => Ok(TokenKind::NotEq),
        RawToken::LtEq => Ok(TokenKind::LtEq),
        RawToken::GtEq => Ok(TokenKind::GtEq),
        RawToken::Eq => Ok(TokenKind::Eq),
        RawToken::Walrus => Ok(TokenKind::Walrus),
        RawToken::Lt => Ok(TokenKind::Lt),
        RawToken::Gt => Ok(TokenKind::Gt),
        RawToken::LParen => Ok(TokenKind::LParen),
        RawToken::RParen => Ok(TokenKind::RParen),
        RawToken::LBracket => Ok(TokenKind::LBracket),
        RawToken::RBracket => Ok(TokenKind::RBracket),
        RawToken::LBrace => Ok(TokenKind::LBrace),
        RawToken::RBrace => Ok(TokenKind::RBrace),
        RawToken::Comma => Ok(TokenKind::Comma),
        RawToken::Colon => Ok(TokenKind::Colon),
        RawToken::Arrow => Ok(TokenKind::Arrow),
        RawToken::Pipe => Ok(TokenKind::Pipe),
        RawToken::Amp => Ok(TokenKind::Amp),
        RawToken::Caret => Ok(TokenKind::Caret),
        RawToken::Dot => Ok(TokenKind::Dot),
        RawToken::Ellipsis => Ok(TokenKind::Ellipsis),
        RawToken::Space | RawToken::Comment | RawToken::Newline | RawToken::Tab => {
            unreachable!("structural token leaked into map_token")
        }
        RawToken::UnterminatedDoubleStr | RawToken::UnterminatedSingleStr => {
            Err(err(LexErrorKind::UnterminatedString))
        }
    }
}

/// Strip the quotes from a matched string literal and resolve escapes.
fn unescape_str(raw: &str) -> Result<String, LexErrorKind> {
    unescape_inner(&raw[1..raw.len() - 1])
}

fn unescape_inner(inner: &str) -> Result<String, LexErrorKind> {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some(other) => return Err(LexErrorKind::InvalidEscape(other)),
                None => return Err(LexErrorKind::UnterminatedString),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Byte offset of each line start (line 1 starts at offset 0).
fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

/// Map a byte offset to a 1-based `Span`.
fn span_at(line_starts: &[usize], offset: usize) -> Span {
    let line_idx = line_starts.partition_point(|&s| s <= offset) - 1;
    Span::new(
        (line_idx + 1) as u32,
        (offset - line_starts[line_idx] + 1) as u32,
        offset as u32,
    )
}

/// Parse a Python integer literal: decimal with `_` separators, or a
/// `0x`/`0b`/`0o` radix form (case-insensitive prefix, `_` separators).
fn parse_int(slice: &str) -> Result<i64, std::num::ParseIntError> {
    let cleaned = slice.replace('_', "");
    let (digits, radix) = if cleaned.len() > 2 && cleaned.starts_with('0') {
        match cleaned.as_bytes()[1] {
            b'x' | b'X' => (&cleaned[2..], 16),
            b'b' | b'B' => (&cleaned[2..], 2),
            b'o' | b'O' => (&cleaned[2..], 8),
            _ => (cleaned.as_str(), 10),
        }
    } else {
        (cleaned.as_str(), 10)
    };
    i64::from_str_radix(digits, radix)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn line_starts_tracks_crlf_and_plain_newlines() {
        // "ab\ncd\ref\ng": \n at 2 and 8, so line starts are 0, 3, 9.
        assert_eq!(line_starts("ab\ncd\ref\ng"), vec![0, 3, 9]);
    }

    #[test]
    fn span_at_is_one_based() {
        let starts = vec![0, 3];
        assert_eq!(span_at(&starts, 0), Span::new(1, 1, 0));
        assert_eq!(span_at(&starts, 2), Span::new(1, 3, 2));
        assert_eq!(span_at(&starts, 3), Span::new(2, 1, 3));
        assert_eq!(span_at(&starts, 5), Span::new(2, 3, 5));
    }

    #[test]
    fn unescape_handles_known_escapes() {
        assert_eq!(unescape_str("\"a\\nb\"").unwrap(), "a\nb");
        assert_eq!(unescape_str("'\\t\\''").unwrap(), "\t'");
        assert_eq!(unescape_str("\"a\\\"b\"").unwrap(), "a\"b");
        assert_eq!(unescape_str("\"\\\\\"").unwrap(), "\\");
    }

    #[test]
    fn unescape_rejects_unknown_escape() {
        assert_eq!(
            unescape_str("\"\\q\""),
            Err(LexErrorKind::InvalidEscape('q'))
        );
    }
}
