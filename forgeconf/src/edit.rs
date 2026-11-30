//! Format-preserving edits to configuration files.
//!
//! The parsers record where each value starts. An edit reads that position
//! for the value or key it wants, finds the end of the token with a small
//! scanner, and splices new text in without touching any other byte. The
//! scanners are deliberately simple: every edit is checked by parsing the
//! result and comparing it with the old tree plus the intended change, so a
//! scanner that guesses wrong produces an error, never a damaged file.

mod add;

use std::fmt::Write;
use std::ops::Range;
use std::path::Path;
use std::{fs, io};

use self::add::add_key;
use crate::format::{infer_from_extension, parse_source};
use crate::suggest::suggest;
use crate::write::{GUARDED, render_key, render_scalar, replace_file, same_value, strip_optional};
use crate::{
    ConfigError,
    ConfigNode,
    EnumInfo,
    ErrorKind,
    FieldInfo,
    FileFormat,
    FromNode,
    Shape,
    StructInfo,
    Table,
    Text,
    ToNode,
    Value,
    VariantInfo,
};

/// Edits a configuration file in place, keeping its comments, key order and
/// layout.
///
/// [`set`](Self::set) replaces one scalar value, or adds one that is absent,
/// and [`migrate`](Self::migrate) renames the keys that fields list under
/// `renamed_from`. Both touch only
/// the bytes of the value or key they change. After each edit the result is
/// parsed again and compared with the old tree plus the intended change, and
/// [`set`](Self::set) also converts it into the type, so an edit that would
/// damage the file or produce a value the field rejects is an error and
/// writes nothing.
///
/// ```
/// # #[cfg(feature = "toml")]
/// # fn main() -> Result<(), forgeconf::ConfigError> {
/// use forgeconf::{Config, Editor, FileFormat};
///
/// #[derive(Config)]
/// struct App {
///     port: u16,
/// }
///
/// let text = "# the port\nport   = 8080 # keep me\n";
/// let edited = Editor::new().set_str::<App>(text, FileFormat::Toml, "port", &9090_u16)?;
/// assert_eq!(edited, "# the port\nport   = 9090 # keep me\n");
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "toml"))]
/// # fn main() {}
/// ```
///
/// Limits: `set` addresses a key by its dotted path and writes scalars
/// only, and YAML block scalars (`|`, `>`) are refused. It adds a key only to
/// a table that exists in the file, never creates the table, and cannot add
/// to a TOML table that has no `[header]` of its own or to an inline table.
/// `migrate` follows struct fields, lists and maps; it does not look inside
/// enum variants.
#[derive(Clone, Debug, Default)]
pub struct Editor {
    format: Option<FileFormat>,
    guarded: bool,
}

impl Editor {
    /// Settings that infer the format from the path in [`set`](Self::set) and
    /// [`migrate`](Self::migrate) and refuse to change guarded keys.
    #[must_use]
    pub const fn new() -> Self {
        Self { format: None, guarded: false }
    }

    /// Force the format instead of inferring it from the path extension.
    #[must_use]
    pub const fn format(mut self, format: FileFormat) -> Self {
        self.format = Some(format);
        self
    }

    /// Let [`set`](Self::set) change keys marked `guarded`. Off by default.
    #[must_use]
    pub const fn allow_guarded(mut self) -> Self {
        self.guarded = true;
        self
    }

    /// Replace the scalar at the dotted path `key` in `text` with `value` and
    /// return the new text. A value that is present changes only in its own
    /// bytes.
    ///
    /// A key that is absent is added to its table. If the table already holds
    /// another spelling the field accepts (an alias, a `renamed_from` key, or
    /// the same key in another case for an `insensitive` field), that key's
    /// value is replaced instead. In TOML and YAML, when the
    /// table holds the commented line a template wrote for it (`#key = ...`
    /// or `#key: ...`, with a value that is valid or a placeholder such as
    /// `<string>`), that line becomes the live line in place, so the
    /// doc comments above it stay. A commented-out table (`#[tls]`, `#tls:`)
    /// ends the table above it: nothing under it is enabled, and a new key goes
    /// above it. Otherwise the key goes after the last key
    /// of its table: before the first `[header]` for TOML root keys, at the
    /// end of the mapping with its indentation for YAML, and as the last
    /// member of the object for JSON.
    ///
    /// The value is written the way [`to_string`](crate::to_string) would
    /// write a field of that type: bare where the field wants a number or a
    /// boolean, quoted otherwise.
    ///
    /// # Errors
    ///
    /// An invalid-value error at the key path when the key holds a table,
    /// array or null, is guarded and [`allow_guarded`](Self::allow_guarded)
    /// was not called, when `value` is not a scalar, when the field rejects
    /// the new value, or when the edit could not be made safely. The same
    /// error at the table's path when the key is absent and the table that
    /// should hold it is absent, commented out or not a table. An unknown-key
    /// error, with a did-you-mean hint, when the key is absent and no field of
    /// the struct that holds it accepts it. An invalid-value error when the key
    /// has an empty segment. A syntax
    /// error when `text` does not parse.
    pub fn set_str<T: FromNode>(
        &self,
        text: &str,
        format: FileFormat,
        key: &str,
        value: &(impl ToNode + ?Sized),
    ) -> Result<String, ConfigError> {
        self.set_text::<T>(text, format, "<string>", key, value)
    }

