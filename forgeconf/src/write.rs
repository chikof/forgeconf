//! Writing a value back to TOML, JSON or YAML text.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use crate::format::infer_from_extension;
#[cfg(any(feature = "toml", feature = "yaml"))]
use crate::template::bare_key;
use crate::template::push_quoted;
use crate::{
    ConfigError,
    ConfigNode,
    EnumInfo,
    ErrorKind,
    FileFormat,
    FromNode,
    Shape,
    StructInfo,
    Table,
    ToNode,
    Value,
    VariantInfo,
};

/// Serialization settings.
///
/// ```
/// # #[cfg(feature = "toml")]
/// # fn main() -> Result<(), forgeconf::ConfigError> {
/// use forgeconf::{Config, FileFormat, ToNode, Writer};
///
/// #[derive(Config, ToNode)]
/// struct Login {
///     user: String,
///     #[config(sensitive)]
///     password: String,
/// }
///
/// let login = Login { user: "ada".into(), password: "hunter2".into() };
/// assert_eq!(Writer::new().to_string(&login, FileFormat::Toml)?, "user = \"ada\"\n");
/// let all = Writer::new().include_sensitive();
/// assert!(all.to_string(&login, FileFormat::Toml)?.contains("hunter2"));
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "toml"))]
/// # fn main() {}
/// ```
///
/// Fields marked `sensitive` are left out unless
/// [`include_sensitive`](Self::include_sensitive) is called, so a file saved
/// with the defaults may not load on its own. Values that came from
/// environment variables or command-line flags are part of the loaded value
/// and are written like any other.
#[derive(Clone, Debug, Default)]
pub struct Writer {
    format: Option<FileFormat>,
    sensitive: bool,
}

impl Writer {
    /// Settings that infer the format from the path in [`save`](Self::save)
    /// and skip sensitive fields.
    #[must_use]
    pub const fn new() -> Self {
        Self { format: None, sensitive: false }
    }

    /// Force the format instead of inferring it from the path extension in
    /// [`save`](Self::save).
    #[must_use]
    pub const fn format(mut self, format: FileFormat) -> Self {
        self.format = Some(format);
        self
    }

    /// Also write fields marked `sensitive`. Off by default.
    #[must_use]
    pub const fn include_sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    /// Render `value` as `format`.
    ///
    /// Keys follow the declaration order of `T`'s fields, leaf values before
    /// sub-tables in TOML. A `String` is always quoted, so text such as `8080`
    /// or `true` stays a string; numbers and booleans are bare where `T`
    /// expects one. Absent optional values are left out. The text ends with a
    /// single newline; an empty top-level table gives an empty string, or
    /// `{}` for JSON.
    ///
    /// # Errors
    ///
    /// TOML has no null, so an array or map that holds an absent value (a
    /// `None` in a `Vec<Option<_>>` or a `HashMap<_, Option<_>>`) is an error
    /// naming its path, as is a value whose top level is not a table.
    pub fn to_string<T: ToNode + FromNode>(
        &self,
        value: &T,
        format: FileFormat,
    ) -> Result<String, ConfigError> {
        let node = value.to_node();
        let item = Walk { sensitive: self.sensitive }.item(&node, T::shape());
        match format {
            #[cfg(feature = "toml")]
            FileFormat::Toml => toml(&item),
            #[cfg(feature = "json")]
            FileFormat::Json => Ok(json(&item)),
            #[cfg(feature = "yaml")]
            FileFormat::Yaml => Ok(yaml(&item)),
        }
    }

    /// Write `value` to `path`, replacing the file in one step.
    ///
    /// The format is the one set with [`format`](Self::format), else the one
    /// the extension names. The text goes to a temporary file in the same
    /// directory first, which is synced and then renamed over `path`, so a
    /// reader never sees a half-written file and a failed save leaves the
    /// old file in place. Comments and layout of an existing file are not
    /// kept.
    ///
    /// Fields marked `sensitive` are skipped by default, so the saved file may
    /// not load on its own. Values merged in from environment variables and
    /// flags are written as they are.
    ///
    /// # Errors
    ///
    /// An unsupported error when the format cannot be inferred, the errors of
    /// [`to_string`](Self::to_string), and [`ErrorKind::Write`] when the
    /// temporary file cannot be written or renamed.
    pub fn save<T: ToNode + FromNode>(
        &self,
        value: &T,
        path: impl AsRef<Path>,
    ) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let format = match self.format {
            Some(format) => format,
            None => infer_from_extension(path)?,
        };
        let text = self.to_string(value, format)?;
        replace_file(path, text.as_bytes()).map_err(|source| {
            ConfigError::new(ErrorKind::Write { path: path.to_path_buf(), source })
        })
    }
}

