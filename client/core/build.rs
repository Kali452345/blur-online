use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=BLURONLINE_SERVER_HOST");
    println!("cargo:rerun-if-env-changed=BLURONLINE_SERVER_PORT");
    println!("cargo:rerun-if-env-changed=BLURONLINE_NETWORK_NAME");
    println!("cargo:rerun-if-env-changed=BLURONLINE_NETWORK_SECRET");
    println!("cargo:rerun-if-env-changed=BLURONLINE_RELAY_HOSTNAME");

    // No default relay: without one the launcher reports an unprovisioned build.
    let host = env::var("BLURONLINE_SERVER_HOST").unwrap_or_default();
    let port = env::var("BLURONLINE_SERVER_PORT").unwrap_or_else(|_| "11010".into());
    let name = env::var("BLURONLINE_NETWORK_NAME").unwrap_or_else(|_| "blur-online".into());
    let secret = env::var("BLURONLINE_NETWORK_SECRET").unwrap_or_default();
    let relay =
        env::var("BLURONLINE_RELAY_HOSTNAME").unwrap_or_else(|_| "blur-relay".into());

    let port: u16 = port.parse().expect("BLURONLINE_SERVER_PORT must be a u16");
    for (label, value) in [("host", &host), ("network name", &name)] {
        assert!(
            value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)),
            "unexpected character in {label}: {value}"
        );
    }
    assert!(
        secret.is_empty() || secret.len() >= 16,
        "network secret looks truncated"
    );

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("embedded_config.rs");
    let source = format!(
        "pub const SERVER_HOST: &str = {host:?};\n\
         pub const SERVER_PORT: u16 = {port};\n\
         pub const NETWORK_NAME: &str = {name:?};\n\
         pub const NETWORK_SECRET: &str = {secret:?};\n\
         pub const RELAY_HOSTNAME: &str = {relay:?};\n\
         pub const EASYTIER_VERSION: &str = \"2.6.4\";\n\
         pub const BUILD_ID: &str = \"2026-12-16\";\n"
    );
    fs::write(out, source).unwrap();
}
