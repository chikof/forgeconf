//! `Editor`, `set` and `migrate` tests.
#![cfg(all(feature = "write", any(feature = "toml", feature = "json", feature = "yaml")))]
#![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]
#![allow(dead_code, reason = "fields exist for the shape, not to be read")]

use std::path::Path;

use forgeconf::{Config, Editor, FileFormat, validators};

#[derive(Config, Debug)]
struct Server {
    host: String,
    #[config(validate = validators::range(1024..=65535))]
    port: u16,
}

#[derive(Config, Debug)]
struct App {
    name: String,
    workers: u32,
    debug: bool,
    #[config(guarded)]
    region: String,
    server: Server,
}

#[derive(Config, Debug)]
struct Db {
    #[config(renamed_from = "hostname")]
    host: String,
    port: u16,
}

#[derive(Config, Debug)]
struct Renamed {
    #[config(renamed_from = "title")]
    name: String,
    db: Db,
}

struct Fixture {
    format: FileFormat,
    text: &'static str,
    edited: &'static str,
    old_keys: &'static str,
    migrated: &'static str,
    both_keys: &'static str,
}

#[cfg(feature = "toml")]
fn toml() -> Fixture {
    Fixture {
        format: FileFormat::Toml,
        text: r#"# application settings
name    =  "demo"   # the name
workers = 4
debug   = false
region  = "eu"

[server]  # listener
host = 'localhost'
port   =   8080   # keep
"#,
        edited: r#"# application settings
name    =  "say \"hi\"\n"   # the name
workers = 16
debug   = true
region  = "eu"

[server]  # listener
host = 'localhost'
port   =   9090   # keep
"#,
        old_keys: r#"# top
title   =  "demo"  # keep

[db]
hostname = "localhost"
port = 1
"#,
        migrated: r#"# top
name   =  "demo"  # keep

[db]
host = "localhost"
port = 1
"#,
        both_keys: "title = \"a\"\nname = \"b\"\n\n[db]\nhost = \"x\"\nport = 1\n",
    }
}

#[cfg(feature = "json")]
fn json() -> Fixture {
    Fixture {
        format: FileFormat::Json,
        text: r#"{
  "name"  :   "demo",
    "workers":4 ,
  "debug"
     : false,
  "region": "eu",
  "server": {  "host": "localhost",
      "port"  : 8080 }
}
"#,
        edited: r#"{
  "name"  :   "say \"hi\"\n",
    "workers":16 ,
  "debug"
     : true,
  "region": "eu",
  "server": {  "host": "localhost",
      "port"  : 9090 }
}
"#,
        old_keys: r#"{
  "title"  : "demo",
  "db": { "hostname":"localhost", "port": 1 }
}
"#,
        migrated: r#"{
  "name"  : "demo",
  "db": { "host":"localhost", "port": 1 }
}
"#,
        both_keys: "{\"title\": \"a\", \"name\": \"b\", \"db\": {\"host\": \"x\", \"port\": 1}}",
    }
}

#[cfg(feature = "yaml")]
fn yaml() -> Fixture {
    Fixture {
        format: FileFormat::Yaml,
        text: r#"# application settings
name:    demo   # the name
workers:   4
debug:  false
region: eu
server:
    host:   localhost
    port: 8080   # keep
"#,
        edited: r#"# application settings
name:    "say \"hi\"\n"   # the name
workers:   16
debug:  true
region: eu
server:
    host:   localhost
    port: 9090   # keep
"#,
        old_keys: r#"# top
title:  demo
db:
  hostname: localhost   # keep
  port: 1
"#,
        migrated: r#"# top
name:  demo
db:
  host: localhost   # keep
  port: 1
"#,
        both_keys: "title: a\nname: b\ndb:\n  host: x\n  port: 1\n",
    }
}

fn fixtures() -> Vec<Fixture> {
    Vec::from([
        #[cfg(feature = "toml")]
        toml(),
        #[cfg(feature = "json")]
        json(),
        #[cfg(feature = "yaml")]
        yaml(),
    ])
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn set_changes_only_the_value_bytes() {
    for fixture in fixtures() {
        let editor = Editor::new();
        let label = fixture.format.label();
        let mut text = fixture.text.to_owned();
        text = editor
            .set_str::<App>(&text, fixture.format, "workers", &16_u32)
            .unwrap();
        text = editor
            .set_str::<App>(&text, fixture.format, "name", "say \"hi\"\n")
            .unwrap();
        text = editor
            .set_str::<App>(&text, fixture.format, "debug", &true)
            .unwrap();
        text = editor
            .set_str::<App>(&text, fixture.format, "server.port", &9090_u16)
            .unwrap();
        assert_eq!(text, fixture.edited, "{label}");
    }
}

#[test]
fn set_refuses_a_value_the_field_rejects() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let wrong_type = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "server.port", "abc")
            .unwrap_err();
        assert_eq!(wrong_type.path(), "server.port", "{label}: {wrong_type}");
        let out_of_range = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "server.port", &80_u16)
            .unwrap_err();
        assert_eq!(out_of_range.path(), "server.port", "{label}: {out_of_range}");
        let not_scalar = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "workers", &[1_u8])
            .unwrap_err();
        assert!(not_scalar.to_string().contains("scalar"), "{label}: {not_scalar}");
    }
}

