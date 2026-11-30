//! Let tools and coding agents read a program's configuration.
//!
//! Run with: cargo run --example inspect --features inspect -- --config-schema
//!
//! Also try `--config-explain`, `--config-check` and `--config-check --port x`.
#![cfg_attr(not(all(feature = "inspect", feature = "cli", feature = "toml")), allow(dead_code))]

use forgeconf::Config;

/// Example server.
#[derive(Config)]
#[config(file = "examples/fixtures/server.toml", env_prefix = "SERVER_")]
struct Server {
    /// Address to bind.
    #[config(default = "127.0.0.1")]
    host: String,
    /// Port to listen on.
    #[config(default = 8080, validate = forgeconf::validators::range(1024..=65535))]
    port: u16,
    /// Verify TLS certificates of upstream servers.
    #[config(default = true, guarded)]
    tls_verify: bool,
    /// Token for the admin API.
    #[config(default = "", sensitive, skip_cli)]
    admin_token: String,
}

#[cfg(all(feature = "inspect", feature = "cli", feature = "toml"))]
fn main() {
    let server = Server::loader().cli().warn_unknown_env().load_or_exit();
    println!("listening on {}:{}", server.host, server.port);
    println!(
        "tls verify: {}, admin token set: {}",
        server.tls_verify,
        !server.admin_token.is_empty()
    );
}

#[cfg(not(all(feature = "inspect", feature = "cli", feature = "toml")))]
fn main() {
    println!("Run with: cargo run --example inspect --features inspect -- --config-schema");
}
