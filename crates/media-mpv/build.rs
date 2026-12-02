use std::{env, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let prefix = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "/opt/homebrew",
        Ok("x86_64") => "/usr/local",
        _ => return,
    };
    let directory = Path::new(prefix).join("opt/mpv/lib");
    let library = directory.join("libmpv.dylib");
    println!("cargo:rerun-if-changed={}", library.display());
    if library.is_file() {
        println!("cargo:rustc-link-search=native={}", directory.display());
    }
}