#[test]
fn set_refuses_an_absent_table_and_a_table_value() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let absent = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "cache.size", &1_u8)
            .unwrap_err();
        assert_eq!(absent.path(), "cache", "{label}: {absent}");
        assert!(absent.to_string().contains("not in the file"), "{label}: {absent}");
        let table = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "server", &1_u8)
            .unwrap_err();
        assert_eq!(table.path(), "server", "{label}: {table}");
        assert!(table.to_string().contains("table"), "{label}: {table}");
    }
}

#[test]
fn set_refuses_a_guarded_key_unless_allowed() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let err = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "region", "us")
            .unwrap_err();
        assert_eq!(err.path(), "region", "{label}: {err}");
        assert!(err.to_string().contains("explicit opt-in"), "{label}: {err}");
        let text = Editor::new()
            .allow_guarded()
            .set_str::<App>(fixture.text, fixture.format, "region", "us")
            .unwrap();
        let us = if label == "yaml" { "\"us\"" } else { "us" };
        assert_eq!(text, fixture.text.replacen("eu", us, 1), "{label}");
    }
}

#[cfg(feature = "toml")]
#[test]
fn set_on_a_file_rewrites_it_and_leaves_no_temporary() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, toml().text).unwrap();
    Editor::new().set::<App>(&path, "workers", &16_u32).unwrap();
    forgeconf::set::<App>(&path, "debug", &true).unwrap();
    let expected = toml()
        .text
        .replace("workers = 4", "workers = 16")
        .replace("debug   = false", "debug   = true");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn a_refused_set_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, toml().text).unwrap();
    assert!(
        Editor::new()
            .set::<App>(&path, "server.port", &80_u16)
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), toml().text);
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn set_reports_a_file_it_cannot_read_as_an_io_error() {
    use forgeconf::ErrorKind;
    let dir = tempfile::tempdir().unwrap();
    let unreadable = dir.path().join("dir.toml");
    std::fs::create_dir(&unreadable).unwrap();
    let err = forgeconf::set::<App>(&unreadable, "workers", &1_u32).unwrap_err();
    assert!(matches!(err.kind(), ErrorKind::Io { .. }), "{err}");
}

#[cfg(feature = "toml")]
#[test]
fn set_handles_strings_and_dates_the_scanner_must_skip() {
    #[derive(Config, Debug)]
    struct Odd {
        a: String,
        b: String,
        c: String,
        d: String,
        e: String,
    }
    let text = "a = '''\nraw # text\n'''\nb = \"\"\"\nmulti\\\nline\"\"\" # c\nc = 'lit'\nd = \
                1979-05-27 07:32:00 # d\ne = [1,\n  2]\n";
    let out = Editor::new()
        .set_str::<Odd>(text, FileFormat::Toml, "a", "x")
        .unwrap();
    let out = Editor::new()
        .set_str::<Odd>(&out, FileFormat::Toml, "b", "y")
        .unwrap();
    let out = Editor::new()
        .set_str::<Odd>(&out, FileFormat::Toml, "c", "z")
        .unwrap();
    let out = Editor::new()
        .set_str::<Odd>(&out, FileFormat::Toml, "d", "2000-01-01")
        .unwrap();
    assert_eq!(out, "a = \"x\"\nb = \"y\" # c\nc = \"z\"\nd = \"2000-01-01\" # d\ne = [1,\n  2]\n");
}

#[test]
fn migrate_renames_old_keys() {
    let pairs = vec![
        ("title".to_owned(), "name".to_owned()),
        ("db.hostname".to_owned(), "db.host".to_owned()),
    ];
    for fixture in fixtures() {
        let label = fixture.format.label();
        let (text, found) = Editor::new()
            .migrate_str::<Renamed>(fixture.old_keys, fixture.format)
            .unwrap();
        assert_eq!(text, fixture.migrated, "{label}");
        assert_eq!(found, pairs, "{label}");
    }
}

#[test]
fn migrate_with_nothing_to_do_returns_the_text_unchanged() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let (text, found) = Editor::new()
            .migrate_str::<Renamed>(fixture.migrated, fixture.format)
            .unwrap();
        assert_eq!(text, fixture.migrated, "{label}");
        assert!(found.is_empty(), "{label}");
    }
}

#[test]
fn migrate_refuses_when_both_keys_are_present() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let err = Editor::new()
            .migrate_str::<Renamed>(fixture.both_keys, fixture.format)
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("`title`") && message.contains("`name`"), "{label}: {message}");
        assert_eq!(err.path(), "name", "{label}: {message}");
    }
}

#[cfg(feature = "toml")]
#[test]
fn migrate_on_a_file_rewrites_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, toml().old_keys).unwrap();
    let pairs = forgeconf::migrate::<Renamed>(&path).unwrap();
    assert_eq!(pairs.len(), 2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), toml().migrated);
    assert!(Editor::new().migrate::<Renamed>(&path).unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), toml().migrated);
    assert_eq!(names(dir.path()), ["app.toml"]);
}

