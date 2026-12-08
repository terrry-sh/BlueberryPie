//! Lexer integration tests: token streams, indentation structure, and the
//! P1 acceptance edge cases (blank/comment lines, EOF dedents, CRLF, tab
//! rejection).

use applepie_lexer::{lex, LexErrorKind};
use applepie_token::{Span, TokenKind};

fn kinds(src: &str) -> Vec<TokenKind> {
    lex(src).unwrap().into_iter().map(|t| t.kind).collect()
}

fn lex_err(src: &str) -> LexErrorKind {
    lex(src).unwrap_err().kind
}

fn is(actual: Vec<TokenKind>, expected: &[TokenKind]) {
    assert_eq!(actual, expected);
}

#[test]
fn simple_assignment_and_arithmetic() {
    is(
        kinds("x = 1 + 2"),
        &[
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Plus,
            TokenKind::Int(2),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn token_end_uses_source_bytes_for_unicode_and_escapes() {
    let source = r#"s = "é\n""#;
    let tokens = lex(source).unwrap();
    let literal = tokens
        .iter()
        .find(|token| matches!(token.kind, TokenKind::Str(_)))
        .unwrap();
    assert_eq!(literal.span.offset, 4);
    assert_eq!(literal.end_offset, source.len() as u32);
    assert_eq!(tokens.last().unwrap().end_offset, source.len() as u32);
}

#[test]
fn keywords_are_recognized() {
    is(
        kinds("if x:\n    return\n"),
        &[
            TokenKind::If,
            TokenKind::Ident("x".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::Return,
            TokenKind::Newline,
            TokenKind::Dedent(4),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn lambda_is_a_keyword() {
    is(
        kinds("f = lambda x: x\n"),
        &[
            TokenKind::Ident("f".into()),
            TokenKind::Eq,
            TokenKind::Lambda,
            TokenKind::Ident("x".into()),
            TokenKind::Colon,
            TokenKind::Ident("x".into()),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn keyword_before_identifier_tie_breaks() {
    is(
        kinds("iffy if"),
        &[
            TokenKind::Ident("iffy".into()),
            TokenKind::If,
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn bool_none_range_keywords() {
    is(
        kinds("True False None range"),
        &[
            TokenKind::True,
            TokenKind::False,
            TokenKind::None,
            TokenKind::Range,
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn boolean_operator_keywords() {
    is(
        kinds("and or not"),
        &[
            TokenKind::And,
            TokenKind::Or,
            TokenKind::Not,
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
    // `and`/`or` must not match the prefix of a longer identifier.
    is(
        kinds("android orca"),
        &[
            TokenKind::Ident("android".into()),
            TokenKind::Ident("orca".into()),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn operators_longest_match() {
    is(
        kinds("a <= b >= c == d != e < f > g = h"),
        &[
            TokenKind::Ident("a".into()),
            TokenKind::LtEq,
            TokenKind::Ident("b".into()),
            TokenKind::GtEq,
            TokenKind::Ident("c".into()),
            TokenKind::EqEq,
            TokenKind::Ident("d".into()),
            TokenKind::NotEq,
            TokenKind::Ident("e".into()),
            TokenKind::Lt,
            TokenKind::Ident("f".into()),
            TokenKind::Gt,
            TokenKind::Ident("g".into()),
            TokenKind::Eq,
            TokenKind::Ident("h".into()),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn numeric_literals() {
    is(
        kinds("1 2.5 1e3 1. 0.5 .5 1E-2"),
        &[
            TokenKind::Int(1),
            TokenKind::Float(2.5),
            TokenKind::Float(1000.0),
            TokenKind::Float(1.0),
            TokenKind::Float(0.5),
            TokenKind::Float(0.5),
            TokenKind::Float(0.01),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn string_literals_and_escapes() {
    is(
        kinds(r#""a\nb" 'c\'d' "e\"f" 'g\\h'"#),
        &[
            TokenKind::Str("a\nb".into()),
            TokenKind::Str("c'd".into()),
            TokenKind::Str("e\"f".into()),
            TokenKind::Str("g\\h".into()),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn comments_are_dropped() {
    is(
        kinds("x = 1  # trailing comment"),
        &[
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn blank_and_comment_only_lines_produce_no_newlines() {
    is(
        kinds("x = 1\n\n# a comment\n\n\ny = 2\n"),
        &[
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::Ident("y".into()),
            TokenKind::Eq,
            TokenKind::Int(2),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn crlf_line_endings() {
    is(
        kinds("x = 1\r\ny = 2\r\n"),
        &[
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::Ident("y".into()),
            TokenKind::Eq,
            TokenKind::Int(2),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn nested_blocks_emit_indent_dedent() {
    is(
        kinds("if a:\n    b = 1\n    if c:\n        d = 2\n    e = 3\nf = 4\n"),
        &[
            TokenKind::If,
            TokenKind::Ident("a".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::Ident("b".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::If,
            TokenKind::Ident("c".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(8),
            TokenKind::Ident("d".into()),
            TokenKind::Eq,
            TokenKind::Int(2),
            TokenKind::Newline,
            TokenKind::Dedent(8),
            TokenKind::Ident("e".into()),
            TokenKind::Eq,
            TokenKind::Int(3),
            TokenKind::Newline,
            TokenKind::Dedent(4),
            TokenKind::Ident("f".into()),
            TokenKind::Eq,
            TokenKind::Int(4),
            TokenKind::Newline,
            TokenKind::Eof,
        ],
    );
}

#[test]
fn eof_without_trailing_newline_dedents() {
    is(
        kinds("if a:\n    b = 1"),
        &[
            TokenKind::If,
            TokenKind::Ident("a".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::Ident("b".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::Dedent(4),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn different_block_widths_are_allowed() {
    is(
        kinds("if a:\n  x = 1\n  if b:\n        y = 2\n"),
        &[
            TokenKind::If,
            TokenKind::Ident("a".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(2),
            TokenKind::Ident("x".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::If,
            TokenKind::Ident("b".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(8),
            TokenKind::Ident("y".into()),
            TokenKind::Eq,
            TokenKind::Int(2),
            TokenKind::Newline,
            TokenKind::Dedent(8),
            TokenKind::Dedent(2),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn inline_comment_on_header_line() {
    is(
        kinds("if a:  # header\n    b = 1\n"),
        &[
            TokenKind::If,
            TokenKind::Ident("a".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::Ident("b".into()),
            TokenKind::Eq,
            TokenKind::Int(1),
            TokenKind::Newline,
            TokenKind::Dedent(4),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn empty_source_is_just_eof() {
    is(kinds(""), &[TokenKind::Eof]);
}

#[test]
fn tab_is_rejected() {
    assert_eq!(lex_err("\tx = 1"), LexErrorKind::TabNotAllowed);
    assert_eq!(lex_err("x\t= 1"), LexErrorKind::TabNotAllowed);
}

#[test]
fn unterminated_string_is_rejected() {
    assert_eq!(lex_err("x = \"abc"), LexErrorKind::UnterminatedString);
    assert_eq!(lex_err("x = 'abc"), LexErrorKind::UnterminatedString);
}

#[test]
fn invalid_escape_is_rejected() {
    assert_eq!(lex_err(r#"x = "\q""#), LexErrorKind::InvalidEscape('q'));
}

#[test]
fn integer_overflow_is_rejected() {
    assert_eq!(
        lex_err("x = 99999999999999999999999"),
        LexErrorKind::InvalidNumber("99999999999999999999999".into())
    );
}

#[test]
fn unexpected_char_is_rejected() {
    assert_eq!(lex_err("x = $"), LexErrorKind::UnexpectedChar('$'));
}

#[test]
fn decorator_marker_is_tokenized() {
    is(
        kinds("@dataclass\nclass Point:\n    x: int\n"),
        &[
            TokenKind::At,
            TokenKind::Ident("dataclass".into()),
            TokenKind::Newline,
            TokenKind::Class,
            TokenKind::Ident("Point".into()),
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::Ident("x".into()),
            TokenKind::Colon,
            TokenKind::Ident("int".into()),
            TokenKind::Newline,
            TokenKind::Dedent(4),
            TokenKind::Eof,
        ],
    );
}

#[test]
fn dedent_mismatch_is_rejected() {
    assert_eq!(
        lex_err("if a:\n        b = 1\n    c = 2\n"),
        LexErrorKind::Indentation("unindent does not match any outer indentation level".into())
    );
}

#[test]
fn spans_track_line_and_column() {
    let tokens = lex("x = 1\ny = \"hi\"\n").unwrap();
    let ident_y = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Ident("y".into()))
        .unwrap();
    assert_eq!(ident_y.span, Span::new(2, 1, 6));

    let str_hi = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Str("hi".into()))
        .unwrap();
    assert_eq!(str_hi.span, Span::new(2, 5, 10));
}

#[test]
fn def_and_for_produce_keywords() {
    is(
        kinds("def f(a, b):\n    for i in range(3):\n        return\n"),
        &[
            TokenKind::Def,
            TokenKind::Ident("f".into()),
            TokenKind::LParen,
            TokenKind::Ident("a".into()),
            TokenKind::Comma,
            TokenKind::Ident("b".into()),
            TokenKind::RParen,
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(4),
            TokenKind::For,
            TokenKind::Ident("i".into()),
            TokenKind::In,
            TokenKind::Range,
            TokenKind::LParen,
            TokenKind::Int(3),
            TokenKind::RParen,
            TokenKind::Colon,
            TokenKind::Newline,
            TokenKind::Indent(8),
            TokenKind::Return,
            TokenKind::Newline,
            TokenKind::Dedent(8),
            TokenKind::Dedent(4),
            TokenKind::Eof,
        ],
    );
}
