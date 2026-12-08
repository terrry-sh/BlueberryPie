//! Stable checker diagnostics (STATIC_ANALYSER.md): `AP1xxx` subset
//! violations, `AP2xxx` type errors, `AP3xxx` import/module-boundary errors.
//! Every diagnostic carries a source span and renders as
//! `file:line:col: APxxxx: message`.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use applepie_token::{Span, Token};

/// A half-open byte range in a UTF-8 source file.
///
/// Construction is checked against the source so consumers can rely on both
/// endpoints being in bounds and on character boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

impl TextRange {
    pub fn checked(source: &str, start: u32, end: u32) -> Option<Self> {
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        (start <= end
            && end <= source.len()
            && source.is_char_boundary(start)
            && source.is_char_boundary(end))
        .then_some(Self {
            start: start as u32,
            end: end as u32,
        })
    }

    pub const fn empty(offset: u32) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }
}

/// Stable checker error codes, grouped by category (STATIC_ANALYSER.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticCode {
    // AP1xxx — subset violations.
    /// Concrete class inheritance (only `Protocol`-derived bases allowed).
    Ap1001,
    /// Unannotated parameter.
    Ap1002,
    /// Reserved: unannotated return type. Superseded by return-type inference
    /// (a function's return type is inferred from its body; ambiguous
    /// inference is `AP2022`). Kept for API stability, not emitted.
    Ap1003,
    /// Reserved: unannotated public variable. Superseded by variable
    /// inference (module/function locals infer; ambiguous inference is
    /// `AP2012`). Kept for API stability, not emitted.
    Ap1004,
    /// Unannotated class field (dataclass-style record members stay explicit).
    Ap1005,
    /// `Any` use (imported or written).
    Ap1006,
    /// Dynamic attribute mutation (`setattr`/`getattr`/`delattr`).
    Ap1007,
    /// Star import (`from m import *`).
    Ap1008,
    /// Generic annotation with omitted parameters (bare `list`, bare
    /// `Final`, `Callable[..., R]`): no static type can be recovered.
    Ap1009,
    /// Declaration outside module scope (`def`/`class` nested in another
    /// body): such bindings never resolve statically.
    Ap1010,
    /// Invalid generic declaration or application: duplicate type-parameter
    /// names, a type parameter on a `Protocol` base, or a bounds/constraint
    /// clause.
    Ap1011,
    /// Quoted (deferred) annotation (`x: "C"`): a runtime-evaluated forward
    /// reference, i.e. a dynamic mechanism the subset does not model.
    Ap1012,
    /// A call expansion whose exact shape is not statically available. Fixed
    /// tuples and TypedDict keyword sets are supported; arbitrary iterables
    /// and mappings fail closed.
    Ap1013,
    /// Predicate body does not prove its TypeIs/TypeGuard narrowing contract.
    Ap1014,

    // AP2xxx — type errors.
    /// Unresolved name.
    Ap2001,
    /// Read of a local that may be unassigned on the current path
    /// (definite-assignment analysis).
    Ap2002,
    /// Assignment type mismatch against a declared type.
    Ap2010,
    /// Plain assignment to an already-typed name with a mismatched value.
    Ap2011,
    /// Ambiguous local inference (no single unambiguous type).
    Ap2012,
    /// Return value does not match the declared return type.
    Ap2020,
    /// Return with no value where a non-`None` type is declared.
    Ap2021,
    /// Cannot infer a unique return type from the function body (no `->`
    /// annotation present); an explicit return type is required.
    Ap2022,
    /// Call arity mismatch.
    Ap2030,
    /// Call argument type mismatch.
    Ap2031,
    /// Cannot infer a unique type for a function's type parameter from the
    /// call arguments (unsolved or conflicting bindings).
    Ap2032,
    /// Unknown class field on `self`.
    Ap2040,
    /// Assignment to a `Final` field outside `__init__`.
    Ap2041,
    /// Assignment to a `ClassVar` field through an instance or method: the
    /// typing spec reserves class-variable writes for the class body.
    Ap2042,
    /// Operation on incompatible operand types.
    Ap2050,
    /// Subscript index/key type mismatch.
    Ap2060,

    // AP21xx — protocol definition and conformance errors.
    /// Concrete class derived from a protocol is missing a required member.
    Ap2101,
    /// A required protocol member exists but its type/signature is incompatible.
    Ap2102,
    /// A protocol body contains a non-declaration statement.
    Ap2103,
    /// Invalid protocol inheritance graph (M15): a base cycle among
    /// protocols, a class listing itself as a base, or a duplicated base.
    Ap2104,

    // AP22xx — flow sensitivity / field initialization / mutation safety.
    /// Field not initialized on every path through `__init__`.
    Ap2201,
    /// Read of a field before it is definitely initialized in `__init__`.
    Ap2202,
    /// Field assignment value does not match the field's declared type.
    Ap2203,
    /// Declared non-`None` return type but the body can fall off the end.
    Ap2204,
    /// A class declares the same field or method name more than once: the
    /// record layout would be ambiguous.
    Ap2205,

    // AP3xxx — import/module-boundary errors.
    /// Unresolved import.
    Ap3001,
    /// Invalid package-relative import.
    Ap3002,
    /// Imported `typing` name is not part of the allowed surface.
    Ap3003,

    // AP0xxx — front-end (lex/parse) errors.
    /// Source did not parse as the checked subset.
    Ap0001,
}

