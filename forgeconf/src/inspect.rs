//! Machine-readable views of a configuration type, for tools and agents: the
//! schema, a JSON Schema, the effective values with their sources, JSON
//! errors and unknown environment variable warnings.
//!
//! The JSON is hand-written, so the crate keeps no serializer dependency.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::fmt::Write as _;

use crate::quote::push_quoted;
use crate::source::walk;
use crate::suggest::suggest;
use crate::{
    ConfigError,
    ConfigNode,
    ErrorKind,
    FieldInfo,
    FromNode,
    Origin,
    Shape,
    Table,
    Text,
    Value,
    Warning,
};

/// A JSON object under construction; members keep the order they are added.
struct Obj {
    out: String,
    first: bool,
}

impl Obj {
    fn new() -> Self {
        Self { out: String::from("{"), first: true }
    }

    fn key(&mut self, key: &str) -> &mut String {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        push_quoted(&mut self.out, key);
        self.out.push(':');
        &mut self.out
    }

    fn raw(&mut self, key: &str, json: &str) {
        self.key(key).push_str(json);
    }

    fn string(&mut self, key: &str, text: &str) {
        push_quoted(self.key(key), text);
    }

    fn bool(&mut self, key: &str, value: bool) {
        self.raw(key, if value { "true" } else { "false" });
    }

    fn strings<'a>(&mut self, key: &str, items: impl IntoIterator<Item = &'a str>) {
        let out = self.key(key);
        out.push('[');
        for (i, item) in items.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_quoted(out, item);
        }
        out.push(']');
    }

    fn finish(mut self) -> String {
        self.out.push('}');
        self.out
    }
}

/// `[]`, or one entry per line between brackets.
fn array_lines(entries: &[String]) -> String {
    if entries.is_empty() {
        return "[]".to_owned();
    }
    format!("[\n{}\n]", entries.join(",\n"))
}

fn strip_optional(shape: Shape) -> Shape {
    match shape {
        Shape::Optional(inner) => strip_optional(inner()),
        other => other,
    }
}

fn type_label(shape: Shape) -> &'static str {
    match shape {
        Shape::Scalar(label) => label,
        Shape::Bool => "bool",
        Shape::Optional(inner) => type_label(inner()),
        Shape::List(_) => "list",
        Shape::Map(_) => "map",
        Shape::Struct(_) => "table",
        Shape::Enum(_) => "enum",
        Shape::Any => "any",
    }
}

/// The variant keys of an enum whose variants all lack a payload.
fn unit_values(shape: Shape) -> Option<Vec<&'static str>> {
    match shape {
        Shape::Enum(info) if info.variants().iter().all(|v| v.payload().is_none()) => Some(
            info.variants()
                .iter()
                .map(crate::VariantInfo::key)
                .collect(),
        ),
        _ => None,
    }
}

/// Whether a missing key still loads. A secret field's default is never
/// evaluated, so only its recorded source text counts for it.
fn has_default(field: &FieldInfo, secret: bool) -> bool {
    field.default_value().is_some()
        || field.is_optional()
        || (!secret && field.literal_default().is_some())
}

/// What only the walk over leaves knows: the effective variable and flag.
struct Facts {
    env: Option<String>,
    flag: Option<String>,
}

#[cfg(feature = "cli")]
fn leaf_facts(shape: Shape) -> HashMap<String, Facts> {
    walk::leaves(shape)
        .into_iter()
        .map(|leaf| {
            let flag = (!leaf.field.is_skip_cli())
                .then(|| format!("--{}", crate::source::cli::long_name(&leaf)));
            (leaf.path.join("."), Facts { env: leaf.env, flag })
        })
        .collect()
}

#[cfg(not(feature = "cli"))]
fn leaf_facts(shape: Shape) -> HashMap<String, Facts> {
    let mut out = HashMap::new();
    let walked: Result<(), Infallible> = walk::visit(shape, true, &mut |path, _, _, env| {
        out.insert(path.join("."), Facts { env: env.map(str::to_owned), flag: None });
        Ok(())
    });
    walked.unwrap_or(());
    out
}

