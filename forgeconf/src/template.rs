//! Starter config files rendered from a type's static [`Shape`].

use std::fmt::Write;

use crate::{EnumInfo, FieldInfo, FileFormat, FromNode, Shape};

enum Entry {
    Leaf {
        field: &'static FieldInfo,
        #[cfg_attr(
            not(any(feature = "toml", feature = "yaml")),
            allow(dead_code, reason = "only the commented formats show placeholders")
        )]
        placeholder: String,
    },
    Table {
        field: &'static FieldInfo,
        #[cfg_attr(
            not(any(feature = "toml", feature = "json")),
            allow(dead_code, reason = "YAML headers are always commented out")
        )]
        optional: bool,
        entries: Vec<Entry>,
    },
}

/// Render a commented starter config file for `T` in `format`.
///
/// The text comes from `T`'s [`Shape`] alone, so no value of `T` is needed.
/// TOML and YAML keep every key commented out so uncommenting a line is
/// deleting one `#`; each key carries its doc comment, whether it is required
/// and its default. A table is left live only when `T` cannot load without
/// it. JSON has no comments, so it holds only keys with a literal default and
/// the tables `T` requires. A type that is not a struct yields an empty
/// string (`{}` plus a newline for JSON).
///
/// ```
/// # #[cfg(feature = "toml")]
/// # fn main() {
/// use forgeconf::{Config, FileFormat, template};
///
/// #[derive(Config)]
/// struct App {
///     /// Port to listen on.
///     #[config(default = 8080)]
///     port: u16,
/// }
///
/// let text = template::<App>(FileFormat::Toml);
/// assert_eq!(text, "# Port to listen on.\n#port = 8080\n");
/// # }
/// # #[cfg(not(feature = "toml"))]
/// # fn main() {}
/// ```
#[must_use]
pub fn template<T: FromNode>(format: FileFormat) -> String {
    let (docs, tree) = match T::shape() {
        Shape::Struct(info) => (info.docs(), entries(info.fields())),
        _ => (None, Vec::new()),
    };
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => {
            let mut blocks = Vec::new();
            toml_blocks(&tree, &mut Vec::new(), false, &mut blocks);
            commented_file(docs, blocks)
        },
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => {
            let mut blocks = Vec::new();
            yaml_blocks(&tree, 0, &mut blocks);
            commented_file(docs, blocks)
        },
        #[cfg(feature = "json")]
        FileFormat::Json => {
            let _ = docs;
            let mut out = json_object(&tree, 0);
            out.push('\n');
            out
        },
    }
}

fn entries(fields: &'static [FieldInfo]) -> Vec<Entry> {
    let mut out = Vec::new();
    for field in fields {
        if field.deprecation().is_some() {
            continue;
        }
        let mut shape = field.shape();
        let mut stripped = false;
        while let Shape::Optional(inner) = shape {
            shape = inner();
            stripped = true;
        }
        match shape {
            Shape::Struct(info) if field.is_flatten() => out.extend(entries(info.fields())),
            Shape::Struct(info) => out.push(Entry::Table {
                field,
                optional: stripped || field.is_optional(),
                entries: entries(info.fields()),
            }),
            _ if field.is_flatten() => {},
            shape => out.push(Entry::Leaf { field, placeholder: placeholder(shape) }),
        }
    }
    out
}

fn placeholder(shape: Shape) -> String {
    match shape {
        Shape::Scalar(label) => format!("<{label}>"),
        Shape::Bool => "<bool>".to_owned(),
        Shape::Optional(inner) => placeholder(inner()),
        Shape::List(inner) => format!("[{}]", placeholder(inner())),
        Shape::Map(_) => "<map>".to_owned(),
        Shape::Struct(_) => "<table>".to_owned(),
        Shape::Enum(info) => enum_placeholder(info),
        Shape::Any => "<any>".to_owned(),
    }
}

fn enum_placeholder(info: &EnumInfo) -> String {
    let variants = info.variants();
    if variants.iter().all(|variant| variant.payload().is_none()) {
        let keys: Vec<&str> = variants.iter().map(|variant| variant.key()).collect();
        format!("<{}>", keys.join("|"))
    } else {
        format!("<{}>", info.name())
    }
}

// A sensitive default stays out of the file so the template is safe to commit.
fn displayed(field: &FieldInfo) -> Option<&'static str> {
    if field.is_sensitive() { None } else { field.literal_default() }
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_quoted(&mut out, text);
    out
}

/// Append `text` as a double-quoted string with JSON escapes, which TOML,
/// JSON and YAML all read the same way.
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

/// Whether `name` can stand as an unquoted TOML or YAML key.
#[cfg(any(feature = "toml", feature = "yaml"))]
pub(crate) fn bare_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(any(feature = "toml", feature = "yaml"))]
fn key(name: &str) -> String {
    if bare_key(name) { name.to_owned() } else { quoted(name) }
}

