//! Adding a key that the file does not hold: the commented template line for
//! it is switched on, or the key is appended to its table.
//!
//! Like the other scanners in the editor these read lines, not syntax trees.
//! A wrong guess shows up as a result that does not parse or that differs
//! from the old tree plus the new key, which the caller turns into an error.

#[cfg(feature = "yaml")]
use std::ops::Range;

use super::{FileFormat, quoted_end};

/// `text` with `key` set to `shown` (both as the file spells them) in the
/// table at `parents`. `anchor` is the offset where the parser says that
/// table starts; only JSON needs it.
pub(super) fn add_key(
    format: FileFormat,
    text: &str,
    #[cfg_attr(
        not(any(feature = "toml", feature = "yaml")),
        allow(unused_variables, reason = "only TOML and YAML find their table by name")
    )]
    parents: &[&str],
    #[cfg_attr(
        not(feature = "json"),
        allow(unused_variables, reason = "only JSON finds its table by offset")
    )]
    anchor: Option<usize>,
    key: &str,
    shown: &str,
) -> Result<String, &'static str> {
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => toml_add(text, parents, key, shown),
        #[cfg(feature = "json")]
        FileFormat::Json => json_add(text, anchor, key, shown),
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => yaml_add(text, parents, key, shown),
    }
}

fn eol(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// One line of the text. `body` leaves out the line terminator.
#[cfg(any(feature = "toml", feature = "yaml"))]
struct Line<'t> {
    start: usize,
    end: usize,
    body: &'t str,
}

/// The lines of `text`, after a leading byte-order mark.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn lines(text: &str) -> Vec<Line<'_>> {
    let mut start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let mut out = Vec::new();
    for raw in text.get(start..).unwrap_or("").split_inclusive('\n') {
        let end = start + raw.len();
        out.push(Line {
            start,
            end,
            body: raw.trim_end_matches(['\n', '\r']),
        });
        start = end;
    }
    out
}

/// `text` with `line` as a new line at `at`, which starts a line or is the
/// end of the text, followed by a blank line when `gap` is set.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn insert_line(text: &str, at: usize, line: &str, gap: bool) -> Result<String, &'static str> {
    const OUTSIDE: &str = "the position lies outside the text";
    let (head, tail) = (text.get(..at).ok_or(OUTSIDE)?, text.get(at..).ok_or(OUTSIDE)?);
    let eol = eol(text);
    let mut out = String::with_capacity(text.len() + line.len() + 2 * eol.len());
    out.push_str(head);
    if !head.is_empty() && !head.ends_with('\n') {
        out.push_str(eol);
    }
    out.push_str(line);
    out.push_str(eol);
    if gap {
        out.push_str(eol);
    }
    out.push_str(tail);
    Ok(out)
}

/// `text` with the body of `line` replaced by `new`; its terminator stays.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn replace_line(text: &str, line: &Line<'_>, new: &str) -> Result<String, &'static str> {
    let head = text.get(..line.start);
    let tail = text.get(line.start + line.body.len()..);
    let (Some(head), Some(tail)) = (head, tail) else {
        return Err("the line lies outside the text");
    };
    Ok([head, new, tail].concat())
}

/// The blanks that start `text`.
#[cfg(any(feature = "toml", feature = "json"))]
fn leading_blanks(text: &str) -> &str {
    text.get(..text.len() - text.trim_start_matches([' ', '\t']).len())
        .unwrap_or("")
}

/// Whether the text of a commented line, taken as a line of the file, is a
/// template line: a placeholder such as `<string>` or `[<string>]` for the
/// value, or a key and value the format reads.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn template_value(line: &str, value: &str, format: FileFormat) -> bool {
    let bare = value.trim().trim_start_matches('[').trim_end_matches(']');
    (bare.starts_with('<') && bare.ends_with('>'))
        || crate::format::parse_source(line, format, "<comment>").is_ok()
}

/// The line index a new key goes to so that it lands above the table that
/// starts at `stop` and above the comment lines attached to it. A comment
/// block that opens the file stays first.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn above_block(is_comment: impl Fn(usize) -> bool, stop: usize, first: usize) -> usize {
    let mut at = stop;
    while at > first && is_comment(at - 1) {
        at -= 1;
    }
    if at == 0 && stop > 0 { stop } else { at }
}

/// What a TOML line is, as far as finding the end of a table needs.
#[cfg(feature = "toml")]
enum TomlLine<'t> {
    Blank,
    Comment,
    /// A `[header]` with its key parts, or `None` for a `[[header]]`.
    Header(Option<Vec<&'t str>>),
    /// A `#[header]` or `#[[header]]` that a template left commented out.
    CommentedHeader,
    /// A line that starts a `key = value` pair.
    Value,
    /// A line inside a value that spans lines.
    Inside,
}