/// JSON description of the configuration surface of `T`.
///
/// The result is an object with `name`, `doc`, `env_prefix` and `fields`;
/// absent members are left out. `fields` has one entry per field, flattened to
/// dotted paths: `server.port`, list items as `servers[]`, map values as
/// `limits.*`, each entry on its own line. An entry has `path`, `type` (the
/// shape label, or `bool`, `list`, `map`, `table`, `enum`, `any`), `required`,
/// `default` (the literal, as a JSON value) or `default_expr` (source text),
/// `doc`, `env`, `flag` and `short` (the effective ones, only with the `cli`
/// feature and for fields a flag can set), `aliases`, `renamed_from`,
/// `sensitive`, `guarded`, `deprecated` (the message, empty when none was
/// given), `validate` (source text of each validator) and `values` (the
/// variants of an enum without payloads). The default of a `sensitive` field,
/// or of any field below one, is never shown.
#[must_use]
pub fn schema<T: FromNode>() -> String {
    schema_of(T::shape())
}

pub(crate) fn schema_of(shape: Shape) -> String {
    let mut root = Obj::new();
    let mut entries = Vec::new();
    match shape {
        Shape::Struct(info) => {
            root.string("name", info.name());
            if let Some(doc) = info.docs().filter(|doc| !doc.is_empty()) {
                root.string("doc", doc);
            }
            if let Some(prefix) = info.prefix() {
                root.string("env_prefix", prefix);
            }
            let facts = leaf_facts(shape);
            collect_entries(info.fields(), &mut String::new(), false, &facts, &mut entries);
        },
        other => root.string("name", type_label(other)),
    }
    root.raw("fields", &array_lines(&entries));
    root.finish()
}

fn collect_entries(
    fields: &'static [FieldInfo],
    path: &mut String,
    secret: bool,
    facts: &HashMap<String, Facts>,
    out: &mut Vec<String>,
) {
    for field in fields {
        let shape = strip_optional(field.shape());
        let secret = secret || field.is_sensitive();
        if field.is_flatten() {
            if let Shape::Struct(info) = shape {
                collect_entries(info.fields(), path, secret, facts, out);
            }
            continue;
        }
        let mark = path.len();
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(field.key());
        out.push(field_entry(field, shape, path, secret, facts));
        collect_inner(shape, path, secret, facts, out);
        path.truncate(mark);
    }
}

/// Entries below a value: the fields of a table, the items of a list, the
/// values of a map.
fn collect_inner(
    shape: Shape,
    path: &mut String,
    secret: bool,
    facts: &HashMap<String, Facts>,
    out: &mut Vec<String>,
) {
    match shape {
        Shape::Struct(info) => collect_entries(info.fields(), path, secret, facts, out),
        Shape::List(item) => collect_item(strip_optional(item()), path, "[]", secret, facts, out),
        Shape::Map(item) => collect_item(strip_optional(item()), path, ".*", secret, facts, out),
        _ => {},
    }
}

fn collect_item(
    item: Shape,
    path: &mut String,
    suffix: &str,
    secret: bool,
    facts: &HashMap<String, Facts>,
    out: &mut Vec<String>,
) {
    let mark = path.len();
    path.push_str(suffix);
    let mut entry = Obj::new();
    entry.string("path", path);
    entry.string("type", type_label(item));
    if let Some(values) = unit_values(item) {
        entry.strings("values", values);
    }
    out.push(entry.finish());
    collect_inner(item, path, secret, facts, out);
    path.truncate(mark);
}

