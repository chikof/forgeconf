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
fn set_refuses_an_absent_key_and_a_table() {
    for fixture in fixtures() {
        let label = fixture.format.label();
        let absent = Editor::new()
            .set_str::<App>(fixture.text, fixture.format, "server.timeout", &1_u8)
            .unwrap_err();
        assert_eq!(absent.path(), "server.timeout", "{label}: {absent}");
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
        assert!(err.to_string().contains("allow_guarded"), "{label}: {err}");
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
fn set_reports_a_missing_file_as_an_io_error() {
    use forgeconf::ErrorKind;
    let dir = tempfile::tempdir().unwrap();
    let err = forgeconf::set::<App>(dir.path().join("none.toml"), "workers", &1_u32).unwrap_err();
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
        assert!(err.to_string().contains("allow_guarded"), "{err}");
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
    assert!(err.to_string().contains("allow_guarded"), "{err}");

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
    assert!(err.to_string().contains("allow_guarded"), "{err}");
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