    /// [`set_str`](Self::set_str) with positions reported against `source`.
    fn set_text<T: FromNode>(
        &self,
        text: &str,
        format: FileFormat,
        source: &str,
        key: &str,
        value: &(impl ToNode + ?Sized),
    ) -> Result<String, ConfigError> {
        let segments: Vec<&str> = key.split('.').collect();
        let path_at = |depth: usize, err: ConfigError| {
            segments
                .iter()
                .take(depth)
                .rev()
                .fold(err, |err, segment| err.at_key(segment))
        };
        let fail_at = |depth: usize, message: &str| path_at(depth, ConfigError::invalid(message));
        let fail = |message: &str| fail_at(segments.len(), message);
        if segments.iter().any(|segment| segment.is_empty()) {
            return Err(fail("the key has an empty segment"));
        }
        let new = value.to_node();
        let Some(new_text) = new.as_str() else {
            return Err(fail(&format!("set needs a scalar value, found {}", new.kind())));
        };
        let Some((last, parents)) = segments.split_last() else {
            return Err(fail("the key is empty"));
        };
        let tree = parse_source(text, format, source)?;
        let target = Target::of(T::shape(), &tree, &segments);
        let exact = segments.iter().try_fold(&tree, |node, key| node.get(key));
        let table = match exact {
            Some(_) => None,
            None => Some(table_of(&tree, parents, &fail_at)?),
        };
        // The table may already hold the key under another spelling the field
        // accepts.
        let spelled = target.field.zip(table).and_then(|(field, table)| {
            let table = table.as_table()?;
            let key = field.find_key(table)?;
            Some((key, table.get(key)?))
        });
        let found = exact.or(spelled.map(|(_, node)| node));
        let held = spelled.map(|(key, _)| key.as_str().to_owned());
        let anchor = found.or(table).unwrap_or(&tree);
        let origin = anchor.origin().cloned();
        // A position is given only for a key that is in the file. For an
        // absent key the anchor is its table, or line 1, which says nothing
        // about the key, and a refused new line exists only in the edited
        // text.
        let present = found.is_some();
        let located = |err: ConfigError| match present {
            true => err.with_origin(origin.as_ref()),
            false => err,
        };
        if let (None, Some(info)) = (found, target.unknown) {
            let mut names = Vec::new();
            known_keys(info, &mut names);
            let suggestion = suggest(last, names).map(str::to_owned);
            let err = ConfigError::new(ErrorKind::UnknownKey { suggestion });
            return Err(located(path_at(segments.len(), err)));
        }
        if let Some(node) = found.filter(|node| node.as_str().is_none()) {
            let message = format!("the key holds a {}; set only replaces a scalar", node.kind());
            return Err(located(fail(&message)));
        }
        if target.guarded && !self.guarded {
            return Err(located(fail(GUARDED)));
        }
        let cannot =
            |why: &str| located(fail(&format!("the edit could not be made safely: {why}")));

        let shown = render_scalar(format, new_text, target.shape);
        let out = if found.is_some() {
            let Some(start) = origin
                .as_ref()
                .and_then(|origin| offset(format, text, origin.line(), origin.column()))
            else {
                return Err(cannot("the position of the value is unknown"));
            };
            let end = scalar_end(format, text, start).map_err(cannot)?;
            let (Some(head), Some(tail)) = (text.get(..start), text.get(end..)) else {
                return Err(cannot("the value lies outside the text"));
            };
            let mut out = String::with_capacity(text.len() + shown.len());
            out.push_str(head);
            out.push_str(&shown);
            out.push_str(tail);
            out
        } else {
            let anchor = origin
                .as_ref()
                .and_then(|origin| offset(format, text, origin.line(), origin.column()));
            add_key(format, text, parents, anchor, &render_key(format, last), &shown)
                .map_err(cannot)?
        };

        let reparsed =
            parse_source(&out, format, source).map_err(|_| cannot("the result does not parse"))?;
        let mut expected = tree;
        let mut stored = parents.to_vec();
        stored.push(held.as_deref().unwrap_or(last));
        if !put_scalar(&mut expected, &stored, new_text) || !same_value(&expected, &reparsed) {
            return Err(cannot("another value would change"));
        }
        if let Err(err) = T::from_node(&reparsed) {
            let mut leaves = Vec::new();
            err.into_leaves(&mut leaves);
            let hit = leaves
                .into_iter()
                .find(|leaf| leaf.path() == key || leaf.path() == target.canonical);
            if let Some(hit) = hit {
                return Err(if present { hit } else { hit.without_origin() });
            }
        }
        Ok(out)
    }