/// `secret`: the field or an enclosing one is `sensitive`, so no default shows.
fn field_entry(
    field: &'static FieldInfo,
    shape: Shape,
    path: &str,
    secret: bool,
    facts: &HashMap<String, Facts>,
) -> String {
    let mut entry = Obj::new();
    entry.string("path", path);
    entry.string("type", type_label(shape));
    entry.bool("required", !has_default(field, secret));
    if !secret {
        match (field.literal_default(), field.default_value()) {
            (Some(literal), _) => entry.raw("default", &literal),
            (None, Some(expr)) => entry.string("default_expr", expr),
            (None, None) => {},
        }
    }
    if let Some(doc) = field.docs() {
        entry.string("doc", doc);
    }
    let fact = facts.get(path);
    if let Some(env) = fact.and_then(|fact| fact.env.as_deref()) {
        entry.string("env", env);
    }
    if let Some(flag) = fact.and_then(|fact| fact.flag.as_deref()) {
        entry.string("flag", flag);
        if let Some(short) = field.short_flag() {
            entry.string("short", &format!("-{short}"));
        }
    }
    let old = field.old_keys();
    let aliases = field
        .alias_keys()
        .iter()
        .copied()
        .filter(|alias| !old.contains(alias))
        .collect::<Vec<_>>();
    if !aliases.is_empty() {
        entry.strings("aliases", aliases);
    }
    if !old.is_empty() {
        entry.strings("renamed_from", old.iter().copied());
    }
    if field.is_sensitive() {
        entry.bool("sensitive", true);
    }
    if field.is_guarded() {
        entry.bool("guarded", true);
    }
    if let Some(message) = field.deprecation() {
        entry.string("deprecated", message);
    }
    if !field.validator_texts().is_empty() {
        entry.strings("validate", field.validator_texts().iter().copied());
    }
    if let Some(values) = unit_values(shape) {
        entry.strings("values", values);
    }
    entry.finish()
}

/// JSON Schema (draft 2020-12) for the configuration file of `T`.
///
/// Tables become objects with `properties` and `required`, integers
/// `integer`, floats `number`, booleans `boolean`, other scalars `string`,
/// lists `array` with `items`, maps `object` with `additionalProperties`, and
/// enums without payloads `enum`; an enum with payloads is a permissive
/// object. `description` comes from the docs, `default` from the literal
/// default, `deprecated` and `writeOnly` (for `sensitive` fields) are `true`.
/// A validator whose arguments are literals adds bounds: `range(a..=b)`,
/// `range(a..)` and `range(..=b)` give `minimum` and `maximum`, `len(..)` and
/// `non_empty()` give `minLength` and `maxLength` (`minItems` and `maxItems`
/// on a list, `minProperties` and `maxProperties` on a map), and
/// `one_of([..])` gives `enum`. Any other validator adds nothing. String
/// lengths count characters in the schema and bytes in the validator.
#[must_use]
pub fn json_schema<T: FromNode>() -> String {
    let shape = T::shape();
    let mut root = Obj::new();
    root.string("$schema", "https://json-schema.org/draft/2020-12/schema");
    if let Shape::Struct(info) = shape {
        root.string("title", info.name());
        if let Some(doc) = info.docs().filter(|doc| !doc.is_empty()) {
            root.string("description", doc);
        }
    }
    shape_members(&mut root, shape, false);
    root.finish()
}

fn shape_schema(shape: Shape, secret: bool) -> String {
    let mut obj = Obj::new();
    shape_members(&mut obj, shape, secret);
    obj.finish()
}