/// Where a value that spans lines is still open.
#[cfg(feature = "toml")]
#[derive(Default)]
struct Open {
    /// The quote byte of the multi-line string being read.
    multiline: Option<u8>,
    /// Unclosed `[` and `{` of an array or inline table.
    depth: u32,
}

/// Follow `line` through strings and brackets, leaving in `open` what is
/// still unclosed at its end.
#[cfg(feature = "toml")]
fn track(line: &str, open: &mut Open) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if let Some(quote) = open.multiline {
            if byte == b'\\' && quote == b'"' {
                i += 2;
            } else if byte == quote && bytes.get(i..i + 3) == Some(&[quote; 3][..]) {
                open.multiline = None;
                i += 3;
            } else {
                i += 1;
            }
            continue;
        }
        match byte {
            b'#' => return,
            b'"' | b'\'' if bytes.get(i..i + 3) == Some(&[byte; 3][..]) => {
                open.multiline = Some(byte);
                i += 3;
            },
            b'"' | b'\'' => match quoted_end(line, i, byte == b'"', false) {
                Some(end) => i = end,
                None => return,
            },
            b'[' | b'{' => {
                open.depth += 1;
                i += 1;
            },
            b']' | b'}' => {
                open.depth = open.depth.saturating_sub(1);
                i += 1;
            },
            _ => i += 1,
        }
    }
}

#[cfg(feature = "toml")]
fn toml_lines<'t>(rows: &[Line<'t>]) -> Result<Vec<TomlLine<'t>>, &'static str> {
    let mut open = Open::default();
    let mut kinds = Vec::with_capacity(rows.len());
    for row in rows {
        let trimmed = row.body.trim_start_matches([' ', '\t']);
        let kind = if open.multiline.is_some() || open.depth > 0 {
            track(row.body, &mut open);
            TomlLine::Inside
        } else if trimmed.is_empty() {
            TomlLine::Blank
        } else if trimmed.starts_with('#') {
            let header = trimmed
                .strip_prefix('#')
                .filter(|rest| rest.starts_with('['))
                .and_then(|rest| super::header_parts(rest, 0));
            if header.is_some() { TomlLine::CommentedHeader } else { TomlLine::Comment }
        } else if trimmed.starts_with('[') {
            let (parts, array) =
                super::header_parts(row.body, 0).ok_or("a table header could not be read")?;
            TomlLine::Header((!array).then(|| parts.into_iter().map(|(name, _)| name).collect()))
        } else {
            track(row.body, &mut open);
            TomlLine::Value
        };
        kinds.push(kind);
    }
    Ok(kinds)
}

#[cfg(feature = "toml")]
fn toml_add(text: &str, parents: &[&str], key: &str, shown: &str) -> Result<String, &'static str> {
    let rows = lines(text);
    let kinds = toml_lines(&rows)?;

    let header = if parents.is_empty() {
        None
    } else {
        let at = kinds.iter().position(
            |kind| matches!(kind, TomlLine::Header(Some(parts)) if parts.as_slice() == parents),
        );
        Some(at.ok_or("the table has no header of its own")?)
    };
    let first = header.map_or(0, |at| at + 1);
    let stop = kinds
        .iter()
        .enumerate()
        .skip(first)
        .find_map(|(index, kind)| {
            matches!(kind, TomlLine::Header(_) | TomlLine::CommentedHeader).then_some(index)
        })
        .unwrap_or(kinds.len());
    let region = first..stop;

    let template = region.clone().find(|&index| {
        let Some((TomlLine::Comment, row)) = kinds.get(index).zip(rows.get(index)) else {
            return false;
        };
        let line = row
            .body
            .trim_start_matches([' ', '\t'])
            .strip_prefix('#')
            .unwrap_or("");
        let value = line
            .strip_prefix(key)
            .map(|rest| rest.trim_start_matches([' ', '\t']))
            .and_then(|rest| rest.strip_prefix('='));
        value.is_some_and(|value| template_value(line, value, FileFormat::Toml))
    });
    if let Some(row) = template.and_then(|index| rows.get(index)) {
        let line = format!("{}{key} = {shown}", leading_blanks(row.body));
        return replace_line(text, row, &line);
    }

    let line = format!("{key} = {shown}");
    let last = region
        .clone()
        .rev()
        .find(|&index| matches!(kinds.get(index), Some(TomlLine::Value | TomlLine::Inside)));
    if let Some(row) = last.and_then(|index| rows.get(index)) {
        return insert_line(text, row.end, &line, false);
    }
    if let Some(row) = header.and_then(|index| rows.get(index)) {
        return insert_line(text, row.end, &line, false);
    }
    if stop < rows.len() {
        let at = above_block(
            |index| matches!(kinds.get(index), Some(TomlLine::Comment | TomlLine::CommentedHeader)),
            stop,
            first,
        );
        let start = rows.get(at).map_or(text.len(), |row| row.start);
        return insert_line(text, start, &line, true);
    }
    insert_line(text, text.len(), &line, false)
}

