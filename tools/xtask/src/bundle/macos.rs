use super::{Bundle, execute, read, scripts};
use anyhow::{Result, ensure};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const LIBRARY: &str = "libmpv.2.dylib";
const REVISION: &str = "b0841e8c4d156b8403dc1876c4cbd9011eb583f3";

fn verify_mpv(path: &Path) -> Result<()> {
    let symbols = read(Command::new("nm").arg("-gU").arg(path))?;
    ensure!(
        symbols
            .lines()
            .any(|line| line.split_whitespace().next_back()
                == Some("_mpv_giligili_render_videotoolbox_v1")),
        "Missing VideoToolbox patch in {}",
        path.display()
    );
    Ok(())
}

pub fn build_mpv(directory: &Path) -> Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let directory = directory.canonicalize()?;
    let source = directory.join("source");
    let build = directory.join("build");
    ensure!(
        !source.try_exists()? && !build.try_exists()?,
        "Use a fresh libmpv build directory"
    );
    let origin = env::var_os("GILIGILI_MPV_SOURCE")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://github.com/mpv-player/mpv.git".into());
    execute(Command::new("git").args(["init", "-q"]).arg(&source))?;
    let git = || {
        let mut command = Command::new("git");
        command.arg("-C").arg(&source);
        command
    };
    execute(git().args(["fetch", "-q", "--depth", "1"]).arg(origin).arg(REVISION))?;
    execute(git().args(["checkout", "-q", "--detach", REVISION]))?;
    execute(
        git()
            .arg("apply")
            .arg(scripts("macos").join("libmpv-videotoolbox.patch")),
    )?;
    let epoch = read(git().args(["show", "-s", "--format=%ct", REVISION]))?;
    let meson = || {
        let mut command = Command::new("uvx");
        command.env("SOURCE_DATE_EPOCH", epoch.trim()).args([
            "--from",
            "meson==1.11.0",
            "--with",
            "ninja==1.13.0",
            "meson",
        ]);
        command
    };
    execute(meson().arg("setup").arg(&build).arg(source).args([
        "--buildtype=release",
        "-Dlibmpv=true",
        "-Dcplayer=false",
        "-Dgpl=false",
        "-Dbuild-date=false",
        "-Dcocoa=enabled",
        "-Dgl=enabled",
        "-Dgl-cocoa=enabled",
        "-Dvideotoolbox-gl=enabled",
        "-Dmanpage-build=disabled",
        "-Dhtml-build=disabled",
        "-Dpdf-build=disabled",
    ]))?;
    execute(meson().args(["compile", "-C"]).arg(&build))?;
    let library = build.join(LIBRARY);
    verify_mpv(&library)?;
    Ok(library)
}

fn duplicate_paths(commands: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    let mut rpath = false;
    let mut duplicates = Vec::new();
    for line in commands.lines().map(str::trim) {
        if let Some(cmd) = line.strip_prefix("cmd ") {
            rpath = cmd == "LC_RPATH";
        } else if rpath && let Some(path) = line.strip_prefix("path ") {
            let path = path.rsplit_once(" (offset ").map_or(path, |(path, _)| path);
            if !seen.insert(path) {
                duplicates.push(path);
            }
        }
    }
    duplicates
}

fn sign(path: &Path) -> Result<()> {
    execute(Command::new("codesign").args(["--force", "--sign", "-"]).arg(path))
}

fn verify(path: &Path) -> Result<()> {
    execute(
        Command::new("codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(path),
    )
}

fn frameworks(staging: &Path, contents: &Path, binary: &Path) -> Result<()> {
    let source = match env::var_os("GILIGILI_PATCHED_LIBMPV").filter(|s| !s.is_empty()) {
        Some(path) => {
            verify_mpv(Path::new(&path))?;
            PathBuf::from(path)
        }
        None => build_mpv(&staging.join("libmpv"))?,
    };
    let dir = contents.join("Frameworks");
    fs::create_dir(&dir)?;
    let bundled = dir.join(LIBRARY);
    execute(Command::new("install").args(["-m", "755"]).arg(source).arg(&bundled))?;
    let prefix = "@executable_path/../Frameworks/";
    execute(
        Command::new("install_name_tool")
            .arg("-id")
            .arg(format!("{prefix}{LIBRARY}"))
            .arg(&bundled),
    )?;
    let dependencies = read(Command::new("otool").arg("-L").arg(binary))?;
    for dependency in dependencies
        .lines()
        .filter_map(|line| line.trim().split_once(" (compatibility version ").map(|(path, _)| path))
    {
        if Path::new(dependency).file_name().is_some_and(|name| name == LIBRARY) {
            execute(
                Command::new("install_name_tool")
                    .args(["-change", dependency])
                    .arg(format!("{prefix}{LIBRARY}"))
                    .arg(binary),
            )?;
        }
    }
    execute(
        Command::new("dylibbundler")
            .args(["-b", "-ns", "-x"])
            .arg(&bundled)
            .arg("-x")
            .arg(binary)
            .arg("-d")
            .arg(dir.join(""))
            .args(["-p", prefix]),
    )?;
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "dylib") {
            let commands = read(Command::new("otool").arg("-l").arg(&path))?;
            for duplicate in duplicate_paths(&commands) {
                execute(
                    Command::new("install_name_tool")
                        .args(["-delete_rpath", duplicate])
                        .arg(&path),
                )?;
            }
            sign(&path)?;
        }
    }
    verify_mpv(&bundled)
}