fn shape_members(obj: &mut Obj, shape: Shape, secret: bool) {
    match shape {
        Shape::Scalar(label) => obj.string("type", scalar_type(label)),
        Shape::Bool => obj.string("type", "boolean"),
        Shape::Optional(inner) => shape_members(obj, inner(), secret),
        Shape::List(item) => {
            obj.string("type", "array");
            obj.raw("items", &shape_schema(item(), secret));
        },
        Shape::Map(item) => {
            obj.string("type", "object");
            obj.raw("additionalProperties", &shape_schema(item(), secret));
        },
        Shape::Struct(info) => {
            obj.string("type", "object");
            let mut properties = Obj::new();
            let mut required = Vec::new();
            collect_properties(info.fields(), &mut properties, &mut required, secret);
            obj.raw("properties", &properties.finish());
            if !required.is_empty() {
                obj.strings("required", required);
            }
        },
        Shape::Enum(info) => match unit_values(shape) {
            Some(values) => {
                obj.string("type", "string");
                obj.strings("enum", values);
            },
            None if info.variants().iter().any(|v| v.payload().is_none()) => {
                obj.raw("type", "[\"object\",\"string\"]");
            },
            None => obj.string("type", "object"),
        },
        Shape::Any => {},
    }
}

fn scalar_type(label: &str) -> &'static str {
    match label {
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" => "integer",
        "f32" | "f64" => "number",
        _ => "string",
    }
}

fn collect_properties(
    fields: &'static [FieldInfo],
    properties: &mut Obj,
    required: &mut Vec<&'static str>,
    secret: bool,
) {
    for field in fields {
        let shape = strip_optional(field.shape());
        if field.is_flatten() {
            if let Shape::Struct(info) = shape {
                collect_properties(
                    info.fields(),
                    properties,
                    required,
                    secret || field.is_sensitive(),
                );
            }
            continue;
        }
        properties.raw(field.key(), &field_schema(field, shape, secret));
        if !has_default(field, secret || field.is_sensitive()) {
            required.push(field.key());
        }
    }
}

fn field_schema(field: &FieldInfo, shape: Shape, secret: bool) -> String {
    let secret = secret || field.is_sensitive();
    let mut obj = Obj::new();
    shape_members(&mut obj, shape, secret);
    if let Some(doc) = field.docs() {
        obj.string("description", doc);
    }
    if !secret {
        if let Some(literal) = field.literal_default() {
            obj.raw("default", &literal);
        }
    }
    if field.deprecation().is_some() {
        obj.bool("deprecated", true);
    }
    if field.is_sensitive() {
        obj.bool("writeOnly", true);
    }
    let own_enum = unit_values(shape).is_some();
    let mut bounds: Vec<(&'static str, String)> = Vec::new();
    for text in field.validator_texts() {
        for (key, value) in constraints(text, shape) {
            let seen = bounds.iter().any(|(seen, _)| *seen == key);
            if !seen && !(own_enum && key == "enum") {
                bounds.push((key, value));
            }
        }
    }
    for (key, value) in bounds {
        obj.raw(key, &value);
    }
    obj.finish()
}

/// The JSON Schema keywords a validator's source text implies.
fn constraints(text: &str, shape: Shape) -> Vec<(&'static str, String)> {
    let Some((name, rest)) = text.split_once('(') else { return Vec::new() };
    let Some(args) = rest.trim().strip_suffix(')') else { return Vec::new() };
    let (min, max) = match shape {
        Shape::List(_) => ("minItems", "maxItems"),
        Shape::Map(_) => ("minProperties", "maxProperties"),
        _ => ("minLength", "maxLength"),
    };
    let mut out = Vec::new();
    match name.trim() {
        "range" => {
            if let Some((low, high)) = bounds(args, number) {
                out.extend(low.map(|low| ("minimum", low)));
                out.extend(high.map(|high| ("maximum", high)));
            }
        },
        "len" => {
            if let Some((low, high)) = bounds(args, count) {
                out.extend(low.map(|low| (min, low)));
                out.extend(high.map(|high| (max, high)));
            }
        },
        "non_empty" if args.trim().is_empty() => out.push((min, "1".to_owned())),
        "one_of" => {
            if let Some(list) = one_of(args) {
                out.push(("enum", list));
            }
        },
        _ => {},
    }
    out
}

/// The ends of `a..=b`, `a..` or `..=b`. Exclusive upper bounds have no
/// matching keyword here, so they give `None`.
fn bounds(
    args: &str,
    value: fn(&str) -> Option<String>,
) -> Option<(Option<String>, Option<String>)> {
    let (low, high) = args.split_once("..")?;
    let (low, high) = (low.trim(), high.trim());
    let high = if high.is_empty() { None } else { Some(high.strip_prefix('=')?.trim()) };
    let low = if low.is_empty() { None } else { Some(low) };
    if low.is_none() && high.is_none() {
        return None;
    }
    let low = match low {
        Some(text) => Some(value(text)?),
        None => None,
    };
    let high = match high {
        Some(text) => Some(value(text)?),
        None => None,
    };
    Some((low, high))
}

fn number(text: &str) -> Option<String> {
    let clean = text.trim().replace('_', "");
    if clean.parse::<i128>().is_ok() {
        return Some(clean);
    }
    clean
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|n| n.to_string())
}

