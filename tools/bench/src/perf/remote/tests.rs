use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::FromArgMatches;
use serde_json::{Value, json};

fn parse(args: &[&str]) -> Result<Options> {
    let matches = Options::augment_args(clap::Command::new("remote"))
        .mut_args(|arg| arg.env(None))
        .try_get_matches_from(std::iter::once("remote").chain(args.iter().copied()))?;
    Ok(Options::from_arg_matches(&matches)?)
}

#[test]
fn android_forwards_only_local_video_prompts_across_reads() -> Result<()> {
    let mut prompts = PlaybackPrompts { line: Vec::new(), output: Vec::new() };
    let hint = format!("{}http://127.0.0.1:5017/video.mp4\n", android::PLAYBACK_PROMPT);
    prompts.write_all(b"unrelated terminal output\n")?;
    prompts.write_all(hint.replace("5017", "65536").as_bytes())?;
    prompts.write_all(hint.replace("/video.mp4", "/video.mp4?token=private").as_bytes())?;
    prompts.write_all(&hint.as_bytes()[..5])?;
    prompts.write_all(&hint.as_bytes()[5..])?;
    assert_eq!(prompts.output, hint.as_bytes());
    Ok(())
}

fn fixture() -> Value {
    let record = |rounds: Value| {
        json!({
            "version": "1.0.0", "time": "2026-01-01-120000", "commit": "abc",
            "conditions": {}, "rounds": rounds
        })
    };
    json!({
        "package": record(json!([{"values":{"Installer MB":21.8}}])),
        "startup": record(json!([{"values":{"Window ms":140}},{"values":{"Window ms":160}}])),
        "idle": record(json!([{"values":{"CPU %":0.4, "Memory MB":110.2}}])),
        "opening": record(json!([{"values":{"Media to frame ms":62.5}}]))
    })
}

#[test]
fn defaults_and_transport_selection() -> Result<()> {
    let linux = parse(&["--host-os", "linux"])?;
    let mac = parse(&["--host-os", "macos"])?;
    assert_eq!(linux.plans()?[0].profile, "linux-x86_64-weston");
    assert_eq!(mac.plans()?[0].profile, "macos-aarch64-native");
    for (target, os) in [
        (Target::MacosSsh, "linux"),
        (Target::TvosSim, "linux"),
        (Target::IosSim, "linux"),
        (Target::WindowsVm, "linux"),
        (Target::Android, "linux"),
        (Target::LinuxWeston, "macos"),
    ] {
        assert!(linux.plan(target, os).is_err());
    }
    let args = parse(&[
        "--targets",
        "all",
        "--host-os",
        "linux",
        "--ssh-host",
        "mac.example",
        "--ssh-repo",
        "~/src/giligili",
        "--linux-host",
        "linux.example",
        "--linux-repo",
        "/srv/giligili",
        "--win-vm",
        "windows-test",
        "--win-repo",
        r"D:\work\giligili",
        "--android-serial",
        "emulator-5588",
        "--engine",
        "mpv",
        "--only",
        "startup,idle",
        "--runs",
        "2",
    ])?;
    let plans = args.plans()?;
    assert_eq!(plans.len(), 7);
    assert_eq!(plans[0].label(), "local");
    assert_eq!(plans[2].label(), "ssh:mac.example");
    assert_eq!(plans[3].label(), "qga:windows-test");
    assert_eq!(
        args.plan(Target::WindowsVm, "macos")?.label(),
        "ssh:linux.example+qga:windows-test"
    );
    assert_eq!(plans[4].profile, "android-emulator-5588-mpv");
    assert_eq!(plans[4].args[..3], ["android", "--serial", "emulator-5588"]);
    assert_eq!(plans[5].args[0], "tvos");
    assert_eq!(plans[6].args[0], "ios");
    let phone = parse(&[
        "--targets",
        "android,android",
        "--host-os",
        "linux",
        "--android-device=--ace3",
    ])?;
    assert_eq!(phone.plans()?.len(), 1);
    assert_eq!(phone.plans()?[0].profile, "android-ace3-exo");
    Ok(())
}