    /// [`set_str`](Self::set_str) on the file at `path`, written back through
    /// a temporary file that is renamed over it, as
    /// [`save`](crate::Writer::save) does. A file that does not exist is
    /// treated as empty and created; its directory must exist.
    ///
    /// # Errors
    ///
    /// The errors of [`set_str`](Self::set_str), an unsupported error when the
    /// format cannot be inferred, an I/O error when the file exists and cannot
    /// be read, and [`ErrorKind::Write`] when it cannot be written.
    pub fn set<T: FromNode>(
        &self,
        path: impl AsRef<Path>,
        key: &str,
        value: &(impl ToNode + ?Sized),
    ) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let format = self.format_of(path)?;
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            // An empty JSON document is an empty object, not empty text.
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::from(match format {
                #[cfg(feature = "toml")]
                FileFormat::Toml => "",
                #[cfg(feature = "yaml")]
                FileFormat::Yaml => "",
                #[cfg(feature = "json")]
                FileFormat::Json => "{}\n",
            }),
            Err(source) => {
                return Err(ConfigError::new(ErrorKind::Io { path: path.to_path_buf(), source }));
            },
        };
        let source = path.display().to_string();
        let out = self.set_text::<T>(&text, format, &source, key, value)?;
        write_back(path, &out)
    }

    /// Rename every key a field of `T` lists under `renamed_from` to the
    /// field's current key, in `text`. Returns the new text and the
    /// `(old path, new path)` pairs. When nothing is to be renamed the text
    /// comes back unchanged with an empty list.
    ///
    /// Only the key tokens change. Paths are dotted, with `[n]` for list
    /// positions.
    ///
    /// # Errors
    ///
    /// An invalid-value error when a field's old and current keys are both
    /// present, or when the rename could not be made safely; a syntax error
    /// when `text` does not parse.
    pub fn migrate_str<T: FromNode>(
        &self,
        text: &str,
        format: FileFormat,
    ) -> Result<(String, Vec<(String, String)>), ConfigError> {
        self.migrate_text::<T>(text, format, "<string>")
    }

    /// [`migrate_str`](Self::migrate_str) with positions reported against
    /// `source`.
    fn migrate_text<T: FromNode>(
        &self,
        text: &str,
        format: FileFormat,
        source: &str,
    ) -> Result<(String, Vec<(String, String)>), ConfigError> {
        let tree = parse_source(text, format, source)?;
        let mut walker = Walker { renames: Vec::new(), errors: Vec::new() };
        walker.node(T::shape(), &tree, &mut Vec::new(), &mut Vec::new());
        let Walker { renames, mut errors } = walker;
        if errors.len() > 1 {
            return Err(ConfigError::new(ErrorKind::Multiple(errors)));
        }
        if let Some(err) = errors.pop() {
            return Err(err);
        }
        if renames.is_empty() {
            return Ok((text.to_owned(), Vec::new()));
        }

        let cannot = |why: &str| {
            let keys: Vec<&str> = renames.iter().map(|r| r.old_path.as_str()).collect();
            ConfigError::invalid(format!(
                "renaming {} could not be made safely: {why}",
                keys.join(", ")
            ))
        };
        let mut edits = Vec::new();
        for rename in &renames {
            if rename.edits(format, text, &mut edits).is_none() {
                return Err(cannot("a key was not where the parser says"));
            }
        }
        let Some(out) = apply(text, edits) else {
            return Err(cannot("the edits overlap"));
        };
        let reparsed =
            parse_source(&out, format, source).map_err(|_| cannot("the result does not parse"))?;
        let mut expected = tree.clone();
        for rename in renames.iter().rev() {
            if rename.apply_to(&mut expected).is_none() {
                return Err(cannot("a key is missing from the tree"));
            }
        }
        if !same_value(&expected, &reparsed) {
            return Err(cannot("another value would change"));
        }
        let pairs = renames
            .into_iter()
            .map(|rename| (rename.old_path, rename.new_path))
            .collect();
        Ok((out, pairs))
    }

    /// [`migrate_str`](Self::migrate_str) on the file at `path`. A file with
    /// nothing to rename is left alone; otherwise it is written back through
    /// a temporary file that is renamed over it. Returns the
    /// `(old path, new path)` pairs.
    ///
    /// # Errors
    ///
    /// The errors of [`migrate_str`](Self::migrate_str), an unsupported error
    /// when the format cannot be inferred, an I/O error when the file cannot
    /// be read, and [`ErrorKind::Write`] when it cannot be written.
    pub fn migrate<T: FromNode>(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Vec<(String, String)>, ConfigError> {
        let path = path.as_ref();
        let (text, format) = self.read(path)?;
        let source = path.display().to_string();
        let (out, pairs) = self.migrate_text::<T>(&text, format, &source)?;
        if !pairs.is_empty() {
            write_back(path, &out)?;
        }
        Ok(pairs)
    }

    fn format_of(&self, path: &Path) -> Result<FileFormat, ConfigError> {
        match self.format {
            Some(format) => Ok(format),
            None => infer_from_extension(path),
        }
    }

    fn read(&self, path: &Path) -> Result<(String, FileFormat), ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| {
            ConfigError::new(ErrorKind::Io { path: path.to_path_buf(), source })
        })?;
        Ok((text, self.format_of(path)?))
    }
}

/// [`Editor::set`] with the default settings.
///
/// # Errors
///
/// See [`Editor::set`].
pub fn set<T: FromNode>(
    path: impl AsRef<Path>,
    key: &str,
    value: &(impl ToNode + ?Sized),
) -> Result<(), ConfigError> {
    Editor::new().set::<T>(path, key, value)
}

/// [`Editor::migrate`] with the default settings.
///
/// # Errors
///
/// See [`Editor::migrate`].
pub fn migrate<T: FromNode>(path: impl AsRef<Path>) -> Result<Vec<(String, String)>, ConfigError> {
    Editor::new().migrate::<T>(path)
}

fn write_back(path: &Path, text: &str) -> Result<(), ConfigError> {
    replace_file(path, text.as_bytes())
        .map_err(|source| ConfigError::new(ErrorKind::Write { path: path.to_path_buf(), source }))
}

/// What the shape says about the field a dotted key addresses.
struct Target {
    shape: Shape,
    guarded: bool,
    /// The path with every key spelled as the field declares it, which is how
    /// conversion errors name it.
    canonical: String,
    /// The field the whole path addresses, when it is a struct field.
    field: Option<&'static FieldInfo>,
    /// The struct whose fields do not include the last segment.
    unknown: Option<&'static StructInfo>,
}

