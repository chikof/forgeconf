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

#[cfg(feature = "toml")]
#[derive(Config, ToNode, Debug, PartialEq, Clone)]
struct Quota {
    max: u32,
}

#[cfg(feature = "toml")]
#[derive(Config, ToNode, Debug, PartialEq, Clone)]
struct Nested {
    #[config(guarded)]
    id: u8,
    note: String,
}

#[cfg(feature = "toml")]
#[derive(Config, ToNode, Debug, PartialEq, Clone)]
struct Locked {
    host: String,
    #[config(guarded)]
    region: String,
    #[config(guarded)]
    limits: Quota,
    nested: Nested,
}

#[cfg(feature = "toml")]
fn locked() -> Locked {
    Locked {
        host: "a".into(),
        region: "eu".into(),
        limits: Quota { max: 5 },
        nested: Nested { id: 1, note: "n".into() },
    }
}

#[cfg(feature = "toml")]
#[test]
fn save_creates_a_file_with_guarded_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    save(&locked(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Locked>(&text, FileFormat::Toml).unwrap(), locked());
}

#[cfg(feature = "toml")]
#[test]
fn save_refuses_to_change_a_guarded_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    save(&locked(), &path).unwrap();
    let before = std::fs::read_to_string(&path).unwrap();

    let mut moved = locked();
    moved.region = "us".into();
    let err = save(&moved, &path).unwrap_err();
    assert_eq!(err.path(), "region", "{err}");
    assert!(err.to_string().contains("explicit opt-in"), "{err}");

    let mut deep = locked();
    deep.nested.id = 9;
    assert_eq!(save(&deep, &path).unwrap_err().path(), "nested.id");

    let mut table = locked();
    table.limits.max = 7;
    assert_eq!(save(&table, &path).unwrap_err().path(), "limits");

    let mut both = locked();
    both.region = "us".into();
    both.nested.id = 9;
    let err = save(&both, &path).unwrap_err();
    let paths: Vec<String> = err.errors().map(forgeconf::ConfigError::path).collect();
    assert_eq!(paths, ["region", "nested.id"]);

    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn save_permits_a_guarded_change_when_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    save(&locked(), &path).unwrap();
    let mut moved = locked();
    moved.region = "us".into();
    moved.limits.max = 7;
    Writer::new().allow_guarded().save(&moved, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Locked>(&text, FileFormat::Toml).unwrap(), moved);
}

#[cfg(feature = "toml")]
#[test]
fn save_permits_unchanged_guarded_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    save(&locked(), &path).unwrap();
    let mut moved = locked();
    moved.host = "b".into();
    moved.nested.note = "m".into();
    save(&moved, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Locked>(&text, FileFormat::Toml).unwrap(), moved);
}

#[cfg(feature = "toml")]
#[test]
fn save_over_an_unparsable_file_has_nothing_to_compare() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, "region = = broken").unwrap();
    save(&locked(), &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(from_str::<Locked>(&text, FileFormat::Toml).unwrap(), locked());
}

#[cfg(feature = "toml")]
mod guarded_save {
    use std::collections::BTreeMap;
    use std::path::Path;

    use forgeconf::{Config, FileFormat, ToNode, Writer, from_str, save};

    #[derive(Config, ToNode, Debug, PartialEq, Clone)]
    enum Mode {
        Remote {
            #[config(guarded)]
            url: String,
            retries: u8,
        },
        Local {
            path: String,
        },
    }

    #[derive(Config, ToNode, Debug, PartialEq, Clone)]
    #[config(tag = "t")]
    enum Via {
        Remote {
            #[config(guarded)]
            url: String,
        },
        Local {
            path: String,
        },
    }

    #[derive(Config, ToNode, Debug, PartialEq, Clone)]
    struct Deploy {
        mode: Mode,
        via: Via,
    }

