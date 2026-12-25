#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "../../../tools/xtask/src/mpv.rs"]
mod mpv;
#[cfg(any(target_os = "macos", target_os = "linux"))]
const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../scripts/desktop");
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "../../../tools/xtask/src/process.rs"]
mod process;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        prepare_mpv();
        return Ok(());
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }
    let source = "src/playback/renderer/macos/scaler.m";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rerun-if-changed=src/playback/interpolation/apple.m");
    let mut build = cc::Build::new();
    build
        .file("src/playback/interpolation/apple.m")
        .file(source)
        .flag("-fobjc-arc")
        .compile("giligili_scaler");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        let runtime = process::read(
            build
                .get_compiler()
                .to_command()
                .arg("-print-file-name=libclang_rt.osx.a"),
        )?;
        let directory = std::path::Path::new(runtime.trim())
            .parent()
            .ok_or("Clang runtime path has no parent directory")?;
        println!("cargo:rustc-link-search=native={}", directory.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
    for framework in ["VideoToolbox", "CoreMedia", "CoreVideo", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    #[cfg(target_os = "macos")]
    prepare_mpv();
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn prepare_mpv() {
    use std::env;

    println!("cargo:rerun-if-changed={}", mpv::build_script().display());
    #[cfg(target_os = "macos")]
    println!("cargo:rerun-if-changed={}", mpv::patch().display());
    #[cfg(target_os = "linux")]
    {
        for source in mpv::linux_sources() {
            println!("cargo:rerun-if-changed={}", source.display());
        }
        println!("cargo:rerun-if-env-changed=MPV_DIR");
        println!("cargo:rerun-if-env-changed=XDG_CACHE_HOME");
        if env::var_os("MPV_DIR").is_some_and(|dir| !dir.is_empty()) {
            return;
        }
    }
    for name in [
        "MACOSX_DEPLOYMENT_TARGET",
        "GILIGILI_PATCHED_LIBMPV",
        "GILIGILI_MPV_SOURCE",
        "GILIGILI_TEST_STOCK_LIBMPV",
        "HOME",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    if env::var_os("GILIGILI_TEST_STOCK_LIBMPV").is_some()
        || env::var_os("HOST") != env::var_os("TARGET")
    {
        return;
    }
    match development_library() {
        Ok(path) => {
            println!("cargo:rustc-env=GILIGILI_BUILT_LIBMPV={}", path.display());
        }
        Err(error) => {
            println!("cargo:warning=无法准备补丁版 libmpv（{error}），开发版将尝试备用库");
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn development_library() -> anyhow::Result<std::path::PathBuf> {
    match mpv::configured_library() {
        Ok(Some(path)) => {
            println!("cargo:rerun-if-changed={}", path.display());
            return Ok(path);
        }
        Ok(None) => {}
        Err(error) => println!("cargo:warning=指定的 libmpv 不可用（{error}），尝试共享缓存"),
    }
    #[cfg(target_os = "linux")]
    {
        let local = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .map(|root| root.join("target/mpv/build").join(mpv::LIBRARY));
        if let Some(path) = local
            && path.is_file()
            && mpv::verify_mpv(&path).is_ok()
        {
            println!("cargo:rerun-if-changed={}", path.display());
            return Ok(path);
        }
    }
    let path = mpv::cached_library()?;
    println!("cargo:rerun-if-changed={}", path.display());
    Ok(path)
}