/// A YAML line with its indentation. Blank lines, comments and document
/// markers are not `live`.
#[cfg(feature = "yaml")]
struct Row<'t> {
    line: Line<'t>,
    indent: usize,
    live: bool,
    comment: bool,
}

#[cfg(feature = "yaml")]
fn yaml_rows(text: &str) -> Vec<Row<'_>> {
    lines(text)
        .into_iter()
        .map(|line| {
            let indent = line.body.len() - line.body.trim_start_matches(' ').len();
            let rest = line.body.get(indent..).unwrap_or("");
            let comment = rest.starts_with('#');
            let marker = ["---", "..."].iter().any(|marker| {
                rest.strip_prefix(marker)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
            });
            let live = !rest.trim_end().is_empty() && !comment && !marker;
            Row { line, indent, live, comment }
        })
        .collect()
}

/// The key a block mapping line holds and the text after its colon.
#[cfg(feature = "yaml")]
fn yaml_key<'t>(row: &Row<'t>) -> Option<(&'t str, &'t str)> {
    let body = row.line.body;
    let rest = body.get(row.indent..)?;
    match rest.bytes().next()? {
        quote @ (b'"' | b'\'') => {
            let end = quoted_end(body, row.indent, quote == b'"', false)?;
            let name = body.get(row.indent + 1..end - 1)?;
            let after = body
                .get(end..)?
                .trim_start_matches([' ', '\t'])
                .strip_prefix(':')?;
            (!name.contains('\\')).then_some((name, after))
        },
        b'-' if rest
            .get(1..)
            .is_none_or(|tail| tail.is_empty() || tail.starts_with(' ')) =>
        {
            None
        },
        _ => {
            let colon = rest.char_indices().find_map(|(index, c)| {
                let tail = rest.get(index + 1..)?;
                (c == ':' && (tail.is_empty() || tail.starts_with([' ', '\t']))).then_some(index)
            })?;
            Some((rest.get(..colon)?.trim_end(), rest.get(colon + 1..)?))
        },
    }
}

#[cfg(feature = "yaml")]
fn yaml_add(text: &str, parents: &[&str], key: &str, shown: &str) -> Result<String, &'static str> {
    let rows = yaml_rows(text);
    let live_in = |range: &Range<usize>| {
        range
            .clone()
            .find(|&index| rows.get(index).is_some_and(|row| row.live))
    };
    let mut region = 0..rows.len();
    for parent in parents {
        let level = live_in(&region)
            .and_then(|index| rows.get(index))
            .map(|row| row.indent)
            .ok_or("the table was not found in the text")?;
        let at = region
            .clone()
            .find(|&index| {
                rows.get(index).is_some_and(|row| {
                    row.live
                        && row.indent == level
                        && yaml_key(row).is_some_and(|(name, _)| name == *parent)
                })
            })
            .ok_or("the table was not found in the text")?;
        let held = rows
            .get(at)
            .and_then(yaml_key)
            .map_or("", |(_, after)| after);
        if !held.trim().is_empty() && !held.trim_start().starts_with('#') {
            return Err("the table is written inline");
        }
        let end = (at + 1..region.end)
            .find(|&index| {
                rows.get(index)
                    .is_some_and(|row| row.live && row.indent <= level)
            })
            .unwrap_or(region.end);
        region = at + 1..end;
    }
    let level = match live_in(&region).and_then(|index| rows.get(index)) {
        Some(row) => row.indent,
        None if parents.is_empty() => 0,
        None => return Err("the table holds no keys"),
    };

    let pad = " ".repeat(level);
    let stop = region.clone().find(|&index| {
        rows.get(index)
            .is_some_and(|row| commented_table(row, level))
    });
    let region = region.start..stop.unwrap_or(region.end);

    let template = region.clone().find(|&index| {
        let Some(row) = rows.get(index).filter(|row| row.comment) else {
            return false;
        };
        let line = row.line.body.strip_prefix('#').unwrap_or("");
        let value = line
            .strip_prefix(pad.as_str())
            .and_then(|rest| rest.strip_prefix(key))
            .and_then(|rest| rest.strip_prefix(':'));
        value.is_some_and(|value| template_value(line, value, FileFormat::Yaml))
    });
    let line = format!("{pad}{key}: {shown}");
    if let Some(row) = template.and_then(|index| rows.get(index)) {
        return replace_line(text, &row.line, &line);
    }
    let last = region
        .clone()
        .rev()
        .find(|&index| rows.get(index).is_some_and(|row| row.live));
    if let Some(row) = last.and_then(|index| rows.get(index)) {
        return insert_line(text, row.line.end, &line, false);
    }
    if let Some(stop) = stop {
        let at =
            above_block(|index| rows.get(index).is_some_and(|row| row.comment), stop, region.start);
        let start = rows.get(at).map_or(text.len(), |row| row.line.start);
        return insert_line(text, start, &line, true);
    }
    insert_line(text, text.len(), &line, false)
}

