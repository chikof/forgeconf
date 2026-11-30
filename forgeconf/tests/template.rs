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

#timeout = "5s"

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

#[server]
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

#timeout: "5s"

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
  "timeout": "5s",
  "max_conn": 100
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

// Validators and a guarded key; no doc comment, so the template has no title.
#[derive(Config, Debug)]
#[allow(dead_code, reason = "only its shape is read")]
struct Marked {
    /// Where to listen.
    #[config(validate = forgeconf::validators::range(1024..=65535), guarded)]
    port: u16,
    #[config(validate = forgeconf::validators::non_empty(), default = "abc")]
    code: String,
    #[config(guarded, default = 1)]
    level: u8,
}

#[cfg(feature = "toml")]
const MARKED_TOML: &str = r#"# Where to listen.
# Validate: range(1024..=65535)
# Guarded.
# Required.
#port = <u16>

# Validate: non_empty()
#code = "abc"

# Guarded.
#level = 1
"#;

#[cfg(feature = "toml")]
#[test]
fn toml_template_lists_validators_and_guarded_keys() {
    assert_eq!(template::<Marked>(FileFormat::Toml), MARKED_TOML);
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_template_lists_validators_and_guarded_keys() {
    let expected = r#"# Where to listen.
# Validate: range(1024..=65535)
# Guarded.
# Required.
#port: <u16>

# Validate: non_empty()
#code: "abc"

# Guarded.
#level: 1
"#;
    let text = template::<Marked>(FileFormat::Yaml);
    assert_eq!(text, expected);
    parse_str(&text, FileFormat::Yaml).unwrap();
}

#[cfg(feature = "json")]
#[test]
fn json_template_has_no_comments_to_hold_them() {
    assert_eq!(
        template::<Marked>(FileFormat::Json),
        "{\n  \"code\": \"abc\",\n  \"level\": 1\n}\n"
    );
}

#[cfg(feature = "toml")]
#[test]
fn toml_template_with_schema_starts_with_the_directive() {
    let text = forgeconf::template_with_schema::<Marked>(FileFormat::Toml, "marked.schema.json");
    assert_eq!(text, format!("#:schema marked.schema.json\n\n{MARKED_TOML}"));
    parse_str(&text, FileFormat::Toml).unwrap();
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_template_with_schema_starts_with_the_language_server_comment() {
    let text = forgeconf::template_with_schema::<Marked>(FileFormat::Yaml, "marked.schema.json");
    let body = template::<Marked>(FileFormat::Yaml);
    assert_eq!(text, format!("# yaml-language-server: $schema=marked.schema.json\n\n{body}"));
    parse_str(&text, FileFormat::Yaml).unwrap();
}

#[cfg(feature = "json")]
#[test]
fn json_template_with_schema_is_unchanged() {
    assert_eq!(
        forgeconf::template_with_schema::<Marked>(FileFormat::Json, "marked.schema.json"),
        template::<Marked>(FileFormat::Json)
    );
}

#[cfg(feature = "toml")]
#[test]
fn check_template_passes_on_a_fresh_template() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.toml");
    std::fs::write(&path, MARKED_TOML).unwrap();
    forgeconf::check_template::<Marked>(&path).unwrap();
}

#[cfg(feature = "toml")]
#[test]
fn check_template_names_the_first_differing_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.toml");
    std::fs::write(&path, MARKED_TOML.replace("#code = \"abc\"", "#code = \"xyz\"")).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    assert!(err.to_string().contains("at line 8"), "{err}");

    std::fs::write(&path, MARKED_TOML.trim_end()).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    assert!(err.to_string().contains("at line 12"), "{err}");

    let err = forgeconf::check_template::<Marked>(dir.path().join("none.toml")).unwrap_err();
    assert!(matches!(err.kind(), forgeconf::ErrorKind::Io { .. }), "{err}");
}

#[cfg(feature = "toml")]
#[test]
fn check_template_treats_crlf_as_lf() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.toml");
    std::fs::write(&path, MARKED_TOML.replace('\n', "\r\n")).unwrap();
    forgeconf::check_template::<Marked>(&path).unwrap();

    let drifted = MARKED_TOML.replace("#code = \"abc\"", "#code = \"xyz\"");
    std::fs::write(&path, drifted.replace('\n', "\r\n")).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    assert!(err.to_string().contains("at line 8"), "{err}");
}