impl Target {
    /// Follow `segments` through `T`'s shape, with `tree` telling which
    /// variant an enum holds.
    fn of(root: Shape, tree: &ConfigNode, segments: &[&str]) -> Self {
        let mut target = Self {
            shape: Shape::Any,
            guarded: false,
            canonical: String::new(),
            field: None,
            unknown: None,
        };
        target.walk(root, Some(tree), segments);
        target
    }

    fn push(&mut self, key: &str) {
        if !self.canonical.is_empty() {
            self.canonical.push('.');
        }
        self.canonical.push_str(key);
    }

    fn walk(&mut self, shape: Shape, node: Option<&ConfigNode>, segments: &[&str]) {
        let shape = strip_optional(shape);
        let Some((segment, rest)) = segments.split_first() else {
            self.shape = shape;
            return;
        };
        let child = node.and_then(|node| node.get(segment));
        match shape {
            Shape::Struct(info) => match find_field(info, segment, &mut self.guarded) {
                Some(field) => {
                    if rest.is_empty() {
                        self.field = Some(field);
                    }
                    self.guarded |= field.is_guarded();
                    self.push(field.key());
                    self.walk(field.shape(), child, rest);
                },
                None => {
                    if rest.is_empty() && !takes_any_key(info) {
                        self.unknown = Some(info);
                    }
                    self.other(segment, rest);
                },
            },
            Shape::Map(value) => {
                self.push(segment);
                self.walk(value(), child, rest);
            },
            Shape::Enum(info) => self.variant(info, node, segments),
            _ => self.other(segment, rest),
        }
    }

    /// A key the shape does not name.
    fn other(&mut self, segment: &str, rest: &[&str]) {
        self.push(segment);
        self.walk(Shape::Any, None, rest);
    }

    /// Step into the variant `segments` selects: the first segment names it
    /// in an externally tagged enum, the tag value in `node` otherwise.
    fn variant(&mut self, info: &'static EnumInfo, node: Option<&ConfigNode>, segments: &[&str]) {
        let Some((segment, rest)) = segments.split_first() else { return };
        let named = |name: &str| info.variants().iter().find(|variant| variant.key() == name);
        let Some(tag) = info.tag_key() else {
            self.push(segment);
            match named(segment) {
                Some(variant) => {
                    let child = node.and_then(|node| node.get(segment));
                    self.walk(variant.payload().unwrap_or(Shape::Any), child, rest);
                },
                None => self.any_variant(info, rest),
            }
            return;
        };
        let chosen = node
            .and_then(|node| node.get(tag))
            .and_then(ConfigNode::as_str)
            .and_then(named)
            .and_then(VariantInfo::payload);
        match chosen {
            _ if *segment == tag => self.other(segment, rest),
            Some(payload) => self.walk(payload, node, segments),
            None => self.any_variant(info, segments),
        }
    }

    /// The variant is unknown, so the path is guarded when it is guarded in
    /// any variant's payload.
    fn any_variant(&mut self, info: &'static EnumInfo, segments: &[&str]) {
        let mut guarded = self.guarded;
        let mut first = None;
        for payload in info.variants().iter().filter_map(VariantInfo::payload) {
            let mut sub = Self {
                shape: Shape::Any,
                guarded: self.guarded,
                canonical: self.canonical.clone(),
                field: None,
                unknown: None,
            };
            sub.walk(payload, None, segments);
            guarded |= sub.guarded;
            first.get_or_insert((sub.shape, sub.canonical));
        }
        self.guarded = guarded;
        if let Some((shape, canonical)) = first {
            self.shape = shape;
            self.canonical = canonical;
        } else {
            for segment in segments {
                self.push(segment);
            }
            self.shape = Shape::Any;
        }
    }
}

/// The field of `info` stored under `key` or one of its aliases, looking
/// through flattened fields. `guarded` is set when a flattened field on the
/// way is guarded.
fn find_field(
    info: &'static StructInfo,
    key: &str,
    guarded: &mut bool,
) -> Option<&'static FieldInfo> {
    for field in info.fields() {
        if field.is_flatten() {
            if let Shape::Struct(inner) = strip_optional(field.shape()) {
                if let Some(found) = find_field(inner, key, guarded) {
                    *guarded |= field.is_guarded();
                    return Some(found);
                }
            }
        } else if field.accepts(key) {
            return Some(field);
        }
    }
    None
}

/// Whether a key that no field names can still be read: a flattened field
/// that is not a struct (a map or an untyped value) takes the rest.
fn takes_any_key(info: &'static StructInfo) -> bool {
    info.fields()
        .iter()
        .filter(|field| field.is_flatten())
        .any(|field| match strip_optional(field.shape()) {
            Shape::Struct(inner) => takes_any_key(inner),
            _ => true,
        })
}

/// Every key the fields of `info` accept, through flattened structs.
fn known_keys(info: &'static StructInfo, out: &mut Vec<&'static str>) {
    for field in info.fields() {
        match strip_optional(field.shape()) {
            Shape::Struct(inner) if field.is_flatten() => known_keys(inner, out),
            _ if field.is_flatten() => {},
            _ => {
                out.push(field.key());
                out.extend_from_slice(field.alias_keys());
            },
        }
    }
}