#[cfg(feature = "toml")]
#[test]
fn migrate_renames_a_table_in_every_header() {
    #[derive(Config, Debug)]
    struct Tls {
        cert: String,
    }
    #[derive(Config, Debug)]
    struct Listener {
        host: String,
        tls: Tls,
    }
    #[derive(Config, Debug)]
    struct Gateway {
        #[config(renamed_from = "srv")]
        server: Listener,
    }
    let text = "[srv]\nhost = \"a\"\n\n[srv.tls]\ncert = \"c\"\n";
    let (out, pairs) = Editor::new()
        .migrate_str::<Gateway>(text, FileFormat::Toml)
        .unwrap();
    assert_eq!(out, "[server]\nhost = \"a\"\n\n[server.tls]\ncert = \"c\"\n");
    assert_eq!(pairs, [("srv".to_owned(), "server".to_owned())]);
}

#[derive(Config, Debug)]
enum Mode {
    Remote {
        #[config(guarded)]
        url: String,
    },
    Local {
        path: String,
    },
}

#[derive(Config, Debug)]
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

#[derive(Config, Debug)]
struct Deploy {
    mode: Mode,
    via: Via,
}

#[cfg(feature = "toml")]
#[test]
fn guarded_fields_inside_enum_variants_are_guarded() {
    let text = "[mode.Remote]\nurl = \"a\"\n\n[via]\nt = \"Remote\"\nurl = \"b\"\n";
    for key in ["mode.Remote.url", "via.url"] {
        let err = Editor::new()
            .set_str::<Deploy>(text, FileFormat::Toml, key, "z")
            .unwrap_err();
        assert_eq!(err.path(), key, "{err}");
        assert!(err.to_string().contains("explicit opt-in"), "{err}");
        let edited = Editor::new()
            .allow_guarded()
            .set_str::<Deploy>(text, FileFormat::Toml, key, "z")
            .unwrap();
        assert!(edited.contains("url = \"z\""), "{edited}");
    }
    let untagged = "[mode.Remote]\nurl = \"a\"\n\n[via]\nurl = \"b\"\n";
    let err = Editor::new()
        .set_str::<Deploy>(untagged, FileFormat::Toml, "via.url", "z")
        .unwrap_err();
    assert!(err.to_string().contains("explicit opt-in"), "{err}");

    let local = "[mode.Local]\npath = \"a\"\n\n[via]\nt = \"Local\"\npath = \"b\"\n";
    for key in ["mode.Local.path", "via.path"] {
        Editor::new()
            .set_str::<Deploy>(local, FileFormat::Toml, key, "z")
            .unwrap();
    }
}

#[derive(Config, Debug)]
struct Loose {
    #[config(guarded, insensitive)]
    token: String,
    #[config(insensitive, validate = validators::range(1..=5))]
    level: u8,
}

#[cfg(feature = "toml")]
#[test]
fn insensitive_keys_keep_the_guard_and_the_value_check() {
    let text = "TOKEN = \"a\"\nLEVEL = 3\n";
    let err = Editor::new()
        .set_str::<Loose>(text, FileFormat::Toml, "TOKEN", "b")
        .unwrap_err();
    assert!(err.to_string().contains("explicit opt-in"), "{err}");
    let edited = Editor::new()
        .allow_guarded()
        .set_str::<Loose>(text, FileFormat::Toml, "TOKEN", "b")
        .unwrap();
    assert_eq!(edited, "TOKEN = \"b\"\nLEVEL = 3\n");

    let err = Editor::new()
        .set_str::<Loose>(text, FileFormat::Toml, "LEVEL", &9_u8)
        .unwrap_err();
    assert_eq!(err.path(), "level", "{err}");
    let ok = Editor::new()
        .set_str::<Loose>(text, FileFormat::Toml, "LEVEL", &4_u8)
        .unwrap();
    assert_eq!(ok, "TOKEN = \"a\"\nLEVEL = 4\n");
}

#[derive(Config, Debug)]
struct Dual {
    #[config(alias = "al", renamed_from = "old")]
    port: u16,
}

#[derive(Config, Debug)]
struct Twice {
    #[config(renamed_from = "old", renamed_from = "older")]
    port: u16,
}

#[cfg(feature = "toml")]
#[test]
fn migrate_refuses_when_another_accepted_key_is_present() {
    let err = Editor::new()
        .migrate_str::<Dual>("al = 1\nold = 2\n", FileFormat::Toml)
        .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("`old`") && message.contains("`al`"), "{message}");
    assert_eq!(err.path(), "port", "{message}");

    let err = Editor::new()
        .migrate_str::<Twice>("older = 1\nold = 2\n", FileFormat::Toml)
        .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("`old`") && message.contains("`older`"), "{message}");

    let (text, pairs) = Editor::new()
        .migrate_str::<Dual>("old = 2\n", FileFormat::Toml)
        .unwrap();
    assert_eq!((text.as_str(), pairs.len()), ("port = 2\n", 1));
}

#[derive(Config, Debug)]
struct Bom {
    a: u32,
    #[config(renamed_from = "b")]
    c: u32,
}