fn count(text: &str) -> Option<String> {
    text.trim()
        .replace('_', "")
        .parse::<u64>()
        .ok()
        .map(|n| n.to_string())
}

/// `["a", "b"]` or `[1, 2]` as a JSON array; `None` for any other element.
fn one_of(args: &str) -> Option<String> {
    let inner = args.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut items = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in inner.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                items.push(&inner[start..i]);
                start = i + 1;
            },
            _ => {},
        }
    }
    items.push(&inner[start..]);
    if items.last().is_some_and(|last| last.trim().is_empty()) {
        items.pop();
    }
    let json = items
        .into_iter()
        .map(|item| {
            let item = item.trim();
            match item
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
            {
                Some(body)
                    if !body.contains(['\\', '"']) && !body.chars().any(char::is_control) =>
                {
                    Some(item.to_owned())
                },
                Some(_) => None,
                None => number(item),
            }
        })
        .collect::<Option<Vec<_>>>()?;
    if json.is_empty() { None } else { Some(format!("[{}]", json.join(","))) }
}

pub(crate) fn explain(shape: Shape, merged: &ConfigNode) -> String {
    let mut entries = Vec::new();
    if let Shape::Struct(info) = shape {
        explain_fields(info.fields(), Some(merged), false, &mut String::new(), &mut entries);
    }
    array_lines(&entries)
}

/// First present, non-null child under the field's key or one of its aliases.
fn lookup<'a>(table: &'a Table, field: &FieldInfo) -> Option<&'a ConfigNode> {
    field.find_key(table).and_then(|key| table.get(key))
}

fn explain_fields(
    fields: &'static [FieldInfo],
    node: Option<&ConfigNode>,
    secret: bool,
    path: &mut String,
    out: &mut Vec<String>,
) {
    let table = node.and_then(ConfigNode::as_table);
    for field in fields {
        let shape = strip_optional(field.shape());
        let secret = secret || field.is_sensitive();
        if field.is_flatten() {
            if let Shape::Struct(info) = shape {
                explain_fields(info.fields(), node, secret, path, out);
            }
            continue;
        }
        let child = table.and_then(|table| lookup(table, field));
        let mark = path.len();
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(field.key());
        match shape {
            Shape::Struct(info) => explain_fields(info.fields(), child, secret, path, out),
            _ => out.push(leaf_entry(field, shape, child, secret, path)),
        }
        path.truncate(mark);
    }
}

fn leaf_entry(
    field: &FieldInfo,
    shape: Shape,
    child: Option<&ConfigNode>,
    secret: bool,
    path: &str,
) -> String {
    let mut expr = None;
    let (value, source, origin) = match child {
        Some(node) => {
            let value = (!secret).then(|| render(node, shape));
            (value, node.origin().map_or("unknown", Origin::source), node.origin())
        },
        None => match (if secret { None } else { literal_text(field) }, field.default_value()) {
            (Some(text), _) => (Some(text), "default", None),
            (None, Some(text)) => {
                expr = Some(text);
                (None, "default", None)
            },
            (None, None) if field.is_optional() => (None, "default", None),
            (None, None) => (None, "unset", None),
        },
    };
    let mut entry = Obj::new();
    entry.string("path", path);
    match (&value, secret) {
        (_, true) => {
            entry.raw("value", "null");
            if source != "unset" {
                entry.bool("redacted", true);
            }
        },
        (Some(text), false) => entry.string("value", text),
        (None, false) => {
            entry.raw("value", "null");
            if let Some(expr) = expr {
                entry.string("default_expr", expr);
            }
        },
    }
    entry.string("source", source);
    if let Some(origin) = origin.filter(|origin| origin.line() != 0) {
        entry.raw("line", &origin.line().to_string());
        entry.raw("column", &origin.column().to_string());
    }
    entry.finish()
}

