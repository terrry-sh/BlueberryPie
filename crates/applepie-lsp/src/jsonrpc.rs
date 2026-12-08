//! Minimal JSON-RPC 2.0 for the LSP: message types and the
//! Content-Length-framed stream transport used by the Language Server
//! Protocol.
//!
//! Only the message shapes the ApplePie server needs are modeled; everything
//! else travels as untyped `serde_json::Value` params/results.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// A JSON-RPC message id: an integer or a string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    String(String),
}

/// A request: expects a response carrying the same `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: Id,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// A notification: fire-and-forget, no response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// A response to a request, or an error response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ResponseError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Any JSON-RPC message on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Request(Request),
    Response(Response),
    Notification(Notification),
}

/// Read one Content-Length-framed message body from `reader`. `Ok(None` on
/// clean end-of-input.
pub fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut content_length: Option<usize> = None;
    let mut header_budget = MAX_HEADER_BYTES;
    let mut saw_header = false;
    loop {
        let Some(line) = read_bounded_header_line(reader, &mut header_budget)? else {
            return if saw_header {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "message ended before header terminator",
                ))
            } else {
                Ok(None)
            };
        };
        saw_header = true;
        let line = line.strip_suffix(b"\n").unwrap_or(&line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        let line = std::str::from_utf8(line)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "header is not ASCII"))?;
        if let Some(value) = line.strip_prefix("Content-Length:") {
            if content_length.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate Content-Length header",
                ));
            }
            let length = value.trim().parse::<usize>().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "malformed Content-Length header",
                )
            })?;
            if length > MAX_BODY_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "message body exceeds 4 MiB limit",
                ));
            }
            content_length = Some(length);
        } else if !line.contains(':') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "malformed message header",
            ));
        }
    }
    let length = content_length.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length header")
    })?;
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let body = String::from_utf8(body)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "message body is not UTF-8"))?;
    Ok(Some(body))
}

fn read_bounded_header_line<R: BufRead>(
    reader: &mut R,
    budget: &mut usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete message header",
                ))
            };
        }
        let count = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |position| position + 1);
        if count > *budget {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message headers exceed 8 KiB limit",
            ));
        }
        let complete = available[count - 1] == b'\n';
        line.extend_from_slice(&available[..count]);
        reader.consume(count);
        *budget -= count;
        if complete {
            return Ok(Some(line));
        }
    }
}

/// Write one Content-Length-framed message to `writer`.
pub fn write_message<W: Write>(writer: &mut W, message: &Message) -> io::Result<()> {
    let body = serde_json::to_string(message).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("cannot serialize message: {e}"),
        )
    })?;
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framing_round_trip() {
        let msg = Message::Request(Request {
            id: Id::Number(1),
            method: "initialize".into(),
            params: serde_json::json!({"capabilities": {}}),
        });
        let mut wire = Vec::new();
        write_message(&mut wire, &msg).unwrap();
        assert!(wire.starts_with(b"Content-Length: "));

        let mut cursor = Cursor::new(wire);
        let body = read_message(&mut cursor).unwrap().unwrap();
        let parsed: Message = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed, msg);
    }

    #[test]
    fn multiple_messages_in_one_stream() {
        let mut wire = Vec::new();
        for i in 0..3 {
            write_message(
                &mut wire,
                &Message::Notification(Notification {
                    method: "textDocument/didOpen".into(),
                    params: serde_json::json!({"version": i}),
                }),
            )
            .unwrap();
        }
        let mut cursor = Cursor::new(wire);
        let mut bodies = Vec::new();
        while let Some(body) = read_message(&mut cursor).unwrap() {
            bodies.push(body);
        }
        assert_eq!(bodies.len(), 3);
        assert_eq!(
            bodies[1],
            r#"{"method":"textDocument/didOpen","params":{"version":1}}"#
        );
    }

    #[test]
    fn missing_content_length_is_an_error() {
        let mut cursor = Cursor::new(b"\r\n{}\r\n");
        assert!(read_message(&mut cursor).is_err());
    }

    #[test]
    fn clean_eof_is_none() {
        let mut cursor = Cursor::new(Vec::new());
        assert!(read_message(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn framing_rejects_oversize_duplicate_and_truncated_inputs() {
        for wire in [
            format!("Content-Length: {}\r\n\r\n", MAX_BODY_BYTES + 1),
            format!("X-Large: {}\r\n\r\n", "x".repeat(MAX_HEADER_BYTES)),
            "Content-Length: 1\r\nContent-Length: 2\r\n\r\nx".into(),
        ] {
            let error = read_message(&mut Cursor::new(wire)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        for wire in ["Content-Length: 1\r\n", "Content-Length: 2\r\n\r\nx"] {
            let error = read_message(&mut Cursor::new(wire)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        }
    }

    #[test]
    fn fragmented_unicode_body_is_read_without_losing_bytes() {
        let body = r#"{"text":"é"}"#;
        let wire = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        let mut reader = io::BufReader::with_capacity(1, Cursor::new(wire));
        assert_eq!(read_message(&mut reader).unwrap(), Some(body.to_string()));
    }

    #[test]
    fn numeric_and_string_ids() {
        let n: Id = serde_json::from_str("7").unwrap();
        let s: Id = serde_json::from_str(r#""abc""#).unwrap();
        assert_eq!(n, Id::Number(7));
        assert_eq!(s, Id::String("abc".into()));
    }
}
