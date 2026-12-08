//! Conversion of ApplePie checker diagnostics into LSP `Diagnostic`s.
//!
//! The checker reports 1-based line/column byte positions; LSP wants 0-based
//! UTF-16 line/character positions, computed from the byte offset so
//! non-ASCII identifiers stay aligned.

#![forbid(unsafe_code)]

use applepie_checker::Diagnostic;
use serde_json::{json, Value};
use std::path::Path;

/// Convert a byte offset into a 0-based (line, UTF-16 character) pair.
pub fn position_at(source: &str, offset: u32) -> (u32, u32) {
    let mut offset = (offset as usize).min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|b| *b == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map_or(0, |i| i + 1);
    let character = source[line_start..offset].encode_utf16().count() as u32;
    (line, character)
}

/// Convert a 0-based (line, UTF-16 character) LSP position into a byte offset.
/// Clamps to the end of the line / source.
pub fn position_to_offset(source: &str, line: u32, character: u32) -> u32 {
    let mut offset = 0usize;
    for _ in 0..line {
        match source[offset..].find('\n') {
            Some(rel) => offset += rel + 1,
            None => return source.len() as u32,
        }
    }
    let mut units = 0u32;
    for ch in source[offset..].chars() {
        if ch == '\n' || units >= character {
            break;
        }
        units += ch.len_utf16() as u32;
        offset += ch.len_utf8();
    }
    offset as u32
}

/// Render every checker diagnostic as an LSP `Diagnostic`, converting both
/// endpoints of its checked byte range to UTF-16 positions.
pub fn checker_to_lsp(diagnostics: &[Diagnostic], source: &str) -> Vec<Value> {
    checker_to_lsp_with_sources(diagnostics, source, &|_| None)
}

/// Convert diagnostics with a source resolver for cross-file related
/// locations. The resolver keeps filesystem/overlay access at the LSP
/// boundary while checker metadata remains byte-range based.
pub fn checker_to_lsp_with_sources(
    diagnostics: &[Diagnostic],
    source: &str,
    related_source: &impl Fn(&Path) -> Option<String>,
) -> Vec<Value> {
    diagnostics
        .iter()
        .map(|d| {
            let range = d.range();
            let (line, character) = position_at(source, range.start);
            let (end_line, end_character) = position_at(source, range.end);
            let mut rendered = json!({
                "range": {
                    "start": { "line": line, "character": character },
                    "end": { "line": end_line, "character": end_character },
                },
                "severity": 1,
                "code": d.code.code(),
                "source": "applepie",
                "message": d.message,
            });
            if let Some(object) = rendered.as_object_mut() {
                let related = d
                    .related()
                    .iter()
                    .filter_map(|related| {
                        let source = related_source(&related.path)?;
                        let range = related.range();
                        let (line, character) = position_at(&source, range.start);
                        let (end_line, end_character) = position_at(&source, range.end);
                        Some(json!({
                            "location": {
                                "uri": file_uri(&related.path),
                                "range": {
                                    "start": { "line": line, "character": character },
                                    "end": { "line": end_line, "character": end_character },
                                },
                            },
                            "message": related.message,
                        }))
                    })
                    .collect::<Vec<_>>();
                if !related.is_empty() {
                    object.insert("relatedInformation".into(), Value::Array(related));
                }
                if d.rule_id().is_some() || d.remedy().is_some() {
                    object.insert(
                        "data".into(),
                        json!({
                            "ruleId": d.rule_id(),
                            "remedy": d.remedy(),
                        }),
                    );
                }
            }
            rendered
        })
        .collect()
}

fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'.' | b'_' | b'~') {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(&mut uri, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_at_counts_lines_and_utf16_units() {
        assert_eq!(position_at("", 0), (0, 0));
        assert_eq!(position_at("x: int = 5\n", 4), (0, 4));
        assert_eq!(position_at("x: int = 5\ny = 1\n", 13), (1, 2));
    }

    #[test]
    fn position_at_handles_non_ascii_before_the_offset() {
        // "café" is 5 bytes but 4 UTF-16 code units.
        let src = "x = \"café\"\n";
        assert_eq!(position_at(src, 9), (0, 8));
    }

    #[test]
    fn position_round_trips_through_utf16() {
        let src = "café = 1\nx = café + 1\n";
        for (line, character) in [
            (0, 0),
            (0, 2),
            (1, 3),
            (1, 7), // over `+`
            (1, 8),
        ] {
            let offset = position_to_offset(src, line, character);
            assert_eq!(position_at(src, offset), (line, character), "round-trip");
        }
    }

    #[test]
    fn position_to_offset_clamps_past_the_end() {
        let src = "x = 1\n";
        assert_eq!(position_to_offset(src, 0, 99), 5); // end of line 0
        assert_eq!(position_to_offset(src, 99, 0), 6); // past EOF
    }

    #[test]
    fn checker_diagnostics_render_as_lsp() {
        let diags = applepie_checker::check_source("x: int = \"s\"\n");
        assert_eq!(diags.len(), 1);
        let lsp = checker_to_lsp(&diags, "x: int = \"s\"\n");
        assert_eq!(lsp[0]["code"], "AP2010");
        assert_eq!(lsp[0]["range"]["start"]["line"], 0);
        assert_eq!(lsp[0]["range"]["start"]["character"], 0);
        assert_eq!(lsp[0]["range"]["end"]["character"], 1);
        assert_eq!(lsp[0]["severity"], 1);
        assert_eq!(lsp[0]["source"], "applepie");
        assert!(lsp[0]["message"].as_str().unwrap().contains("int"));
    }

    #[test]
    fn diagnostic_endpoints_preserve_a_unicode_scalar() {
        let src = "café: int = \"bad\"\n";
        let diags = applepie_checker::check_source(src);
        let lsp = checker_to_lsp(&diags, src);
        assert_eq!(lsp[0]["range"]["start"]["character"], 3);
        assert_eq!(lsp[0]["range"]["end"]["character"], 4);
    }

    #[test]
    fn newer_subset_codes_render_generically() {
        // AP2205 was added after the LSP mapping existed; the conversion is
        // code-agnostic, so new diagnostics surface without changes here.
        let src = "class C:\n    v: int\n    v: str = \"s\"\n";
        let diags = applepie_checker::check_source(src);
        assert_eq!(diags.len(), 1);
        let lsp = checker_to_lsp(&diags, src);
        assert_eq!(lsp[0]["code"], "AP2205");
        assert_eq!(lsp[0]["range"]["start"]["line"], 2);
        assert_eq!(lsp[0]["severity"], 1);
    }
}
