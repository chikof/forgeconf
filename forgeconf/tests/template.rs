//! `template` output tests.
#![cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
#![cfg_attr(
    not(feature = "toml"),
    allow(dead_code, reason = "fields are read only by the TOML round trip")
)]
#![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]

use std::path::PathBuf;
use std::time::Duration;

use forgeconf::{Config, FileFormat, parse_str, template};

/// Log verbosity.
#[derive(Config, Debug, PartialEq)]
#[config(rename_all = "lowercase")]
enum Level {
    Debug,
    Info,
    Warn,
}

#[derive(Config, Debug)]
struct Server {
    /// Bind host.
    #[config(default = "localhost")]
    host: String,
}

#[derive(Config, Debug)]
struct Tls {
    cert: PathBuf,
}

#[derive(Config, Debug)]
struct Limits {
    /// Open connections allowed.
    #[config(default = 100)]
    max_conn: u32,
}

/// App settings.
#[derive(Config)]
struct App {
    /// Port to listen on.
    #[config(default = 8080)]
    port: u16,
    database_url: String,
    #[config(default = Duration::from_secs(5))]
    timeout: Duration,
    tags: Vec<String>,
    pair: [u8; 2],
    /// Log verbosity.
    #[config(default = Level::Info)]
    level: Level,
    /// API token.
    #[config(default = "changeme", sensitive)]
    token: String,
    #[config(deprecated = "use level")]
    verbose: Option<bool>,
    #[config(default)]
    retries: u8,
    #[config(flatten)]
    limits: Limits,
    server: Server,
    tls: Option<Tls>,
}

#[cfg(feature = "toml")]
const TOML: &str = r#"# App settings.

# Port to listen on.
#port = 8080

# Required.
#database_url = <string>

# Default: Duration::from_secs(5)
#timeout = <duration>

#tags = [<string>]

# Required.
#pair = [<u8>]

# Log verbosity.
# Default: Level::Info
#level = <debug|info|warn>

# API token.
#token = <string>

#retries = <u8>

# Open connections allowed.
#max_conn = 100

[server]
# Bind host.
#host = "localhost"

#[tls]
# Required.
#cert = <path>
"#;

#[cfg(feature = "toml")]
#[test]
fn toml_template_matches() {
    assert_eq!(template::<App>(FileFormat::Toml), TOML);
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_template_matches() {
    let expected = r#"# App settings.

# Port to listen on.
#port: 8080

# Required.
#database_url: <string>

# Default: Duration::from_secs(5)
#timeout: <duration>

#tags: [<string>]

# Required.
#pair: [<u8>]

# Log verbosity.
# Default: Level::Info
#level: <debug|info|warn>

# API token.
#token: <string>

#retries: <u8>

# Open connections allowed.
#max_conn: 100

#server:
  # Bind host.
#  host: "localhost"

#tls:
  # Required.
#  cert: <path>
"#;
    let text = template::<App>(FileFormat::Yaml);
    assert_eq!(text, expected);
    parse_str(&text, FileFormat::Yaml).unwrap();
}

#[cfg(feature = "json")]
#[test]
fn json_template_matches() {
    let expected = r#"{
  "port": 8080,
  "max_conn": 100,
  "server": {
    "host": "localhost"
  }
}
"#;
    let text = template::<App>(FileFormat::Json);
    assert_eq!(text, expected);
    parse_str(&text, FileFormat::Json).unwrap();
}

#[cfg(feature = "json")]
#[test]
fn json_template_for_a_non_struct_is_an_empty_object() {
    assert_eq!(template::<u16>(FileFormat::Json), "{}\n");
}

#[cfg(feature = "toml")]
#[test]
fn toml_template_loads_once_required_keys_are_filled() {
    let text = template::<App>(FileFormat::Toml);
    parse_str(&text, FileFormat::Toml).unwrap();

    let live = text
        .replace("#database_url = <string>", "database_url = \"db://x\"")
        .replace("#pair = [<u8>]", "pair = [1, 2]")
        .replace("#[tls]", "[tls]")
        .replace("#cert = <path>", "cert = \"/etc/cert.pem\"");
    let cfg = forgeconf::from_str::<App>(&live, FileFormat::Toml).unwrap();
    assert_eq!(cfg.port, 8080);
    assert_eq!(cfg.database_url, "db://x");
    assert_eq!(cfg.timeout, Duration::from_secs(5));
    assert!(cfg.tags.is_empty());
    assert_eq!(cfg.pair, [1, 2]);
    assert_eq!(cfg.level, Level::Info);
    assert_eq!(cfg.token, "changeme");
    assert_eq!(cfg.verbose, None);
    assert_eq!(cfg.retries, 0);
    assert_eq!(cfg.limits.max_conn, 100);
    assert_eq!(cfg.server.host, "localhost");
    assert_eq!(cfg.tls.unwrap().cert, PathBuf::from("/etc/cert.pem"));
}

#[cfg(feature = "toml")]
#[test]
fn toml_template_without_the_optional_table_loads() {
    let live = template::<App>(FileFormat::Toml)
        .replace("#database_url = <string>", "database_url = \"db://x\"")
        .replace("#pair = [<u8>]", "pair = [1, 2]");
    let cfg = forgeconf::from_str::<App>(&live, FileFormat::Toml).unwrap();
    assert!(cfg.tls.is_none());
}

#[cfg(feature = "toml")]
#[test]
fn pristine_toml_template_reports_exactly_the_required_keys() {
    let text = template::<App>(FileFormat::Toml);
    let report = forgeconf::from_str::<App>(&text, FileFormat::Toml)
        .err()
        .unwrap()
        .to_string();
    let keys: Vec<&str> = report
        .lines()
        .skip(1)
        .map(|line| line.trim_start_matches("  - ").split(':').next().unwrap())
        .collect();
    assert_eq!(keys, ["database_url", "pair"], "{report}");
    assert_eq!(report.matches("missing value").count(), 2, "{report}");
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_template_keeps_its_structure_when_every_key_is_uncommented() {
    let live: String = template::<App>(FileFormat::Yaml)
        .lines()
        .map(|line| match line.strip_prefix('#') {
            Some(rest) if !rest.is_empty() && !is_comment(rest) => rest,
            _ => line,
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    let node = parse_str(&live, FileFormat::Yaml).unwrap();
    assert_eq!(node.get("port").and_then(|n| n.as_str()), Some("8080"));
    assert_eq!(node.get("database_url").and_then(|n| n.as_str()), Some("<string>"));
    let host = node.get("server").and_then(|n| n.get("host"));
    assert_eq!(host.and_then(|n| n.as_str()), Some("localhost"));
    let cert = node.get("tls").and_then(|n| n.get("cert"));
    assert_eq!(cert.and_then(|n| n.as_str()), Some("<path>"));
}

// A top-level comment line is `# text`; a commented key line has no space
// after the `#`.
#[cfg(feature = "yaml")]
fn is_comment(rest: &str) -> bool {
    rest.starts_with(' ') && !rest.starts_with("  ")
}