#[cfg(any(feature = "toml", feature = "yaml"))]
fn shown<'a>(field: &FieldInfo, placeholder: &'a str) -> &'a str {
    displayed(field).unwrap_or(placeholder)
}

#[cfg(any(feature = "toml", feature = "yaml"))]
fn push_comment(out: &mut String, indent: &str, text: &str) {
    out.push_str(indent);
    out.push('#');
    if !text.is_empty() {
        out.push(' ');
        out.push_str(text);
    }
    out.push('\n');
}

#[cfg(any(feature = "toml", feature = "yaml"))]
fn push_docs(out: &mut String, indent: &str, docs: Option<&str>) {
    for line in docs.into_iter().flat_map(str::lines) {
        push_comment(out, indent, line.trim());
    }
}

// Comment lines before an entry, each ending in a newline.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn comment_block(field: &FieldInfo, leaf: bool, indent: &str) -> String {
    let mut out = String::new();
    push_docs(&mut out, indent, field.docs());
    if leaf {
        if !field.is_optional() {
            push_comment(&mut out, indent, "Required.");
        }
        if let Some(default) = field.default_value() {
            if field.literal_default().is_none() && !field.is_sensitive() {
                push_comment(&mut out, indent, &format!("Default: {default}"));
            }
        }
    }
    out
}

// Move the block after `start` onto the header block at `start`, so a table
// header and its first key read as one group.
#[cfg(any(feature = "toml", feature = "yaml"))]
fn attach_child(blocks: &mut Vec<String>, start: usize) {
    if blocks.len() > start + 1 {
        let child = blocks.remove(start + 1);
        blocks[start].push('\n');
        blocks[start].push_str(&child);
    }
}

#[cfg(any(feature = "toml", feature = "yaml"))]
fn commented_file(docs: Option<&str>, body: Vec<String>) -> String {
    let mut head = String::new();
    push_docs(&mut head, "", docs);
    let mut blocks = Vec::with_capacity(body.len() + 1);
    if head.pop().is_some() {
        blocks.push(head);
    }
    blocks.extend(body);
    if blocks.is_empty() {
        return String::new();
    }
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

// TOML needs a table's keys before its sub-table headers, so leaves go first.
#[cfg(feature = "toml")]
fn toml_blocks(entries: &[Entry], path: &mut Vec<String>, commented: bool, out: &mut Vec<String>) {
    for entry in entries {
        if let Entry::Leaf { field, placeholder } = entry {
            let mut block = comment_block(field, true, "");
            let _ = write!(block, "#{} = {}", key(field.key()), shown(field, placeholder));
            out.push(block);
        }
    }
    for entry in entries {
        if let Entry::Table { field, optional, entries: children } = entry {
            let commented = commented || *optional;
            path.push(key(field.key()));
            let mut header = comment_block(field, false, "");
            header.push_str(if commented { "#[" } else { "[" });
            header.push_str(&path.join("."));
            header.push(']');
            let start = out.len();
            out.push(header);
            toml_blocks(children, path, commented, out);
            if children
                .iter()
                .any(|child| matches!(child, Entry::Leaf { .. }))
            {
                attach_child(out, start);
            }
            path.pop();
        }
    }
}

// Headers are commented too: a live `server:` holding only comments parses as
// null, which loading reports as missing.
#[cfg(feature = "yaml")]
fn yaml_blocks(entries: &[Entry], depth: usize, out: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for entry in entries {
        match entry {
            Entry::Leaf { field, placeholder } => {
                let mut block = comment_block(field, true, &indent);
                let _ =
                    write!(block, "#{indent}{}: {}", key(field.key()), shown(field, placeholder));
                out.push(block);
            },
            Entry::Table { field, entries: children, .. } => {
                let mut header = comment_block(field, false, &indent);
                let _ = write!(header, "#{indent}{}:", key(field.key()));
                let start = out.len();
                out.push(header);
                yaml_blocks(children, depth + 1, out);
                if matches!(children.first(), Some(Entry::Leaf { .. })) {
                    attach_child(out, start);
                }
            },
        }
    }
}

#[cfg(feature = "json")]
fn json_object(entries: &[Entry], depth: usize) -> String {
    let inner = "  ".repeat(depth + 1);
    let mut members = Vec::new();
    for entry in entries {
        match entry {
            Entry::Leaf { field, .. } => {
                if let Some(literal) = displayed(field) {
                    members.push(format!("{inner}{}: {literal}", quoted(field.key())));
                }
            },
            Entry::Table {
                field,
                optional: false,
                entries: children,
            } => {
                let object = json_object(children, depth + 1);
                members.push(format!("{inner}{}: {object}", quoted(field.key())));
            },
            Entry::Table { .. } => {},
        }
    }
    if members.is_empty() {
        return "{}".to_owned();
    }
    format!("{{\n{}\n{}}}", members.join(",\n"), "  ".repeat(depth))
}
