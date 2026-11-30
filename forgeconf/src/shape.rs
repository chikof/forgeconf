//! Static description of a configuration type, used by help output, env lookup
//! and warnings.

#[cfg(any(feature = "write", feature = "inspect"))]
use std::borrow::Cow;

use crate::ConfigNode;
#[cfg(feature = "write")]
use crate::Value;
#[cfg(feature = "write")]
use crate::quote::{is_bare, quoted};
#[cfg(any(
    feature = "inspect",
    feature = "secrets",
    all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))
))]
use crate::{Table, Text};

/// What a [`FromNode`](crate::FromNode) type accepts.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Shape {
    /// A text leaf with the type label shown in help: `"string"`, `"u16"`,
    /// `"duration"`, ...
    Scalar(&'static str),
    /// A boolean leaf.
    Bool,
    /// A value that may be absent.
    Optional(fn() -> Shape),
    /// A list of values.
    List(fn() -> Shape),
    /// A string-keyed map of values.
    Map(fn() -> Shape),
    /// A table with declared fields.
    Struct(&'static StructInfo),
    /// A set of named variants.
    Enum(&'static EnumInfo),
    /// Any node, passed through untouched.
    Any,
}

/// Description of a struct type.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct StructInfo {
    name: &'static str,
    fields: &'static [FieldInfo],
    doc: Option<&'static str>,
    env_prefix: Option<&'static str>,
}

impl StructInfo {
    /// Describe struct `name` with `fields`.
    #[must_use]
    pub const fn new(name: &'static str, fields: &'static [FieldInfo]) -> Self {
        Self {
            name,
            fields,
            doc: None,
            env_prefix: None,
        }
    }

    /// Set the doc text.
    #[must_use]
    pub const fn doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }

    /// Set the environment variable prefix.
    #[must_use]
    pub const fn env_prefix(mut self, prefix: &'static str) -> Self {
        self.env_prefix = Some(prefix);
        self
    }

    /// Type name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Declared fields in declaration order.
    #[must_use]
    pub const fn fields(&self) -> &'static [FieldInfo] {
        self.fields
    }

    /// Doc text.
    #[must_use]
    pub const fn docs(&self) -> Option<&'static str> {
        self.doc
    }

    /// Environment variable prefix.
    #[must_use]
    pub const fn prefix(&self) -> Option<&'static str> {
        self.env_prefix
    }
}

/// Whether tools may change a key without an explicit opt-in.
#[cfg(any(feature = "write", feature = "inspect"))]
#[derive(Clone, Copy, Debug)]
enum Access {
    Open,
    Guarded,
}

/// How a field's key is matched against the keys in a file.
#[cfg(any(feature = "write", feature = "inspect", feature = "secrets"))]
#[derive(Clone, Copy, Debug)]
enum Matching {
    Exact,
    Insensitive,
}

/// Description of one struct field.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FieldInfo {
    key: &'static str,
    shape: fn() -> Shape,
    aliases: &'static [&'static str],
    doc: Option<&'static str>,
    env: Option<&'static str>,
    flag: Option<&'static str>,
    short: Option<char>,
    skip_cli: bool,
    default_text: Option<&'static str>,
    sensitive: bool,
    deprecated: Option<&'static str>,
    flatten: bool,
    #[cfg(any(feature = "write", feature = "inspect"))]
    default_literal: Option<&'static str>,
    #[cfg(feature = "write")]
    default_node: fn() -> Option<ConfigNode>,
    #[cfg(any(feature = "write", feature = "inspect"))]
    optional: fn() -> bool,
    #[cfg(any(feature = "write", feature = "inspect"))]
    validators: &'static [&'static str],
    #[cfg(any(feature = "write", feature = "inspect"))]
    access: Access,
    #[cfg(any(feature = "write", feature = "inspect", feature = "rename-warnings"))]
    renamed_from: &'static [&'static str],
    #[cfg(any(feature = "write", feature = "inspect", feature = "secrets"))]
    matching: Matching,
}

