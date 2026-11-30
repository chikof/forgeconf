//! Forgeconf - ergonomic configuration loading for Rust structs.
//!
//! `#[derive(Config)]` describes a configuration struct. [`Loader`] merges
//! files and other sources in a predictable priority order and converts the
//! result, reporting every bad field at once with its path and origin.
//!
//! # Example
//! ```
//! # #[cfg(feature = "toml")]
//! # fn main() -> Result<(), forgeconf::ConfigError> {
//! use forgeconf::Config;
//!
//! #[derive(Config)]
//! #[config(file = "examples/fixtures/basic.toml")]
//! struct AppConfig {
//!     host: String,
//!     port: u16,
//!     #[config(default = 4)]
//!     workers: u8,
//! }
//!
//! let cfg = AppConfig::loader().load()?;
//! assert_eq!(cfg.host, "localhost");
//! assert_eq!(cfg.port, 8080);
//! assert_eq!(cfg.workers, 4); // not in the file: the default applies
//! # Ok(())
//! # }
//! # #[cfg(not(feature = "toml"))]
//! # fn main() {}
//! ```
//!
//! # Features
//!
//! `default = ["toml", "cli"]`. Parsers: `toml`, `json`, `yaml`. Sources:
//! `cli`, `dotenv`. `watch` reloads on file changes. `write` adds
//! `template`, which renders a commented starter file from a type's shape,
//! and `ToNode` with `to_string` and `save`, which write a value back to
//! TOML, JSON or YAML. `Editor`, with `set` and `migrate`, edits one value or
//! renames keys in a file without touching its comments or layout, and
//! `check_template` tells whether a starter file still matches its type.
//! `rename-warnings` makes loading warn about keys listed under `renamed_from`.
//! `inspect` describes the config surface for tools and
//! agents, and `secrets` resolves secret references; both are off by default
//! and add no cost when off.
//! The crate has no third-party runtime dependency besides its own
//! proc-macro crate.

extern crate self as forgeconf;

#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;
mod duration;
#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
mod edit;
mod error;
mod format;
mod from_node;
#[cfg(feature = "cli")]
mod help;
#[cfg(feature = "inspect")]
mod inspect;
mod loader;
mod merge;
mod node;
mod origin;
#[cfg(any(feature = "write", feature = "inspect"))]
mod quote;
#[cfg(feature = "secrets")]
mod secret;
mod shape;
mod source;
mod suggest;
#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
mod template;
mod text;
#[cfg(feature = "write")]
mod to_node;
pub mod validators;
#[cfg(feature = "watch")]
mod watch;
#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
mod write;

#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
pub use edit::{Editor, migrate, set};
pub use error::{ConfigError, ErrorKind, PathSegment, Warning};
/// Derive macro for configuration types, next to the [`Config`] trait it
/// implements.
///
/// The helper attribute is `config`. Struct attributes: `file`, `env_prefix`,
/// `rename_all`, `deny_unknown_fields`, `validate`. Field attributes: `rename`,
/// `alias`, `renamed_from`, `default`, `env`, `flag`, `short`, `skip_cli`,
/// `insensitive`, `validate`, `sensitive`, `guarded`, `deprecated`, `skip`,
/// `flatten`. `renamed_from = "old"` (repeatable) keeps loading an old key like
/// an `alias` and records it for tools; `guarded` marks a key tools must not
/// change without an explicit opt-in. Enums take `rename_all` and `tag`;
/// variants take `rename` and `alias`. See the
/// [`forgeconf_macros`](https://docs.rs/forgeconf_macros) crate docs for the
/// full reference.
///
/// Generic types and lifetimes are rejected:
///
/// ```compile_fail
/// use forgeconf::Config;
/// #[derive(Config)]
/// struct Wrapper<T> {
///     value: T,
/// }
/// ```
///
/// So is `deny_unknown_fields` together with a `flatten` field:
///
/// ```compile_fail
/// use forgeconf::Config;
/// #[derive(Config)]
/// struct Inner {
///     a: u8,
/// }
/// #[derive(Config)]
/// #[config(deny_unknown_fields)]
/// struct Strict {
///     #[config(flatten)]
///     inner: Inner,
/// }
/// ```
pub use forgeconf_macros::Config;
/// Derive macro for the [`ToNode`](trait@ToNode) trait, behind the `write`
/// feature.
///
/// It reads the same `#[config(...)]` attributes as [`Config`](macro@Config),
/// so the keys it writes are the keys that derive reads: `rename`,
/// `rename_all`, `skip`, `flatten`, `tag`, and variant `rename`. An absent
/// optional value is left out, and an alias is never written.
#[cfg(feature = "write")]
pub use forgeconf_macros::ToNode;
pub use format::{FileFormat, from_str, parse_str};
pub use from_node::FromNode;
#[cfg(feature = "inspect")]
pub use inspect::{json_schema, schema};
pub use loader::{Config, Loader};
pub use node::{ConfigNode, Table, Value};
pub use origin::Origin;
pub use shape::{EnumInfo, FieldInfo, Shape, StructInfo, VariantInfo};
pub use source::{ConfigFile, ConfigSource};
#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
pub use template::{check_template, template, template_with_schema};
pub use text::Text;
#[cfg(feature = "write")]
pub use to_node::ToNode;
#[cfg(feature = "watch")]
pub use watch::Watcher;
#[cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
pub use write::{Writer, save, to_string};