/// Put the scalar `text` at the dotted path `segments`, which may be a new key
/// of an existing table.
fn put_scalar(root: &mut ConfigNode, segments: &[&str], text: &str) -> bool {
    let Some((last, parents)) = segments.split_last() else { return false };
    let mut node = root;
    for key in parents {
        let Value::Table(table) = &mut node.value else { return false };
        let Some(next) = table.get_mut(*key) else { return false };
        node = next;
    }
    let Value::Table(table) = &mut node.value else { return false };
    table.insert(Text::from(*last), ConfigNode::scalar(text));
    true
}

/// The table at `parents` below `tree`, or an error naming the first segment
/// that is absent or does not hold a table.
fn table_of<'t>(
    tree: &'t ConfigNode,
    parents: &[&str],
    fail_at: &impl Fn(usize, &str) -> ConfigError,
) -> Result<&'t ConfigNode, ConfigError> {
    if tree.as_table().is_none() {
        return Err(fail_at(0, "the file does not hold a table"));
    }
    let mut node = tree;
    for (depth, segment) in parents.iter().enumerate() {
        match node.get(segment) {
            Some(next) if next.as_table().is_some() => node = next,
            Some(next) => {
                let message =
                    format!("the key holds a {}; set only adds a key to a table", next.kind());
                return Err(fail_at(depth + 1, &message).with_origin(next.origin()));
            },
            None => {
                let message = "the table is not in the file, or is commented out; set only adds a \
                               key to a table that exists";
                return Err(fail_at(depth + 1, message));
            },
        }
    }
    Ok(node)
}

/// Byte offset of the 1-based `line` and character `column`. JSON and YAML
/// leave a leading byte-order mark out of the first line's columns, TOML
/// counts it.
fn offset(format: FileFormat, text: &str, line: u32, column: u32) -> Option<usize> {
    if line == 0 {
        return None;
    }
    let mut start = 0;
    for _ in 1..line {
        start += text.get(start..)?.find('\n')? + 1;
    }
    if line == 1 && !counts_bom(format) && text.starts_with('\u{feff}') {
        start = '\u{feff}'.len_utf8();
    }
    let skip = usize::try_from(column.checked_sub(1)?).ok()?;
    let (index, _) = text.get(start..)?.char_indices().nth(skip)?;
    Some(start + index)
}

fn counts_bom(format: FileFormat) -> bool {
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => true,
        #[cfg(feature = "json")]
        FileFormat::Json => false,
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => false,
    }
}

/// Index just past the closing quote of the string opening at `open`.
/// `escapes` makes a backslash skip the next byte; a string may cross lines
/// only when `multiline` is set.
fn quoted_end(text: &str, open: usize, escapes: bool, multiline: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = *bytes.get(open)?;
    let mut i = open + 1;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'\\' if escapes => i += 2,
            b'\n' if !multiline => return None,
            _ if byte == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

#[cfg(any(feature = "toml", feature = "json"))]
/// Index just past the run of bytes from `start` up to the first byte `stop`
/// accepts.
fn token_end(text: &str, start: usize, stop: fn(u8) -> bool) -> Result<usize, &'static str> {
    let rest = text
        .as_bytes()
        .get(start..)
        .ok_or("the value lies outside the text")?;
    match rest
        .iter()
        .position(|byte| stop(*byte))
        .unwrap_or(rest.len())
    {
        0 => Err("the value is empty"),
        len => Ok(start + len),
    }
}

/// Index just past the scalar that starts at `start`.
fn scalar_end(format: FileFormat, text: &str, start: usize) -> Result<usize, &'static str> {
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => toml_end(text, start),
        #[cfg(feature = "json")]
        FileFormat::Json => json_end(text, start),
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => yaml_end(text, start),
    }
}

#[cfg(feature = "toml")]
fn is_bare_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

#[cfg(feature = "toml")]
fn toml_stop(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'#' | b',' | b']' | b'}' | b'\n' | b'\r')
}

/// End of a multi-line string opened with three `quote` bytes at `start`. Up
/// to two quotes may sit right before the closing three.
#[cfg(feature = "toml")]
fn multiline_end(text: &str, start: usize, quote: u8, escapes: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = start + 3;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'\\' && escapes {
            i += 2;
        } else if byte == quote {
            let run = bytes.get(i..)?.iter().take_while(|b| **b == quote).count();
            if run >= 3 {
                return Some(i + run.min(5));
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(feature = "toml")]
fn toml_end(text: &str, start: usize) -> Result<usize, &'static str> {
    const OPEN: &str = "the string is not terminated";
    let bytes = text.as_bytes();
    let rest = text.get(start..).unwrap_or("");
    match bytes.get(start) {
        Some(b'"') if rest.starts_with("\"\"\"") => {
            multiline_end(text, start, b'"', true).ok_or(OPEN)
        },
        Some(b'\'') if rest.starts_with("'''") => {
            multiline_end(text, start, b'\'', false).ok_or(OPEN)
        },
        Some(b'"') => quoted_end(text, start, true, false).ok_or(OPEN),
        Some(b'\'') => quoted_end(text, start, false, false).ok_or(OPEN),
        _ => {
            let end = token_end(text, start, toml_stop)?;
            // A date and a time may be separated by one space.
            let spaced = end - start == 10
                && bytes.get(end) == Some(&b' ')
                && bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
            if spaced { token_end(text, end + 1, toml_stop) } else { Ok(end) }
        },
    }
}

#[cfg(feature = "json")]
fn json_end(text: &str, start: usize) -> Result<usize, &'static str> {
    if text.as_bytes().get(start) == Some(&b'"') {
        return quoted_end(text, start, true, false).ok_or("the string is not terminated");
    }
    token_end(text, start, |byte| matches!(byte, b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n'))
}

/// Whether `start` sits inside an unclosed flow collection on its own line.
#[cfg(feature = "yaml")]
fn in_flow(text: &str, start: usize) -> bool {
    let line = text
        .get(..start)
        .and_then(|head| head.rsplit('\n').next())
        .unwrap_or("");
    let mut depth = 0_i32;
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {},
            (None, '"' | '\'') => quote = Some(c),
            (None, '{' | '[') => depth += 1,
            (None, '}' | ']') => depth -= 1,
            (None, _) => {},
        }
    }
    depth > 0
}