#[test]
fn a_byte_order_mark_does_not_shift_first_line_edits() {
    let bom = "\u{feff}";
    let cases = [
        #[cfg(feature = "toml")]
        (FileFormat::Toml, "a = 1\n", "a = 2\n", "b = 1\n", "c = 1\n"),
        #[cfg(feature = "json")]
        (FileFormat::Json, "{\"a\": 1}\n", "{\"a\": 2}\n", "{\"b\": 1}\n", "{\"c\": 1}\n"),
        #[cfg(feature = "yaml")]
        (FileFormat::Yaml, "a: 1\n", "a: 2\n", "b: 1\n", "c: 1\n"),
    ];
    for (format, set_text, set_expected, old_text, new_text) in cases {
        let label = format.label();
        let set = Editor::new()
            .set_str::<Bom>(&format!("{bom}{set_text}"), format, "a", &2_u32)
            .unwrap_or_else(|err| panic!("{label}: {err}"));
        assert_eq!(set, format!("{bom}{set_expected}"), "{label}");
        let (migrated, _) = Editor::new()
            .migrate_str::<Bom>(&format!("{bom}{old_text}"), format)
            .unwrap_or_else(|err| panic!("{label}: {err}"));
        assert_eq!(migrated, format!("{bom}{new_text}"), "{label}");
    }
}

#[cfg(all(unix, feature = "toml"))]
#[test]
fn set_and_migrate_through_a_symlink_keep_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.toml");
    std::fs::write(&target, "name = \"n\"\nworkers = 4\n").unwrap();
    let link = dir.path().join("link.toml");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    Editor::new().set::<App>(&link, "workers", &16_u32).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "name = \"n\"\nworkers = 16\n");

    std::fs::write(&target, "title = \"n\"\n").unwrap();
    Editor::new().migrate::<Renamed>(&link).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "name = \"n\"\n");
}

#[cfg(feature = "toml")]
#[test]
fn refusals_on_a_file_name_the_file_and_the_guard_reads_plainly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    let shown = path.display().to_string();

    std::fs::write(&path, toml().text).unwrap();
    let err = Editor::new().set::<App>(&path, "region", "us").unwrap_err();
    assert_eq!(
        err.to_string(),
        format!("region: guarded key would change; it needs an explicit opt-in ({shown}:5:11)")
    );

    let err = Editor::new()
        .set::<App>(&path, "server", &1_u8)
        .unwrap_err();
    assert!(err.to_string().contains(&shown) && !err.to_string().contains("<string>"), "{err}");

    let both = "title = \"a\"\nname = \"b\"\n\n[db]\nhost = \"x\"\nport = 1\n";
    std::fs::write(&path, both).unwrap();
    let err = Editor::new().migrate::<Renamed>(&path).unwrap_err();
    assert!(err.to_string().contains(&shown), "{err}");
    assert!(!err.to_string().contains("<string>"), "{err}");

    let err = Editor::new()
        .migrate_str::<Renamed>(both, FileFormat::Toml)
        .unwrap_err();
    assert!(err.to_string().contains("<string>"), "{err}");
}

/// Turn limit and the rest.
#[derive(Config, Debug)]
struct Agent {
    /// Turn limit.
    #[config(default = 20)]
    max_turns: u32,
    /// Model name.
    #[config(default = "base")]
    model: String,
    #[config(default = false)]
    verbose: bool,
    limits: Limits,
    tls: Option<Limits>,
}

#[derive(Config, Debug)]
struct Limits {
    /// Pool name.
    name: String,
    #[config(default = 5)]
    retries: u8,
}

#[cfg(feature = "toml")]
const AGENT_TOML: &str = "\
#:schema agent.schema.json

# Turn limit and the rest.

# Turn limit.
#max_turns = 20

# Model name.
#model = \"base\"

#verbose = false

[limits]
# Pool name.
# Required.
#name = <string>

#retries = 5

#[tls]
# Pool name.
# Required.
#name = <string>

#retries = 5
";

#[cfg(feature = "yaml")]
const AGENT_YAML: &str = "\
# yaml-language-server: $schema=agent.schema.json

# Turn limit and the rest.

# Turn limit.
#max_turns: 20

# Model name.
#model: \"base\"

#verbose: false

#limits:
  # Pool name.
  # Required.
#  name: <string>

#  retries: 5

#tls:
  # Pool name.
  # Required.
#  name: <string>

#  retries: 5
";

#[cfg(feature = "toml")]
#[test]
fn set_enables_a_commented_template_line_in_toml() {
    let editor = Editor::new();
    let text = editor
        .set_str::<Agent>(AGENT_TOML, FileFormat::Toml, "max_turns", &30_u32)
        .unwrap();
    let expected = AGENT_TOML.replace("#max_turns = 20", "max_turns = 30");
    assert_eq!(text, expected);
    assert!(text.contains("# Turn limit.\nmax_turns = 30\n"));

    let text = editor
        .set_str::<Agent>(&text, FileFormat::Toml, "model", "big \"one\"")
        .unwrap();
    let expected = expected.replace("#model = \"base\"", "model = \"big \\\"one\\\"\"");
    assert_eq!(text, expected);

    let nested = editor
        .set_str::<Agent>(&text, FileFormat::Toml, "limits.name", "pool")
        .unwrap();
    let expected = expected.replace(
        "#name = <string>\n\n#retries = 5\n\n#[tls]",
        "name = \"pool\"\n\n#retries = 5\n\n#[tls]",
    );
    assert_eq!(nested, expected);
    let nested = editor
        .set_str::<Agent>(&nested, FileFormat::Toml, "limits.retries", &9_u8)
        .unwrap();
    assert_eq!(nested, expected.replace("#retries = 5\n\n#[tls]", "retries = 9\n\n#[tls]"));
}