/// Whether `row` is a commented-out table a template left behind: `#key:`
/// with nothing after the colon, indented no deeper than the keys of the
/// mapping at `level`, so it would end that mapping if it were live.
#[cfg(feature = "yaml")]
fn commented_table(row: &Row<'_>, level: usize) -> bool {
    let Some(rest) = row
        .comment
        .then(|| row.line.body.strip_prefix('#'))
        .flatten()
    else {
        return false;
    };
    let indent = rest.len() - rest.trim_start_matches(' ').len();
    let probe = Row {
        line: Line { start: 0, end: 0, body: rest },
        indent,
        live: true,
        comment: false,
    };
    indent <= level
        && yaml_key(&probe)
            .is_some_and(|(name, after)| after.trim().is_empty() && !name.contains(' '))
}

#[cfg(feature = "json")]
fn json_add(
    text: &str,
    anchor: Option<usize>,
    key: &str,
    shown: &str,
) -> Result<String, &'static str> {
    const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];
    let open = anchor.ok_or("the position of the object is unknown")?;
    let bytes = text.as_bytes();
    if bytes.get(open) != Some(&b'{') {
        return Err("the object does not start where the parser says");
    }
    let mut depth = 0_u32;
    let mut boundary = open + 1;
    let mut i = open;
    let close = loop {
        match bytes.get(i) {
            None => return Err("the object is not closed"),
            Some(b'"') => {
                i = quoted_end(text, i, true, false).ok_or("the string is not terminated")?;
                continue;
            },
            Some(b'{' | b'[') => depth += 1,
            Some(b'}' | b']') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break i;
                }
            },
            Some(b',') if depth == 1 => boundary = i + 1,
            Some(_) => {},
        }
        i += 1;
    };
    let inner = text
        .get(open + 1..close)
        .ok_or("the object lies outside the text")?;
    if inner.trim_matches(BLANKS).is_empty() {
        let line_start = text
            .get(..open)
            .and_then(|head| head.rfind('\n'))
            .map_or(0, |at| at + 1);
        let indent = leading_blanks(text.get(line_start..open).unwrap_or(""));
        let eol = eol(text);
        let (head, tail) = (text.get(..open), text.get(close + 1..));
        let (Some(head), Some(tail)) = (head, tail) else {
            return Err("the object lies outside the text");
        };
        return Ok(format!("{head}{{{eol}{indent}  {key}: {shown}{eol}{indent}}}{tail}"));
    }

    let member = text
        .get(boundary..close)
        .ok_or("the object lies outside the text")?;
    let lead = member
        .get(..member.len() - member.trim_start_matches(BLANKS).len())
        .unwrap_or("");
    let key_start = boundary + lead.len();
    let key_end = quoted_end(text, key_start, true, false).ok_or("the last key was not found")?;
    let after_key = text
        .get(key_end..close)
        .ok_or("the object lies outside the text")?;
    let colon = after_key.trim_start_matches(BLANKS);
    if !colon.starts_with(':') {
        return Err("the last key has no colon");
    }
    let value = colon.get(1..).unwrap_or("").trim_start_matches(BLANKS);
    let sep = after_key
        .get(..after_key.len() - value.len())
        .unwrap_or(":");
    let end = open + 1 + inner.trim_end_matches(BLANKS).len();
    let (head, tail) = (text.get(..end), text.get(end..));
    let (Some(head), Some(tail)) = (head, tail) else {
        return Err("the object lies outside the text");
    };
    Ok(format!("{head},{lead}{key}{sep}{shown}{tail}"))
}