#[cfg(feature = "yaml")]
fn yaml_end(text: &str, start: usize) -> Result<usize, &'static str> {
    const OPEN: &str = "the string is not terminated";
    let bytes = text.as_bytes();
    match bytes.get(start) {
        Some(b'"') => quoted_end(text, start, true, true).ok_or(OPEN),
        Some(b'\'') => {
            let mut i = start + 1;
            loop {
                match bytes.get(i) {
                    None => return Err(OPEN),
                    Some(b'\'') if bytes.get(i + 1) == Some(&b'\'') => i += 2,
                    Some(b'\'') => return Ok(i + 1),
                    Some(_) => i += 1,
                }
            }
        },
        Some(b'|' | b'>') => Err("block scalars are not supported"),
        Some(_) => {
            let flow = in_flow(text, start);
            let mut end = start;
            let mut i = start;
            while let Some(&byte) = bytes.get(i) {
                let after_space = i
                    .checked_sub(1)
                    .and_then(|before| bytes.get(before))
                    .is_some_and(|b| matches!(b, b' ' | b'\t'));
                match byte {
                    b'\n' | b'\r' => break,
                    b'#' if after_space => break,
                    b',' | b']' | b'}' if flow => break,
                    b' ' | b'\t' => {},
                    _ => end = i + 1,
                }
                i += 1;
            }
            if end > start { Ok(end) } else { Err("the value is empty") }
        },
        None => Err("the value lies outside the text"),
    }
}

#[derive(Clone)]
enum Seg {
    Key(String),
    Index(usize),
}

/// `parent` followed by `key`, as `a.b[2].key`.
fn render_path(parent: &[Seg], key: &str) -> String {
    let mut out = String::new();
    for seg in parent {
        match seg {
            Seg::Key(key) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(key);
            },
            Seg::Index(index) => {
                let _ = write!(out, "[{index}]");
            },
        }
    }
    if !out.is_empty() {
        out.push('.');
    }
    out.push_str(key);
    out
}

/// One key to rename. `parent` is the path of its table with the key names
/// as they stand in the file; `node` is the value under the old key.
struct Rename<'t> {
    parent: Vec<Seg>,
    old: &'static str,
    new: &'static str,
    node: &'t ConfigNode,
    old_path: String,
    new_path: String,
}

struct Walker<'t> {
    /// Parents come before their children.
    renames: Vec<Rename<'t>>,
    errors: Vec<ConfigError>,
}

impl<'t> Walker<'t> {
    fn node(&mut self, shape: Shape, node: &'t ConfigNode, old: &mut Vec<Seg>, new: &mut Vec<Seg>) {
        match strip_optional(shape) {
            Shape::Struct(info) => {
                if let Some(table) = node.as_table() {
                    self.fields(info, table, old, new);
                }
            },
            Shape::List(inner) => {
                let inner = inner();
                for (index, item) in node.as_array().unwrap_or_default().iter().enumerate() {
                    old.push(Seg::Index(index));
                    new.push(Seg::Index(index));
                    self.node(inner, item, old, new);
                    old.pop();
                    new.pop();
                }
            },
            Shape::Map(value) => {
                let value = value();
                for (key, child) in node.as_table().into_iter().flatten() {
                    old.push(Seg::Key(key.as_str().to_owned()));
                    new.push(Seg::Key(key.as_str().to_owned()));
                    self.node(value, child, old, new);
                    old.pop();
                    new.pop();
                }
            },
            _ => {},
        }
    }

    fn fields(
        &mut self,
        info: &'static StructInfo,
        table: &'t Table,
        old: &mut Vec<Seg>,
        new: &mut Vec<Seg>,
    ) {
        for field in info.fields() {
            if field.is_flatten() {
                if let Shape::Struct(inner) = strip_optional(field.shape()) {
                    self.fields(inner, table, old, new);
                }
                continue;
            }
            let mut stale = field
                .old_keys()
                .iter()
                .copied()
                .filter(|key| table.contains_key(*key));
            let first = stale.next();
            let found = if let Some(old_key) = first {
                let other = std::iter::once(field.key())
                    .chain(field.alias_keys().iter().copied())
                    .find(|key| *key != old_key && table.contains_key(*key));
                if let Some(other) = other {
                    let message = format!("`{old_key}` and `{other}` are both set; remove one");
                    let err = old.iter().rev().fold(
                        ConfigError::invalid(message).at_key(field.key()),
                        |err, seg| match seg {
                            Seg::Key(key) => err.at_key(key),
                            Seg::Index(index) => err.at_index(*index),
                        },
                    );
                    let origin = table.get(old_key).and_then(ConfigNode::origin);
                    self.errors.push(err.with_origin(origin));
                    continue;
                }
                table.get(old_key).map(|node| (old_key, node))
            } else {
                std::iter::once(field.key())
                    .chain(field.alias_keys().iter().copied())
                    .find_map(|key| table.get(key).map(|node| (key, node)))
            };
            let Some((text_key, child)) = found else { continue };
            if let Some(old_key) = first {
                self.renames.push(Rename {
                    parent: old.clone(),
                    old: old_key,
                    new: field.key(),
                    node: child,
                    old_path: render_path(old, old_key),
                    new_path: render_path(new, field.key()),
                });
            }
            let new_key = if first.is_some() { field.key() } else { text_key };
            old.push(Seg::Key(text_key.to_owned()));
            new.push(Seg::Key(new_key.to_owned()));
            self.node(field.shape(), child, old, new);
            old.pop();
            new.pop();
        }
    }
}

