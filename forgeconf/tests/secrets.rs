//! Secret references in sensitive fields.
#![cfg(feature = "secrets")]
#![allow(clippy::unwrap_used, reason = "tests fail loudly")]

use std::fs;

use forgeconf::{Config, ConfigError};

#[derive(Config)]
#[config(env_prefix = "APP_")]
struct App {
    #[config(sensitive, default = "none")]
    token: String,
    #[config(default = "none")]
    plain: String,
    #[config(sensitive, default)]
    keys: Vec<String>,
    #[config(default = Db { password: String::new() })]
    db: Db,
}

#[derive(Config)]
struct Db {
    #[config(sensitive, default = "x")]
    password: String,
}

fn load(vars: &[(&str, &str)]) -> Result<App, ConfigError> {
    App::loader()
        .env_vars(vars.iter().copied())
        .secret_refs()
        .load()
}

#[test]
fn env_reference_resolves_for_a_sensitive_field() {
    let cfg = load(&[("APP_TOKEN", "env:REAL"), ("REAL", "s3cret")]).unwrap();
    assert_eq!(cfg.token, "s3cret");
}

#[test]
fn sensitive_fields_in_nested_tables_and_lists_resolve() {
    let cfg = load(&[
        ("APP_DB_PASSWORD", "env:A"),
        ("APP_KEYS", "env:A,plain,env:B"),
        ("A", "1"),
        ("B", "2"),
    ])
    .unwrap();
    assert_eq!(cfg.db.password, "1");
    assert_eq!(cfg.keys, ["1", "plain", "2"]);
}

#[test]
fn non_sensitive_fields_are_left_alone() {
    let cfg = load(&[("APP_PLAIN", "env:REAL"), ("REAL", "s3cret")]).unwrap();
    assert_eq!(cfg.plain, "env:REAL");
}

#[test]
fn nothing_resolves_without_opt_in() {
    let cfg = App::loader()
        .env_vars([("APP_TOKEN", "env:REAL"), ("REAL", "s3cret")])
        .load()
        .unwrap();
    assert_eq!(cfg.token, "env:REAL");
}

#[test]
fn unset_variable_is_an_error_naming_the_key_and_the_reference() {
    let err = load(&[("APP_TOKEN", "env:NOT_SET_ANYWHERE")]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "token: secret reference `env:NOT_SET_ANYWHERE`: variable is not set (env:APP_TOKEN)"
    );
}

#[test]
fn a_bad_list_item_is_reported_at_its_index() {
    let err = load(&[("APP_KEYS", "env:A,env:NOPE"), ("A", "1")]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "keys[1]: secret reference `env:NOPE`: variable is not set (env:APP_KEYS)"
    );
}

#[test]
fn file_reference_reads_the_file_and_trims_one_trailing_newline() {
    let dir = tempfile::tempdir().unwrap();
    for (name, contents, expected) in [
        ("plain.txt", "from-file\n", "from-file"),
        ("crlf.txt", "from-file\r\n", "from-file"),
        ("two.txt", "a\n\n", "a\n"),
        ("bare.txt", "no-newline", "no-newline"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        let reference = format!("file:{}", path.display());
        let cfg = load(&[("APP_TOKEN", &reference)]).unwrap();
        assert_eq!(cfg.token, expected, "{name}");
    }
}

#[test]
fn missing_file_is_an_error_naming_the_key_and_the_reference() {
    let err = load(&[("APP_TOKEN", "file:/definitely/not/here.txt")]).unwrap_err();
    assert_eq!(err.path(), "token");
    assert!(
        err.to_string().starts_with(
            "token: secret reference `file:/definitely/not/here.txt`: cannot read \
             /definitely/not/here.txt"
        ),
        "{err}"
    );
}

#[test]
fn relative_path_from_the_environment_resolves_against_the_working_directory() {
    let err = load(&[("APP_TOKEN", "file:forgeconf-no-such-secret.txt")]).unwrap_err();
    assert!(
        err.to_string()
            .contains("cannot read forgeconf-no-such-secret.txt"),
        "{err}"
    );
}

#[cfg(feature = "toml")]
#[test]
fn relative_path_in_a_config_file_resolves_against_that_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("secret.txt"), "from-dir\n").unwrap();
    let config = dir.path().join("app.toml");
    fs::write(&config, "token = \"file:secret.txt\"\nkeys = [\"file:secret.txt\"]\n").unwrap();
    let cfg = App::loader()
        .file(forgeconf::ConfigFile::new(&config))
        .env_vars([("UNRELATED", "1")])
        .secret_refs()
        .load()
        .unwrap();
    assert_eq!(cfg.token, "from-dir");
    assert_eq!(cfg.keys, ["from-dir"]);
}

#[test]
fn reference_text_without_a_target_stays_as_is() {
    let cfg = load(&[("APP_TOKEN", "env:")]).unwrap();
    assert_eq!(cfg.token, "env:");
}

#[test]
fn a_directory_is_not_a_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let reference = format!("file:{}", dir.path().display());
    let err = load(&[("APP_TOKEN", reference.as_str())]).unwrap_err();
    assert_eq!(err.path(), "token");
    let message = err.to_string();
    assert!(message.contains(&reference) && message.contains("not a regular file"), "{message}");
}

#[test]
fn a_secret_file_over_one_mebibyte_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let limit = 1024 * 1024;
    let ok = dir.path().join("ok.txt");
    fs::write(&ok, "a".repeat(limit)).unwrap();
    let ok_ref = format!("file:{}", ok.display());
    assert_eq!(load(&[("APP_TOKEN", ok_ref.as_str())]).unwrap().token.len(), limit);

    let big = dir.path().join("big.txt");
    fs::write(&big, "a".repeat(limit + 1)).unwrap();
    let reference = format!("file:{}", big.display());
    let err = load(&[("APP_TOKEN", reference.as_str())]).unwrap_err();
    assert_eq!(err.path(), "token");
    let message = err.to_string();
    assert!(message.contains(&reference) && message.contains("larger than"), "{message}");
}

#[cfg(feature = "toml")]
#[derive(Config)]
struct Loose {
    #[config(sensitive, insensitive)]
    token: String,
}

#[cfg(feature = "toml")]
#[test]
fn insensitive_sensitive_fields_resolve_under_any_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("loose.toml");
    fs::write(&config, "TOKEN = \"env:REAL\"\n").unwrap();
    let cfg = Loose::loader()
        .file(forgeconf::ConfigFile::new(&config))
        .env_vars([("REAL", "s3cret")])
        .secret_refs()
        .load()
        .unwrap();
    assert_eq!(cfg.token, "s3cret");
}