/// Render `value` as `format` with the default [`Writer`] settings.
///
/// ```
/// # #[cfg(feature = "toml")]
/// # fn main() -> Result<(), forgeconf::ConfigError> {
/// use forgeconf::{Config, FileFormat, ToNode, to_string};
///
/// #[derive(Config, ToNode)]
/// struct App {
///     host: String,
///     #[config(default = 8080)]
///     port: u16,
/// }
///
/// let app = App { host: "localhost".into(), port: 8080 };
/// assert_eq!(to_string(&app, FileFormat::Toml)?, "host = \"localhost\"\nport = 8080\n");
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "toml"))]
/// # fn main() {}
/// ```
///
/// # Errors
///
/// See [`Writer::to_string`].
pub fn to_string<T: ToNode + FromNode>(
    value: &T,
    format: FileFormat,
) -> Result<String, ConfigError> {
    Writer::new().to_string(value, format)
}

/// Write `value` to `path` with the default [`Writer`] settings. Fields marked
/// `sensitive` are skipped, so the saved file may not load on its own.
///
/// # Errors
///
/// See [`Writer::save`].
pub fn save<T: ToNode + FromNode>(value: &T, path: impl AsRef<Path>) -> Result<(), ConfigError> {
    Writer::new().save(value, path)
}

/// Write `bytes` to a temporary sibling of `path`, then rename it into place.
/// The temporary file is removed when any step fails.
fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(tmp_name),
        _ => Path::new(".").join(tmp_name),
    };
    let result = write_synced(&tmp, path, bytes).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Create `tmp` with `bytes`, carrying over the permissions of `target` when
/// it already exists so a 0600 file does not become world-readable.
fn write_synced(tmp: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(tmp)?;
    if let Ok(existing) = fs::metadata(target) {
        file.set_permissions(existing.permissions())?;
    }
    file.write_all(bytes)?;
    file.sync_all()
}