struct Edit {
    span: Range<usize>,
    text: String,
}

/// `text` with every edit spliced in; `None` when two overlap or one lies
/// outside the text.
fn apply(text: &str, mut edits: Vec<Edit>) -> Option<String> {
    edits.sort_by_key(|edit| (edit.span.start, edit.span.end));
    edits.dedup_by(|a, b| a.span == b.span && a.text == b.text);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in &edits {
        out.push_str(text.get(cursor..edit.span.start)?);
        out.push_str(&edit.text);
        cursor = edit.span.end;
    }
    out.push_str(text.get(cursor..)?);
    Some(out)
}

impl Rename<'_> {
    /// The edits that rename this key: its own token, and in TOML every
    /// header that spells the table the old key opens.
    fn edits(&self, format: FileFormat, text: &str, out: &mut Vec<Edit>) -> Option<()> {
        let origin = self.node.origin()?;
        let at = offset(format, text, origin.line(), origin.column())?;
        let span = key_span(format, text, at, self.node, self.old)?;
        let key = render_key(format, self.new);
        #[cfg(feature = "toml")]
        {
            if matches!(format, FileFormat::Toml) && !toml_value_form(self.node, text, at) {
                let parents: Vec<&str> = self
                    .parent
                    .iter()
                    .filter_map(|seg| match seg {
                        Seg::Key(key) => Some(key.as_str()),
                        Seg::Index(_) => None,
                    })
                    .collect();
                toml_header_edits(text, &parents, self.old, &key, out);
            }
        }
        out.push(Edit { span, text: key });
        Some(())
    }

    /// Rename the key in `root`, a copy of the tree the rename was found in.
    fn apply_to(&self, root: &mut ConfigNode) -> Option<()> {
        let mut node = root;
        for seg in &self.parent {
            node = match (seg, &mut node.value) {
                (Seg::Key(key), Value::Table(table)) => table.get_mut(key.as_str())?,
                (Seg::Index(index), Value::Array(items)) => items.get_mut(*index)?,
                _ => return None,
            };
        }
        let Value::Table(table) = &mut node.value else { return None };
        let moved = table.remove(self.old)?;
        table.insert(Text::from(self.new), moved);
        Some(())
    }
}

/// The span of the old key's token, given where its node starts.
fn key_span(
    format: FileFormat,
    text: &str,
    at: usize,
    node: &ConfigNode,
    old: &str,
) -> Option<Range<usize>> {
    #[cfg(not(feature = "toml"))]
    let _ = node;
    match format {
        #[cfg(feature = "toml")]
        FileFormat::Toml => {
            if toml_value_form(node, text, at) {
                let sep = separator_before(text, at, b'=', false)?;
                key_ending_at(text, sep, old, toml_boundary)
            } else {
                key_token_at(text, at, old)
            }
        },
        #[cfg(feature = "json")]
        FileFormat::Json => {
            let sep = separator_before(text, at, b':', true)?;
            key_ending_at(text, sep, old, |_| true)
        },
        #[cfg(feature = "yaml")]
        FileFormat::Yaml => {
            let sep =
                separator_before(text, at, b':', false).or_else(|| prev_line_colon(text, at))?;
            key_ending_at(text, sep, old, yaml_boundary)
        },
    }
}

/// Index of `sep` when only blanks (and newlines, if `newlines`) lie between
/// it and `at`.
fn separator_before(text: &str, at: usize, sep: u8, newlines: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = at;
    while i > 0 {
        i -= 1;
        match *bytes.get(i)? {
            b' ' | b'\t' => {},
            b'\n' | b'\r' if newlines => {},
            byte if byte == sep => return Some(i),
            _ => return None,
        }
    }
    None
}

/// The token of the key named `old` that ends before the separator at `sep`,
/// quotes included. `boundary` tells whether the byte before a bare key may
/// precede one.
fn key_ending_at(
    text: &str,
    sep: usize,
    old: &str,
    boundary: fn(Option<u8>) -> bool,
) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let mut end = sep;
    while end > 0 && matches!(bytes.get(end - 1), Some(b' ' | b'\t')) {
        end -= 1;
    }
    let last = *bytes.get(end.checked_sub(1)?)?;
    if last == b'"' || last == b'\'' {
        let inner_end = end - 1;
        let mut start = inner_end;
        loop {
            start = start.checked_sub(1)?;
            let escaped = bytes
                .get(..start)?
                .iter()
                .rev()
                .take_while(|byte| **byte == b'\\')
                .count()
                % 2
                == 1;
            if bytes.get(start) == Some(&last) && (last == b'\'' || !escaped) {
                break;
            }
        }
        return (text.get(start + 1..inner_end)? == old).then_some(start..end);
    }
    let start = end.checked_sub(old.len())?;
    let bom = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let before = start
        .checked_sub(1)
        .filter(|at| *at >= bom)
        .and_then(|at| bytes.get(at).copied());
    (text.get(start..end)? == old && boundary(before)).then_some(start..end)
}

