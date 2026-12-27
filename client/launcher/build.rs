use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/app.rc");
    println!("cargo:rerun-if-changed=src/BlurOnline.manifest");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj = out.join("bluronline-resource.o");
    let windres = env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let status = Command::new(&windres)
        .args(["-I", "src", "-i", "src/app.rc", "-O", "coff", "-o"])
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {windres}: {e}"));
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg={}", obj.display());
    // Bundled libopus uses GCC stack protection. Link its runtime into the
    // executable so Windows players do not need a MinGW installation.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        println!("cargo:rustc-link-arg=-Wl,-l:libssp.a,-ladvapi32,-lmoldname,-lmsvcrt");
    }
}