pub(super) fn bundle(bundle: Bundle<'_>, destination: Option<&Path>) -> Result<()> {
    let dmg = bundle.output != Path::new("-");
    ensure!(dmg || destination.is_some(), "An app destination is required without a DMG");
    if let Some(path) = destination {
        ensure!(!path.try_exists()?, "App destination already exists");
    }
    let temp = tempfile::tempdir()?;
    let app = temp.path().join("GiliGili.app");
    let contents = app.join("Contents");
    let binary = contents.join("MacOS/giligili");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir(contents.join("Resources"))?;
    execute(
        Command::new("install")
            .args(["-m", "755"])
            .arg(bundle.binary)
            .arg(&binary),
    )?;
    let plist = contents.join("Info.plist");
    fs::copy(scripts("macos").join("Info.plist"), &plist)?;
    let v = bundle.version;
    let version = format!("{}.{}.{}", v.major, v.minor, v.patch);
    execute(
        Command::new("/usr/libexec/PlistBuddy")
            .arg("-c")
            .arg(format!("Add :CFBundleShortVersionString string {version}"))
            .arg("-c")
            .arg(format!("Add :CFBundleVersion string {version}"))
            .arg(plist),
    )?;
    execute(
        Command::new("iconutil")
            .args(["-c", "icns"])
            .arg(bundle.resources.join("GiliGili.iconset"))
            .arg("-o")
            .arg(contents.join("Resources/GiliGili.icns")),
    )?;
    frameworks(temp.path(), &contents, &binary)?;
    sign(&app)?;
    verify(&app)?;
    if dmg {
        installer(temp.path(), &app, bundle.output)?;
    }
    if let Some(path) = destination {
        execute(Command::new("mv").arg(&app).arg(path))?;
        verify(path)?;
    }
    Ok(())
}

fn installer(staging: &Path, app: &Path, output: &Path) -> Result<()> {
    let width = 500;
    let height = 195;
    let center = width / 2;
    let y = 88;
    let svg = staging.join("installer.svg");
    for (scale, suffix) in [(1, ""), (2, "@2x")] {
        fs::write(
            &svg,
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg"
width="{}" height="{}" viewBox="0 0 {width} {height}">
<path d="M {} {y} H {} m -9 -9 l 9 9 -9 9"
fill="none" stroke="#747983" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
<text x="{center}" y="{}" text-anchor="middle"
font-family="PingFang SC, sans-serif" font-size="16" fill="#494d56">将 GiliGili 拖到「应用程序」</text>
</svg>"##,
                width * scale,
                height * scale,
                center - 38,
                center + 38,
                height - 13
            ),
        )?;
        execute(
            Command::new("/usr/bin/sips")
                .args(["-s", "format", "png"])
                .arg(&svg)
                .arg("--out")
                .arg(staging.join(format!("installer{suffix}.png"))),
        )?;
    }
    let config = staging.join("installer.json");
    fs::write(
        &config,
        serde_json::to_vec(&serde_json::json!({
            "title":"GiliGili", "format":"UDZO", "filesystem":"APFS",
            "window":{"position":{"x":200,"y":160},"size":{"width":width,"height":280}},
            "icon-size":88,"text-size":13,"background":staging.join("installer.png"),
            "contents":[{"path":app,"x":center-115,"y":y},{"path":"/Applications","type":"link","x":center+115,"y":y}]
        }))?,
    )?;
    execute(
        Command::new("uvx")
            .args(["dmgbuild@2.0.0", "-s"])
            .arg(config)
            .arg("GiliGili")
            .arg(output),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_duplicate_rpaths_are_removed() {
        let data = "cmd LC_RPATH\n path a b (offset 12)\ncmd LC_OTHER\n path a b (offset 12)\ncmd LC_RPATH\n path a b (offset 12)";
        assert_eq!(duplicate_paths(data), ["a b"]);
    }
}