impl FieldInfo {
    /// Describe the field stored under `key`.
    pub const fn new(key: &'static str, shape: fn() -> Shape) -> Self {
        Self {
            key,
            shape,
            aliases: &[],
            doc: None,
            env: None,
            flag: None,
            short: None,
            skip_cli: false,
            default_text: None,
            sensitive: false,
            deprecated: None,
            flatten: false,
            #[cfg(any(feature = "write", feature = "inspect"))]
            default_literal: None,
            #[cfg(feature = "write")]
            default_node: no_node,
            #[cfg(any(feature = "write", feature = "inspect"))]
            optional: never,
            #[cfg(any(feature = "write", feature = "inspect"))]
            validators: &[],
            #[cfg(any(feature = "write", feature = "inspect"))]
            access: Access::Open,
            #[cfg(any(feature = "write", feature = "inspect", feature = "rename-warnings"))]
            renamed_from: &[],
            #[cfg(any(feature = "write", feature = "inspect", feature = "secrets"))]
            matching: Matching::Exact,
        }
    }

    /// Set alternative keys.
    #[must_use]
    pub const fn aliases(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }

    /// Set the doc text.
    #[must_use]
    pub const fn doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }

    /// Set the environment variable name.
    #[must_use]
    pub const fn env(mut self, env: &'static str) -> Self {
        self.env = Some(env);
        self
    }

    /// Set the long command-line flag name.
    #[must_use]
    pub const fn flag(mut self, flag: &'static str) -> Self {
        self.flag = Some(flag);
        self
    }

    /// Set the short command-line flag.
    #[must_use]
    pub const fn short(mut self, short: char) -> Self {
        self.short = Some(short);
        self
    }

    /// Hide the field from the command line.
    #[must_use]
    pub const fn skip_cli(mut self) -> Self {
        self.skip_cli = true;
        self
    }

    /// Set the default value as shown in help.
    #[must_use]
    pub const fn default_text(mut self, text: &'static str) -> Self {
        self.default_text = Some(text);
        self
    }

    /// Set the default as a config literal valid verbatim in TOML, JSON and
    /// YAML: a JSON-escaped double-quoted string, or a bare number or boolean.
    /// Discarded unless the `write` or `inspect` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect")),
        allow(unused_mut, unused_variables, reason = "only `write` and `inspect` store it")
    )]
    pub const fn default_literal(mut self, literal: &'static str) -> Self {
        #[cfg(any(feature = "write", feature = "inspect"))]
        {
            self.default_literal = Some(literal);
        }
        self
    }

    /// Set a function that evaluates the default and converts it with
    /// [`ToNode`](crate::ToNode), `None` when the type has no conversion. Used
    /// instead of the source text when a default is not a literal. Discarded
    /// unless the `write` feature is on.
    #[must_use]
    #[cfg_attr(
        not(feature = "write"),
        allow(unused_mut, unused_variables, reason = "only `write` stores it")
    )]
    pub const fn default_node(mut self, node: fn() -> Option<ConfigNode>) -> Self {
        #[cfg(feature = "write")]
        {
            self.default_node = node;
        }
        self
    }

    /// Set whether a missing key still loads. Discarded unless the `write` or
    /// `inspect` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect")),
        allow(unused_mut, unused_variables, reason = "only `write` and `inspect` store it")
    )]
    pub const fn optional(mut self, optional: fn() -> bool) -> Self {
        #[cfg(any(feature = "write", feature = "inspect"))]
        {
            self.optional = optional;
        }
        self
    }

    /// Set the source text of each `validate = EXPR`, with any leading
    /// `forgeconf::validators::` path removed. Discarded unless the `write` or
    /// `inspect` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect")),
        allow(unused_mut, unused_variables, reason = "only `write` and `inspect` store it")
    )]
    pub const fn validators(mut self, texts: &'static [&'static str]) -> Self {
        #[cfg(any(feature = "write", feature = "inspect"))]
        {
            self.validators = texts;
        }
        self
    }

    /// Mark the key as one tools must not change without an explicit opt-in.
    /// Discarded unless the `write` or `inspect` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect")),
        allow(unused_mut, reason = "only `write` and `inspect` store it")
    )]
    pub const fn guarded(mut self) -> Self {
        #[cfg(any(feature = "write", feature = "inspect"))]
        {
            self.access = Access::Guarded;
        }
        self
    }

    /// Set the keys this field was stored under before, which load like
    /// aliases. Discarded unless the `write` or `inspect` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect", feature = "rename-warnings")),
        allow(
            unused_mut,
            unused_variables,
            reason = "only `write`, `inspect` and `rename-warnings` store it"
        )
    )]
    pub const fn renamed_from(mut self, keys: &'static [&'static str]) -> Self {
        #[cfg(any(feature = "write", feature = "inspect", feature = "rename-warnings"))]
        {
            self.renamed_from = keys;
        }
        self
    }

    /// Mark the key as matched ignoring ASCII case. Discarded unless the
    /// `write`, `inspect` or `secrets` feature is on.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "write", feature = "inspect", feature = "secrets")),
        allow(unused_mut, reason = "only `write`, `inspect` and `secrets` store it")
    )]
    pub const fn insensitive(mut self) -> Self {
        #[cfg(any(feature = "write", feature = "inspect", feature = "secrets"))]
        {
            self.matching = Matching::Insensitive;
        }
        self
    }

    /// Mark the value as secret.
    #[must_use]
    pub const fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    /// Mark the field as deprecated with `message` (empty for none).
    #[must_use]
    pub const fn deprecated(mut self, message: &'static str) -> Self {
        self.deprecated = Some(message);
        self
    }

    /// Mark the field's own keys as living at the parent level.
    #[must_use]
    pub const fn flatten(mut self) -> Self {
        self.flatten = true;
        self
    }

    /// Key in the configuration tree.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Alternative keys.
    #[must_use]
    pub const fn alias_keys(&self) -> &'static [&'static str] {
        self.aliases
    }

    /// Doc text.
    #[must_use]
    pub const fn docs(&self) -> Option<&'static str> {
        self.doc
    }

    /// Environment variable name.
    #[must_use]
    pub const fn env_var(&self) -> Option<&'static str> {
        self.env
    }

    /// Long command-line flag name.
    #[must_use]
    pub const fn flag_name(&self) -> Option<&'static str> {
        self.flag
    }

    /// Short command-line flag.
    #[must_use]
    pub const fn short_flag(&self) -> Option<char> {
        self.short
    }

    /// Whether the field is hidden from the command line.
    #[must_use]
    pub const fn is_skip_cli(&self) -> bool {
        self.skip_cli
    }

    /// Default value as shown in help.
    #[must_use]
    pub const fn default_value(&self) -> Option<&'static str> {
        self.default_text
    }

    /// Default value as a config literal: the one the derive wrote for a
    /// literal default, else the one built from the evaluated default.
    #[cfg(any(feature = "write", feature = "inspect"))]
    #[cfg_attr(
        not(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))),
        allow(dead_code, reason = "read by the template renderer and the inspect module")
    )]
    pub(crate) fn literal_default(&self) -> Option<Cow<'static, str>> {
        if let Some(literal) = self.default_literal {
            return Some(Cow::Borrowed(literal));
        }
        #[cfg(feature = "write")]
        return literal_of(&(self.default_node)()?, self.shape()).map(Cow::Owned);
        #[cfg(not(feature = "write"))]
        None
    }

    /// The evaluated default as text for help: a scalar's text, or the
    /// texts of a list of scalars in brackets.
    #[cfg(feature = "write")]
    #[cfg_attr(not(feature = "cli"), allow(dead_code, reason = "read by the help text"))]
    pub(crate) fn default_node_text(&self) -> Option<String> {
        let node = (self.default_node)()?;
        match node.value() {
            Value::Scalar(text) => Some(text.as_str().to_owned()),
            Value::Array(items) => {
                let texts: Option<Vec<&str>> = items.iter().map(ConfigNode::as_str).collect();
                Some(format!("[{}]", texts?.join(", ")))
            },
            _ => None,
        }
    }

    /// Whether a missing key loads without error.
    #[cfg(any(feature = "write", feature = "inspect"))]
    #[cfg_attr(
        not(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))),
        allow(dead_code, reason = "read by the template renderer and the inspect module")
    )]
    pub(crate) fn is_optional(&self) -> bool {
        (self.optional)()
    }

    /// Validator source texts, one per `validate = EXPR`.
    #[cfg(any(feature = "write", feature = "inspect"))]
    #[cfg_attr(
        not(any(
            feature = "inspect",
            all(feature = "write", any(feature = "toml", feature = "yaml"))
        )),
        allow(dead_code, reason = "read by the schema and the commented template renderer")
    )]
    pub(crate) const fn validator_texts(&self) -> &'static [&'static str] {
        self.validators
    }

    /// Whether tools must not change the key without an explicit opt-in: the
    /// field is marked `guarded`. A program that drops guarded keys from an
    /// untrusted file can ask this instead of reading `schema` output.
    /// Available with the `write` or `inspect` feature.
    #[cfg(any(feature = "write", feature = "inspect"))]
    #[must_use]
    pub const fn is_guarded(&self) -> bool {
        matches!(self.access, Access::Guarded)
    }

    /// Keys given with `renamed_from`.
    #[cfg(any(feature = "write", feature = "inspect", feature = "rename-warnings"))]
    #[cfg_attr(
        not(any(
            feature = "inspect",
            feature = "rename-warnings",
            all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))
        )),
        allow(dead_code, reason = "read by the schema, the editor and the loader's warnings")
    )]
    pub(crate) const fn old_keys(&self) -> &'static [&'static str] {
        self.renamed_from
    }

    /// Whether the key is matched ignoring ASCII case.
    #[cfg(any(feature = "write", feature = "inspect", feature = "secrets"))]
    #[cfg_attr(
        not(any(
            feature = "inspect",
            feature = "secrets",
            all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))
        )),
        allow(dead_code, reason = "read by the inspect, secrets and edit modules")
    )]
    pub(crate) const fn is_insensitive(&self) -> bool {
        matches!(self.matching, Matching::Insensitive)
    }

    /// The key `table` stores this field under: its key, else an alias, with
    /// ASCII case ignored when the field is insensitive. A null value does not
    /// count as present.
    #[cfg(any(
        feature = "inspect",
        feature = "secrets",
        all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))
    ))]
    pub(crate) fn find_key<'t>(&self, table: &'t Table) -> Option<&'t Text> {
        std::iter::once(self.key)
            .chain(self.aliases.iter().copied())
            .find_map(|name| {
                let found = if self.is_insensitive() {
                    table
                        .iter()
                        .find(|(key, child)| key.eq_ignore_ascii_case(name) && !child.is_null())
                } else {
                    table
                        .get_key_value(name)
                        .filter(|(_, child)| !child.is_null())
                };
                found.map(|(key, _)| key)
            })
    }

    /// Whether `key` is the field's key or an alias, with ASCII case ignored
    /// when the field is insensitive.
    #[cfg(any(
        feature = "inspect",
        all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml"))
    ))]
    pub(crate) fn accepts(&self, key: &str) -> bool {
        let same = |name: &str| {
            if self.is_insensitive() { name.eq_ignore_ascii_case(key) } else { name == key }
        };
        same(self.key) || self.aliases.iter().any(|alias| same(alias))
    }

    /// Whether the value is secret.
    #[must_use]
    pub const fn is_sensitive(&self) -> bool {
        self.sensitive
    }

    /// Deprecation message; empty when none was given.
    #[must_use]
    pub const fn deprecation(&self) -> Option<&'static str> {
        self.deprecated
    }

    /// Whether the field's keys live at the parent level.
    #[must_use]
    pub const fn is_flatten(&self) -> bool {
        self.flatten
    }

    /// Shape of the field's value.
    #[must_use]
    pub fn shape(&self) -> Shape {
        (self.shape)()
    }
}