/// A value ready to print: strings and bare scalars decided, tables ordered
/// and filtered. Borrows keys and text from the node it was built from.
enum Item<'a> {
    Null,
    /// A number or boolean written without quotes.
    Bare(&'a str),
    Str(&'a str),
    Array(Vec<Item<'a>>),
    Table(Vec<(&'a str, Item<'a>)>),
}

type Entries<'a> = Vec<(&'a str, Item<'a>)>;

/// Walks a node together with its shape, which decides key order, secrecy and
/// whether a scalar is written bare.
struct Walk {
    sensitive: bool,
}

fn strip_optional(mut shape: Shape) -> Shape {
    while let Shape::Optional(inner) = shape {
        shape = inner();
    }
    shape
}

/// `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, the number grammar all
/// three formats share.
fn is_number(text: &str) -> bool {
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

fn is_bool(text: &str) -> bool {
    text == "true" || text == "false"
}

/// Scalars are text, so a bare `8080` and a quoted `"8080"` load the same;
/// quoting is only needed to keep text that looks like a number or a boolean
/// from being read as something else by a type that wants a string.
fn scalar(text: &str, shape: Shape) -> Item<'_> {
    let bare = match shape {
        Shape::Bool => is_bool(text),
        Shape::Scalar("string" | "char" | "path") => false,
        Shape::Scalar(_) => is_number(text),
        _ => is_bool(text) || is_number(text),
    };
    if bare { Item::Bare(text) } else { Item::Str(text) }
}

impl Walk {
    fn item<'a>(&self, node: &'a ConfigNode, shape: Shape) -> Item<'a> {
        let shape = strip_optional(shape);
        match node.value() {
            Value::Null => Item::Null,
            Value::Scalar(text) => scalar(text, shape),
            Value::Array(items) => {
                let inner = match shape {
                    Shape::List(inner) => inner(),
                    _ => Shape::Any,
                };
                Item::Array(items.iter().map(|item| self.item(item, inner)).collect())
            },
            Value::Table(table) => Item::Table(self.table(table, shape)),
        }
    }

    /// Add `key` unless its value is null, which a table cannot hold in
    /// every format.
    fn push<'a>(&self, out: &mut Entries<'a>, key: &'a str, node: &'a ConfigNode, shape: Shape) {
        let item = self.item(node, shape);
        if !matches!(item, Item::Null) {
            out.push((key, item));
        }
    }

    fn table<'a>(&self, table: &'a Table, shape: Shape) -> Entries<'a> {
        match shape {
            Shape::Struct(info) => self.record(table, info),
            Shape::Enum(info) => self.variant(table, info),
            Shape::Map(value) => {
                // An absent map value is an entry of its own: dropping it
                // would lose the key.
                let value = value();
                table
                    .iter()
                    .map(|(key, node)| (key.as_str(), self.item(node, value)))
                    .collect()
            },
            _ => self.unordered(table, Shape::Any),
        }
    }

    /// Every entry in key order, all with `shape`.
    fn unordered<'a>(&self, table: &'a Table, shape: Shape) -> Entries<'a> {
        let mut out = Vec::with_capacity(table.len());
        for (key, node) in table {
            self.push(&mut out, key, node, shape);
        }
        out
    }

    /// Declared fields in order, then the keys no field names.
    fn record<'a>(&self, table: &'a Table, info: &'static StructInfo) -> Entries<'a> {
        let mut out = Vec::with_capacity(table.len());
        let mut named = Vec::new();
        self.fields(table, info, false, &mut out, &mut named);
        for (key, node) in table {
            if !named.iter().any(|claimed| *claimed == key.as_str()) {
                self.push(&mut out, key, node, Shape::Any);
            }
        }
        out
    }

    /// The fields of `info`, with a flattened field's own fields at its
    /// position. `named` collects every key a field claims, including the ones
    /// hidden as sensitive, so none of them reappears as an unknown key.
    fn fields<'a>(
        &self,
        table: &'a Table,
        info: &'static StructInfo,
        hidden: bool,
        out: &mut Entries<'a>,
        named: &mut Vec<&'static str>,
    ) {
        for field in info.fields() {
            let hide = hidden || (field.is_sensitive() && !self.sensitive);
            let shape = field.shape();
            if field.is_flatten() {
                if let Shape::Struct(inner) = strip_optional(shape) {
                    self.fields(table, inner, hide, out, named);
                }
                continue;
            }
            named.push(field.key());
            if hide {
                continue;
            }
            if let Some(node) = table.get(field.key()) {
                self.push(out, field.key(), node, shape);
            }
        }
    }

    fn variant<'a>(&self, table: &'a Table, info: &'static EnumInfo) -> Entries<'a> {
        let payload_of = |key: &str| {
            info.variants()
                .iter()
                .find(|variant| variant.key() == key)
                .and_then(VariantInfo::payload)
        };
        let Some(tag) = info.tag_key() else {
            // Externally tagged: one key naming the variant, holding its
            // payload.
            return match table.iter().next() {
                Some((key, node)) if table.len() == 1 => {
                    let mut out = Vec::with_capacity(1);
                    self.push(&mut out, key, node, payload_of(key).unwrap_or(Shape::Any));
                    out
                },
                _ => self.unordered(table, Shape::Any),
            };
        };
        let payload = table
            .get(tag)
            .and_then(ConfigNode::as_str)
            .and_then(payload_of)
            .unwrap_or(Shape::Any);
        let mut out = self.table(table, strip_optional(payload));
        if let Some(at) = out.iter().position(|(key, _)| *key == tag) {
            let entry = out.remove(at);
            out.insert(0, entry);
        }
        out
    }
}

#[cfg(any(feature = "json", feature = "yaml"))]
fn push_indent(out: &mut String, depth: usize) {
    out.extend(std::iter::repeat_n("  ", depth));
}

#[cfg(feature = "toml")]
fn push_toml_key(out: &mut String, key: &str) {
    if bare_key(key) {
        out.push_str(key);
    } else {
        push_quoted(out, key);
    }
}