    fn deploy() -> Deploy {
        Deploy {
            mode: Mode::Remote { url: "a".into(), retries: 1 },
            via: Via::Remote { url: "b".into() },
        }
    }

    fn saved<T: ToNode + forgeconf::FromNode>(dir: &Path, value: &T) -> std::path::PathBuf {
        let path = dir.join("app.toml");
        save(value, &path).unwrap();
        path
    }

    #[test]
    fn guarded_fields_inside_enum_variants_are_guarded() {
        let dir = tempfile::tempdir().unwrap();
        let path = saved(dir.path(), &deploy());
        let before = std::fs::read_to_string(&path).unwrap();

        let mut external = deploy();
        external.mode = Mode::Remote { url: "z".into(), retries: 1 };
        assert_eq!(save(&external, &path).unwrap_err().path(), "mode.Remote.url");

        let mut internal = deploy();
        internal.via = Via::Remote { url: "z".into() };
        assert_eq!(save(&internal, &path).unwrap_err().path(), "via.url");

        let mut switched = deploy();
        switched.via = Via::Local { path: "p".into() };
        assert_eq!(save(&switched, &path).unwrap_err().path(), "via.url");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

        let mut free = deploy();
        free.mode = Mode::Remote { url: "a".into(), retries: 9 };
        save(&free, &path).unwrap();
        Writer::new()
            .allow_guarded()
            .save(&external, &path)
            .unwrap();
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Ratio {
        #[config(guarded)]
        ratio: f64,
    }

    #[test]
    fn a_guarded_value_spelled_differently_is_not_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ratio.toml");
        std::fs::write(&path, "ratio = 1.0\n").unwrap();
        let value: Ratio = from_str("ratio = 1.0\n", FileFormat::Toml).unwrap();
        save(&value, &path).unwrap();
    }

    #[derive(Config, ToNode, PartialEq)]
    struct Vault {
        name: String,
        #[config(guarded, sensitive)]
        token: String,
    }

    #[test]
    fn saving_cannot_drop_a_guarded_sensitive_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.toml");
        let text = "name = \"n\"\ntoken = \"t\"\n";
        std::fs::write(&path, text).unwrap();
        let value: Vault = from_str(text, FileFormat::Toml).unwrap();
        assert_eq!(save(&value, &path).unwrap_err().path(), "token");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        Writer::new()
            .include_sensitive()
            .save(&value, &path)
            .unwrap();
        Writer::new().allow_guarded().save(&value, &path).unwrap();
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Region {
        name: String,
        #[config(guarded, default = "eu")]
        region: String,
    }

    #[test]
    fn a_default_filled_guarded_key_changes_when_the_value_moves_off_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.toml");
        std::fs::write(&path, "name = \"n\"\n").unwrap();
        let same = Region { name: "n".into(), region: "eu".into() };
        save(&same, &path).unwrap();