/// Whether a TOML node starts at its value, so its key lies before an `=`.
/// A table or array of tables starts at its key instead.
#[cfg(feature = "toml")]
fn toml_value_form(node: &ConfigNode, text: &str, at: usize) -> bool {
    node.as_str().is_some() || matches!(text.as_bytes().get(at), Some(b'[' | b'{'))
}

#[cfg(feature = "toml")]
fn toml_boundary(before: Option<u8>) -> bool {
    !before.is_some_and(is_bare_key_byte)
}

/// The key token that starts at `at`.
#[cfg(feature = "toml")]
fn key_token_at(text: &str, at: usize, old: &str) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    match bytes.get(at)? {
        b'"' | b'\'' => {
            let end = quoted_end(text, at, false, false)?;
            (text.get(at + 1..end - 1)? == old).then_some(at..end)
        },
        _ => {
            let end = at + old.len();
            let whole = !bytes.get(end).copied().is_some_and(is_bare_key_byte);
            (text.get(at..end)? == old && whole).then_some(at..end)
        },
    }
}

/// Edits for every `[header]` and `[[header]]` line whose dotted key runs
/// through `parents` and then `old`.
#[cfg(feature = "toml")]
fn toml_header_edits(text: &str, parents: &[&str], old: &str, key: &str, out: &mut Vec<Edit>) {
    let mut base = 0;
    for line in text.split_inclusive('\n') {
        if let Some(span) = header_part(line, base, parents, old) {
            out.push(Edit { span, text: key.to_owned() });
        }
        base += line.len();
    }
}

/// The key parts of a table header with their spans, and whether it opens an
/// array of tables.
#[cfg(feature = "toml")]
type Header<'t> = (Vec<(&'t str, Range<usize>)>, bool);

/// The key parts of the `[header]` or `[[header]]` on `line` (which starts at
/// byte `base`), each with its span, and whether it is a `[[header]]`.
#[cfg(feature = "toml")]
fn header_parts(line: &str, base: usize) -> Option<Header<'_>> {
    let bytes = line.as_bytes();
    let blank = |i: usize| matches!(bytes.get(i), Some(b' ' | b'\t'));
    let mut i = bytes.iter().position(|b| !matches!(b, b' ' | b'\t'))?;
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let array = bytes.get(i + 1) == Some(&b'[');
    i += if array { 2 } else { 1 };
    let mut parts: Vec<(&str, Range<usize>)> = Vec::new();
    loop {
        while blank(i) {
            i += 1;
        }
        let start = i;
        let (name, end) = match *bytes.get(i)? {
            b'"' | b'\'' => {
                let end = quoted_end(line, i, false, false)?;
                (line.get(i + 1..end - 1)?, end)
            },
            byte if is_bare_key_byte(byte) => {
                let len = bytes
                    .get(i..)?
                    .iter()
                    .take_while(|b| is_bare_key_byte(**b))
                    .count();
                (line.get(i..i + len)?, i + len)
            },
            _ => return None,
        };
        if name.contains('\\') {
            return None;
        }
        parts.push((name, base + start..base + end));
        i = end;
        while blank(i) {
            i += 1;
        }
        if bytes.get(i) == Some(&b'.') {
            i += 1;
        } else {
            break;
        }
    }
    if bytes.get(i) != Some(&b']') {
        return None;
    }
    Some((parts, array))
}

/// The span of `old` in the header on `line` (which starts at byte `base`),
/// when the key parts before it are `parents`.
#[cfg(feature = "toml")]
fn header_part(line: &str, base: usize, parents: &[&str], old: &str) -> Option<Range<usize>> {
    let (parts, _) = header_parts(line, base)?;
    let (name, span) = parts.get(parents.len())?;
    let prefix = parts
        .iter()
        .zip(parents)
        .all(|((name, _), parent)| name == parent);
    (*name == old && prefix).then(|| span.clone())
}

#[cfg(feature = "yaml")]
fn yaml_boundary(before: Option<u8>) -> bool {
    before.is_none_or(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'{' | b','))
}

/// Index of the `:` that ends the last line before the one holding `at`, when
/// `at` starts its line (a block value under a key) and that line is a key.
#[cfg(feature = "yaml")]
fn prev_line_colon(text: &str, at: usize) -> Option<usize> {
    let mut line_start = text.get(..at)?.rfind('\n').map_or(0, |i| i + 1);
    if !text
        .get(line_start..at)?
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t'))
    {
        return None;
    }
    while line_start > 0 {
        let end = line_start - 1;
        let start = text.get(..end)?.rfind('\n').map_or(0, |i| i + 1);
        let line = text.get(start..end)?;
        line_start = start;
        let cut = line.find(" #").or_else(|| line.find("\t#"));
        let code = cut.and_then(|i| line.get(..i)).unwrap_or(line).trim_end();
        if code.trim_start().is_empty() || code.trim_start().starts_with('#') {
            continue;
        }
        return if code.ends_with(':') { Some(start + code.len() - 1) } else { None };
    }
    None
}