/// The literal default as plain text, without its quotes.
fn literal_text(field: &FieldInfo) -> Option<String> {
    let literal = field.literal_default()?;
    Some(match literal.strip_prefix('"').and_then(|l| l.strip_suffix('"')) {
        Some(body) => unescape(body),
        None => literal.into_owned(),
    })
}

fn unescape(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(decoded) => out.push(decoded),
                    None => {
                        out.push_str("\\u");
                        out.push_str(&hex);
                    },
                }
            },
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// A scalar as its text; a list, map or table as compact JSON with every
/// sensitive value inside replaced by `***`.
fn render(node: &ConfigNode, shape: Shape) -> String {
    if let Value::Scalar(text) = node.value() {
        return text.as_str().to_owned();
    }
    let mut masked = node.clone();
    mask(&mut masked, shape);
    let mut out = String::new();
    push_node(&mut out, &masked);
    out
}

fn push_node(out: &mut String, node: &ConfigNode) {
    match node.value() {
        Value::Null => out.push_str("null"),
        Value::Scalar(text) => push_quoted(out, text),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_node(out, item);
            }
            out.push(']');
        },
        Value::Table(table) => {
            out.push('{');
            for (i, (key, child)) in table.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_quoted(out, key);
                out.push(':');
                push_node(out, child);
            }
            out.push('}');
        },
    }
}

/// Replace every value under a `sensitive` field with `***`. An externally
/// tagged enum is masked through each variant's key, an internally tagged one
/// through the fields beside its tag.
fn mask(node: &mut ConfigNode, shape: Shape) {
    match shape {
        Shape::Optional(inner) => mask(node, inner()),
        Shape::Enum(info) => {
            if info.tag_key().is_some() {
                for variant in info.variants() {
                    if let Some(payload) = variant.payload() {
                        mask(node, payload);
                    }
                }
            } else if let Value::Table(table) = &mut node.value {
                for variant in info.variants() {
                    if let (Some(payload), Some(child)) =
                        (variant.payload(), table.get_mut(variant.key()))
                    {
                        mask(child, payload);
                    }
                }
            }
        },
        Shape::List(item) => {
            if let Value::Array(items) = &mut node.value {
                let item = item();
                for child in items {
                    mask(child, item);
                }
            }
        },
        Shape::Map(item) => {
            if let Value::Table(table) = &mut node.value {
                let item = item();
                for child in table.values_mut() {
                    mask(child, item);
                }
            }
        },
        Shape::Struct(info) => {
            if let Value::Table(table) = &mut node.value {
                mask_fields(table, info.fields());
            }
        },
        _ => {},
    }
}

fn mask_fields(table: &mut Table, fields: &[FieldInfo]) {
    for field in fields {
        if field.is_flatten() {
            if let Shape::Struct(info) = strip_optional(field.shape()) {
                mask_fields(table, info.fields());
            }
            continue;
        }
        for (key, child) in table.iter_mut() {
            if !field.accepts(key) {
                continue;
            }
            if field.is_sensitive() {
                child.value = Value::Scalar(Text::from("***"));
            } else {
                mask(child, field.shape());
            }
        }
    }
}

