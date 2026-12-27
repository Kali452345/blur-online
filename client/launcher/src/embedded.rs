//! Compile-time bundled runtime. `packaging/runtime.zip` is produced from the
//! pinned upstream Windows release and verified by `runtime-manifest.json`.

use blur_online_core::runtime::Manifest;

pub static RUNTIME_ZIP: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packaging/runtime.zip"
));

pub static RUNTIME_MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packaging/runtime-manifest.json"
));

pub fn manifest() -> Manifest {
    serde_json::from_str(RUNTIME_MANIFEST).expect("runtime manifest is embedded at build time")
}
