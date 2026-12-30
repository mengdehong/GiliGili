use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::process::{execute, read};

pub fn patch() -> PathBuf {
    Path::new(crate::SCRIPTS).join("macos/libmpv-videotoolbox.patch")
}

#[cfg(target_os = "linux")]
pub fn linux_sources() -> [PathBuf; 2] {
    [
        Path::new(crate::SCRIPTS).join("linux/libmpv-vulkan.c"),
        Path::new(crate::SCRIPTS).join("linux/libmpv-vulkan.patch"),
    ]
}

pub const LIBRARY: &str = if cfg!(windows) {
    "libmpv-2.dll"
} else if cfg!(target_os = "linux") {
    "libmpv.so.2"
} else {
    "libmpv.2.dylib"
};

pub fn build_script() -> PathBuf {
    Path::new(crate::SCRIPTS).join("build-libmpv")
}

pub fn shared_sources() -> PathBuf {
    Path::new(crate::SCRIPTS).join("../libmpv-sources")
}

pub fn verify_mpv(path: &Path) -> Result<()> {
    if cfg!(target_os = "linux") {
        let deps = read(Command::new("readelf").arg("-d").arg(path))?;
        ensure!(
            !deps.contains("[libpipewire")
                && deps.contains("[libasound.so.2]")
                && deps.contains("[libpulse.so.0]")
                && deps.contains("[libvulkan.so.1]")
                && !deps.contains("[libGL")
                && !deps.contains("[libEGL"),
            "Expected Vulkan, PulseAudio and ALSA without PipeWire, OpenGL or EGL in {}",
            path.display()
        );
        let symbols = read(Command::new("nm").args(["-D", "--defined-only"]).arg(path))?;
        ensure!(
            symbols
                .lines()
                .any(|line| line.split_whitespace().next_back() == Some("mpv_giligili_vulkan_abi_v1")),
            "Missing Vulkan ABI symbol in {}",
            path.display()
        );
        return Ok(());
    }
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    };
    let symbols = read(Command::new("nm").args(["-arch", arch, "-gU"]).arg(path))?;
    ensure!(
        symbols
            .lines()
            .any(|line| line.split_whitespace().next_back()
                == Some("_mpv_giligili_render_corevideo_v3")),
        "Missing CoreVideo patch in {}",
        path.display()
    );
    ensure!(
        symbols
            .lines()
            .any(|line| line.split_whitespace().next_back() == Some("_mpv_giligili_interpolate_v1")),
        "Missing interpolation patch in {}",
        path.display()
    );
    Ok(())
}

fn compile(build: &Path) -> Result<()> {
    let staging = tempfile::tempdir_in(build.parent().context("Missing build directory")?)?;
    let mut shell = if cfg!(windows) {
        let root = env::var_os("MSYS2_LOCATION").context("Missing MSYS2_LOCATION")?;
        let mut shell = Command::new(PathBuf::from(root).join("usr/bin/bash.exe"));
        shell
            .env(
                "MSYSTEM",
                if cfg!(target_arch = "aarch64") {
                    "CLANGARM64"
                } else {
                    "UCRT64"
                },
            )
            .env("CHERE_INVOKING", "1")
            .arg("--login");
        shell
    } else {
        Command::new("bash")
    };
    if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
        shell.env("GILIGILI_MPV_ARCH", "x86_64");
    }
    execute(
        shell
            .current_dir(staging.path())
            .arg(build_script().to_string_lossy().replace('\\', "/")),
    )?;
    let output = staging.path().join("build");
    verify_output(&output.join(LIBRARY))?;
    if build.try_exists()? {
        fs::rename(build, staging.path().join("previous"))?;
    }
    fs::rename(output, build)?;
    Ok(())
}

fn verify_output(library: &Path) -> Result<()> {
    ensure!(library.is_file(), "Missing {}", library.display());
    if cfg!(target_os = "macos") {
        verify_mpv(library)?;
    } else if cfg!(target_os = "linux") {
        verify_mpv(library)?;
        ensure!(library.with_file_name("glslang.LICENSE").is_file(), "Missing glslang license");
        ensure!(library.with_file_name("libass.LICENSE").is_file(), "Missing libass license");
    }
    Ok(())
}

pub fn configured_library() -> Result<Option<PathBuf>> {
    if let Some(path) = env::var_os("GILIGILI_PATCHED_LIBMPV").filter(|s| !s.is_empty()) {
        let path = PathBuf::from(path).canonicalize()?;
        verify_mpv(&path)?;
        return Ok(Some(path));
    }
    Ok(None)
}

pub fn cache_root() -> Result<PathBuf> {
    let root = match env::consts::OS {
        "macos" => env::home_dir().context("无法定位用户缓存目录")?.join("Library/Caches"),
        "windows" => match env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => env::home_dir().context("无法定位用户缓存目录")?,
        },
        _ => match env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            Some(dir) => dir,
            None => env::home_dir().context("无法定位用户缓存目录")?.join(".cache"),
        },
    };
    Ok(root.join("GiliGili"))
}

pub fn cached_library() -> Result<PathBuf> {
    let mut digest = Sha256::new();
    digest.update(include_bytes!("mpv.rs"));
    digest.update(fs::read(build_script())?);
    digest.update(fs::read(shared_sources())?);
    if cfg!(target_os = "macos") {
        digest.update(fs::read(patch())?);
        digest.update(include_bytes!("../../../scripts/desktop/macos/Info.plist"));
        digest.update(env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_default());
    } else if cfg!(target_os = "linux") {
        #[cfg(target_os = "linux")]
        for source in linux_sources() {
            digest.update(fs::read(source)?);
        }
    }
    let key = format!("{}-{}-{:x}", env::consts::OS, env::consts::ARCH, digest.finalize());
    let parent = cache_root()?.join("libmpv");
    let directory = parent.join(key);
    let library = directory.join(LIBRARY);
    fs::create_dir_all(parent)?;
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.with_extension("lock"))?;
    lock.lock()?;
    if verify_output(&library).is_err() {
        compile(&directory)?;
    }
    Ok(library)
}