/// The snake_case name of an error kind.
fn kind_name(kind: &ErrorKind) -> &'static str {
    match kind {
        ErrorKind::Missing => "missing",
        ErrorKind::Mismatch { .. } => "mismatch",
        ErrorKind::Invalid(_) => "invalid",
        ErrorKind::UnknownKey { .. } => "unknown_key",
        ErrorKind::UnknownVariant { .. } => "unknown_variant",
        ErrorKind::Syntax { .. } => "syntax",
        ErrorKind::Unsupported(_) => "unsupported",
        ErrorKind::Io { .. } => "io",
        #[cfg(feature = "write")]
        ErrorKind::Write { .. } => "write",
        ErrorKind::Cli(_) => "cli",
        ErrorKind::Check(_) => "check",
        ErrorKind::Help(_) => "help",
        ErrorKind::Multiple(_) => "multiple",
    }
}

impl ConfigError {
    /// The errors as a JSON array with one entry per individual error, each on
    /// its own line; `[]` for a help request.
    ///
    /// An entry has `kind` (the snake_case variant name), `path`, `message`
    /// (the text `Display` gives, without the path prefix and the origin
    /// suffix), `source`, `line` and `column` when the origin is known (the
    /// position only when non-zero), `expected` (the accepted variants of an
    /// unknown variant) and `fix` when one is known: for an unknown key with a
    /// suggestion, `{"replace": "<bad key>", "with": "<suggestion>"}` at the
    /// reported position.
    #[must_use]
    pub fn to_json(&self) -> String {
        let entries: Vec<String> = self
            .errors()
            .filter(|err| !err.is_help())
            .map(error_entry)
            .collect();
        array_lines(&entries)
    }
}

fn error_entry(err: &ConfigError) -> String {
    let mut entry = Obj::new();
    entry.string("kind", kind_name(err.kind()));
    entry.string("path", &err.path());
    entry.string("message", &err.message());
    if let Some(origin) = err.origin() {
        entry.string("source", origin.source());
        if origin.line() != 0 {
            entry.raw("line", &origin.line().to_string());
            entry.raw("column", &origin.column().to_string());
        }
    }
    match err.kind() {
        ErrorKind::UnknownVariant { expected, .. } => {
            entry.strings("expected", expected.iter().copied());
        },
        ErrorKind::UnknownKey { suggestion: Some(with) } => {
            if let Some(bad) = err.last_key() {
                let mut fix = Obj::new();
                fix.string("replace", bad);
                fix.string("with", with);
                entry.raw("fix", &fix.finish());
            }
        },
        _ => {},
    }
    entry.finish()
}

/// Warn about each variable in `vars` (else the process environment) that
/// starts with the root prefix and names no field.
pub(crate) fn warn_unknown_env(
    shape: Shape,
    vars: Option<&BTreeMap<String, String>>,
    warn: &dyn Fn(&Warning),
) {
    let Shape::Struct(info) = shape else { return };
    let Some(prefix) = info.prefix() else { return };
    let mut mapped = String::new();
    walk::push_mapped(&mut mapped, prefix);

    let mut known: Vec<String> = Vec::new();
    let walked: Result<(), Infallible> = walk::visit(shape, true, &mut |_, _, _, env| {
        known.extend(env.map(str::to_owned));
        Ok(())
    });
    walked.unwrap_or(());
    known.sort_unstable();

    let mut found: Vec<String> = match vars {
        Some(vars) => vars.keys().cloned().collect(),
        None => std::env::vars_os()
            .filter_map(|(name, _)| name.into_string().ok())
            .collect(),
    };
    found.retain(|name| name.starts_with(&mapped));
    found.sort_unstable();
    found.dedup();

    for name in found {
        if known.binary_search(&name).is_ok() {
            continue;
        }
        let mut message = String::from("matches no field");
        if let Some(best) = suggest(&name, known.iter().map(String::as_str)) {
            let _ = write!(message, ", did you mean `{best}`?");
        }
        warn(&Warning::new(name, message, None));
    }
}