#[cfg(any(feature = "write", feature = "inspect"))]
const fn never() -> bool {
    false
}

#[cfg(feature = "write")]
const fn no_node() -> Option<ConfigNode> {
    None
}

#[cfg(feature = "write")]
fn peel(mut shape: Shape) -> Shape {
    while let Shape::Optional(inner) = shape {
        shape = inner();
    }
    shape
}

/// A default as a config literal: a number or boolean bare where the shape
/// allows it, any other scalar as a quoted string, a list as `[a, b]`.
/// `None` for anything that is not a scalar or a list of scalars.
#[cfg(feature = "write")]
fn literal_of(node: &ConfigNode, shape: Shape) -> Option<String> {
    let shape = peel(shape);
    let literal = |text: &str, shape: Shape| {
        if is_bare(text, peel(shape)) { text.to_owned() } else { quoted(text) }
    };
    match node.value() {
        Value::Scalar(text) => Some(literal(text, shape)),
        Value::Array(items) => {
            let inner = match shape {
                Shape::List(inner) => inner(),
                _ => Shape::Any,
            };
            let parts: Option<Vec<String>> = items
                .iter()
                .map(|item| item.as_str().map(|text| literal(text, inner)))
                .collect();
            Some(format!("[{}]", parts?.join(", ")))
        },
        _ => None,
    }
}