        std::fs::write(&path, "name = \"n\"\n").unwrap();
        let moved = Region { name: "n".into(), region: "us".into() };
        assert_eq!(save(&moved, &path).unwrap_err().path(), "region");
    }

    #[test]
    fn an_unloadable_old_file_is_compared_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.toml");
        std::fs::write(&path, "region = \"eu\"\n").unwrap();
        let moved = Region { name: "n".into(), region: "us".into() };
        assert_eq!(save(&moved, &path).unwrap_err().path(), "region");
        let same = Region { name: "n".into(), region: "eu".into() };
        save(&same, &path).unwrap();
    }

    #[derive(Config, ToNode, Debug, PartialEq, Clone)]
    struct Item {
        name: String,
        #[config(guarded)]
        id: u8,
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Items {
        tags: Vec<String>,
        items: Vec<Item>,
    }

    fn item(name: &str, id: u8) -> Item {
        Item { name: name.into(), id }
    }

    #[test]
    fn dropping_or_adding_list_items_with_guarded_fields_is_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let both = Items {
            tags: vec!["x".into(), "y".into()],
            items: vec![item("a", 1), item("b", 2)],
        };
        let path = saved(dir.path(), &both);

        let shorter = Items {
            tags: vec!["x".into()],
            items: both.items.clone(),
        };
        save(&shorter, &path).unwrap();

        let tail = Items {
            tags: vec!["x".into()],
            items: vec![item("a", 1)],
        };
        assert_eq!(save(&tail, &path).unwrap_err().path(), "items");

        let grown = Items {
            tags: vec!["x".into()],
            items: vec![item("a", 1), item("b", 2), item("c", 3)],
        };
        assert_eq!(save(&grown, &path).unwrap_err().path(), "items");

        let changed = Items {
            tags: vec!["x".into()],
            items: vec![item("a", 1), item("b", 9)],
        };
        assert_eq!(save(&changed, &path).unwrap_err().path(), "items[1].id");
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Pools {
        pools: BTreeMap<String, Item>,
    }

    #[test]
    fn removing_a_map_entry_with_guarded_fields_is_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let both = Pools {
            pools: BTreeMap::from([("a".into(), item("n", 1)), ("b".into(), item("m", 2))]),
        };
        let path = saved(dir.path(), &both);

        let one = Pools {
            pools: BTreeMap::from([("a".into(), item("n", 1))]),
        };
        assert_eq!(save(&one, &path).unwrap_err().path(), "pools");

        let moved = Pools {
            pools: BTreeMap::from([("a".into(), item("n", 5)), ("b".into(), item("m", 2))]),
        };
        assert_eq!(save(&moved, &path).unwrap_err().path(), "pools.a.id");

        let renamed = Pools {
            pools: BTreeMap::from([("a".into(), item("z", 1)), ("b".into(), item("m", 2))]),
        };
        save(&renamed, &path).unwrap();
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Opt {
        #[config(guarded)]
        id: Option<u8>,
    }

    #[derive(Config, ToNode, Debug, PartialEq)]
    struct OptPools {
        pools: BTreeMap<String, Opt>,
    }

    #[test]
    fn removing_a_guarded_field_from_a_map_value_is_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let old = OptPools {
            pools: BTreeMap::from([("a".into(), Opt { id: Some(1) })]),
        };
        let path = saved(dir.path(), &old);
        let new = OptPools {
            pools: BTreeMap::from([("a".into(), Opt { id: None })]),
        };
        assert_eq!(save(&new, &path).unwrap_err().path(), "pools.a.id");
    }

    #[derive(Config, ToNode)]
    struct Plain {
        n: u8,
    }

    #[cfg(unix)]
    #[test]
    fn save_through_a_symlink_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.toml");
        std::fs::write(&target, "n = 1\n").unwrap();
        let link = dir.path().join("link.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        save(&Plain { n: 2 }, &link).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "n = 2\n");
    }
}

#[cfg(feature = "json")]
#[test]
fn compact_json_is_one_line_with_one_newline() {
    let expected = concat!(
        r#"{"name":"api","server":{"host":"localhost","port":9000},"#,
        r#""version":"1","port":8080,"ratio":0.5,"debug":false,"tags":["a","b"]}"#,
        "\n",
    );
    let writer = Writer::new().compact();
    assert_eq!(writer.to_string(&small(), FileFormat::Json).unwrap(), expected);

    let mut empty = small();
    empty.tags.clear();
    let text = writer.to_string(&empty, FileFormat::Json).unwrap();
    assert!(text.contains("\"tags\":[]"), "{text}");
    assert_eq!(from_str::<Small>(&text, FileFormat::Json).unwrap(), empty);
}

#[test]
fn compact_leaves_toml_and_yaml_alone() {
    for format in formats()
        .into_iter()
        .filter(|format| format.label() != "json")
    {
        assert_eq!(
            Writer::new().compact().to_string(&small(), format).unwrap(),
            to_string(&small(), format).unwrap(),
            "{}",
            format.label()
        );
    }
}

