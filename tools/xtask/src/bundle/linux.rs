use super::{Bundle, execute, read, root, scripts};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn download(dir: &Path, name: &str, url: &str, checksum: &str) -> Result<PathBuf> {
    let path = dir.join(name);
    execute(
        Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--output",
            ])
            .arg(&path)
            .arg(url),
    )?;
    let digest = Sha256::digest(fs::read(&path)?);
    ensure!(format!("{digest:x}") == checksum, "Invalid checksum for {name}");
    Ok(path)
}

pub(super) fn bundle(bundle: Bundle<'_>) -> Result<()> {
    let libdir = read(Command::new("pkg-config").args(["--variable=libdir", "mpv"]))?;
    let library = Path::new(libdir.trim()).join("libmpv.so.2");
    ensure!(library.is_file(), "Missing {}", library.display());
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let app = dir.join("GiliGili.AppDir");
    let linuxdeploy = download(
        dir,
        "linuxdeploy",
        "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage",
        "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d",
    )?;
    let appimagetool = download(
        dir,
        "appimagetool",
        "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage",
        "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0",
    )?;
    let runtime = download(
        dir,
        "runtime",
        "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64",
        "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    )?;
    let patchelf_archive = download(
        dir,
        "patchelf_archive",
        "https://github.com/NixOS/patchelf/releases/download/0.19.3/patchelf-0.19.3-x86_64.tar.gz",
        "38861b171079e440b25ac86483284f690d0ee7921dba98b0c8fe04a9b0a11667",
    )?;
    execute(
        Command::new("tar")
            .arg("-xf")
            .arg(patchelf_archive)
            .arg("-C")
            .arg(dir)
            .arg("./bin/patchelf"),
    )?;
    execute(Command::new("chmod").arg("+x").arg(&linuxdeploy).arg(&appimagetool))?;
    let licenses = app.join("usr/share/licenses/iconoir");
    fs::create_dir_all(&licenses)?;
    fs::copy(root().join("crates/ui-kit/assets/iconoir/LICENSE"), licenses.join("LICENSE"))?;
    let desktop = dir.join("giligili.desktop");
    let template = fs::read_to_string(scripts("linux").join("giligili.desktop"))?;
    fs::write(
        &desktop,
        format!("{}\nX-AppImage-Version={}\n", template.trim_end(), bundle.version),
    )?;
    let tool = |path: PathBuf| {
        let mut cmd = Command::new(path);
        cmd.env("APPIMAGE_EXTRACT_AND_RUN", "1")
            .env("NO_STRIP", "1")
            .env("PATCHELF", dir.join("bin/patchelf"));
        cmd
    };
    execute(
        tool(linuxdeploy)
            .arg("--appdir")
            .arg(&app)
            .arg("--executable")
            .arg(bundle.binary)
            .arg("--library")
            .arg(library)
            .arg("--desktop-file")
            .arg(desktop)
            .arg("--icon-file")
            .arg(root().join("logo.svg"))
            .args(["--icon-filename", "giligili", "--custom-apprun"])
            .arg(scripts("linux").join("AppRun")),
    )?;
    ensure!(app.join("usr/lib/libmpv.so.2").is_file(), "Missing bundled libmpv");
    execute(
        tool(appimagetool)
            .env("ARCH", "x86_64")
            .arg("--runtime-file")
            .arg(runtime)
            .args(["--mksquashfs-opt", "-processors", "--mksquashfs-opt", "2"])
            .arg(app)
            .arg(bundle.output),
    )?;
    execute(Command::new("test").arg("-x").arg(bundle.output))
}