#[cfg(feature = "yaml")]
#[test]
fn set_enables_a_commented_template_line_in_yaml() {
    let editor = Editor::new();
    let text = editor
        .set_str::<Agent>(AGENT_YAML, FileFormat::Yaml, "max_turns", &30_u32)
        .unwrap();
    let expected = AGENT_YAML.replace("#max_turns: 20", "max_turns: 30");
    assert_eq!(text, expected);
    assert!(text.contains("# Turn limit.\nmax_turns: 30\n"));

    let text = editor
        .set_str::<Agent>(&text, FileFormat::Yaml, "verbose", &true)
        .unwrap();
    assert_eq!(text, expected.replace("#verbose: false", "verbose: true"));

    let live = "limits:\n  name: a\n  # Pool name.\n#  retries: 5\n";
    let text = editor
        .set_str::<Agent>(live, FileFormat::Yaml, "limits.retries", &9_u8)
        .unwrap();
    assert_eq!(text, "limits:\n  name: a\n  # Pool name.\n  retries: 9\n");
}

struct Absent {
    format: FileFormat,
    text: &'static str,
    with_b: &'static str,
    with_z: &'static str,
}

#[derive(Config, Debug)]
struct Nest {
    #[config(default = 1)]
    x: u8,
    #[config(default = 2)]
    z: u8,
}

#[derive(Config, Debug)]
struct Flat {
    #[config(default = 1)]
    a: u8,
    #[config(default = 2)]
    b: u8,
    nest: Nest,
    opt: Option<Nest>,
}

fn absent() -> Vec<Absent> {
    Vec::from([
        #[cfg(feature = "toml")]
        Absent {
            format: FileFormat::Toml,
            text: "a = 1  # keep\n\n[nest]\nx = 1\n\n# trailing\n",
            with_b: "a = 1  # keep\nb = 7\n\n[nest]\nx = 1\n\n# trailing\n",
            with_z: "a = 1  # keep\n\n[nest]\nx = 1\nz = 3\n\n# trailing\n",
        },
        #[cfg(feature = "yaml")]
        Absent {
            format: FileFormat::Yaml,
            text: "a: 1  # keep\nnest:\n  x: 1\n\n# trailing\n",
            with_b: "a: 1  # keep\nnest:\n  x: 1\nb: 7\n\n# trailing\n",
            with_z: "a: 1  # keep\nnest:\n  x: 1\n  z: 3\n\n# trailing\n",
        },
        #[cfg(feature = "json")]
        Absent {
            format: FileFormat::Json,
            text: "{\n  \"a\": 1,\n  \"nest\": {\n    \"x\": 1\n  }\n}\n",
            with_b: "{\n  \"a\": 1,\n  \"nest\": {\n    \"x\": 1\n  },\n  \"b\": 7\n}\n",
            with_z: "{\n  \"a\": 1,\n  \"nest\": {\n    \"x\": 1,\n    \"z\": 3\n  }\n}\n",
        },
    ])
}

#[test]
fn set_appends_an_absent_key_to_its_table() {
    for fixture in absent() {
        let label = fixture.format.label();
        let root = Editor::new()
            .set_str::<Flat>(fixture.text, fixture.format, "b", &7_u8)
            .unwrap();
        assert_eq!(root, fixture.with_b, "{label}");
        let nested = Editor::new()
            .set_str::<Flat>(fixture.text, fixture.format, "nest.z", &3_u8)
            .unwrap();
        assert_eq!(nested, fixture.with_z, "{label}");
    }
}

#[cfg(feature = "json")]
#[test]
fn set_adds_to_an_empty_and_to_a_compact_json_object() {
    let empty = "{\n  \"a\": 1,\n  \"nest\": {}\n}\n";
    let text = Editor::new()
        .set_str::<Flat>(empty, FileFormat::Json, "nest.x", &4_u8)
        .unwrap();
    assert_eq!(text, "{\n  \"a\": 1,\n  \"nest\": {\n    \"x\": 4\n  }\n}\n");
    let compact = "{\"a\":1,\"nest\":{\"x\":1}}";
    let text = Editor::new()
        .set_str::<Flat>(compact, FileFormat::Json, "b", &7_u8)
        .unwrap();
    assert_eq!(text, "{\"a\":1,\"nest\":{\"x\":1},\"b\":7}");
    let text = Editor::new()
        .set_str::<Flat>("{}", FileFormat::Json, "a", &7_u8)
        .unwrap();
    assert_eq!(text, "{\n  \"a\": 7\n}");
}

#[test]
fn set_names_a_missing_or_commented_out_parent_table() {
    for fixture in absent() {
        let label = fixture.format.label();
        let err = Editor::new()
            .set_str::<Flat>(fixture.text, fixture.format, "opt.x", &4_u8)
            .unwrap_err();
        assert_eq!(err.path(), "opt", "{label}: {err}");
        assert!(err.to_string().contains("not in the file"), "{label}: {err}");
    }
    #[cfg(feature = "toml")]
    {
        let err = Editor::new()
            .set_str::<Agent>(AGENT_TOML, FileFormat::Toml, "tls.retries", &4_u8)
            .unwrap_err();
        assert_eq!(err.path(), "tls", "{err}");
    }
    #[cfg(feature = "yaml")]
    {
        let err = Editor::new()
            .set_str::<Agent>(AGENT_YAML, FileFormat::Yaml, "limits.retries", &4_u8)
            .unwrap_err();
        assert_eq!(err.path(), "limits", "{err}");
    }
}