/// Whether `text` reads back identically as a bare TOML value. Its integers
/// are 64-bit and stored in canonical form, so a larger one, or `-0`, would
/// change; floats and booleans are kept as written.
#[cfg(feature = "toml")]
fn toml_bare(text: &str) -> bool {
    if is_bool(text) || text.contains(['.', 'e', 'E']) {
        return true;
    }
    text != "-0" && text.parse::<i64>().is_ok()
}

#[cfg(feature = "toml")]
fn toml(root: &Item<'_>) -> Result<String, ConfigError> {
    let mut out = String::new();
    match root {
        Item::Table(entries) => toml_table(&mut out, entries, &mut Vec::new())?,
        Item::Null => {},
        _ => return Err(ConfigError::invalid("TOML needs a table at the top level")),
    }
    Ok(out)
}

/// Leaf values and arrays first, since a `[header]` ends the table's own
/// keys, then each sub-table under its dotted header.
#[cfg(feature = "toml")]
fn toml_table<'a>(
    out: &mut String,
    entries: &[(&'a str, Item<'a>)],
    path: &mut Vec<&'a str>,
) -> Result<(), ConfigError> {
    for (key, item) in entries {
        if matches!(item, Item::Table(_)) {
            continue;
        }
        push_toml_key(out, key);
        out.push_str(" = ");
        toml_value(out, item).map_err(|err| err.at_key(key))?;
        out.push('\n');
    }
    for (key, item) in entries {
        let Item::Table(children) = item else { continue };
        if !out.is_empty() {
            out.push('\n');
        }
        path.push(*key);
        out.push('[');
        for (index, part) in path.iter().enumerate() {
            if index > 0 {
                out.push('.');
            }
            push_toml_key(out, part);
        }
        out.push_str("]\n");
        toml_table(out, children, path).map_err(|err| err.at_key(key))?;
        path.pop();
    }
    Ok(())
}

/// A value on one line. Tables become inline tables, which only occur inside
/// arrays.
#[cfg(feature = "toml")]
fn toml_value(out: &mut String, item: &Item<'_>) -> Result<(), ConfigError> {
    match item {
        Item::Null => {
            return Err(ConfigError::invalid("TOML cannot represent a null value"));
        },
        Item::Bare(text) if toml_bare(text) => out.push_str(text),
        Item::Bare(text) | Item::Str(text) => push_quoted(out, text),
        Item::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                toml_value(out, item).map_err(|err| err.at_index(index))?;
            }
            out.push(']');
        },
        Item::Table(entries) if entries.is_empty() => out.push_str("{}"),
        Item::Table(entries) => {
            out.push_str("{ ");
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                push_toml_key(out, key);
                out.push_str(" = ");
                toml_value(out, item).map_err(|err| err.at_key(key))?;
            }
            out.push_str(" }");
        },
    }
    Ok(())
}

#[cfg(feature = "json")]
fn json(root: &Item<'_>) -> String {
    let mut out = String::new();
    json_value(&mut out, root, 0);
    out.push('\n');
    out
}

#[cfg(feature = "json")]
fn json_value(out: &mut String, item: &Item<'_>, depth: usize) {
    match item {
        Item::Null => out.push_str("null"),
        Item::Bare(text) => out.push_str(text),
        Item::Str(text) => push_quoted(out, text),
        Item::Array(items) if items.is_empty() => out.push_str("[]"),
        Item::Array(items) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                push_indent(out, depth + 1);
                json_value(out, item, depth + 1);
            }
            out.push('\n');
            push_indent(out, depth);
            out.push(']');
        },
        Item::Table(entries) if entries.is_empty() => out.push_str("{}"),
        Item::Table(entries) => {
            out.push_str("{\n");
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                push_indent(out, depth + 1);
                push_quoted(out, key);
                out.push_str(": ");
                json_value(out, item, depth + 1);
            }
            out.push('\n');
            push_indent(out, depth);
            out.push('}');
        },
    }
}

/// A leading `-` would read as a sequence entry marker at the start of a key.
#[cfg(feature = "yaml")]
fn push_yaml_key(out: &mut String, key: &str) {
    if bare_key(key) && !key.starts_with('-') {
        out.push_str(key);
    } else {
        push_quoted(out, key);
    }
}