impl DiagnosticCode {
    /// The stable `APxxxx` spelling.
    pub fn code(self) -> &'static str {
        match self {
            DiagnosticCode::Ap1001 => "AP1001",
            DiagnosticCode::Ap1002 => "AP1002",
            DiagnosticCode::Ap1003 => "AP1003",
            DiagnosticCode::Ap1004 => "AP1004",
            DiagnosticCode::Ap1005 => "AP1005",
            DiagnosticCode::Ap1006 => "AP1006",
            DiagnosticCode::Ap1007 => "AP1007",
            DiagnosticCode::Ap1008 => "AP1008",
            DiagnosticCode::Ap1009 => "AP1009",
            DiagnosticCode::Ap1010 => "AP1010",
            DiagnosticCode::Ap1011 => "AP1011",
            DiagnosticCode::Ap1012 => "AP1012",
            DiagnosticCode::Ap1013 => "AP1013",
            DiagnosticCode::Ap1014 => "AP1014",
            DiagnosticCode::Ap2001 => "AP2001",
            DiagnosticCode::Ap2002 => "AP2002",
            DiagnosticCode::Ap2010 => "AP2010",
            DiagnosticCode::Ap2011 => "AP2011",
            DiagnosticCode::Ap2012 => "AP2012",
            DiagnosticCode::Ap2020 => "AP2020",
            DiagnosticCode::Ap2021 => "AP2021",
            DiagnosticCode::Ap2022 => "AP2022",
            DiagnosticCode::Ap2030 => "AP2030",
            DiagnosticCode::Ap2031 => "AP2031",
            DiagnosticCode::Ap2032 => "AP2032",
            DiagnosticCode::Ap2040 => "AP2040",
            DiagnosticCode::Ap2041 => "AP2041",
            DiagnosticCode::Ap2042 => "AP2042",
            DiagnosticCode::Ap2050 => "AP2050",
            DiagnosticCode::Ap2060 => "AP2060",
            DiagnosticCode::Ap2101 => "AP2101",
            DiagnosticCode::Ap2102 => "AP2102",
            DiagnosticCode::Ap2103 => "AP2103",
            DiagnosticCode::Ap2104 => "AP2104",
            DiagnosticCode::Ap2201 => "AP2201",
            DiagnosticCode::Ap2202 => "AP2202",
            DiagnosticCode::Ap2203 => "AP2203",
            DiagnosticCode::Ap2204 => "AP2204",
            DiagnosticCode::Ap2205 => "AP2205",
            DiagnosticCode::Ap3001 => "AP3001",
            DiagnosticCode::Ap3002 => "AP3002",
            DiagnosticCode::Ap3003 => "AP3003",
            DiagnosticCode::Ap0001 => "AP0001",
        }
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code())
    }
}

/// A checker diagnostic: code, human message, and the offending span.
#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    pub span: Span,
    range: TextRange,
    rule_id: Option<String>,
    remedy: Option<String>,
    related: Vec<RelatedLocation>,
}

/// A secondary source location that explains a diagnostic in another file.
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedLocation {
    pub path: PathBuf,
    pub message: String,
    pub span: Span,
    range: TextRange,
}

impl RelatedLocation {
    pub(crate) fn new(
        path: impl AsRef<Path>,
        message: impl Into<String>,
        span: Span,
        source: &str,
    ) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            message: message.into(),
            span,
            range: source_range_for_span(source, span),
        }
    }

    pub const fn range(&self) -> TextRange {
        self.range
    }
}

