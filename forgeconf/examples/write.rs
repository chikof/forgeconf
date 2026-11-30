//! Generate a starter file, then save a value and load it back.
//!
//! Run with: cargo run --example write --features write
#![cfg_attr(not(all(feature = "write", feature = "toml")), allow(dead_code))]

use forgeconf::Config;

/// Server settings.
#[derive(Config)]
#[cfg_attr(feature = "write", derive(forgeconf::ToNode))]
struct AppConfig {
    /// Address to bind.
    #[config(default = "127.0.0.1")]
    host: String,
    /// Port to listen on.
    #[config(default = 8080)]
    port: u16,
    /// Token for the admin API.
    #[config(sensitive)]
    admin_token: String,
}

#[cfg(all(feature = "write", feature = "toml"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use forgeconf::{ConfigFile, FileFormat, Loader, Writer};

    println!("--- template ---");
    print!("{}", forgeconf::template::<AppConfig>(FileFormat::Toml));

    let config = AppConfig {
        host: "0.0.0.0".to_owned(),
        port: 9000,
        admin_token: "s3cret".to_owned(),
    };
    println!("--- to_string, sensitive fields skipped ---");
    print!("{}", forgeconf::to_string(&config, FileFormat::Toml)?);

    let path = std::env::temp_dir().join(format!("forgeconf-write-{}.toml", std::process::id()));
    Writer::new().include_sensitive().save(&config, &path)?;
    let loaded = Loader::<AppConfig>::new()
        .file(ConfigFile::new(&path))
        .env_vars(std::iter::empty::<(String, String)>())
        .load()?;
    std::fs::remove_file(&path)?;
    println!("--- saved with include_sensitive, then loaded ---");
    println!("{loaded:?}");
    Ok(())
}

#[cfg(not(all(feature = "write", feature = "toml")))]
fn main() {
    println!("Run with: cargo run --example write --features write");
}