#[test]
fn set_still_refuses_a_guarded_key_that_is_absent() {
    #[derive(Config, Debug)]
    struct Locked {
        #[config(guarded, default = "eu")]
        region: String,
    }
    for fixture in absent() {
        let label = fixture.format.label();
        let text = match fixture.format {
            #[cfg(feature = "toml")]
            FileFormat::Toml => "#region = \"eu\"\n",
            #[cfg(feature = "yaml")]
            FileFormat::Yaml => "#region: \"eu\"\n",
            #[cfg(feature = "json")]
            FileFormat::Json => "{}",
            _ => continue,
        };
        let err = Editor::new()
            .set_str::<Locked>(text, fixture.format, "region", "us")
            .unwrap_err();
        assert!(err.to_string().contains("explicit opt-in"), "{label}: {err}");
        let ok = Editor::new()
            .allow_guarded()
            .set_str::<Locked>(text, fixture.format, "region", "us")
            .unwrap();
        assert!(ok.contains("region"), "{label}: {ok}");
    }
}

#[cfg(feature = "toml")]
#[test]
fn set_adds_to_toml_without_being_fooled_by_strings_and_line_endings() {
    #[derive(Config, Debug)]
    struct Note {
        #[config(default)]
        a: String,
        #[config(default = 2)]
        b: u8,
        nest: Nest,
    }
    let text = "a = \"\"\"\n#b = 9\n[nest]\n\"\"\"\n\n[nest]\nx = 1\n";
    let edited = Editor::new()
        .set_str::<Note>(text, FileFormat::Toml, "b", &7_u8)
        .unwrap();
    assert_eq!(edited, "a = \"\"\"\n#b = 9\n[nest]\n\"\"\"\nb = 7\n\n[nest]\nx = 1\n");

    let bare = Editor::new()
        .set_str::<Note>("a = \"x\"", FileFormat::Toml, "b", &7_u8)
        .unwrap();
    assert_eq!(bare, "a = \"x\"\nb = 7\n");

    let crlf = "a = \"x\"\r\n\r\n[nest]\r\nx = 1\r\n";
    let edited = Editor::new()
        .set_str::<Note>(crlf, FileFormat::Toml, "nest.z", &7_u8)
        .unwrap();
    assert_eq!(edited, "a = \"x\"\r\n\r\n[nest]\r\nx = 1\r\nz = 7\r\n");

    let only_comments = "# settings\n\n# a nest\n[nest]\nx = 1\n";
    let edited = Editor::new()
        .set_str::<Note>(only_comments, FileFormat::Toml, "b", &7_u8)
        .unwrap();
    assert_eq!(edited, "# settings\n\nb = 7\n\n# a nest\n[nest]\nx = 1\n");

    let empty = Editor::new()
        .set_str::<Note>("", FileFormat::Toml, "b", &7_u8)
        .unwrap();
    assert_eq!(empty, "b = 7\n");
}

#[cfg(feature = "yaml")]
#[test]
fn set_adds_to_yaml_files_that_are_empty_or_all_comments() {
    #[derive(Config, Debug)]
    struct Two {
        #[config(default = 1)]
        a: u8,
        #[config(default = 2)]
        b: u8,
    }
    let editor = Editor::new();
    assert_eq!(
        editor
            .set_str::<Two>("", FileFormat::Yaml, "b", &7_u8)
            .unwrap(),
        "b: 7\n"
    );
    assert_eq!(
        editor
            .set_str::<Two>("# only a note", FileFormat::Yaml, "b", &7_u8)
            .unwrap(),
        "# only a note\nb: 7\n"
    );
    assert_eq!(
        editor
            .set_str::<Two>("a: 1", FileFormat::Yaml, "b", "x")
            .unwrap_err()
            .path(),
        "b"
    );
}

#[derive(Config, Debug)]
struct Wire {
    #[config(default = 80, alias = "old_port")]
    port: u16,
    #[config(default = "h", renamed_from = "old_host")]
    host: String,
}

#[derive(Config, Debug)]
struct Wrap {
    #[config(default = 1)]
    id: u8,
    server: Wire,
}

#[derive(Config, Debug)]
struct Case {
    #[config(insensitive, default = 1)]
    port: u8,
}

#[derive(Config, Debug)]
struct Tail {
    #[config(default = 5)]
    retries: u8,
    #[config(default = 1)]
    depth: u8,
    tls: Option<Limits>,
}

#[derive(Config, Debug)]
struct Wild {
    #[config(default = 1)]
    a: u8,
    #[config(flatten)]
    rest: std::collections::HashMap<String, u8>,
}

#[derive(Config, Debug)]
struct Bags {
    #[config(default)]
    tags: std::collections::HashMap<String, u8>,
    meta: Option<forgeconf::ConfigNode>,
}

