//! Starter config files rendered from a type's static [`Shape`].

use std::borrow::Cow;
#[cfg(any(feature = "toml", feature = "yaml"))]
use std::fmt::Write;
use std::fs;
use std::path::Path;

use crate::format::infer_from_extension;
use crate::quote::quoted;
use crate::{ConfigError, EnumInfo, ErrorKind, FieldInfo, FileFormat, FromNode, Shape};

enum Entry {
    Leaf {
        field: &'static FieldInfo,
        #[cfg_attr(
            not(any(feature = "toml", feature = "yaml")),
            allow(dead_code, reason = "only the commented formats show placeholders")
        )]
        placeholder: String,
        /// The field or an enclosing one is `sensitive`, so no default shows.
        secret: bool,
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
/// A field with `validate` attributes gets one `# Validate: <text>` line per
/// validator, and a `guarded` field gets `# Guarded.`, both after its doc
/// lines.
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
        Shape::Struct(info) => (info.docs(), entries(info.fields(), false)),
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

/// [`template`] with a first line that points editors at a JSON Schema:
/// `#:schema <schema_path>` for TOML and `# yaml-language-server:
/// $schema=<schema_path>` for YAML, followed by a blank line. JSON has no
/// comments, so its text is the same as [`template`]'s. Only the first line
/// of `schema_path` is used, so it cannot add lines to the file.
///
/// ```
/// # #[cfg(feature = "toml")]
/// # fn main() {
/// use forgeconf::{Config, FileFormat, template_with_schema};
///
/// #[derive(Config)]
/// struct App {
///     #[config(default = 8080)]
///     port: u16,
/// }
///
/// let text = template_with_schema::<App>(FileFormat::Toml, "app.schema.json");
/// assert_eq!(text, "#:schema app.schema.json\n\n#port = 8080\n");
/// # }
/// # #[cfg(not(feature = "toml"))]
/// # fn main() {}
/// ```
#[must_use]
pub fn template_with_schema<T: FromNode>(format: FileFormat, schema_path: &str) -> String {
    let schema_path = schema_path.split(['\n', '\r']).next().unwrap_or_default();
    let body = template::<T>(format);
    let mut out = match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => format!("#:schema {schema_path}\n"),
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => format!("# yaml-language-server: $schema={schema_path}\n"),
        #[cfg(feature = "json")]
        FileFormat::Json => {
            let _ = schema_path;
            String::new()
        },
    };
    if !out.is_empty() && !body.is_empty() {
        out.push('\n');
    }
    out.push_str(&body);
    out
}

/// Check that the file at `path` is exactly [`template`] of `T` in the format
/// its extension names, so a committed starter file cannot drift from the
/// type. `\r\n` line endings count as `\n`. A first line written by
/// [`template_with_schema`] (`#:schema ...` for TOML, `# yaml-language-server:
/// $schema=...` for YAML) is accepted: the file is then compared with
/// [`template_with_schema`] of the path it names. Line numbers refer to the
/// file.
///
/// # Errors
///
/// An I/O error when the file cannot be read, an unsupported error when its
/// extension names no enabled format, and an invalid-value error naming the
/// first line that differs when the text is not the template.
pub fn check_template<T: FromNode>(path: impl AsRef<Path>) -> Result<(), ConfigError> {
    let path = path.as_ref();
    let actual = fs::read_to_string(path)
        .map_err(|source| ConfigError::new(ErrorKind::Io { path: path.to_path_buf(), source }))?
        .replace("\r\n", "\n");
    let format = infer_from_extension(path)?;
    let schema = actual
        .split('\n')
        .next()
        .and_then(|first| schema_path(format, first));
    let expected = match schema {
        Some(schema) => template_with_schema::<T>(format, schema),
        None => template::<T>(format),
    };
    if actual == expected {
        return Ok(());
    }
    let same = actual
        .split('\n')
        .zip(expected.split('\n'))
        .take_while(|(a, b)| a == b)
        .count();
    Err(ConfigError::invalid(format!(
        "{} differs from the template at line {}",
        path.display(),
        same + 1
    )))
}

/// The schema path in the first line of a file `template_with_schema` wrote.
fn schema_path(format: FileFormat, first: &str) -> Option<&str> {
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => first.strip_prefix("#:schema "),
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => first.strip_prefix("# yaml-language-server: $schema="),
        #[cfg(feature = "json")]
        FileFormat::Json => {
            let _ = first;
            None
        },
    }
}

fn entries(fields: &'static [FieldInfo], secret: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    for field in fields {
        if field.deprecation().is_some() {
            continue;
        }
        let secret = secret || field.is_sensitive();
        let mut shape = field.shape();
        let mut stripped = false;
        while let Shape::Optional(inner) = shape {
            shape = inner();
            stripped = true;
        }
        match shape {
            Shape::Struct(info) if field.is_flatten() => out.extend(entries(info.fields(), secret)),
            Shape::Struct(info) => out.push(Entry::Table {
                field,
                optional: stripped || field.is_optional(),
                entries: entries(info.fields(), secret),
            }),
            _ if field.is_flatten() => {},
            shape => out.push(Entry::Leaf {
                field,
                placeholder: placeholder(shape),
                secret,
            }),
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
fn displayed(field: &FieldInfo, secret: bool) -> Option<Cow<'static, str>> {
    if secret { None } else { field.literal_default() }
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
fn shown<'a>(field: &FieldInfo, placeholder: &'a str, secret: bool) -> Cow<'a, str> {
    displayed(field, secret).unwrap_or(Cow::Borrowed(placeholder))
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
fn comment_block(field: &FieldInfo, leaf: bool, secret: bool, indent: &str) -> String {
    let mut out = String::new();
    push_docs(&mut out, indent, field.docs());
    for text in field.validator_texts() {
        push_comment(&mut out, indent, &format!("Validate: {text}"));
    }
    if field.is_guarded() {
        push_comment(&mut out, indent, "Guarded.");
    }
    if leaf {
        if !field.is_optional() {
            push_comment(&mut out, indent, "Required.");
        }
        if let Some(default) = field.default_value() {
            if !secret && field.literal_default().is_none() {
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
        if let Entry::Leaf { field, placeholder, secret } = entry {
            let mut block = comment_block(field, true, *secret, "");
            let _ = write!(block, "#{} = {}", key(field.key()), shown(field, placeholder, *secret));
            out.push(block);
        }
    }
    for entry in entries {
        if let Entry::Table { field, optional, entries: children } = entry {
            let commented = commented || *optional;
            path.push(key(field.key()));
            let mut header = comment_block(field, false, false, "");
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
            Entry::Leaf { field, placeholder, secret } => {
                let mut block = comment_block(field, true, *secret, &indent);
                let _ = write!(
                    block,
                    "#{indent}{}: {}",
                    key(field.key()),
                    shown(field, placeholder, *secret)
                );
                out.push(block);
            },
            Entry::Table { field, entries: children, .. } => {
                let mut header = comment_block(field, false, false, &indent);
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
            Entry::Leaf { field, secret, .. } => {
                if let Some(literal) = displayed(field, *secret) {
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