#[test]
fn rejects_invalid_or_ambiguous_remote_arguments() -> Result<()> {
    for args in [
        &["--targets", "unknown"][..],
        &["--targets", "linux-local,linux-weston", "--profile", "single"],
        &[
            "--targets",
            "android",
            "--android-device",
            "ace3",
            "--android-serial",
            "emulator-5588",
        ],
        &["--targets", "android", "--android-device=--help"],
        &["--targets", "android", "--android-serial", "usb"],
        &["--remote-env", "BAD"],
        &["--remote-env", "1BAD=x"],
        &["--remote-env", "NAME=bad\nvalue"],
        &["--win-user", "bad\nuser"],
        &[
            "--targets",
            "macos-ssh",
            "--host-os",
            "linux",
            "--ssh-host=-oProxyCommand",
            "--ssh-repo",
            "~/repo",
        ],
    ] {
        let opts = parse(args)?;
        assert!(opts.plans().is_err(), "{args:?}");
    }
    Ok(())
}

#[test]
fn ssh_keeps_env_and_paths_quoted_and_imports_reports() -> Result<()> {
    let args = parse(&[
        "--targets",
        "ios-sim",
        "--host-os",
        "linux",
        "--ssh-host",
        "mac.example",
        "--ssh-repo",
        "~/src/my repo",
        "--remote-env",
        "CARGO_PROFILE_DIST_LTO=thin",
        "--remote-env",
        "CUSTOM_FLAG=hello '$world'",
        "--baseline",
        "--only",
        "startup,idle",
    ])?;
    let tmp = tempfile::tempdir()?;
    let store = PerfStore::new(tmp.path(), false);
    let mut calls = 0;
    let mut simulate = |cmd: &mut Command, op| {
        calls += 1;
        assert_eq!(cmd.get_program(), "ssh");
        let raw = cmd.get_args().last().unwrap().to_str().unwrap();
        assert!(raw.contains(r#""$HOME"/"#));
        let argv = shlex::split(raw).unwrap();
        match op {
            Operation::Measure => {
                assert_eq!(
                    &argv[..10],
                    &[
                        "cd",
                        "$HOME/src/my repo",
                        "&&",
                        "env",
                        "CARGO_PROFILE_DIST_LTO=thin",
                        "CUSTOM_FLAG=hello '$world'",
                        "cargo",
                        "xtask",
                        "perf",
                        "ios"
                    ]
                );
                Ok(Vec::new())
            }
            Operation::Fetch => {
                assert_eq!(argv, ["cat", "$HOME/src/my repo/outputs/perf/latest/ios-sim.json"]);
                Ok(serde_json::to_vec(&fixture())?)
            }
            _ => bail!("unexpected operation"),
        }
    };
    let report = args.plans()?[0].collect(&store, &args, &mut simulate)?;
    assert_eq!(calls, 2);
    assert_eq!(summary(&store.load_baseline("ios-sim")?), summary(&report));
    let (scenes, info) = summary(&report);
    assert_eq!(scenes, "package,startup,idle,opening");
    assert_eq!(info, "pkg=21.8MB, start=150.0ms, idle=0.4%/110.2MB, open=62.5ms");
    let rows = [[
        "ios-sim".into(),
        "ios-sim".into(),
        "local".into(),
        "ok".into(),
        scenes,
        info,
    ]];
    assert!(table(&rows).contains("start=150.0ms"));
    Ok(())
}

#[test]
fn local_mobile_import_updates_baseline_only_after_success() -> Result<()> {
    let args = parse(&[
        "--targets",
        "android",
        "--host-os",
        "linux",
        "--android-serial",
        "emulator-5588",
        "--baseline",
    ])?;
    let tmp = tempfile::tempdir()?;
    let store = PerfStore::new(tmp.path(), false);
    let plan = &args.plans()?[0];
    super::super::report::save(&store.latest_path(&plan.profile), &serde_json::from_value(fixture())?)?;
    assert!(
        plan.collect(&store, &args, &mut |_, _| bail!("collector failed"))
            .is_err()
    );
    assert!(store.load_baseline(&plan.profile)?.is_empty());
    let report = plan.collect(&store, &args, &mut |cmd, _| {
        assert_eq!(cmd.get_args().nth(1).unwrap(), "android");
        Ok(vec![])
    })?;
    assert_eq!(summary(&store.load_baseline(&plan.profile)?), summary(&report));
    Ok(())
}

fn payload(cmd: &Command) -> Value {
    let arg = cmd.get_args().last().unwrap().to_str().unwrap();
    if cmd.get_program() == "ssh" {
        serde_json::from_str(shlex::split(arg).unwrap().last().unwrap()).unwrap()
    } else {
        serde_json::from_str(arg).unwrap()
    }
}

#[test]
fn windows_guest_polls_reads_chunks_and_closes_before_import() -> Result<()> {
    let args = parse(&[
        "--targets",
        "windows-vm",
        "--host-os",
        "linux",
        "--win-vm",
        "windows-test",
        "--win-repo",
        r"D:\work\giligili",
        "--win-user",
        "alice",
        "--remote-env",
        "FLAG=quoted 'text'",
        "--only",
        "startup,idle",
        "--runs",
        "2",
    ])?;
    let tmp = tempfile::tempdir()?;
    let store = PerfStore::new(tmp.path(), false);
    let bytes = serde_json::to_vec(&fixture())?;
    let mut steps = 0;
    let mut simulate = |cmd: &mut Command, op| {
        assert_eq!(cmd.get_program(), "virsh");
        let request = payload(cmd);
        steps += 1;
        let data = match (request["execute"].as_str().unwrap(), steps) {
            ("guest-exec", 1) => {
                let encoded = request["arguments"]["arg"][5].as_str().unwrap();
                let script_bytes = STANDARD.decode(encoded)?;
                let words = script_bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect::<Vec<_>>();
                let script = String::from_utf16(&words)?;
                let data = script.lines().next().unwrap().split('\'').nth(1).unwrap();
                let config: Value = serde_json::from_slice(&STANDARD.decode(data)?)?;
                assert_eq!(config["user"], "alice");
                assert_eq!(config["env"][0], "FLAG=quoted 'text'");
                assert_eq!(
                    config["args"],
                    json!([
                        "--profile",
                        "windows-x86_64-vm",
                        "--only",
                        "startup,idle",
                        "--runs",
                        "2"
                    ])
                );
                assert!(script.contains("-LogonType Interactive"));
                json!({"pid":42})
            }
            ("guest-exec-status", 2) => {
                assert_eq!(request["arguments"]["pid"], 42);
                json!({"exited":true,"exitcode":0})
            }
            ("guest-file-open", 3) => {
                assert_eq!(
                    request["arguments"]["path"],
                    r"D:\work\giligili\outputs\perf\latest\windows-x86_64-vm.json"
                );
                json!(88)
            }
            ("guest-file-read", 4 | 5) => {
                assert_eq!(request["arguments"]["handle"], 88);
                let part = if steps == 4 { &bytes[..25] } else { &bytes[25..] };
                json!({"count":part.len(),"buf-b64":STANDARD.encode(part),"eof":steps == 5})
            }
            ("guest-file-close", 6) => {
                assert!(matches!(op, Operation::Close));
                assert!(!store.latest_path("windows-x86_64-vm").exists());
                json!({})
            }
            _ => bail!("unexpected guest operation"),
        };
        Ok(serde_json::to_vec(&json!({"return":data}))?)
    };
    let report = args.plans()?[0].collect(&store, &args, &mut simulate)?;
    assert_eq!(steps, 6);
    assert_eq!(summary(&report), summary(&store.load_latest("windows-x86_64-vm")?));
    Ok(())
}

#[test]
fn failed_guest_file_read_still_closes_handle_over_ssh() -> Result<()> {
    let args = parse(&[
        "--targets",
        "windows-vm",
        "--host-os",
        "macos",
        "--linux-host",
        "linux.example",
        "--win-vm",
        "windows-test",
        "--win-repo",
        r"D:\work\giligili",
    ])?;
    let tmp = tempfile::tempdir()?;
    let store = PerfStore::new(tmp.path(), false);
    let mut closed = false;
    let mut simulate = |cmd: &mut Command, op| {
        assert_eq!(cmd.get_program(), "ssh");
        let request = payload(cmd);
        let data = match request["execute"].as_str().unwrap() {
            "guest-exec" => json!({"pid":42}),
            "guest-exec-status" => json!({"exited":true,"exitcode":0}),
            "guest-file-open" => json!(88),
            "guest-file-read" => bail!("read error"),
            "guest-file-close" => {
                assert_eq!(request["arguments"]["handle"], 88);
                assert!(matches!(op, Operation::Close));
                closed = true;
                json!({})
            }
            _ => bail!("unexpected guest operation"),
        };
        Ok(serde_json::to_vec(&json!({"return":data}))?)
    };
    assert!(args.plans()?[0].collect(&store, &args, &mut simulate).is_err());
    assert!(closed);
    Ok(())
}