#[test]
fn set_refuses_a_key_no_field_accepts_and_hints_like_the_loader() {
    for fixture in absent() {
        let label = fixture.format.label();
        let err = Editor::new()
            .set_str::<Flat>(fixture.text, fixture.format, "nest.xx", &4_u8)
            .unwrap_err();
        assert_eq!(err.path(), "nest.xx", "{label}: {err}");
        assert!(err.to_string().contains("unknown key, did you mean \"x\"?"), "{label}: {err}");
        let err = Editor::new()
            .set_str::<Flat>(fixture.text, fixture.format, "far_away", &4_u8)
            .unwrap_err();
        assert!(err.to_string().contains("unknown key"), "{label}: {err}");
        assert!(!err.to_string().contains("did you mean"), "{label}: {err}");
    }
}

#[cfg(feature = "toml")]
#[test]
fn set_hints_at_the_declared_key_for_a_typo_in_a_table() {
    let err = Editor::new()
        .set_str::<Wrap>("[server]\nport = 1\n", FileFormat::Toml, "server.prot", &1_u8)
        .unwrap_err();
    assert!(err.to_string().contains("did you mean \"port\""), "{err}");
}

#[cfg(feature = "toml")]
#[test]
fn set_still_adds_any_key_to_a_map_an_any_value_or_a_flattened_map() {
    let edit = |text, key| Editor::new().set_str::<Bags>(text, FileFormat::Toml, key, &2_u8);
    assert_eq!(edit("[tags]\nx = 1\n", "tags.y").unwrap(), "[tags]\nx = 1\ny = 2\n");
    assert_eq!(edit("[meta]\nx = 1\n", "meta.y").unwrap(), "[meta]\nx = 1\ny = 2\n");
    let wild = Editor::new().set_str::<Wild>("a = 1\n", FileFormat::Toml, "b", &2_u8);
    assert_eq!(wild.unwrap(), "a = 1\nb = 2\n");
}

#[test]
fn set_refuses_an_empty_key_segment() {
    for fixture in absent() {
        let label = fixture.format.label();
        for key in ["", "nest.", "a..b", ".a"] {
            let err = Editor::new()
                .set_str::<Flat>(fixture.text, fixture.format, key, "x")
                .unwrap_err();
            assert!(err.to_string().contains("empty segment"), "{label} {key:?}: {err}");
        }
    }
}

#[test]
fn set_replaces_an_accepted_spelling_that_is_already_in_the_table() {
    let cases = Vec::from([
        #[cfg(feature = "toml")]
        (
            FileFormat::Toml,
            "[server]\nport = 80\nold_host = \"x\"\n",
            "[server]\nport = 9\nold_host = \"x\"\n",
        ),
        #[cfg(feature = "toml")]
        (FileFormat::Toml, "[server]\nold_port = 80\n", "[server]\nold_port = 9\n"),
        #[cfg(feature = "yaml")]
        (FileFormat::Yaml, "server:\n  old_port: 80\n", "server:\n  old_port: 9\n"),
        #[cfg(feature = "json")]
        (FileFormat::Json, "{\"server\": {\"old_port\": 80}}", "{\"server\": {\"old_port\": 9}}"),
    ]);
    for (format, text, expected) in cases {
        let out = Editor::new()
            .set_str::<Wrap>(text, format, "server.port", &9_u16)
            .unwrap();
        assert_eq!(out, expected, "{}", format.label());
        let loaded = forgeconf::from_str::<Wrap>(&out, format).unwrap();
        assert_eq!(loaded.server.port, 9, "{}", format.label());
    }
}

#[cfg(feature = "toml")]
#[test]
fn set_replaces_a_renamed_from_key_in_place() {
    let out = Editor::new()
        .set_str::<Wrap>("[server]\nold_host = \"x\"\n", FileFormat::Toml, "server.host", "y")
        .unwrap();
    assert_eq!(out, "[server]\nold_host = \"y\"\n");
}

#[cfg(feature = "toml")]
#[test]
fn set_replaces_a_key_that_differs_only_in_case_for_an_insensitive_field() {
    let out = Editor::new()
        .set_str::<Case>("PORT = 1\n", FileFormat::Toml, "port", &2_u8)
        .unwrap();
    assert_eq!(out, "PORT = 2\n");
    assert_eq!(
        forgeconf::from_str::<Case>(&out, FileFormat::Toml)
            .unwrap()
            .port,
        2
    );
}

#[cfg(feature = "toml")]
#[test]
fn set_does_not_cross_a_commented_out_toml_table() {
    let editor = Editor::new();
    let out = editor
        .set_str::<Tail>("#[tls]\n#retries = 5\n", FileFormat::Toml, "retries", &7_u8)
        .unwrap();
    assert_eq!(out, "retries = 7\n\n#[tls]\n#retries = 5\n");

    let out = editor
        .set_str::<Tail>(
            "retries = 1\n\n# the tls table\n#[tls]\n#depth = 2\n",
            FileFormat::Toml,
            "depth",
            &7_u8,
        )
        .unwrap();
    assert_eq!(out, "retries = 1\ndepth = 7\n\n# the tls table\n#[tls]\n#depth = 2\n");

    let text = "[limits]\nname = \"a\"\n\n#[tls]\n#name = <string>\n#retries = 5\n";
    let out = editor
        .set_str::<Agent>(text, FileFormat::Toml, "limits.retries", &7_u8)
        .unwrap();
    assert_eq!(
        out,
        "[limits]\nname = \"a\"\nretries = 7\n\n#[tls]\n#name = <string>\n#retries = 5\n"
    );

    let out = editor
        .set_str::<Agent>("[limits]\nname = \"a\"\n", FileFormat::Toml, "limits.retries", &7_u8)
        .unwrap();
    assert_eq!(out, "[limits]\nname = \"a\"\nretries = 7\n");
}