fn records(text: &str, format: FileFormat) -> (Option<bool>, Option<bool>) {
    let tree = forgeconf::parse_str(text, format).unwrap();
    let spelling = |key: &str| tree.get(key).unwrap().is_string();
    (spelling("a"), spelling("b"))
}

#[test]
fn parsers_record_whether_a_scalar_was_a_string() {
    #[cfg(feature = "json")]
    assert_eq!(records(r#"{"a":"5","b":5}"#, FileFormat::Json), (Some(true), Some(false)));
    #[cfg(feature = "toml")]
    assert_eq!(records("a = \"5\"\nb = 5\n", FileFormat::Toml), (Some(true), Some(false)));
    #[cfg(feature = "toml")]
    assert_eq!(records("a = '5'\nb = 1979-05-27\n", FileFormat::Toml), (Some(true), Some(false)));
    #[cfg(feature = "yaml")]
    assert_eq!(records("a: \"5\"\nb: 5\n", FileFormat::Yaml), (Some(true), Some(false)));
    #[cfg(feature = "yaml")]
    assert_eq!(records("a: '5'\nb: plain\n", FileFormat::Yaml), (Some(true), Some(false)));
    #[cfg(feature = "yaml")]
    assert_eq!(records("a: |\n  5\nb: true\n", FileFormat::Yaml), (Some(true), Some(false)));
}

#[test]
fn scalars_built_by_hand_and_by_to_node_carry_the_expected_record() {
    use forgeconf::ConfigNode;
    assert_eq!(ConfigNode::scalar("5").is_string(), None);
    assert_eq!(ConfigNode::string("5").is_string(), Some(true));
    assert_eq!(ConfigNode::bare("5").is_string(), Some(false));
    assert_eq!(ConfigNode::null().is_string(), None);
    assert_eq!("5".to_owned().to_node().is_string(), Some(true));
    assert_eq!('c'.to_node().is_string(), Some(true));
    assert_eq!(PathBuf::from("/x").to_node().is_string(), Some(true));
    assert_eq!(Duration::from_secs(5).to_node().is_string(), Some(true));
    assert_eq!("127.0.0.1".parse::<IpAddr>().unwrap().to_node().is_string(), Some(true));
    assert_eq!(5_u8.to_node().is_string(), Some(false));
    assert_eq!(0.5_f64.to_node().is_string(), Some(false));
    assert_eq!(true.to_node().is_string(), Some(false));
    assert_eq!(ConfigNode::string("a").clone().is_string(), Some(true));
    assert_eq!(ConfigNode::string("5"), ConfigNode::bare("5"));
    assert_eq!(ConfigNode::string("5"), ConfigNode::scalar("5"));
    let long = "x".repeat(40);
    assert_eq!(ConfigNode::string(long.as_str()).is_string(), Some(true));
    assert_eq!(ConfigNode::bare(long.as_str()).clone().is_string(), Some(false));
}

#[cfg(feature = "json")]
#[test]
fn an_untyped_value_keeps_its_spelling_in_json() {
    #[derive(Config, ToNode, Debug, PartialEq)]
    struct Holder {
        data: ConfigNode,
    }
    use forgeconf::ConfigNode;
    let text = r#"{"data":{"a":"3","b":3,"c":"false","d":false}}"#;
    let holder: Holder = from_str(text, FileFormat::Json).unwrap();
    assert_eq!(
        Writer::new()
            .compact()
            .to_string(&holder, FileFormat::Json)
            .unwrap(),
        format!("{text}\n")
    );

    let root: ConfigNode =
        from_str(r#"{"a":"3","b":3,"c":"false","d":false}"#, FileFormat::Json).unwrap();
    assert_eq!(
        Writer::new()
            .compact()
            .to_string(&root, FileFormat::Json)
            .unwrap(),
        "{\"a\":\"3\",\"b\":3,\"c\":\"false\",\"d\":false}\n"
    );

    let plain = ConfigNode::table(
        [("n".into(), ConfigNode::scalar("3")), ("t".into(), ConfigNode::scalar("false"))].into(),
    );
    assert_eq!(
        Writer::new()
            .compact()
            .to_string(&plain, FileFormat::Json)
            .unwrap(),
        "{\"n\":3,\"t\":false}\n"
    );
}

#[test]
fn an_untyped_map_round_trips_its_spelling() {
    use forgeconf::ConfigNode;
    for format in formats() {
        let source = match format {
            #[cfg(feature = "json")]
            FileFormat::Json => r#"{"a":"3","b":3,"c":"false","d":false,"e":"x"}"#,
            #[cfg(feature = "toml")]
            FileFormat::Toml => "a = \"3\"\nb = 3\nc = \"false\"\nd = false\ne = \"x\"\n",
            #[cfg(feature = "yaml")]
            FileFormat::Yaml => "a: \"3\"\nb: 3\nc: \"false\"\nd: false\ne: x\n",
            _ => continue,
        };
        let map: HashMap<String, ConfigNode> = from_str(source, format).unwrap();
        let text = to_string(&map, format).unwrap();
        let back: HashMap<String, ConfigNode> = from_str(&text, format).unwrap();
        let spelled = |m: &HashMap<String, ConfigNode>, key: &str| m[key].is_string();
        for key in ["a", "c", "e"] {
            assert_eq!(spelled(&back, key), Some(true), "{}: {key}\n{text}", format.label());
        }
        for key in ["b", "d"] {
            assert_eq!(spelled(&back, key), Some(false), "{}: {key}\n{text}", format.label());
        }
    }
}

#[cfg(feature = "toml")]
#[test]
fn an_untyped_toml_date_stays_a_date_and_a_quoted_one_stays_a_string() {
    use forgeconf::ConfigNode;
    let source = "d = 1979-05-27T07:32:00Z\nq = \"1979-05-27\"\nt = 07:32:00\nx = \"a\"\n";
    let map: BTreeMap<String, ConfigNode> = from_str(source, FileFormat::Toml).unwrap();
    assert_eq!(
        to_string(&map, FileFormat::Toml).unwrap(),
        "d = 1979-05-27T07:32:00Z\nq = \"1979-05-27\"\nt = 07:32:00\nx = \"a\"\n"
    );
    #[cfg(feature = "json")]
    assert_eq!(
        Writer::new()
            .compact()
            .to_string(&map, FileFormat::Json)
            .unwrap(),
        "{\"d\":\"1979-05-27T07:32:00Z\",\"q\":\"1979-05-27\",\"t\":\"07:32:00\",\"x\":\"a\"}\n"
    );
}

#[cfg(all(feature = "toml", feature = "yaml"))]
#[test]
fn an_untyped_yaml_scalar_that_only_looks_like_a_date_is_quoted_in_toml() {
    use forgeconf::ConfigNode;
    let source =
        "bad: 2024-13-45\nfeb: 2023-02-29\nok: 2024-02-29\nclock: 25:00:00\ntime: 07:32:00\n";
    let map: BTreeMap<String, ConfigNode> = from_str(source, FileFormat::Yaml).unwrap();
    let text = to_string(&map, FileFormat::Toml).unwrap();
    assert_eq!(
        text,
        "bad = \"2024-13-45\"\nclock = \"25:00:00\"\nfeb = \"2023-02-29\"\nok = 2024-02-29\ntime \
         = 07:32:00\n"
    );
    let back: BTreeMap<String, ConfigNode> = from_str(&text, FileFormat::Toml).unwrap();
    let texts = |m: &BTreeMap<String, ConfigNode>| {
        m.iter()
            .map(|(key, node)| (key.clone(), node.as_str().unwrap().to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(&back), texts(&map));
}