/// Description of an enum type.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct EnumInfo {
    name: &'static str,
    variants: &'static [VariantInfo],
    doc: Option<&'static str>,
    tag: Option<&'static str>,
}

impl EnumInfo {
    /// Describe enum `name` with `variants`.
    #[must_use]
    pub const fn new(name: &'static str, variants: &'static [VariantInfo]) -> Self {
        Self { name, variants, doc: None, tag: None }
    }

    /// Set the doc text.
    #[must_use]
    pub const fn doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }

    /// Set the key that names the variant inside a table.
    #[must_use]
    pub const fn tag(mut self, tag: &'static str) -> Self {
        self.tag = Some(tag);
        self
    }

    /// Type name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Variants in declaration order.
    #[must_use]
    pub const fn variants(&self) -> &'static [VariantInfo] {
        self.variants
    }

    /// Doc text.
    #[must_use]
    pub const fn docs(&self) -> Option<&'static str> {
        self.doc
    }

    /// Key that names the variant inside a table.
    #[must_use]
    pub const fn tag_key(&self) -> Option<&'static str> {
        self.tag
    }
}

/// Description of one enum variant.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct VariantInfo {
    key: &'static str,
    doc: Option<&'static str>,
    data: Option<fn() -> Shape>,
}

impl VariantInfo {
    /// Describe the unit variant stored under `key`.
    #[must_use]
    pub const fn new(key: &'static str) -> Self {
        Self { key, doc: None, data: None }
    }