impl Diagnostic {
    pub fn new(code: DiagnosticCode, message: impl Into<String>, span: Span) -> Self {
        Self {
            code,
            message: message.into(),
            span,
            range: TextRange::empty(span.offset),
            rule_id: None,
            remedy: None,
            related: Vec::new(),
        }
    }

    /// The checked half-open byte range of the offending source spelling.
    pub const fn range(&self) -> TextRange {
        self.range
    }

    pub(crate) fn set_range(&mut self, range: TextRange) {
        self.range = range;
    }

    pub fn rule_id(&self) -> Option<&str> {
        self.rule_id.as_deref()
    }

    pub fn remedy(&self) -> Option<&str> {
        self.remedy.as_deref()
    }

    pub fn related(&self) -> &[RelatedLocation] {
        &self.related
    }

    /// Heap payload retained by this diagnostic, excluding its inline value.
    ///
    /// This is used by bounded host caches. Capacities are counted rather
    /// than lengths so spare allocation cannot escape the cache budget.
    pub(crate) fn retained_heap_bytes(&self) -> usize {
        self.message
            .capacity()
            .saturating_add(self.rule_id.as_ref().map_or(0, String::capacity))
            .saturating_add(self.remedy.as_ref().map_or(0, String::capacity))
            .saturating_add(
                self.related
                    .capacity()
                    .saturating_mul(std::mem::size_of::<RelatedLocation>()),
            )
            .saturating_add(self.related.iter().fold(0usize, |total, related| {
                total
                    .saturating_add(related.path.capacity())
                    .saturating_add(related.message.capacity())
            }))
    }

    pub(crate) fn set_rule_id(&mut self, rule_id: impl Into<String>) {
        self.rule_id = Some(rule_id.into());
    }

    pub(crate) fn set_remedy(&mut self, remedy: impl Into<String>) {
        self.remedy = Some(remedy.into());
    }

    pub(crate) fn add_related(&mut self, related: RelatedLocation) {
        self.related.push(related);
    }

    /// Render as `file:line:col: APxxxx: message`.
    pub fn render(&self, file: &str) -> String {
        format!(
            "{}:{}:{}: {}: {}",
            file, self.span.line, self.span.col, self.code, self.message
        )
    }
}

/// Attach concrete source ranges to diagnostics created from legacy start
/// spans. Prefer the lexer's exact source spelling; for lexer/parser failures
/// without a token, cover one complete Unicode scalar when possible.
pub(crate) fn attach_source_ranges(source: &str, diagnostics: &mut [Diagnostic]) {
    let tokens = applepie_lexer::lex(source).unwrap_or_default();
    for diagnostic in diagnostics {
        diagnostic.set_range(source_range_from_tokens(source, diagnostic.span, &tokens));
    }
}

fn source_range_for_span(source: &str, span: Span) -> TextRange {
    let tokens = applepie_lexer::lex(source).unwrap_or_default();
    source_range_from_tokens(source, span, &tokens)
}

fn source_range_from_tokens(source: &str, span: Span, tokens: &[Token]) -> TextRange {
    let start = span.offset;
    let token_end = tokens
        .iter()
        .find(|token| token.span.offset == start && token.end_offset > start)
        .map(|token| token.end_offset);
    let fallback_end = usize::try_from(start)
        .ok()
        .filter(|offset| *offset < source.len() && source.is_char_boundary(*offset))
        .and_then(|offset| {
            source[offset..]
                .chars()
                .next()
                .map(|ch| offset + ch.len_utf8())
        })
        .and_then(|end| u32::try_from(end).ok())
        .unwrap_or(start);
    TextRange::checked(source, start, token_end.unwrap_or(fallback_end))
        .unwrap_or_else(|| TextRange::empty(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_ranges_reject_invalid_utf8_boundaries_and_bounds() {
        let source = "café";
        assert_eq!(
            TextRange::checked(source, 0, 5),
            Some(TextRange { start: 0, end: 5 })
        );
        assert_eq!(TextRange::checked(source, 0, 4), None);
        assert_eq!(TextRange::checked(source, 5, 6), None);
        assert_eq!(TextRange::checked(source, 4, 3), None);
    }

    #[test]
    fn source_ranges_use_lexed_spelling_not_decoded_values() {
        let source = "x: int = \"a\\n\"\n";
        let mut diagnostics = vec![Diagnostic::new(
            DiagnosticCode::Ap2010,
            "mismatch",
            Span::new(1, 10, 9),
        )];
        attach_source_ranges(source, &mut diagnostics);
        assert_eq!(diagnostics[0].range(), TextRange { start: 9, end: 14 });
    }
}
