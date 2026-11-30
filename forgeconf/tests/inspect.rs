//! Schema, JSON Schema, explain, JSON errors and unknown env warnings.
#![cfg(feature = "inspect")]
#![allow(dead_code, reason = "fixtures are described and loaded, not read")]
#![allow(clippy::unwrap_used, reason = "tests fail loudly")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forgeconf::{Config, ConfigError, ErrorKind, FromNode, json_schema, schema, validators};

/// Small service.
#[derive(Config)]
#[config(env_prefix = "SVC_")]
struct Small {
    /// Port to listen on.
    #[config(default = 8080, short = 'p', validate = validators::range(1024..=65535))]
    port: u16,
    name: String,
    #[config(sensitive, default = "hunter2")]
    token: String,
}

#[derive(Config, Debug)]
#[config(rename_all = "lowercase")]
enum Mode {
    Fast,
    Slow,
}

#[derive(Config, Debug)]
struct Tls {
    /// Certificate path.
    cert: PathBuf,
    #[config(default = true)]
    verify: bool,
}

#[derive(Config, Debug)]
struct Backend {
    host: String,
    #[config(default = 1)]
    weight: u8,
}

#[derive(Config, Debug)]
struct Limits {
    #[config(default = 10)]
    max_conn: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "validators receive `&T`")]
fn even(value: &u8) -> Result<(), ConfigError> {
    if value % 2 == 0 { Ok(()) } else { Err(ConfigError::invalid("must be even")) }
}

#[derive(Config)]
#[config(env_prefix = "APP_")]
struct Big {
    #[config(flatten)]
    limits: Limits,
    #[config(default = Mode::Fast)]
    mode: Mode,
    tls: Tls,
    backends: Vec<Backend>,
    labels: BTreeMap<String, String>,
    tags: Vec<String>,
    #[config(sensitive)]
    api_key: String,
    #[config(guarded, default = "prod")]
    env_name: String,
    #[config(deprecated = "use mode")]
    legacy: Option<String>,
    #[config(alias = "nm", renamed_from = "old_name", default = "x")]
    name: String,
    #[config(default = Duration::from_secs(5))]
    timeout: Duration,
    #[config(validate = validators::len(1..=8), validate = validators::non_empty())]
    code: String,
    #[config(default = 2, validate = validators::one_of([1, 2, 4]))]
    choice: u8,
    #[config(validate = even)]
    even_num: u8,
    #[config(default = 5, validate = validators::range(1..=9))]
    level: u8,
    #[config(default = 20, validate = validators::range(10..))]
    floor: u8,
    #[config(default = 3, validate = validators::range(..=5))]
    ceiling: u8,
    #[config(validate = validators::len(..=3))]
    short_list: Vec<String>,
}

