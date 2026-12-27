//! Build-time provisioning. The network secret is injected by
//! `scripts/build-client.sh` from an untracked file; it is never committed.

include!(concat!(env!("OUT_DIR"), "/embedded_config.rs"));

pub fn is_provisioned() -> bool {
    !NETWORK_SECRET.is_empty() && !SERVER_HOST.is_empty()
}

/// Redacted endpoint for logs and the support bundle.
pub fn endpoint() -> String {
    format!("{}:{}", SERVER_HOST, SERVER_PORT)
}
