fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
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
    {
        let runtime = build
            .get_compiler()
            .to_command()
            .arg("-print-file-name=libclang_rt.osx.a")
            .output()?;
        if !runtime.status.success() {
            return Err(String::from_utf8_lossy(&runtime.stderr).into_owned().into());
        }
        let runtime = String::from_utf8(runtime.stdout)?;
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

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for source in [
        "tools/packaging/mpv.py",
        "tools/packaging/process.py",
        "tools/packaging/__main__.py",
        "tools/packaging/__init__.py",
        "scripts/desktop/build-libmpv",
        "scripts/libmpv-sources",
        #[cfg(target_os = "macos")]
        "scripts/desktop/macos/libmpv-videotoolbox.patch",
        #[cfg(target_os = "macos")]
        "scripts/desktop/macos/Info.plist",
        #[cfg(target_os = "linux")]
        "scripts/desktop/linux/libmpv-vulkan.c",
        #[cfg(target_os = "linux")]
        "scripts/desktop/linux/libmpv-vulkan.patch",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(source).display());
    }
    #[cfg(target_os = "linux")]
    {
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
    let result = std::process::Command::new("python3")
        .args(["-B", "-m", "tools.packaging", "prepare-libmpv"])
        .current_dir(root)
        .output();
    let error = match result {
        Ok(output) => {
            let diagnostics = String::from_utf8_lossy(&output.stderr);
            let path = String::from_utf8_lossy(&output.stdout);
            let path = path.trim_end_matches(['\r', '\n']);
            for line in diagnostics.lines() {
                if line.starts_with("指定的 libmpv") {
                    println!("cargo:warning={line}");
                } else {
                    eprintln!("{line}");
                }
            }
            if output.status.success() && !path.is_empty() && !path.contains(['\r', '\n']) {
                println!("cargo:rerun-if-changed={path}");
                println!("cargo:rustc-env=GILIGILI_BUILT_LIBMPV={path}");
                return;
            }
            diagnostics.lines().last().unwrap_or("prepare-libmpv failed").to_owned()
        }
        Err(error) => error.to_string(),
    };
    println!("cargo:warning=无法准备补丁版 libmpv（{error}），开发版将尝试备用库");
}