#[cfg(feature = "yaml")]
#[test]
fn set_does_not_cross_a_commented_out_yaml_table() {
    let editor = Editor::new();
    let out = editor
        .set_str::<Tail>(
            "#tls:\n#  name: <string>\n#  retries: 5\n",
            FileFormat::Yaml,
            "retries",
            &7_u8,
        )
        .unwrap();
    assert_eq!(out, "retries: 7\n\n#tls:\n#  name: <string>\n#  retries: 5\n");

    let text = "limits:\n  name: a\n\n#tls:\n#  name: <string>\n#  retries: 5\n";
    let out = editor
        .set_str::<Agent>(text, FileFormat::Yaml, "limits.retries", &7_u8)
        .unwrap();
    assert_eq!(
        out,
        "limits:\n  name: a\n  retries: 7\n\n#tls:\n#  name: <string>\n#  retries: 5\n"
    );
}

#[test]
fn set_leaves_a_prose_comment_alone_and_adds_the_key() {
    let cases: Vec<(FileFormat, &str, &str)> = Vec::from([
        #[cfg(feature = "toml")]
        (
            FileFormat::Toml,
            "[server]\nhost = \"h\"\n#port = old value, see docs\n",
            "[server]\nhost = \"h\"\nport = 8080\n#port = old value, see docs\n",
        ),
        #[cfg(feature = "yaml")]
        (
            FileFormat::Yaml,
            "server:\n  host: h\n#  port: \"unterminated\n",
            "server:\n  host: h\n  port: 8080\n#  port: \"unterminated\n",
        ),
    ]);
    for (format, text, expected) in cases {
        let out = Editor::new()
            .set_str::<Wrap>(text, format, "server.port", &8080_u16)
            .unwrap();
        assert_eq!(out, expected, "{}", format.label());
    }
}

#[cfg(feature = "toml")]
#[test]
fn set_keeps_a_first_line_comment_block_first() {
    let editor = Editor::new();
    let out = editor
        .set_str::<Wrap>("#:schema x\n[server]\nhost = \"h\"\n", FileFormat::Toml, "id", &7_u8)
        .unwrap();
    assert_eq!(out, "#:schema x\nid = 7\n\n[server]\nhost = \"h\"\n");
    let out = editor
        .set_str::<Wrap>("# My app\n[server]\n", FileFormat::Toml, "id", &7_u8)
        .unwrap();
    assert_eq!(out, "# My app\nid = 7\n\n[server]\n");
}

#[test]
fn a_program_can_ask_which_fields_are_guarded() {
    use forgeconf::{FromNode, Shape};
    let Shape::Struct(info) = App::shape() else { panic!("App is a struct") };
    let guarded: Vec<&str> = info
        .fields()
        .iter()
        .filter(|field| field.is_guarded())
        .map(|field| field.key())
        .collect();
    assert_eq!(guarded, ["region"]);
}

#[derive(Config, Debug)]
struct Fresh {
    #[config(default = 1, validate = validators::range(1..=5))]
    level: u8,
}

fn created(name: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    forgeconf::set::<Fresh>(&path, "level", &3_u8).unwrap();
    let missing_dir = dir.path().join("absent").join(name);
    let err = forgeconf::set::<Fresh>(&missing_dir, "level", &3_u8).unwrap_err();
    assert!(matches!(err.kind(), forgeconf::ErrorKind::Write { .. }), "{err}");
    std::fs::read_to_string(&path).unwrap()
}

#[cfg(feature = "toml")]
#[test]
fn set_creates_a_toml_file_that_does_not_exist() {
    assert_eq!(created("fresh.toml"), "level = 3\n");
}

#[cfg(feature = "yaml")]
#[test]
fn set_creates_a_yaml_file_that_does_not_exist() {
    assert_eq!(created("fresh.yaml"), "level: 3\n");
}

#[cfg(feature = "json")]
#[test]
fn set_creates_a_json_file_that_does_not_exist() {
    assert_eq!(created("fresh.json"), "{\n  \"level\": 3\n}\n");
}

#[cfg(feature = "toml")]
#[test]
fn an_error_about_a_key_that_is_not_in_the_file_gives_no_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.toml");
    std::fs::write(&path, "# Level.\n#level = 1\n").unwrap();
    // The refused line exists only in the edited text, never on disk.
    let err = forgeconf::set::<Fresh>(&path, "level", &9_u8).unwrap_err();
    assert_eq!(err.to_string(), "level: must be between 1 and 5");
    let err = forgeconf::set::<Fresh>(&path, "bogus", &9_u8).unwrap_err();
    assert_eq!(err.to_string(), "bogus: unknown key");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Level.\n#level = 1\n");

    // A key that is in the file keeps its position.
    std::fs::write(&path, "level = 1\n").unwrap();
    let err = forgeconf::set::<Fresh>(&path, "level", &9_u8).unwrap_err();
    assert_eq!(err.to_string(), format!("level: must be between 1 and 5 ({}:1:9)", path.display()));
}
