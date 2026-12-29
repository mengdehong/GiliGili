#![cfg(unix)]

use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{PoisonError, RwLock},
};

static EXEC_GATE: RwLock<()> = RwLock::new(());

struct Dev {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn script(path: &Path, body: &str) -> Result<()> {
    let _guard = EXEC_GATE.write().unwrap_or_else(PoisonError::into_inner);
    fs::write(path, format!("#!/bin/sh\n{body}\n"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let _guard = EXEC_GATE.read().unwrap_or_else(PoisonError::into_inner);
    cmd.spawn()
}

fn run_output(cmd: &mut Command) -> std::io::Result<Output> {
    let child = {
        let _guard = EXEC_GATE.read().unwrap_or_else(PoisonError::into_inner);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?
    };
    child.wait_with_output()
}

impl Dev {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let scripts = root.join("scripts/mobile");
        fs::create_dir_all(&scripts)?;
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/mobile");
        {
            let _guard = EXEC_GATE.write().unwrap_or_else(PoisonError::into_inner);
            for file in ["dev", "nsh.rev"] {
                fs::copy(source.join(file), scripts.join(file))?;
            }
        }
        let dev = Self { _dir: dir, root };
        let mobile = dev.root.join("outputs/mobile");
        fs::create_dir_all(mobile.join("toolchains/sdk/emulator"))?;
        fs::create_dir_all(mobile.join("toolchains/sdk/system-images/android-36/default/x86_64"))?;
        fs::create_dir_all(mobile.join("runtime/android/avd"))?;
        fs::write(mobile.join("runtime/android/avd/GiliGiliTablet.ini"), "")?;
        dev.tool("adb", r#"test "$*" = start-server"#)?;
        dev.tool("emulator", r#"printf "%s\n" "$@""#)?;
        Ok(dev)
    }

    fn tool(&self, name: &str, body: &str) -> Result<()> {
        script(&self.root.join("outputs/mobile/toolchains/sdk/emulator").join(name), body)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("bash");
        cmd.arg(self.root.join("scripts/mobile/dev"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        cmd
    }
}

fn output(cmd: &mut Command) -> Result<String> {
    let result = run_output(cmd)?;
    ensure!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    Ok(String::from_utf8(result.stdout)?)
}

fn environment(cmd: &mut Command) -> Result<BTreeMap<String, PathBuf>> {
    Ok(output(cmd)?
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), PathBuf::from(v)))
        .collect())
}

#[test]
fn toolchain_overrides_keep_builds_and_runtime_isolated() -> Result<()> {
    let dev = Dev::new()?;
    let mobile = dev.root.join("outputs/mobile");
    let env = environment(&mut dev.command(&["run", "env"]))?;
    for (key, path) in [
        ("HOME", "runtime/home"),
        ("ANDROID_AVD_HOME", "runtime/android/avd"),
        ("ANDROID_HOME", "toolchains/sdk"),
        ("RUSTUP_HOME", "toolchains/rustup"),
        ("CARGO_HOME", "toolchains/cargo"),
        ("GRADLE_USER_HOME", "build/gradle"),
        ("CARGO_TARGET_DIR", "build/target"),
        ("TMPDIR", "tmp"),
    ] {
        assert_eq!(env[key], mobile.join(path));
    }
    let dirs = fs::read_dir(&mobile)?
        .map(|e| e.map(|entry| entry.file_name()))
        .collect::<std::io::Result<BTreeSet<_>>>()?;
    assert_eq!(dirs, ["toolchains", "runtime", "build", "tmp"].map(Into::into).into());
    let shared = dev.root.join("shared");
    fs::create_dir_all(shared.join("toolchains/sdk"))?;
    fs::create_dir_all(shared.join("avd"))?;
    let changed = environment(
        dev.command(&["run", "env"])
            .env("GILIGILI_TOOLCHAINS_DIR", shared.join("toolchains"))
            .env("GILIGILI_AVD_HOME", shared.join("avd")),
    )?;
    assert_eq!(changed["ANDROID_HOME"], shared.join("toolchains/sdk"));
    assert_eq!(changed["RUSTUP_HOME"], shared.join("toolchains/rustup"));
    assert_eq!(changed["ANDROID_AVD_HOME"], shared.join("avd"));
    for key in ["CARGO_TARGET_DIR", "GRADLE_USER_HOME"] {
        assert_eq!(changed[key], env[key]);
    }
    Ok(())
}

#[test]
fn install_uses_override_then_own_build_then_dist() -> Result<()> {
    let dev = Dev::new()?;
    dev.tool("adb", r#"if [ "$3" = install ]; then echo "$5"; fi"#)?;
    let name = "GiliGili-debug-x86_64.apk";
    let dir = dev.root.join("outputs/mobile/tmp/builds/a");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(name), "")?;
    for (task, path, expected) in [
        ("a", None, dir.join(name)),
        ("a", Some("custom.apk"), PathBuf::from("custom.apk")),
        ("b", None, dev.root.join("dist").join(name)),
    ] {
        let mut cmd = dev.command(&["install", "emulator-5588"]);
        cmd.env("CODEX_THREAD_ID", task).args(path);
        assert_eq!(Path::new(output(&mut cmd)?.trim()), expected);
    }
    Ok(())
}

#[test]
fn avd_window_and_audio_are_opt_in() -> Result<()> {
    let dev = Dev::new()?;
    let args = ["avd", "tablet"];
    for (window, audio) in [(false, false), (true, false), (true, true)] {
        let mut cmd = dev.command(&args);
        if window {
            cmd.env("GILIGILI_AVD_WINDOW", "1");
        }
        if audio {
            cmd.env("GILIGILI_AVD_AUDIO", "1");
        }
        let text = output(&mut cmd)?;
        let options: Vec<_> = text.lines().collect();
        assert_eq!(&options[..3], ["@GiliGiliTablet", "-port", "5588"]);
        assert_eq!(options.contains(&"-no-window"), !window);
        assert_eq!(options.contains(&"-no-audio"), !audio);
        assert!(!options.contains(&""));
    }
    for key in ["GILIGILI_AVD_WINDOW", "GILIGILI_AVD_AUDIO"] {
        let result = run_output(dev.command(&args).env(key, "bad"))?;
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    Ok(())
}

#[test]
fn readonly_avd_uses_existing_profile_on_a_separate_port() -> Result<()> {
    let dev = Dev::new()?;
    let launch = output(&mut dev.command(&["avd", "tablet", "readonly"]))?;
    let options: Vec<_> = launch.lines().collect();
    assert_eq!(&options[..3], ["@GiliGiliTablet", "-port", "5590"]);
    assert!(options.contains(&"-read-only"));
    assert!(
        !run_output(&mut dev.command(&["avd", "phone", "readonly"]))?
            .status
            .success()
    );
    Ok(())
}

#[test]
fn orient_matches_natural_display_aspect() -> Result<()> {
    let dev = Dev::new()?;
    dev.tool(
        "adb",
        r#"if [ "$3 $4 $5" = "shell wm size" ]; then
    printf "Physical size: %s\r\n" "$SIZE"
else
    printf "%s\n" "$*"
fi"#,
    )?;
    for (size, mode, expected) in [
        ("2560x1600", "landscape", "0"),
        ("2560x1600", "portrait", "1"),
        ("1080x2400", "landscape", "1"),
        ("1080x2400", "portrait", "0"),
    ] {
        let result = output(dev.command(&["orient", "emulator-5588", mode]).env("SIZE", size))?;
        assert_eq!(
            result,
            format!(
                "-s emulator-5588 shell settings put system accelerometer_rotation 0\n-s emulator-5588 shell settings put system user_rotation {expected}\n"
            )
        );
    }
    assert_eq!(
        output(&mut dev.command(&["orient", "emulator-5588", "auto"]))?,
        "-s emulator-5588 shell settings put system accelerometer_rotation 1\n"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn wait_for_boot_and_save_screenshot() -> Result<()> {
    let dev = Dev::new()?;
    dev.tool(
        "adb",
        r#"if [ "$3" = wait-for-device ]; then exit 0; fi
if [ "$3 $4" = "shell getprop" ]; then printf "1\r\n"; exit 0; fi
if [ "$3 $4" = "exec-out screencap" ]; then printf "\211PNG\r\n"; exit 0; fi
exit 1"#,
    )?;
    output(&mut dev.command(&["wait", "emulator-5588", "5"]))?;
    output(&mut dev.command(&["screenshot", "emulator-5588", "shots/tablet.png"]))?;
    assert_eq!(fs::read(dev.root.join("shots/tablet.png"))?, b"\x89PNG\r\n");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn instrument_checks_boot_property_and_emulator_fallback_before_install() -> Result<()> {
    let dev = Dev::new()?;
    script(&dev.root.join("scripts/mobile/media-fixtures"), "exit 42")?;
    dev.tool(
        "adb",
        r#"case "$3 $4 $5" in
    "shell getprop ro.boot.qemu.avd_name") printf "%s\r\n" "$PROP";;
    "emu avd name") printf "%s\r\n" "$EMU";;
    *) exit 1;;
esac"#,
    )?;
    let launch = |prop, emu| {
        run_output(
            dev.command(&["instrument", "emulator-5588"])
                .env("PROP", prop)
                .env("EMU", emu),
        )
    };
    assert_eq!(launch("GiliGiliTablet", "")?.status.code(), Some(42));
    assert_eq!(launch("", "GiliGiliTablet")?.status.code(), Some(42));
    let foreign = launch("Pixel_8_API_35", "")?;
    assert_eq!(foreign.status.code(), Some(1));
    assert!(String::from_utf8(foreign.stderr)?.contains("Unexpected emulator Pixel_8_API_35"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn parallel_builds_wait_for_a_free_slot_and_reuse_the_cache() -> Result<()> {
    use std::{
        io::Write,
        thread,
        time::{Duration, Instant},
    };

    struct Build {
        child: Child,
        log: PathBuf,
    }

    impl Build {
        fn wait_for(&self, needle: &str) -> Result<String> {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let text = fs::read_to_string(&self.log)?;
                if let Some(line) = text.lines().find(|line| line.contains(needle)) {
                    return Ok(line.to_owned());
                }
                ensure!(Instant::now() < deadline, "Missing {needle} in {text}");
                thread::sleep(Duration::from_millis(20));
            }
        }

        fn target(&self) -> Result<PathBuf> {
            let line = self.wait_for("target=")?;
            assert!(line.ends_with(" jobs=6"));
            Ok(PathBuf::from(&line[7..line.len() - 7]))
        }

        fn finish(mut self, code: u8) -> Result<()> {
            writeln!(self.child.stdin.take().context("Missing cargo input")?, "{code}")?;
            assert_eq!(self.child.wait()?.code(), Some(code.into()));
            Ok(())
        }
    }

    impl Drop for Build {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    use anyhow::Context;
    let dev = Dev::new()?;
    dev.tool(
        "cargo",
        r#"echo "target=$CARGO_TARGET_DIR jobs=$CARGO_BUILD_JOBS"
read -r code || exit 0
exit "$code""#,
    )?;
    let start = |task: &str, custom: bool| -> Result<Build> {
        let log = dev.root.join(format!("{task}-{custom}.log"));
        let file = fs::File::create(&log)?;
        let mut command = dev.command(&["run", "cargo", "test"]);
        if custom {
            command.args(["--target-dir", "custom"]);
        }
        let child = spawn(
            command
                .env("CODEX_THREAD_ID", task)
                .stdin(Stdio::piped())
                .stdout(file.try_clone()?)
                .stderr(file),
        )?;
        Ok(Build { child, log })
    };
    let first = start("a", false)?;
    let base = first.target()?;
    assert_eq!(base, dev.root.join("outputs/mobile/build/target"));
    let second = start("b", false)?;
    let third = start("c", false)?;
    let reused = second.target()?;
    assert_eq!(BTreeSet::from([base.clone(), reused.clone(), third.target()?]).len(), 3);
    let waiting = start("d", false)?;
    waiting.wait_for("Waiting for a free build slot")?;
    second.finish(17)?;
    assert_eq!(waiting.target()?, reused);
    waiting.finish(0)?;
    let custom = start("d", true)?;
    assert_eq!(custom.target()?, base);
    let resumed = start("d", false)?;
    resumed.wait_for("Waiting for a free build slot")?;
    drop(first);
    assert_eq!(resumed.target()?, reused);
    third.finish(0)?;
    assert_eq!(start("e", false)?.target()?, base);
    Ok(())
}
