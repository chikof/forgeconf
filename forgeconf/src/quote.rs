//! Double-quoted string escaping shared by the template renderer, the writer
//! and the JSON output of the inspect features.

use std::fmt::Write;

#[cfg(feature = "write")]
use crate::Shape;

/// `text` as a double-quoted string with JSON escapes, which TOML, JSON and
/// YAML all read the same way.
#[cfg_attr(
    not(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))),
    allow(dead_code, reason = "read by the template renderer and the inspect module")
)]
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_quoted(&mut out, text);
    out
}

/// Append `text` as a double-quoted string with JSON escapes.
#[cfg_attr(
    not(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))),
    allow(dead_code, reason = "read by the writer and the inspect module")
)]
pub(crate) fn push_quoted(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            },
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, the number grammar all
/// three formats share.
#[cfg(feature = "write")]
pub(crate) fn is_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes
            .iter()
            .skip(from)
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut end = usize::from(bytes.first() == Some(&b'-'));
    match bytes.get(end) {
        Some(b'0') => end += 1,
        Some(b'1'..=b'9') => end += 1 + digits(end + 1),
        _ => return false,
    }
    if bytes.get(end) == Some(&b'.') {
        match digits(end + 1) {
            0 => return false,
            n => end += 1 + n,
        }
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        end += 1;
        if matches!(bytes.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        match digits(end) {
            0 => return false,
            n => end += n,
        }
    }
    end == bytes.len()
}

#[cfg(feature = "write")]
pub(crate) fn is_bool(text: &str) -> bool {
    text == "true" || text == "false"
}

/// Whether `text` is written without quotes for a field of `shape`: scalars
/// are text, so a bare `8080` and a quoted `"8080"` load the same, and quoting
/// only keeps text that looks like a number or a boolean from being read as
/// something else by a type that wants a string.
#[cfg(feature = "write")]
pub(crate) fn is_bare(text: &str, shape: Shape) -> bool {
    match shape {
        Shape::Bool => is_bool(text),
        Shape::Scalar("string" | "char" | "path") => false,
        Shape::Scalar(_) => is_number(text),
        _ => is_bool(text) || is_number(text),
    }
}