#[cfg(feature = "yaml")]
fn yaml(root: &Item<'_>) -> String {
    let mut out = String::new();
    match root {
        // An empty document and `null` both load as an empty table.
        Item::Null => {},
        Item::Table(entries) if entries.is_empty() => {},
        other => yaml_value(&mut out, other, 0, false),
    }
    out
}

/// A value that fits after `key:` or `- ` on one line: scalars and the empty
/// collections. Anything else is a block.
#[cfg(feature = "yaml")]
fn yaml_inline(out: &mut String, item: &Item<'_>) {
    match item {
        Item::Null => out.push_str("null"),
        Item::Bare(text) => out.push_str(text),
        Item::Str(text) => push_quoted(out, text),
        Item::Array(_) => out.push_str("[]"),
        Item::Table(_) => out.push_str("{}"),
    }
}

#[cfg(feature = "yaml")]
fn is_block(item: &Item<'_>) -> bool {
    match item {
        Item::Array(items) => !items.is_empty(),
        Item::Table(entries) => !entries.is_empty(),
        _ => false,
    }
}

/// A block mapping `depth` levels in. `after_marker` means the first key
/// follows a `- ` that already sits on the line, so it gets no indentation.
#[cfg(feature = "yaml")]
fn yaml_map(out: &mut String, entries: &[(&str, Item<'_>)], depth: usize, after_marker: bool) {
    for (index, (key, item)) in entries.iter().enumerate() {
        if !(after_marker && index == 0) {
            push_indent(out, depth);
        }
        push_yaml_key(out, key);
        out.push(':');
        out.push(if is_block(item) { '\n' } else { ' ' });
        yaml_value(out, item, depth + 1, false);
    }
}

/// A block sequence `depth` levels in; see [`yaml_map`] for `after_marker`.
#[cfg(feature = "yaml")]
fn yaml_seq(out: &mut String, items: &[Item<'_>], depth: usize, after_marker: bool) {
    for (index, item) in items.iter().enumerate() {
        if !(after_marker && index == 0) {
            push_indent(out, depth);
        }
        out.push_str("- ");
        yaml_value(out, item, depth + 1, true);
    }
}

/// A block, or a scalar or empty collection on its own line.
#[cfg(feature = "yaml")]
fn yaml_value(out: &mut String, item: &Item<'_>, depth: usize, after_marker: bool) {
    match item {
        Item::Table(entries) if !entries.is_empty() => yaml_map(out, entries, depth, after_marker),
        Item::Array(items) if !items.is_empty() => yaml_seq(out, items, depth, after_marker),
        other => {
            yaml_inline(out, other);
            out.push('\n');
        },
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn number_grammar() {
        for text in ["0", "-0", "7", "-12", "1.5", "0.25", "1e5", "1E+5", "-2.5e-3", "10"] {
            assert!(is_number(text), "{text}");
        }
        for text in
            ["", "-", "01", "+1", "1.", ".5", "1e", "1e+", "0x10", "nan", "inf", "1 2", "--1"]
        {
            assert!(!is_number(text), "{text}");
        }
    }

    #[test]
    fn scalars_are_bare_only_where_the_shape_allows() {
        let bare = |text: &str, shape: Shape| matches!(scalar(text, shape), Item::Bare(_));
        assert!(bare("8080", Shape::Scalar("u16")));
        assert!(!bare("8080", Shape::Scalar("string")));
        assert!(!bare("8080", Shape::Scalar("char")));
        assert!(!bare("30s", Shape::Scalar("duration")));
        assert!(bare("true", Shape::Bool));
        assert!(!bare("yes", Shape::Bool));
        assert!(bare("true", Shape::Any));
        assert!(bare("1.5", Shape::Any));
        assert!(!bare("abc", Shape::Any));
    }

    #[cfg(feature = "toml")]
    #[test]
    fn toml_bare_rejects_what_the_parser_would_change() {
        assert!(toml_bare("9223372036854775807"));
        assert!(!toml_bare("9223372036854775808"));
        assert!(!toml_bare("-0"));
        assert!(toml_bare("-0.0"));
        assert!(toml_bare("1e5"));
        assert!(toml_bare("true"));
    }
}