#[cfg(any(feature = "toml", feature = "yaml"))]
#[test]
fn template_with_schema_uses_only_the_first_line_of_the_path() {
    for path in ["a.json\nevil = 1", "a.json\revil = 1", "a.json\r\nevil = 1"] {
        #[cfg(feature = "toml")]
        assert_eq!(
            forgeconf::template_with_schema::<Marked>(FileFormat::Toml, path),
            format!("#:schema a.json\n\n{MARKED_TOML}"),
            "{path:?}"
        );
        #[cfg(feature = "yaml")]
        assert_eq!(
            forgeconf::template_with_schema::<Marked>(FileFormat::Yaml, path),
            format!(
                "# yaml-language-server: $schema=a.json\n\n{}",
                template::<Marked>(FileFormat::Yaml)
            ),
            "{path:?}"
        );
    }
}

#[cfg(feature = "toml")]
#[test]
fn check_template_accepts_the_schema_line_in_toml() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.toml");
    let text = forgeconf::template_with_schema::<Marked>(FileFormat::Toml, "marked.schema.json");
    std::fs::write(&path, &text).unwrap();
    forgeconf::check_template::<Marked>(&path).unwrap();

    std::fs::write(&path, text.replace("#code = \"abc\"", "#code = \"xyz\"")).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    assert!(err.to_string().contains("at line 10"), "{err}");

    std::fs::write(&path, text.replacen("\n\n", "\n", 1)).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    assert!(err.to_string().contains("at line 2"), "{err}");
}

#[cfg(feature = "yaml")]
#[test]
fn check_template_accepts_the_schema_line_in_yaml() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("marked.yaml");
    let text = forgeconf::template_with_schema::<Marked>(FileFormat::Yaml, "marked.schema.json");
    std::fs::write(&path, &text).unwrap();
    forgeconf::check_template::<Marked>(&path).unwrap();

    std::fs::write(&path, format!("{text}extra\n")).unwrap();
    let err = forgeconf::check_template::<Marked>(&path).unwrap_err();
    let line = text.lines().count() + 1;
    assert!(err.to_string().contains(&format!("at line {line}")), "{err}");
}

#[allow(dead_code, reason = "only the generated template is checked")]
#[derive(Config, Debug)]
struct Lazy {
    /// Model name.
    #[config(default = "x")]
    model: String,
}

#[allow(dead_code, reason = "only the generated template is checked")]
#[derive(Config, Debug)]
struct Holder {
    /// Provider settings.
    lazy: Lazy,
}

#[cfg(feature = "toml")]
#[test]
fn a_table_of_defaults_is_not_required_in_the_toml_template() {
    assert_eq!(
        template::<Holder>(FileFormat::Toml),
        "# Provider settings.\n#[lazy]\n# Model name.\n#model = \"x\"\n"
    );
}

fn make_key() -> String {
    "s3cr3t-from-fn".to_owned()
}

#[derive(Config, Debug)]
#[allow(dead_code, reason = "only the template is checked")]
struct Keys {
    #[config(default = make_key())]
    key: String,
    #[config(default = "lit-secret")]
    lit: String,
}

#[allow(dead_code, reason = "only the template is checked")]
#[derive(Config)]
struct Sealed {
    #[config(sensitive)]
    inner: Keys,
}

#[allow(dead_code, reason = "only the template is checked")]
#[derive(Config)]
struct SealedFlat {
    #[config(sensitive, flatten)]
    inner: Keys,
}

#[test]
fn template_shows_no_default_below_a_sensitive_table() {
    for format in [
        #[cfg(feature = "toml")]
        FileFormat::Toml,
        #[cfg(feature = "yaml")]
        FileFormat::Yaml,
        #[cfg(feature = "json")]
        FileFormat::Json,
    ] {
        for text in [template::<Sealed>(format), template::<SealedFlat>(format)] {
            for leaked in ["s3cr3t", "lit-secret", "make_key"] {
                assert!(!text.contains(leaked), "{leaked} leaked in {text}");
            }
        }
    }
    #[cfg(feature = "toml")]
    assert_eq!(template::<SealedFlat>(FileFormat::Toml), "#key = <string>\n\n#lit = <string>\n");
}
