//! Token kinds and source spans for ApplePie (P1).
//!
//! The vocabulary here is the M1 token set from DESIGN_DOC.md
//! ("M1 Detailed Design → Token set"): numeric/string literals, identifiers,
//! the keyword set, operators, and the synthesized NEWLINE/INDENT/DEDENT/EOF
//! structure tokens. Spans are 1-based line/column plus a byte offset,
//! captured at lex time.

#![forbid(unsafe_code)]

use std::fmt;

/// A location in the source: 1-based line and column (in bytes) plus the raw
/// byte offset, captured at lex time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub offset: u32,
}

impl Span {
    pub fn new(line: u32, col: u32, offset: u32) -> Self {
        Self { line, col, offset }
    }
}

/// The M1 token vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals.
    Int(i64),
    Float(f64),
    Str(String),
    /// Checked f-string body, after ordinary string escape processing.
    FStr(String),
    Ident(String),

    // Keywords.
    If,
    Elif,
    Else,
    While,
    For,
    With,
    Try,
    Except,
    Finally,
    Raise,
    Assert,
    In,
    Is,
    Def,
    Return,
    Break,
    Continue,
    Lambda,
    Nonlocal,
    Global,
    Not,
    And,
    Or,
    True,
    False,
    None,
    Range,

    // Keywords (M8 checker: the checked subset is a superset of the runtime
    // grammar, so the checker front-end needs these).
    Class,
    Import,
    From,
    As,

    // Operators.
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PipeEq,
    AmpEq,
    CaretEq,
    /// `@` — decorator marker (M24 checked syntax; runtime parser rejects it).
    At,
    Eq,
    Walrus,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    /// `->` return-type annotation arrow (M8).
    Arrow,
    /// `|` — union types (`int | str`) in annotations (M8).
    Pipe,
    Amp,
    Caret,
    /// `.` — attribute access (`self.value`, `typing.Protocol`) (M8).
    Dot,
    /// `...` — `Callable[..., int]` ellipsis (M8).
    Ellipsis,

    // Structure, synthesized by the lexer post-pass.
    Newline,
    /// Block indentation width, in leading-space bytes.
    Indent(u32),
    /// The indentation width being closed.
    Dedent(u32),
    Eof,
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Int(n) => write!(f, "Int({n})"),
            TokenKind::Float(n) => write!(f, "Float({n})"),
            TokenKind::Str(s) => write!(f, "Str({s:?})"),
            TokenKind::FStr(s) => write!(f, "FStr({s:?})"),
            TokenKind::Ident(s) => write!(f, "Ident({s})"),
            TokenKind::If => write!(f, "If"),
            TokenKind::Elif => write!(f, "Elif"),
            TokenKind::Else => write!(f, "Else"),
            TokenKind::While => write!(f, "While"),
            TokenKind::For => write!(f, "For"),
            TokenKind::With => write!(f, "With"),
            TokenKind::Try => write!(f, "Try"),
            TokenKind::Except => write!(f, "Except"),
            TokenKind::Finally => write!(f, "Finally"),
            TokenKind::Raise => write!(f, "Raise"),
            TokenKind::Assert => write!(f, "Assert"),
            TokenKind::In => write!(f, "In"),
            TokenKind::Is => write!(f, "Is"),
            TokenKind::Def => write!(f, "Def"),
            TokenKind::Return => write!(f, "Return"),
            TokenKind::Break => write!(f, "Break"),
            TokenKind::Continue => write!(f, "Continue"),
            TokenKind::Lambda => write!(f, "Lambda"),
            TokenKind::Nonlocal => write!(f, "Nonlocal"),
            TokenKind::Global => write!(f, "Global"),
            TokenKind::Not => write!(f, "Not"),
            TokenKind::And => write!(f, "And"),
            TokenKind::Or => write!(f, "Or"),
            TokenKind::True => write!(f, "True"),
            TokenKind::False => write!(f, "False"),
            TokenKind::None => write!(f, "None"),
            TokenKind::Range => write!(f, "Range"),
            TokenKind::Class => write!(f, "Class"),
            TokenKind::Import => write!(f, "Import"),
            TokenKind::From => write!(f, "From"),
            TokenKind::As => write!(f, "As"),
            TokenKind::Plus => write!(f, "Plus"),
            TokenKind::Minus => write!(f, "Minus"),
            TokenKind::Star => write!(f, "Star"),
            TokenKind::Slash => write!(f, "Slash"),
            TokenKind::Percent => write!(f, "Percent"),
            TokenKind::PlusEq => write!(f, "PlusEq"),
            TokenKind::MinusEq => write!(f, "MinusEq"),
            TokenKind::StarEq => write!(f, "StarEq"),
            TokenKind::SlashEq => write!(f, "SlashEq"),
            TokenKind::PipeEq => write!(f, "PipeEq"),
            TokenKind::AmpEq => write!(f, "AmpEq"),
            TokenKind::CaretEq => write!(f, "CaretEq"),
            TokenKind::At => write!(f, "At"),
            TokenKind::Eq => write!(f, "Eq"),
            TokenKind::Walrus => write!(f, "Walrus"),
            TokenKind::EqEq => write!(f, "EqEq"),
            TokenKind::NotEq => write!(f, "NotEq"),
            TokenKind::Lt => write!(f, "Lt"),
            TokenKind::LtEq => write!(f, "LtEq"),
            TokenKind::Gt => write!(f, "Gt"),
            TokenKind::GtEq => write!(f, "GtEq"),
            TokenKind::LParen => write!(f, "LParen"),
            TokenKind::RParen => write!(f, "RParen"),
            TokenKind::LBracket => write!(f, "LBracket"),
            TokenKind::RBracket => write!(f, "RBracket"),
            TokenKind::LBrace => write!(f, "LBrace"),
            TokenKind::RBrace => write!(f, "RBrace"),
            TokenKind::Comma => write!(f, "Comma"),
            TokenKind::Colon => write!(f, "Colon"),
            TokenKind::Arrow => write!(f, "Arrow"),
            TokenKind::Pipe => write!(f, "Pipe"),
            TokenKind::Amp => write!(f, "Amp"),
            TokenKind::Caret => write!(f, "Caret"),
            TokenKind::Dot => write!(f, "Dot"),
            TokenKind::Ellipsis => write!(f, "Ellipsis"),
            TokenKind::Newline => write!(f, "Newline"),
            TokenKind::Indent(w) => write!(f, "Indent({w})"),
            TokenKind::Dedent(w) => write!(f, "Dedent({w})"),
            TokenKind::Eof => write!(f, "Eof"),
        }
    }
}

/// A single token: a kind plus the source location it was lexed from.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// Exclusive byte offset of the source spelling. Synthetic tokens have
    /// an empty range at their insertion point.
    pub end_offset: u32,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self {
            kind,
            span,
            end_offset: span.offset,
        }
    }

    pub fn with_end(kind: TokenKind, span: Span, end_offset: u32) -> Self {
        Self {
            kind,
            span,
            end_offset,
        }
    }
}
