//! Secret references: `env:NAME` and `file:PATH` values in `sensitive` fields
//! are replaced by what they point to before the configuration converts.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::__private::Collector;
use crate::{ConfigError, ConfigNode, FieldInfo, Origin, PathSegment, Shape, Table, Text, Value};

/// The most a secret file may hold.
const MAX_FILE: u64 = 1024 * 1024;

/// Looks a variable up: `None` when unset, `Err` when it is not valid UTF-8.
pub(crate) type Vars<'a> = &'a dyn Fn(&str) -> Option<Result<String, OsString>>;

/// Resolve every reference under a `sensitive` field of `root`.
///
/// # Errors
/// Every reference that cannot be resolved, each at its key path.
pub(crate) fn resolve(
    root: &mut ConfigNode,
    shape: Shape,
    vars: Vars<'_>,
) -> Result<(), ConfigError> {
    let mut walker = Walker {
        vars,
        errors: Collector::new(),
        path: Vec::new(),
    };
    walker.shape(root, shape);
    walker.errors.finish(())
}

struct Walker<'a> {
    vars: Vars<'a>,
    errors: Collector,
    /// Keys and indices from the root down to the node being visited.
    path: Vec<PathSegment>,
}

impl Walker<'_> {
    fn shape(&mut self, node: &mut ConfigNode, shape: Shape) {
        match shape {
            Shape::Optional(inner) => self.shape(node, inner()),
            Shape::Struct(info) => {
                if let Value::Table(table) = &mut node.value {
                    self.fields(table, info.fields(), false);
                }
            },
            Shape::List(item) => {
                if let Value::Array(items) = &mut node.value {
                    let item = item();
                    for (index, child) in items.iter_mut().enumerate() {
                        self.path.push(PathSegment::Index(index));
                        self.shape(child, item);
                        self.path.pop();
                    }
                }
            },
            Shape::Map(item) => {
                if let Value::Table(table) = &mut node.value {
                    let item = item();
                    for (key, child) in table.iter_mut() {
                        self.path.push(PathSegment::Key(key.as_str().to_owned()));
                        self.shape(child, item);
                        self.path.pop();
                    }
                }
            },
            Shape::Enum(info) => self.variant(node, info),
            _ => {},
        }
    }

    /// The payload of the variant `node` selects: through the tag key, or as
    /// the only key of an externally tagged table.
    fn variant(&mut self, node: &mut ConfigNode, info: &'static crate::EnumInfo) {
        let Value::Table(table) = &mut node.value else { return };
        if let Some(tag) = info.tag_key() {
            let chosen = table
                .get(tag)
                .and_then(ConfigNode::as_str)
                .and_then(|name| info.variants().iter().find(|variant| variant.key() == name));
            if let Some(payload) = chosen.and_then(|variant| variant.payload()) {
                self.shape(node, payload);
            }
            return;
        }
        for variant in info.variants() {
            let Some(payload) = variant.payload() else { continue };
            if let Some(child) = table.get_mut(variant.key()) {
                self.path.push(PathSegment::Key(variant.key().to_owned()));
                self.shape(child, payload);
                self.path.pop();
            }
        }
    }

    /// `secret`: an enclosing field is sensitive, so every scalar resolves.
    fn fields(&mut self, table: &mut Table, fields: &'static [FieldInfo], secret: bool) {
        for field in fields {
            let secret = secret || field.is_sensitive();
            if field.is_flatten() {
                if let Shape::Struct(info) = strip_optional(field.shape()) {
                    self.fields(table, info.fields(), secret);
                }
                continue;
            }
            let Some(key) = field.find_key(table).map(|key| key.as_str().to_owned()) else {
                continue;
            };
            let Some(child) = table.get_mut(key.as_str()) else { continue };
            self.path.push(PathSegment::Key(field.key().to_owned()));
            if secret {
                self.all(child);
            } else {
                self.shape(child, field.shape());
            }
            self.path.pop();
        }
    }

    /// Resolve every scalar under `node`.
    fn all(&mut self, node: &mut ConfigNode) {
        if matches!(node.value, Value::Scalar(_)) {
            self.scalar(node);
            return;
        }
        match &mut node.value {
            Value::Scalar(_) | Value::Null => {},
            Value::Array(items) => {
                for (index, child) in items.iter_mut().enumerate() {
                    self.path.push(PathSegment::Index(index));
                    self.all(child);
                    self.path.pop();
                }
            },
            Value::Table(table) => {
                for (key, child) in table.iter_mut() {
                    self.path.push(PathSegment::Key(key.as_str().to_owned()));
                    self.all(child);
                    self.path.pop();
                }
            },
        }
    }

    fn scalar(&mut self, node: &mut ConfigNode) {
        let Some(text) = node.as_str() else { return };
        let outcome = if let Some(name) = reference(text, "env:") {
            self.variable(name)
        } else if let Some(path) = reference(text, "file:") {
            read_file(path, node.origin())
        } else {
            return;
        };
        match outcome {
            Ok(value) => node.value = Value::Scalar(Text::from(value)),
            Err(message) => {
                let mut err = ConfigError::invalid(message);
                for segment in self.path.iter().rev() {
                    err = match segment {
                        PathSegment::Key(key) => err.at_key(key),
                        PathSegment::Index(index) => err.at_index(*index),
                    };
                }
                self.errors.push(err.with_origin(node.origin()));
            },
        }
    }

    fn variable(&self, name: &str) -> Result<String, String> {
        match (self.vars)(name) {
            Some(Ok(value)) => Ok(value),
            Some(Err(_)) => {
                Err(format!("secret reference `env:{name}`: variable is not valid UTF-8"))
            },
            None => Err(format!("secret reference `env:{name}`: variable is not set")),
        }
    }
}

fn strip_optional(shape: Shape) -> Shape {
    match shape {
        Shape::Optional(inner) => strip_optional(inner()),
        other => other,
    }
}

/// The text after `prefix`, when there is any.
fn reference<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.strip_prefix(prefix).filter(|rest| !rest.is_empty())
}

/// The file's contents without one trailing newline. A relative `path` is
/// resolved against the directory of the config file the value came from, when
/// the origin has a position; any other origin leaves it to the working
/// directory.
fn read_file(path: &str, origin: Option<&Origin>) -> Result<String, String> {
    let given = Path::new(path);
    let full: PathBuf = match origin
        .filter(|origin| origin.line() > 0)
        .and_then(|origin| Path::new(origin.source()).parent())
    {
        Some(dir) if given.is_relative() => dir.join(given),
        _ => given.to_path_buf(),
    };
    let cannot = |why: &dyn std::fmt::Display| {
        format!("secret reference `file:{path}`: cannot read {}: {why}", full.display())
    };
    let meta = fs::metadata(&full).map_err(|err| cannot(&err))?;
    if !meta.is_file() {
        return Err(cannot(&"not a regular file"));
    }
    let mut text = String::new();
    File::open(&full)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_string(&mut text))
        .map_err(|err| cannot(&err))?;
    if u64::try_from(text.len()).is_ok_and(|len| len > MAX_FILE) {
        return Err(cannot(&"the file is larger than 1 MiB"));
    }
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Ok(text)
}