#[test]
fn schema_of_a_small_struct_is_exact() {
    let (port_flags, name_flags, token_flags) = if cfg!(feature = "cli") {
        (r#","flag":"--port","short":"-p""#, r#","flag":"--name""#, r#","flag":"--token""#)
    } else {
        ("", "", "")
    };
    let expected = [
        r#"{"name":"Small","doc":"Small service.","env_prefix":"SVC_","fields":["#,
        "\n",
        r#"{"path":"port","type":"u16","required":false,"default":8080,"doc":"Port to listen on.","env":"SVC_PORT""#,
        port_flags,
        r#","validate":["range(1024..=65535)"]},"#,
        "\n",
        r#"{"path":"name","type":"string","required":true,"env":"SVC_NAME""#,
        name_flags,
        "},\n",
        r#"{"path":"token","type":"string","required":false,"env":"SVC_TOKEN""#,
        token_flags,
        r#","sensitive":true}"#,
        "\n]}",
    ]
    .concat();
    assert_eq!(schema::<Small>(), expected);
}

#[test]
fn schema_entries_cover_the_field_metadata() {
    let text = schema::<Big>();
    for needle in [
        r#"{"path":"tls","type":"table","required":true}"#,
        r#"{"path":"tls.cert","type":"path","required":true,"doc":"Certificate path.""#,
        r#"{"path":"backends","type":"list","required":false}"#,
        r#"{"path":"backends[]","type":"table"}"#,
        r#"{"path":"backends[].host","type":"string","required":true}"#,
        r#"{"path":"backends[].weight","type":"u8","required":false,"default":1}"#,
        r#"{"path":"labels","type":"map","required":false}"#,
        r#"{"path":"labels.*","type":"string"}"#,
        r#""path":"max_conn","type":"u32","required":false,"default":10"#,
        r#""path":"mode","type":"enum","required":false,"default_expr":"Mode::Fast""#,
        r#""values":["fast","slow"]"#,
        r#""path":"api_key","type":"string","required":true"#,
        r#""sensitive":true"#,
        r#""default":"prod""#,
        r#""guarded":true"#,
        r#""deprecated":"use mode""#,
        r#""aliases":["nm"],"renamed_from":["old_name"]"#,
        if cfg!(feature = "write") {
            r#""path":"timeout","type":"duration","required":false,"default":"5s""#
        } else {
            r#""default_expr":"Duration::from_secs(5)""#
        },
        r#""validate":["len(1..=8)","non_empty()"]"#,
        r#""validate":["even"]"#,
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    assert!(!text.contains(r#""path":"limits""#), "flatten adds no segment: {text}");
}

#[test]
fn json_schema_of_a_small_struct_is_exact() {
    assert_eq!(
        json_schema::<Small>(),
        concat!(
            r#"{"$schema":"https://json-schema.org/draft/2020-12/schema","title":"Small","#,
            r#""description":"Small service.","type":"object","properties":{"#,
            r#""port":{"type":"integer","description":"Port to listen on.","default":8080,"#,
            r#""minimum":1024,"maximum":65535},"name":{"type":"string"},"#,
            r#""token":{"type":"string","writeOnly":true}},"required":["name"]}"#,
        )
    );
}

#[test]
fn json_schema_maps_shapes_and_validators() {
    let text = json_schema::<Big>();
    for needle in [
        r#""max_conn":{"type":"integer","default":10}"#,
        r#""mode":{"type":"string","enum":["fast","slow"]}"#,
        concat!(
            r#""backends":{"type":"array","items":{"type":"object","properties":{"#,
            r#""host":{"type":"string"},"weight":{"type":"integer","default":1}},"#,
            r#""required":["host"]}}"#,
        ),
        r#""labels":{"type":"object","additionalProperties":{"type":"string"}}"#,
        r#""code":{"type":"string","minLength":1,"maxLength":8}"#,
        r#""choice":{"type":"integer","default":2,"enum":[1,2,4]}"#,
        r#""even_num":{"type":"integer"}"#,
        r#""legacy":{"type":"string","deprecated":true}"#,
        r#""api_key":{"type":"string","writeOnly":true}"#,
        r#""level":{"type":"integer","default":5,"minimum":1,"maximum":9}"#,
        r#""floor":{"type":"integer","default":20,"minimum":10}"#,
        r#""ceiling":{"type":"integer","default":3,"maximum":5}"#,
        r#""short_list":{"type":"array","items":{"type":"string"},"maxItems":3}"#,
        concat!(
            r#""tls":{"type":"object","properties":{"cert":{"type":"string","#,
            r#""description":"Certificate path."},"verify":{"type":"boolean","default":true}},"#,
            r#""required":["cert"]}"#,
        ),
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
}

#[cfg(feature = "json")]
#[test]
fn schema_and_json_schema_parse_as_json() {
    use forgeconf::{FileFormat, parse_str};

    let small = parse_str(&schema::<Small>(), FileFormat::Json).unwrap();
    assert_eq!(small.get("name").and_then(|n| n.as_str()), Some("Small"));
    assert_eq!(
        small
            .get("fields")
            .and_then(|f| f.as_array())
            .map(<[_]>::len),
        Some(3)
    );
    for text in [schema::<Big>(), json_schema::<Big>(), json_schema::<Small>()] {
        parse_str(&text, FileFormat::Json).unwrap();
    }
    let root = parse_str(&json_schema::<Small>(), FileFormat::Json).unwrap();
    let port = root.get("properties").and_then(|p| p.get("port")).unwrap();
    assert_eq!(port.get("minimum").and_then(|n| n.as_str()), Some("1024"));
}

#[derive(Config, Debug)]
#[config(deny_unknown_fields)]
struct Closed {
    host: String,
    port: u16,
}

#[derive(Config, Debug)]
struct Holder {
    mode: Mode,
}

#[cfg(feature = "toml")]
#[test]
fn to_json_lists_every_error_with_its_fix() {
    let err =
        forgeconf::from_str::<Closed>("port = \"abc\"\nprot = 2", forgeconf::FileFormat::Toml)
            .unwrap_err();
    assert_eq!(
        err.to_json(),
        concat!(
            "[\n",
            r#"{"kind":"missing","path":"host","message":"missing value","source":"<string>","line":1,"column":1},"#,
            "\n",
            r#"{"kind":"mismatch","path":"port","message":"expected u16, found \"abc\"","source":"<string>","line":1,"column":8},"#,
            "\n",
            r#"{"kind":"unknown_key","path":"prot","message":"unknown key, did you mean \"port\"?","source":"<string>","line":2,"column":8,"fix":{"replace":"prot","with":"port"}}"#,
            "\n]",
        )
    );
}

#[cfg(feature = "toml")]
#[test]
fn to_json_names_the_accepted_variants() {
    let err =
        forgeconf::from_str::<Holder>("mode = \"nope\"", forgeconf::FileFormat::Toml).unwrap_err();
    assert_eq!(
        err.to_json(),
        concat!(
            "[\n",
            r#"{"kind":"unknown_variant","path":"mode","message":"unknown variant \"nope\", expected one of: fast, slow","source":"<string>","line":1,"column":8,"expected":["fast","slow"]}"#,
            "\n]",
        )
    );
}

#[test]
fn to_json_of_a_help_request_is_empty() {
    assert_eq!(ConfigError::new(ErrorKind::Help("usage".into())).to_json(), "[]");
}

#[derive(Config)]
#[config(env_prefix = "EX_")]
struct Explained {
    #[config(default = 1)]
    port: u16,
    #[config(default = "localhost")]
    host: String,
    #[config(default = 3)]
    retries: u8,
    #[config(sensitive, default = "hunter2")]
    token: String,
    mode: Option<String>,
    must: String,
    tags: Vec<String>,
    nested: Inner,
}

#[derive(Config)]
struct Inner {
    #[config(default = 5)]
    depth: u8,
    #[config(sensitive)]
    key: String,
}

#[cfg(feature = "toml")]
#[test]
fn explain_reports_file_env_default_and_unset_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(
        &path,
        "port = 9000\ntoken = \"super-secret-value\"\ntags = [\"a\", \"b\"]\n\n[nested]\ndepth = \
         7\nkey = \"inner-secret\"\n",
    )
    .unwrap();
    let loader = Explained::loader()
        .file(forgeconf::ConfigFile::new(&path))
        .env_vars([("EX_HOST", "example.org")]);
    assert!(loader.load().is_err(), "`must` is missing, explain must not care");

    let out = loader.explain().unwrap();
    let f = path.to_str().unwrap();
    let lines = [
        format!(r#"{{"path":"port","value":"9000","source":"{f}","line":1,"column":8}}"#),
        r#"{"path":"host","value":"example.org","source":"env:EX_HOST"}"#.to_owned(),
        r#"{"path":"retries","value":"3","source":"default"}"#.to_owned(),
        format!(
            r#"{{"path":"token","value":null,"redacted":true,"source":"{f}","line":2,"column":9}}"#
        ),
        r#"{"path":"mode","value":null,"source":"default"}"#.to_owned(),
        r#"{"path":"must","value":null,"source":"unset"}"#.to_owned(),
        format!(r#"{{"path":"tags","value":"[\"a\",\"b\"]","source":"{f}","line":3,"column":8}}"#),
        format!(r#"{{"path":"nested.depth","value":"7","source":"{f}","line":6,"column":9}}"#),
        format!(
            r#"{{"path":"nested.key","value":null,"redacted":true,"source":"{f}","line":7,"column":7}}"#
        ),
    ];
    assert_eq!(out, format!("[\n{}\n]", lines.join(",\n")));
    assert!(!out.contains("super-secret-value") && !out.contains("inner-secret"));
}

#[derive(Config)]
struct Account {
    user: String,
    #[config(sensitive)]
    pass: String,
}

#[derive(Config)]
struct Vault {
    accounts: Vec<Account>,
    #[config(sensitive)]
    keys: Vec<String>,
}

#[cfg(feature = "toml")]
#[test]
fn explain_masks_sensitive_values_inside_lists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.toml");
    std::fs::write(
        &path,
        "keys = [\"k-one\", \"k-two\"]\n[[accounts]]\nuser = \"bob\"\npass = \"pw123\"\n",
    )
    .unwrap();
    let out = Vault::loader()
        .file(forgeconf::ConfigFile::new(&path))
        .explain()
        .unwrap();
    assert!(out.contains(r#""value":"[{\"pass\":\"***\",\"user\":\"bob\"}]""#), "{out}");
    assert!(out.contains(r#"{"path":"keys","value":null,"redacted":true"#), "{out}");
    for secret in ["pw123", "k-one", "k-two"] {
        assert!(!out.contains(secret), "{secret} leaked in {out}");
    }
}

#[derive(Config)]
#[config(env_prefix = "WARN_")]
struct Warned {
    #[config(default = 1)]
    port: u16,
    #[config(default = "n")]
    name: String,
    #[config(env = "CUSTOM_TOKEN", default = "t")]
    token: String,
}

fn warnings(vars: &[(&str, &str)], enabled: bool) -> Vec<String> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let mut loader = Warned::loader()
        .env_vars(vars.iter().copied())
        .on_warning(move |warning| sink.lock().unwrap().push(warning.to_string()));
    if enabled {
        loader = loader.warn_unknown_env();
    }
    loader.load().unwrap();
    seen.lock().unwrap().clone()
}

#[test]
fn unknown_env_variables_are_reported_with_a_suggestion() {
    let vars = [
        ("WARN_PORT", "2"),
        ("WARN_PROT", "3"),
        ("WARN_ZZZZZZZZZZ", "4"),
        ("CUSTOM_TOKEN", "x"),
        ("OTHER_THING", "5"),
    ];
    assert_eq!(
        warnings(&vars, true),
        [
            "WARN_PROT: matches no field, did you mean `WARN_PORT`?",
            "WARN_ZZZZZZZZZZ: matches no field",
        ]
    );
}

#[test]
fn known_env_variables_do_not_warn() {
    let vars = [("WARN_PORT", "2"), ("WARN_NAME", "x"), ("CUSTOM_TOKEN", "y")];
    assert!(warnings(&vars, true).is_empty());
}

#[test]
fn unknown_env_warnings_need_opt_in() {
    assert!(warnings(&[("WARN_PROT", "3")], false).is_empty());
}

#[cfg(feature = "cli")]
mod cli {
    use forgeconf::{Config, ErrorKind};

    use super::{Small, schema};

    fn small(args: &[&str]) -> forgeconf::Loader<Small> {
        Small::loader()
            .env_vars([("SVC_NAME", "n")])
            .cli_args(["app"].into_iter().chain(args.iter().copied()))
    }

    #[test]
    fn config_schema_prints_the_schema() {
        let err = small(&["--config-schema"]).load().err().unwrap();
        assert!(err.is_help());
        assert_eq!(err.to_string(), schema::<Small>());
    }

    #[test]
    fn config_explain_prints_the_effective_values() {
        let err = small(&["--port", "9", "--config-explain"])
            .load()
            .err()
            .unwrap();
        assert!(err.is_help());
        assert_eq!(
            err.to_string(),
            concat!(
                "[\n",
                r#"{"path":"port","value":"9","source":"cli:--port"},"#,
                "\n",
                r#"{"path":"name","value":"n","source":"env:SVC_NAME"},"#,
                "\n",
                r#"{"path":"token","value":null,"redacted":true,"source":"default"}"#,
                "\n]",
            )
        );
    }

    #[test]
    fn config_check_prints_an_empty_array_for_a_good_config() {
        let err = small(&["--config-check"]).load().err().unwrap();
        assert!(err.is_help());
        assert_eq!(err.to_string(), "[]");
    }

    #[test]
    fn config_check_returns_the_errors_as_json() {
        let err = Small::loader()
            .env_vars([("UNRELATED", "1")])
            .cli_args(["app", "--config-check"])
            .load()
            .err()
            .unwrap();
        let expected =
            "[\n{\"kind\":\"missing\",\"path\":\"name\",\"message\":\"missing value\"}\n]";
        assert!(matches!(err.kind(), ErrorKind::Check(text) if text == expected), "{err}");
        assert_eq!(err.to_string(), expected);
    }

    #[test]
    fn config_check_reports_a_bad_flag_as_json() {
        let err = small(&["--bogus", "--config-check"]).load().err().unwrap();
        assert!(
            matches!(err.kind(), ErrorKind::Check(text)
                if text.contains(r#""kind":"cli""#) && text.contains("unknown flag --bogus")),
            "{err}"
        );
    }

    #[cfg(feature = "toml")]
    #[test]
    fn config_check_reports_a_syntax_error_in_a_file_as_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.toml");
        std::fs::write(&path, "name = = broken\n").unwrap();
        let err = small(&["--config-check"])
            .file(forgeconf::ConfigFile::new(&path))
            .load()
            .err()
            .unwrap();
        assert!(
            matches!(err.kind(), ErrorKind::Check(text) if text.contains(r#""kind":"syntax""#)),
            "{err}"
        );
    }

    #[test]
    fn help_lists_the_generated_flags() {
        let help = small(&["-h"]).load().err().unwrap().to_string();
        for flag in ["--config-schema", "--config-explain", "--config-check"] {
            assert!(help.contains(flag), "{flag} missing in {help}");
        }
    }
}

#[derive(Config)]
enum Auth {
    Basic {
        user: String,
        #[config(sensitive)]
        pw: String,
    },
    Anonymous,
}

#[derive(Config)]
struct Gate {
    auth: Auth,
}

#[derive(Config)]
#[config(tag = "kind")]
enum Via {
    Token {
        #[config(sensitive)]
        secret: String,
    },
}

#[derive(Config)]
struct Door {
    via: Via,
}

#[cfg(feature = "toml")]
fn explain_file<T: Config>(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, text).unwrap();
    T::loader()
        .file(forgeconf::ConfigFile::new(&path))
        .env_vars([("UNRELATED", "1")])
        .explain()
        .unwrap()
}

#[cfg(feature = "toml")]
#[test]
fn explain_masks_sensitive_values_in_externally_tagged_enums() {
    let out = explain_file::<Gate>("auth = { Basic = { user = \"bob\", pw = \"hunter2\" } }\n");
    assert!(!out.contains("hunter2"), "leaked in {out}");
    assert!(out.contains("bob") && out.contains("***"), "{out}");
}

#[cfg(feature = "toml")]
#[test]
fn explain_masks_sensitive_values_in_internally_tagged_enums() {
    let out = explain_file::<Door>("[via]\nkind = \"Token\"\nsecret = \"s3cr3t\"\n");
    assert!(!out.contains("s3cr3t"), "leaked in {out}");
}

#[derive(Config)]
struct Creds {
    #[config(default = "s3cr3t")]
    pass: String,
    #[config(default = std::env::temp_dir())]
    home: PathBuf,
}

#[derive(Config)]
struct Locker {
    #[config(sensitive)]
    creds: Creds,
    #[config(sensitive)]
    all: Vec<Creds>,
}

#[test]
fn schemas_hide_defaults_below_a_sensitive_field() {
    for text in [schema::<Locker>(), json_schema::<Locker>()] {
        assert!(!text.contains("s3cr3t"), "default leaked in {text}");
        assert!(!text.contains("temp_dir"), "default expression leaked in {text}");
    }
}

#[derive(Config)]
struct Login {
    user: String,
    #[config(insensitive, sensitive)]
    password: String,
}

#[derive(Config)]
struct Loose {
    #[config(insensitive, default = 1)]
    port: u16,
    items: Vec<Login>,
    by_name: BTreeMap<String, Login>,
}

#[cfg(feature = "toml")]
#[test]
fn explain_matches_insensitive_keys_for_sources_and_masks() {
    let out = explain_file::<Loose>(
        "PORT = 9000\n[[items]]\nuser = \"a\"\nPASSWORD = \"pw-in-list\"\n[by_name.x]\nuser = \
         \"b\"\nPASSWORD = \"pw-in-map\"\n",
    );
    assert!(out.contains(r#"{"path":"port","value":"9000","source":""#), "{out}");
    assert!(out.contains(r#"","line":1,"column":8}"#), "{out}");
    for secret in ["pw-in-list", "pw-in-map"] {
        assert!(!out.contains(secret), "{secret} leaked in {out}");
    }
}

/// Converts from a node but has no `ToNode`, so its default stays source text.
#[derive(Debug)]
struct Opaque(String);

impl Opaque {
    fn new() -> Self {
        Self("x".into())
    }
}

impl FromNode for Opaque {
    fn from_node(node: &forgeconf::ConfigNode) -> Result<Self, ConfigError> {
        String::from_node(node).map(Self)
    }

    fn shape() -> forgeconf::Shape {
        forgeconf::Shape::Scalar("string")
    }
}

#[derive(Config)]
struct Dirs {
    #[config(default = std::env::temp_dir())]
    dir: PathBuf,
    #[config(default = "x")]
    lit: String,
    #[config(default = Opaque::new())]
    opaque: Opaque,
}

#[test]
fn explain_reports_a_default_expression_as_one_not_a_value() {
    let out = Dirs::loader()
        .env_vars([("UNRELATED", "1")])
        .explain()
        .unwrap();
    let dir = if cfg!(feature = "write") {
        let shown = std::env::temp_dir();
        format!(r#"{{"path":"dir","value":"{}","source":"default"}},"#, shown.display())
    } else {
        r#"{"path":"dir","value":null,"default_expr":"std::env::temp_dir()","source":"default"},"#
            .to_owned()
    };
    assert_eq!(
        out,
        [
            "[\n",
            &dir,
            "\n",
            r#"{"path":"lit","value":"x","source":"default"},"#,
            "\n",
            r#"{"path":"opaque","value":null,"default_expr":"Opaque::new()","source":"default"}"#,
            "\n]",
        ]
        .concat()
    );
}

#[derive(Debug)]
struct Pick(String);

static PICK: forgeconf::EnumInfo = forgeconf::EnumInfo::new(
    "Pick",
    &[forgeconf::VariantInfo::new("a"), forgeconf::VariantInfo::new("b")],
);

impl FromNode for Pick {
    fn from_node(node: &forgeconf::ConfigNode) -> Result<Self, ConfigError> {
        String::from_node(node).map(Self)
    }

    fn shape() -> forgeconf::Shape {
        forgeconf::Shape::Enum(&PICK)
    }
}

impl AsRef<str> for Pick {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

fn one_of<T: AsRef<str>>(allowed: [&'static str; 2]) -> impl Fn(&T) -> Result<(), ConfigError> {
    move |value| {
        if allowed.contains(&value.as_ref()) { Ok(()) } else { Err(ConfigError::invalid("no")) }
    }
}

#[derive(Config)]
struct Picker {
    #[config(validate = one_of(["a", "b"]))]
    pick: Pick,
}

#[test]
fn a_unit_enum_with_one_of_lists_enum_once() {
    let text = json_schema::<Picker>();
    assert_eq!(text.matches("\"enum\"").count(), 1, "{text}");
}

#[derive(Config)]
struct Ranged {
    #[config(validate = validators::range(-5..=5))]
    delta: i8,
    #[config(validate = one_of(["a (b)", "x . y"]))]
    word: String,
}

#[test]
fn derived_validator_text_feeds_the_schema_exactly() {
    let text = json_schema::<Ranged>();
    assert!(text.contains(r#""delta":{"type":"integer","minimum":-5,"maximum":5}"#), "{text}");
    assert!(text.contains(r#""enum":["a (b)","x . y"]"#), "{text}");
    assert!(
        schema::<Ranged>().contains(r#""validate":["range(-5..=5)"]"#),
        "{}",
        schema::<Ranged>()
    );
}

#[derive(Config, Debug)]
struct Wrapper {
    limits: Limits,
    backend: Backend,
}

#[test]
fn a_table_of_defaults_is_not_required_in_the_schemas() {
    let text = schema::<Wrapper>();
    assert!(text.contains(r#"{"path":"limits","type":"table","required":false}"#), "{text}");
    assert!(text.contains(r#"{"path":"backend","type":"table","required":true}"#), "{text}");
    let text = json_schema::<Wrapper>();
    assert!(text.ends_with(r#""required":["backend"]}"#), "{text}");
}

#[derive(Config)]
struct Timed {
    #[config(default = Duration::from_secs(120))]
    timeout: Duration,
    #[config(default = vec![1_u8, 2])]
    ids: Vec<u8>,
    #[config(sensitive, default = Duration::from_secs(1))]
    secret: Duration,
    #[config(default = Opaque::new())]
    opaque: Opaque,
}

#[cfg(feature = "write")]
#[test]
fn a_default_expression_with_a_value_shows_as_that_value() {
    let text = schema::<Timed>();
    for needle in [
        r#"{"path":"timeout","type":"duration","required":false,"default":"120s""#,
        r#"{"path":"ids","type":"list","required":false,"default":[1, 2]"#,
        r#"{"path":"opaque","type":"string","required":false,"default_expr":"Opaque::new()""#,
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    assert!(!text.contains("Duration::from_secs(1)"), "{text}");
    let text = json_schema::<Timed>();
    for needle in [
        r#""timeout":{"type":"string","default":"120s"}"#,
        r#""ids":{"type":"array","items":{"type":"integer"},"default":[1, 2]}"#,
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    let out = Timed::loader()
        .env_vars([("UNRELATED", "1")])
        .explain()
        .unwrap();
    assert!(out.contains(r#"{"path":"timeout","value":"120s","source":"default"}"#), "{out}");
    assert!(out.contains(r#"{"path":"ids","value":"[1, 2]","source":"default"}"#), "{out}");
    assert!(
        out.contains(r#"{"path":"secret","value":null,"redacted":true,"source":"default"}"#),
        "{out}"
    );
}

#[cfg(not(feature = "write"))]
#[test]
fn a_default_expression_stays_source_text_without_write() {
    let text = schema::<Timed>();
    assert!(text.contains(r#""default_expr":"Duration::from_secs(120)""#), "{text}");
    let text = json_schema::<Timed>();
    assert!(text.contains(r#""timeout":{"type":"string"}"#), "{text}");
}

static EVALUATED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn counted() -> String {
    EVALUATED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    "k".to_owned()
}

#[derive(Config)]
struct Counted {
    #[config(sensitive, default = counted())]
    key: String,
}

#[test]
fn describing_a_sensitive_field_never_evaluates_its_default() {
    let out = Counted::loader()
        .env_vars([("UNRELATED", "1")])
        .explain()
        .unwrap();
    assert!(
        out.contains(r#"{"path":"key","value":null,"redacted":true,"source":"default"}"#),
        "{out}"
    );
    let _ = (schema::<Counted>(), json_schema::<Counted>());
    assert_eq!(EVALUATED.load(std::sync::atomic::Ordering::SeqCst), 0);
}
