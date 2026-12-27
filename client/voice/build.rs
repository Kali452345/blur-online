fn main() {
    println!("cargo:rerun-if-changed=src/audio.c");
    println!("cargo:rerun-if-changed=../../third-party/dist/miniaudio.h");
    cc::Build::new()
        .include("../../third-party/dist")
        .file("src/audio.c")
        .opt_level(2)
        .warnings(false)
        .compile("blur_audio");
}
