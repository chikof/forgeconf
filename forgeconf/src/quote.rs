//! Double-quoted string escaping shared by the template renderer, the writer
//! and the JSON output of the inspect features.

use std::fmt::Write;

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