    /// Set the doc text.
    #[must_use]
    pub const fn doc(mut self, doc: &'static str) -> Self {
        self.doc = Some(doc);
        self
    }

    /// Give the variant a payload of the given shape.
    #[must_use]
    pub const fn data(mut self, data: fn() -> Shape) -> Self {
        self.data = Some(data);
        self
    }

    /// Key that selects the variant.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Doc text.
    #[must_use]
    pub const fn docs(&self) -> Option<&'static str> {
        self.doc
    }

    /// Shape of the payload; `None` for a unit variant.
    #[must_use]
    pub fn payload(&self) -> Option<Shape> {
        self.data.map(|shape| shape())
    }
}

#[cfg(test)]
mod test {
    #![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]

    use super::*;

    fn text_shape() -> Shape {
        Shape::Scalar("string")
    }

    static FIELDS: [FieldInfo; 2] = [
        FieldInfo::new("port", text_shape)
            .aliases(&["p"])
            .doc("Listen port")
            .env("APP_PORT")
            .flag("port")
            .short('p')
            .default_text("8080"),
        FieldInfo::new("token", text_shape)
            .skip_cli()
            .sensitive()
            .deprecated("use key")
            .flatten(),
    ];
    static SERVER: StructInfo = StructInfo::new("Server", &FIELDS)
        .doc("Server settings")
        .env_prefix("APP_");
    static VARIANTS: [VariantInfo; 2] =
        [VariantInfo::new("off").doc("disabled"), VariantInfo::new("on").data(text_shape)];
    static MODE: EnumInfo = EnumInfo::new("Mode", &VARIANTS).doc("Run mode").tag("type");

    #[test]
    fn struct_info_getters() {
        assert_eq!(SERVER.name(), "Server");
        assert_eq!(SERVER.docs(), Some("Server settings"));
        assert_eq!(SERVER.prefix(), Some("APP_"));
        assert_eq!(SERVER.fields().len(), 2);
    }

    #[test]
    fn field_info_getters() {
        let port = &SERVER.fields()[0];
        assert_eq!(port.key(), "port");
        assert_eq!(port.alias_keys(), ["p"]);
        assert_eq!(port.docs(), Some("Listen port"));
        assert_eq!(port.env_var(), Some("APP_PORT"));
        assert_eq!(port.flag_name(), Some("port"));
        assert_eq!(port.short_flag(), Some('p'));
        assert_eq!(port.default_value(), Some("8080"));
        assert!(!port.is_skip_cli() && !port.is_sensitive() && !port.is_flatten());
        assert!(matches!(port.shape(), Shape::Scalar("string")));
        let token = &SERVER.fields()[1];
        assert!(token.is_skip_cli() && token.is_sensitive() && token.is_flatten());
        assert_eq!(token.deprecation(), Some("use key"));
        assert_eq!(token.docs(), None);
    }

    #[test]
    fn enum_info_getters() {
        assert_eq!(MODE.name(), "Mode");
        assert_eq!(MODE.docs(), Some("Run mode"));
        assert_eq!(MODE.tag_key(), Some("type"));
        let [off, on] = MODE.variants() else { panic!("two variants") };
        assert_eq!((off.key(), off.docs()), ("off", Some("disabled")));
        assert!(off.payload().is_none());
        assert!(matches!(on.payload(), Some(Shape::Scalar("string"))));
    }
}
