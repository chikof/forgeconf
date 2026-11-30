//! `ToNode`, `to_string` and `save` tests.
#![cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
#![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::time::Duration;

use forgeconf::{Config, FileFormat, FromNode, ToNode, Writer, from_str, save, to_string};

fn formats() -> Vec<FileFormat> {
    Vec::from([
        #[cfg(feature = "toml")]
        FileFormat::Toml,
        #[cfg(feature = "json")]
        FileFormat::Json,
        #[cfg(feature = "yaml")]
        FileFormat::Yaml,
    ])
}

fn round_trip<T: ToNode + FromNode + PartialEq + Debug>(value: &T, format: FileFormat) {
    let text = to_string(value, format).unwrap();
    let back: T = from_str(&text, format).unwrap_or_else(|err| panic!("{err}\n{text}"));
    assert_eq!(&back, value, "{}:\n{text}", format.label());
}

#[derive(Config, ToNode, Debug, PartialEq)]
#[config(rename_all = "lowercase")]
enum Level {
    Debug,
    Info,
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Endpoint {
    host: String,
    port: u16,
}

#[derive(Config, ToNode, Debug, PartialEq)]
enum Source {
    Env(String),
    File {
        path: PathBuf,
        #[config(rename = "must-exist")]
        required: bool,
    },
}

#[derive(Config, ToNode, Debug, PartialEq)]
#[config(tag = "kind", rename_all = "snake_case")]
enum Sink {
    Stdout,
    Syslog { facility: u8 },
    Http(Endpoint),
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Limits {
    max_conn: u32,
    burst: u32,
}

#[derive(Config, ToNode, Debug, PartialEq)]
#[config(rename_all = "kebab-case")]
struct Tuning {
    worker_count: u8,
    #[config(rename = "QueueDepth")]
    queue_depth: u16,
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Everything {
    quoted: String,
    numeric_text: String,
    boolean_text: String,
    null_text: String,
    blank: String,
    port: u16,
    delta: i64,
    big: u64,
    ratio: f64,
    ceiling: f64,
    enabled: bool,
    letter: char,
    timeout: Duration,
    precise: Duration,
    dir: PathBuf,
    addr: IpAddr,
    socket: SocketAddr,
    nonzero: NonZeroU16,
    nickname: Option<String>,
    missing: Option<String>,
    tags: Vec<String>,
    empty: Vec<u8>,
    pair: [u8; 2],
    grid: Vec<Vec<u8>>,
    unique: BTreeSet<u8>,
    weights: BTreeMap<String, u32>,
    servers: HashMap<String, Endpoint>,
    endpoints: Vec<Endpoint>,
    primary: Endpoint,
    backup: Option<Endpoint>,
    #[config(flatten)]
    limits: Limits,
    tuning: Tuning,
    #[config(skip)]
    scratch: u8,
    level: Level,
    source: Source,
    sink: Sink,
    sinks: Vec<Sink>,
}

fn endpoint(host: &str, port: u16) -> Endpoint {
    Endpoint { host: host.to_owned(), port }
}

fn everything() -> Everything {
    Everything {
        quoted: "say \"hi\" \\ back\nline\ttab \u{e9} \u{20ac}\u{7}\u{7f}".to_owned(),
        numeric_text: "8080".to_owned(),
        boolean_text: "true".to_owned(),
        null_text: "null".to_owned(),
        blank: String::new(),
        port: 8080,
        delta: -42,
        big: u64::MAX,
        ratio: 0.25,
        ceiling: f64::INFINITY,
        enabled: true,
        letter: '7',
        timeout: Duration::from_millis(1500),
        precise: Duration::new(3, 5),
        dir: PathBuf::from("/var/lib/app"),
        addr: "10.0.0.1".parse().unwrap(),
        socket: "127.0.0.1:8080".parse().unwrap(),
        nonzero: NonZeroU16::new(9).unwrap(),
        nickname: Some("ada".to_owned()),
        missing: None,
        tags: vec!["a".to_owned(), "b c".to_owned()],
        empty: Vec::new(),
        pair: [1, 2],
        grid: vec![vec![1, 2], vec![], vec![3]],
        unique: BTreeSet::from([3, 1, 2]),
        weights: BTreeMap::from([("x".to_owned(), 1), ("y".to_owned(), 2)]),
        servers: HashMap::from([
            ("alpha".to_owned(), endpoint("a.example", 1)),
            ("eu.west".to_owned(), endpoint("eu.example", 2)),
            ("a b".to_owned(), endpoint("ab.example", 3)),
        ]),
        endpoints: vec![endpoint("one", 1), endpoint("two", 2)],
        primary: endpoint("localhost", 9000),
        backup: Some(endpoint("backup", 9001)),
        limits: Limits { max_conn: 100, burst: 10 },
        tuning: Tuning { worker_count: 4, queue_depth: 256 },
        scratch: 0,
        level: Level::Debug,
        source: Source::File {
            path: PathBuf::from("/etc/app.toml"),
            required: true,
        },
        sink: Sink::Http(endpoint("sink", 5)),
        sinks: vec![Sink::Stdout, Sink::Syslog { facility: 3 }, Sink::Http(endpoint("h", 8))],
    }
}

#[test]
fn everything_round_trips_in_every_format() {
    for format in formats() {
        round_trip(&everything(), format);
    }
}

#[test]
fn other_variants_round_trip() {
    let mut value = everything();
    value.level = Level::Info;
    value.source = Source::Env("HOME".to_owned());
    value.sink = Sink::Stdout;
    value.backup = None;
    value.nickname = None;
    for format in formats() {
        round_trip(&value, format);
    }
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Small {
    name: String,
    server: Endpoint,
    version: String,
    port: u16,
    ratio: f64,
    debug: bool,
    tags: Vec<String>,
}

fn small() -> Small {
    Small {
        name: "api".to_owned(),
        server: endpoint("localhost", 9000),
        version: "1".to_owned(),
        port: 8080,
        ratio: 0.5,
        debug: false,
        tags: vec!["a".to_owned(), "b".to_owned()],
    }
}

#[cfg(feature = "toml")]
#[test]
fn toml_layout_keeps_declaration_order_and_puts_leaves_first() {
    let expected = "\
name = \"api\"
version = \"1\"
port = 8080
ratio = 0.5
debug = false
tags = [\"a\", \"b\"]

[server]
host = \"localhost\"
port = 9000
";
    assert_eq!(to_string(&small(), FileFormat::Toml).unwrap(), expected);
}

#[cfg(feature = "json")]
#[test]
fn json_layout_is_indented_in_declaration_order() {
    let expected = "\
{
  \"name\": \"api\",
  \"server\": {
    \"host\": \"localhost\",
    \"port\": 9000
  },
  \"version\": \"1\",
  \"port\": 8080,
  \"ratio\": 0.5,
  \"debug\": false,
  \"tags\": [
    \"a\",
    \"b\"
  ]
}
";
    assert_eq!(to_string(&small(), FileFormat::Json).unwrap(), expected);
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_layout_uses_block_collections() {
    let expected = "\
name: \"api\"
server:
  host: \"localhost\"
  port: 9000
version: \"1\"
port: 8080
ratio: 0.5
debug: false
tags:
  - \"a\"
  - \"b\"
";
    assert_eq!(to_string(&small(), FileFormat::Yaml).unwrap(), expected);
}

#[cfg(feature = "toml")]
#[test]
fn toml_quotes_what_its_integers_cannot_hold() {
    let text = to_string(&everything(), FileFormat::Toml).unwrap();
    assert!(text.contains("big = \"18446744073709551615\""), "{text}");
    assert!(text.contains("numeric_text = \"8080\""), "{text}");
    assert!(text.contains("boolean_text = \"true\""), "{text}");
    assert!(text.contains("ceiling = \"inf\""), "{text}");
    assert!(text.contains("timeout = \"1500ms\""), "{text}");
    assert!(text.contains("[servers.\"eu.west\"]"), "{text}");
    assert!(text.contains("endpoints = [{ host = \"one\", port = 1 }"), "{text}");
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Optional {
    value: Option<u8>,
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Wrapper {
    inner: Optional,
}

#[test]
fn empty_tables_follow_each_format() {
    let empty = Optional { value: None };
    let nested = Wrapper { inner: Optional { value: None } };
    for format in formats() {
        round_trip(&empty, format);
        round_trip(&nested, format);
        let (root, inner) = match format.label() {
            "json" => ("{}\n", "{\n  \"inner\": {}\n}\n"),
            "yaml" => ("", "inner: {}\n"),
            _ => ("", "[inner]\n"),
        };
        assert_eq!(to_string(&empty, format).unwrap(), root);
        assert_eq!(to_string(&nested, format).unwrap(), inner);
    }
}

#[cfg(feature = "toml")]
#[derive(Config, ToNode, Debug, PartialEq)]
struct Aliased {
    #[config(alias = "old_name")]
    name: String,
}

#[cfg(feature = "toml")]
#[test]
fn aliases_are_never_written() {
    let value = Aliased { name: "x".to_owned() };
    assert_eq!(to_string(&value, FileFormat::Toml).unwrap(), "name = \"x\"\n");
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Holes {
    items: Vec<Option<u8>>,
}

#[cfg(feature = "toml")]
#[test]
fn toml_cannot_hold_a_null_in_an_array() {
    let holes = Holes { items: vec![Some(1), None] };
    let err = to_string(&holes, FileFormat::Toml).unwrap_err();
    assert_eq!(err.path(), "items[1]");
    assert_eq!(err.to_string(), "items[1]: TOML cannot represent a null value");
}

#[cfg(any(feature = "json", feature = "yaml"))]
#[test]
fn json_and_yaml_write_null_in_an_array() {
    let holes = Holes { items: vec![Some(1), None, Some(3)] };
    #[cfg(feature = "json")]
    round_trip(&holes, FileFormat::Json);
    #[cfg(feature = "yaml")]
    round_trip(&holes, FileFormat::Yaml);
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Gaps {
    named: std::collections::BTreeMap<String, Option<u8>>,
}

fn gaps() -> Gaps {
    Gaps {
        named: [("a".to_owned(), Some(1)), ("b".to_owned(), None)].into(),
    }
}

#[cfg(feature = "toml")]
#[test]
fn toml_cannot_hold_a_null_map_value() {
    let err = to_string(&gaps(), FileFormat::Toml).unwrap_err();
    assert_eq!(err.to_string(), "named.b: TOML cannot represent a null value");
}

#[cfg(any(feature = "json", feature = "yaml"))]
#[test]
fn json_and_yaml_keep_a_null_map_value() {
    #[cfg(feature = "json")]
    round_trip(&gaps(), FileFormat::Json);
    #[cfg(feature = "yaml")]
    round_trip(&gaps(), FileFormat::Yaml);
}

#[derive(Config, ToNode, Debug, PartialEq)]
enum Slot {
    Filled(Option<u8>),
}

#[derive(Config, ToNode, Debug, PartialEq)]
struct Rack {
    slot: Slot,
}

#[cfg(feature = "toml")]
#[test]
fn toml_cannot_hold_a_null_variant_payload() {
    let err = to_string(&Rack { slot: Slot::Filled(None) }, FileFormat::Toml).unwrap_err();
    assert_eq!(err.to_string(), "slot.Filled: TOML cannot represent a null value");
}

#[cfg(any(feature = "json", feature = "yaml"))]
#[test]
fn json_and_yaml_keep_a_null_variant_payload() {
    let rack = Rack { slot: Slot::Filled(None) };
    #[cfg(feature = "json")]
    round_trip(&rack, FileFormat::Json);
    #[cfg(feature = "yaml")]
    round_trip(&rack, FileFormat::Yaml);
}

#[derive(Config, ToNode)]
struct Vault {
    #[config(sensitive)]
    key: String,
    label: String,
}

#[derive(Config, ToNode)]
struct Login {
    user: String,
    #[config(sensitive)]
    password: String,
    #[config(sensitive)]
    vault: Vault,
    accounts: Vec<Vault>,
    #[config(flatten, sensitive)]
    hidden: Vault,
}

fn login() -> Login {
    let vault = |key: &str, label: &str| Vault {
        key: key.to_owned(),
        label: label.to_owned(),
    };
    Login {
        user: "ada".to_owned(),
        password: "pw-hunter2".to_owned(),
        vault: vault("vault-key-1", "vault"),
        accounts: vec![vault("account-key-2", "one"), vault("account-key-3", "two")],
        hidden: vault("hidden-key-4", "hidden-label"),
    }
}

#[test]
fn sensitive_fields_are_left_out_by_default() {
    for format in formats() {
        let text = to_string(&login(), format).unwrap();
        for secret in
            ["pw-hunter2", "vault-key-1", "account-key-2", "account-key-3", "hidden-key-4"]
        {
            assert!(!text.contains(secret), "{secret} leaked in {}:\n{text}", format.label());
        }
        for shown in ["ada", "one", "two"] {
            assert!(text.contains(shown), "{shown} missing in {}:\n{text}", format.label());
        }
        assert!(!text.contains("hidden-label"), "{text}");
        assert_eq!(text, Writer::new().to_string(&login(), format).unwrap());
    }
}

#[test]
fn include_sensitive_writes_them_and_round_trips() {
    let writer = Writer::new().include_sensitive();
    for format in formats() {
        let text = writer.to_string(&login(), format).unwrap();
        for secret in ["pw-hunter2", "vault-key-1", "account-key-2", "hidden-key-4"] {
            assert!(text.contains(secret), "{secret} missing in {}:\n{text}", format.label());
        }
        let back: Login = from_str(&text, format).unwrap();
        let expected = login();
        assert_eq!(back.user, expected.user);
        assert_eq!(back.password, expected.password);
        assert_eq!(back.vault.key, expected.vault.key);
        assert_eq!(back.accounts.len(), 2);
        assert_eq!(back.accounts[1].key, "account-key-3");
        assert_eq!(back.hidden.key, expected.hidden.key);
        assert_eq!(back.hidden.label, expected.hidden.label);
    }
}

#[cfg(feature = "toml")]
fn names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[cfg(feature = "toml")]
#[test]
fn save_writes_the_file_and_leaves_no_temporary() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    save(&small(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Small>(&text, FileFormat::Toml).unwrap(), small());
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn save_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, "stale = true\nport = 1\n").unwrap();
    save(&small(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("stale"), "{text}");
    assert_eq!(text, to_string(&small(), FileFormat::Toml).unwrap());
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn save_rejects_an_unknown_extension() {
    let dir = tempfile::tempdir().unwrap();
    let err = save(&small(), dir.path().join("app.cfg")).unwrap_err();
    assert!(
        matches!(err.kind(), forgeconf::ErrorKind::Unsupported(msg) if msg.starts_with("cannot infer")),
        "{err}"
    );
    assert!(names(dir.path()).is_empty());
}

#[cfg(feature = "toml")]
#[test]
fn writer_format_overrides_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.cfg");
    Writer::new()
        .format(FileFormat::Toml)
        .save(&small(), &path)
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, to_string(&small(), FileFormat::Toml).unwrap());
}

#[cfg(feature = "toml")]
#[test]
fn save_reports_a_missing_directory_as_a_write_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("app.toml");
    let err = save(&small(), &path).unwrap_err();
    assert!(
        matches!(err.kind(), forgeconf::ErrorKind::Write { path: failed, .. } if *failed == path),
        "{err}"
    );
    assert!(
        err.to_string()
            .starts_with(&format!("cannot write {}: ", path.display())),
        "{err}"
    );
    assert!(names(dir.path()).is_empty());
}

#[cfg(feature = "toml")]
#[test]
fn save_keeps_a_failed_serialization_away_from_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("holes.toml");
    std::fs::write(&path, "items = [1]\n").unwrap();
    let holes = Holes { items: vec![None] };
    assert!(save(&holes, &path).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "items = [1]\n");
    assert_eq!(names(dir.path()), ["holes.toml"]);
}

#[cfg(feature = "json")]
#[test]
fn save_infers_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.json");
    save(&small(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Small>(&text, FileFormat::Json).unwrap(), small());
}

#[cfg(feature = "yaml")]
#[test]
fn save_infers_yaml() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.yml");
    save(&small(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Small>(&text, FileFormat::Yaml).unwrap(), small());
}
