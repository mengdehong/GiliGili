use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_giligili")
}

fn run(config_home: &Path, extra_path: Option<&Path>, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut cmd = Command::new(bin());
    cmd.env("XDG_CONFIG_HOME", config_home)
        .env("HOME", config_home)
        .env_remove("GILIGILI_MODE")
        .env_remove("SSH_CONNECTION")
        .env_remove("SSH_CLIENT")
        .env_remove("SSH_TTY");
    if let Some(dir) = extra_path {
        cmd.env("PATH", dir);
    } else {
        cmd.env("PATH", "");
    }
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.args(args);
    match cmd.output() {
        Ok(output) => output,
        Err(error) => {
            assert!(error.to_string().is_empty(), "failed to execute giligili: {error}");
            unreachable!()
        }
    }
}

#[test]
fn prints_help_and_version_cleanly() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    for args in [
        &["--help"][..],
        &["-h"][..],
        &["gui", "--help"][..],
        &["tui", "--help"][..],
        &["web", "--help"][..],
        &["default", "--help"][..],
        &["--version"][..],
        &["-V"][..],
    ] {
        let out = run(dir.path(), None, &[], args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(!out.stdout.is_empty(), "{args:?} produced empty stdout");
    }
    let root = run(dir.path(), None, &[], &["--help"]);
    let text = String::from_utf8(root.stdout)?;
    assert!(text.contains("gili gui"));
    assert!(text.contains("gili tui"));
    assert!(text.contains("gili web"));
    assert!(text.contains("gili default"));
    Ok(())
}

#[test]
fn default_command_reads_writes_and_resets_mode() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;

    let initial = run(dir.path(), None, &[("DISPLAY", ":0")], &["default"]);
    assert!(initial.status.success());
    let initial_text = String::from_utf8(initial.stdout)?;
    assert!(initial_text.contains("auto"));

    let set_tui = run(dir.path(), None, &[], &["default", "tui"]);
    assert!(set_tui.status.success());
    assert!(String::from_utf8(set_tui.stdout)?.contains("tui"));

    let show_tui = run(dir.path(), None, &[], &["default"]);
    assert!(show_tui.status.success());
    assert!(String::from_utf8(show_tui.stdout)?.starts_with("tui"));

    let env_show = run(dir.path(), None, &[("GILIGILI_MODE", "web")], &["default"]);
    assert!(env_show.status.success());
    assert!(String::from_utf8(env_show.stdout)?.contains("GILIGILI_MODE=web"));

    let reset = run(dir.path(), None, &[], &["default", "--reset"]);
    assert!(reset.status.success());
    let after_reset = run(dir.path(), None, &[("DISPLAY", ":0")], &["default"]);
    assert!(String::from_utf8(after_reset.stdout)?.contains("auto"));

    let set_web = run(dir.path(), None, &[], &["default", "web"]);
    assert!(set_web.status.success());
    let reset_auto = run(dir.path(), None, &[], &["default", "auto"]);
    assert!(reset_auto.status.success());
    let after_auto = run(dir.path(), None, &[("DISPLAY", ":0")], &["default"]);
    assert!(String::from_utf8(after_auto.stdout)?.contains("auto"));

    let invalid = run(dir.path(), None, &[], &["default", "invalid"]);
    assert!(!invalid.status.success());
    Ok(())
}

#[test]
fn validates_targets_and_environment_errors() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;

    let missing_file =
        run(dir.path(), None, &[("DISPLAY", ":0")], &["gui", "./does-not-exist-video.mp4"]);
    assert!(!missing_file.status.success());
    assert!(String::from_utf8(missing_file.stderr)?.contains("找不到本地文件"));

    let bad_url = run(
        dir.path(),
        None,
        &[("DISPLAY", ":0")],
        &["gui", "https://example.com/not-bilibili"],
    );
    assert!(!bad_url.status.success());
    assert!(String::from_utf8(bad_url.stderr)?.contains("不支持的链接"));

    let no_gui = run(
        dir.path(),
        None,
        &[("DISPLAY", ""), ("WAYLAND_DISPLAY", ""), ("SSH_CONNECTION", "1 2 3 4")],
        &["gui"],
    );
    assert!(!no_gui.status.success());
    assert!(String::from_utf8(no_gui.stderr)?.contains("gili tui"));

    let bad_env = run(dir.path(), None, &[("GILIGILI_MODE", "nope")], &[]);
    assert!(!bad_env.status.success());
    assert!(String::from_utf8(bad_env.stderr)?.contains("GILIGILI_MODE"));

    let missing_tui = run(dir.path(), None, &[], &["tui"]);
    assert!(!missing_tui.status.success());
    assert!(String::from_utf8(missing_tui.stderr)?.contains("giligili-tui"));

    let missing_web = run(dir.path(), None, &[], &["web"]);
    assert!(!missing_web.status.success());
    assert!(String::from_utf8(missing_web.stderr)?.contains("giligili-web"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn dispatches_to_companion_web_binary_and_rejects_local_files() -> Result<(), Box<dyn std::error::Error>>
{
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let bin_dir = dir.path().join("bin");
    fs::create_dir_all(&bin_dir)?;
    let mock_web = bin_dir.join("giligili-web");
    fs::write(&mock_web, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n")?;
    fs::set_permissions(&mock_web, fs::Permissions::from_mode(0o755))?;

    let out = run(
        dir.path(),
        Some(&bin_dir),
        &[],
        &[
            "web",
            "--host",
            "0.0.0.0",
            "--port",
            "9123",
            "--no-open",
            "BV1GJ411x7h7",
        ],
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let lines: Vec<String> = String::from_utf8(out.stdout)?.lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        vec![
            "--host",
            "0.0.0.0",
            "--port",
            "9123",
            "--no-open",
            "--",
            "https://www.bilibili.com/video/BV1GJ411x7h7",
        ]
    );

    let escaped = run(dir.path(), Some(&bin_dir), &[("GILIGILI_MODE", "web")], &["--", "web"]);
    assert!(escaped.status.success(), "{}", String::from_utf8_lossy(&escaped.stderr));
    let escaped_lines: Vec<String> =
        String::from_utf8(escaped.stdout)?.lines().map(str::to_owned).collect();
    assert_eq!(
        escaped_lines,
        vec![
            "--host",
            "127.0.0.1",
            "--port",
            "8787",
            "--",
            "https://search.bilibili.com/all?keyword=web",
        ]
    );

    let local_video = dir.path().join("clip.mp4");
    fs::write(&local_video, b"mp4")?;
    let local_in_web = run(dir.path(), Some(&bin_dir), &[], &["web", &local_video.to_string_lossy()]);
    assert!(!local_in_web.status.success());
    assert!(String::from_utf8(local_in_web.stderr)?.contains("本地文件路径"));

    let mock_tui = bin_dir.join("giligili-tui");
    fs::write(&mock_tui, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n")?;
    fs::set_permissions(&mock_tui, fs::Permissions::from_mode(0o755))?;
    let non_tty_tui = run(dir.path(), Some(&bin_dir), &[], &["tui"]);
    assert!(!non_tty_tui.status.success());
    assert!(String::from_utf8(non_tty_tui.stderr)?.contains("交互式终端"));
    Ok(())
}
