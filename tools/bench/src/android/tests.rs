use super::*;
use frames::Frames;
use serde_json::json;

#[test]
fn launch_filters_invalid_windows_and_private_fields() {
    let data = parse::start(
        "Status: ok\nLaunchState: WARM\nActivity: private\nThisTime: 12\nTotalTime: 34\nWaitTime: 56\n",
    );
    assert_eq!(
        data,
        json!({"status":"ok","launch_state":"warm","activity_ms":12,"total_ms":34,"wait_ms":56})
    );
    assert!(parse::start("Permission Denial")["total_ms"].is_null());
    assert_eq!(parse::uptime("391.24 2273.44\n"), Some(391240));
    assert_eq!(parse::uptime("391.24 private"), None);
    let line = "home boot=391249 source=snapshot prior=94 setup=21 ready=85 submitted=110";
    let page = parse::home(line, Some(391220), Some(391240), true).unwrap();
    assert_eq!(
        page,
        json!({"source":"snapshot","activity_setup_ms":21,"viewable_ms":85,
        "submitted_ms":110,"since_process_ms":204})
    );
    assert!(parse::home(line, Some(391220), Some(391240), false).unwrap()["since_process_ms"].is_null());
    assert!(parse::home(line, Some(391220), Some(391230), true).is_none());
    for text in [
        format!("{line}\n{line}"),
        format!("{line} token"),
        line.replace("snapshot", "other"),
        line.replace("85", "10"),
        line.replace("110", "78"),
    ] {
        assert!(parse::home(&text, Some(391220), Some(391240), true).is_none());
    }
    let starts = [
        json!({"total_ms":55,"valid_for_requested_kind":true,"home":page}),
        json!({"total_ms":0,"valid_for_requested_kind":false,"home":page}),
    ];
    let summary = inspect::summarize(&[], &starts);
    assert_eq!(summary["startup_total_ms"]["median"], 55.0);
    assert_eq!(summary["home_by_source"]["snapshot"]["submitted_ms"]["count"], 1);
    assert_eq!(summary["startup_excluded"], 1);
}

#[test]
fn process_cpu_fallbacks_are_pid_scoped() {
    let mut fields = ["0"; 24];
    fields[0] = "S";
    fields[11] = "125";
    fields[12] = "75";
    fields[19] = "123456";
    assert_eq!(
        parse_proc(&format!("999 (private (name) value) {}", fields.join(" "))),
        Some((200, 123456))
    );
    assert_eq!(parse_proc("1 (x) malformed"), None);
    let top =
        "PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ ARGS\n777 u0 20 0 0 0 0 S 125.5 1 0 private\n";
    assert_eq!(parse::top(top, 777), Some(125.5));
    assert_eq!(parse::top(top, 77), None);
    let cpu = "  4.2% 777/private.app: 2% user + 2.2% kernel\n";
    assert_eq!(parse::cpuinfo(cpu, 777), Some(4.2));
    assert_eq!(parse::cpuinfo(cpu, 77), None);
}

#[test]
fn device_statistics_omit_unavailable_fields_and_sensor_names() {
    let memory = parse_memory(
        "TOTAL PSS: 12,345 TOTAL RSS: 42,000 TOTAL SWAP PSS: 123\nNative Heap: 321\nJava Heap: 222\nGraphics: 111\nViews: 333   ViewRootImpl: 1\nAppContexts: 5 Activities: 2\nWebViews: 0",
    );
    assert_eq!(
        memory,
        json!({"pss_kib":12345,"rss_kib":42000,"swap_pss_kib":123,"native_heap_pss_kib":321,"java_heap_pss_kib":222,"graphics_pss_kib":111,"views":333,"view_roots":1,"app_contexts":5,"activities":2})
    );
    assert_eq!(parse_memory(" TOTAL 100 0 0 0 900")["pss_kib"], 100);
    assert!(
        parse_memory("WebViews: 8\nViews: ,")
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_null)
    );
    let thermal = parse_thermal(
        "Thermal Status: 2\nTemperature{mValue=39.5, mType=3, mName=private/path, mStatus=0}\nTemperature{mValue=41.0, mType=3, mName=secret, mStatus=1}",
    );
    assert_eq!(thermal, json!({"status":2,"temperature_c_max":{"skin":41.0}}));
    assert!(parse_thermal("Temperature{mValue=39.5, mType=3, mName=x, mStatus=6}")["status"].is_null());
    assert!((parse_refresh("16666666\n0 0 0", "")["hz"].as_f64().unwrap() - 60.0).abs() < 0.0001);
    assert_eq!(parse_refresh("0", "renderFrameRate 120.0")["hz"], 120.0);
    assert!(parse_refresh("permission denied", "")["hz"].is_null());
    let own = format!("mResumedActivity: ActivityRecord{{abc u0 {ACTIVITY}}}");
    assert_eq!(
        parse::state("mWakefulness=Awake", &own, true),
        json!({"screen":"on","app":"foreground"})
    );
    assert_eq!(
        parse::state("Display Power: state=OFF", "mResumedActivity: private.app/Home", true),
        json!({"screen":"off","app":"background"})
    );
    assert_eq!(parse::state("", "", false)["app"], "absent");
}

#[test]
fn frame_ring_uses_actual_deadlines_and_filters_duplicates() {
    let ring = "Flags,IntendedVsync,Vsync,FrameDeadline,FrameCompleted,\n\
        0,1000000000,1000000000,1016666667,1010000000,\n\
        0,1020000000,1020000000,1036666667,1040000000,\n\
        1,1040000000,1040000000,1056666667,1060000000,\n\
        0,1060000000,1060000000,1076666667,9223372036854775807,\n";
    let mut frames = Frames::default();
    let row = frames.consume(ring, None, false);
    assert_eq!(row["new_frames"], 2);
    assert_eq!(row["frame_duration_ms"]["median"], 15.0);
    assert_eq!(row["missed_deadline_frames"], 1);
    assert_eq!(frames.consume(ring, None, false)["new_frames"], 0);
    assert_eq!(Frames::default().consume(ring, None, true)["new_frames"], 0);
    let old = "Flags,IntendedVsync,FrameCompleted\n0,100000000,120000000\n";
    assert!(Frames::default().consume(old, None, false)["missed_deadline_frames"].is_null());
    assert_eq!(Frames::default().consume(old, Some(60.0), false)["missed_deadline_frames"], 1);
}

#[test]
fn gpu_histograms_use_process_deltas_without_guessing_overflow() {
    let info = |since, short, long| {
        let bins = (1..=25)
            .map(|i| format!("{i}ms={}", if i == 2 { short } else { 0 }))
            .collect::<Vec<_>>()
            .join(" ");
        let line = format!("GPU HISTOGRAM: {bins} 4950ms={long}");
        format!(
            "Stats since: {since}ns\n{line}\nTotal GPU memory usage:\n  456 bytes, 456 B\nProfile data in ms:\nWindow: private\nStats since: 77ns\n{line}\nTotal attached Views : 43\n"
        )
    };
    let mut frames = Frames::default();
    let first = frames.consume(&info(3, 10, 20), None, false);
    assert!(first["gpu_delta"].is_null());
    assert_eq!(first["hwui"], json!({"cpu_bytes":null,"gpu_bytes":456,"attached_views":43}));
    let second = frames.consume(&info(3, 28, 22), None, false);
    let third = frames.consume(&info(3, 29, 23), None, false);
    assert_eq!(
        frames::gpu_summary(&[
            json!({"ui":first}),
            json!({"ui":second}),
            json!({"ui":third,"state_changed":true})
        ]),
        json!({"intervals":1,"samples":20,"at_least_25ms":2,"p50_below_ms":2,"p95_below_ms":null})
    );
    for value in [
        info(3, 0, 0),
        info(4, 11, 21),
        info(4, 12, 22).replace("10ms=", "9ms="),
        info(4, 14, 24),
    ] {
        assert!(frames.consume(&value, None, false)["gpu_delta"].is_null());
    }
    assert!(frames.consume(&info(4, 15, 25), None, true)["gpu_delta"].is_null());
    let idle = frames.consume(&info(4, 15, 25), None, false);
    let empty = frames::gpu_summary(&[json!({"ui":idle})]);
    assert_eq!(empty["samples"], 0);
    assert!(empty["p50_below_ms"].is_null());
}

#[test]
fn logs_deduplicate_and_never_preserve_ids_or_free_text() {
    let line = "1790000000.125 111 222 I nsh: ui_nsh::features::player::session: first frame id=991 ms=3360 size=1920x1080 decoder=c2.android.avc.decoder candidate=0";
    let (time, event) = parse_log_line(line).unwrap();
    assert_eq!(time, 1790000000.125);
    assert_eq!(
        event,
        json!({"kind":"first_frame","latency_ms":3360,"width":1920,"height":1080,"candidate":0})
    );
    assert!(parse_log_line(&format!("{line} private")).is_none());
    assert!(parse_log_line("1.1 1 2 I GiliGiliMedia: error category=privateUser").is_none());
    let prefix = "1790000001.0 1 2 I GiliGiliMedia: release ";
    let suffix = " droppedFrames=2 firstFrameMs=120 retries=0 videoDecoder=mediacodec audioDecoder=aac";
    let mpv = parse_log_line(&format!("{prefix}mpv{suffix}")).unwrap().1;
    assert_eq!(mpv["engine"], "mpv");
    assert_eq!(mpv["first_frame_ms"], 120);
    assert!(mpv["rendered_frames"].is_null() && mpv["audio_buffers"].is_null());
    let exo = parse_log_line(&format!("{prefix}exo renderedFrames=100 audioBuffers=30{suffix}"))
        .unwrap()
        .1;
    assert_eq!(exo["rendered_frames"], 100);
    assert_eq!(exo["audio_buffers"], 30);
    let legacy=parse_log_line(&format!("{prefix}renderedFrames=100 droppedFrames=2 audioBuffers=30 firstFrameMs=-1 retries=0 videoDecoder=c2.example audioDecoder=c2.example")).unwrap().1;
    assert!(legacy["first_frame_ms"].is_null());
    assert_eq!(legacy["counter_scope"], "source_cumulative");
    let first = "1790000000.125 1 2 I nsh: ui_nsh::features::player::session: media id=123 ready playing=true position=900 duration=123456 dropped=2 released=false";
    let pair = format!("{first}\n{}", first.replace("ready playing=true", "buffering playing=false"));
    let mut logs = Logs::default();
    assert!(logs.consume(first, true).is_empty());
    let events = logs.consume(&pair, false);
    assert_eq!(events.len(), 1);
    assert!(events[0].get("position").is_none() && events[0].get("duration").is_none());
    assert_eq!(logs.state["playing"], false);
    assert!(logs.consume(&pair, false).is_empty());
}

#[test]
fn summaries_distinguish_transitions_unknowns_and_process_metrics() {
    let row = |screen: &str, changed: bool, hz: Option<f64>, cpu: u32| {
        let text = "Flags,IntendedVsync,FrameCompleted\n0,100000000,112000000\n";
        json!({"time_s":1,"state":{"app":"foreground","screen":screen,"playing":true},"process_generation":1,
            "state_changed":changed,"refresh":{"hz":hz},"cpu":{"source":"proc","single_core_percent":cpu},
            "memory":{"pss_kib":100000},"ui":Frames::default().consume(text,hz,false)})
    };
    let rows = [
        row("off", false, None, 5),
        row("on", true, Some(144.0), 90),
        row("on", false, Some(60.0), 10),
        row("on", false, None, 10),
        row("on", false, Some(120.0), 10),
    ];
    let summary = inspect::summarize(&rows, &[]);
    let segments = summary["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 2);
    assert!(segments[0]["ui_missed_deadline_frames"].is_null());
    assert!(segments[0]["refresh_hz_range"].is_null());
    assert_eq!(segments[1]["ui_deadline_classified_frames"], 2);
    assert_eq!(segments[1]["ui_missed_deadline_frames"], 1);
    assert_eq!(segments[1]["refresh_hz_range"], json!([60.0, 120.0]));
    assert_eq!(segments[1]["cpu_intervals_excluded_at_transition"], 1);
    assert_eq!(segments[1]["cpu_single_core_percent"]["proc"]["median"], 10.0);
    let round = aggregate(&rows).unwrap();
    assert_eq!(round.values["CPU %"], 10.0);
    assert_eq!(round.values["Memory MB"], 102.4);
}

#[test]
fn only_test_devices_and_sanctioned_playback_links_are_accepted() {
    let target = |serial: Option<&str>, ace3| Target {
        serial: serial.map(str::to_owned),
        ace3,
        adb_port: Some(5097),
    };
    assert!(Device::new(&target(Some("physical-serial"), false)).is_err());
    assert!(Device::new(&target(Some("emulator-5554"), true)).is_err());
    assert!(Device::new(&target(None, false)).is_err());
    let physical = Device::new(&target(None, true)).unwrap();
    assert!(physical.command().get_args().any(|s| s == "-d"));
    assert!(physical.capture(&["shell", "input", "keyevent", "HOME"]).is_err());
    let emulator = Device::new(&target(Some("emulator-5588"), false)).unwrap();
    assert!(emulator.command().get_args().any(|s| s == "-s"));
    assert!(emulator.command().get_envs().any(|(k, v)| k == "ANDROID_USER_HOME"
        && v.is_some_and(|path| {
            std::path::Path::new(path).ends_with("outputs/mobile/runtime/android")
        })));
    assert!(adb::allowed_url("https://www.bilibili.com/video/BV1GJ411x7h7"));
    for url in [
        "http://127.0.0.1:8080/video.mp4",
        "https://evil.example/video",
        "https://user:pass@www.bilibili.com/",
        "https://www.bilibili.com/x;id",
        "https://b23.tv/x&y",
        "https://b23.tv/x$(id)",
        "https://b23.tv/x y",
        "file:///tmp/video",
    ] {
        assert!(!adb::allowed_url(url));
    }
}

#[cfg(unix)]
fn fake_adb() -> Result<(tempfile::TempDir, Device)> {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir()?;
    let mut d = Device::new(&Target {
        serial: Some("emulator-5588".into()),
        ace3: false,
        adb_port: Some(5097),
    })?;
    d.adb = dir.path().join("adb");
    fs::write(
        &d.adb,
        r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
shift 4
echo "$*" >> calls
case "$*" in
    get-state) echo device ;;
    'emu avd name') cat avd; echo OK ;;
    'shell pidof '*) test -f running && echo 4321 ;;
    'shell am force-stop '*) test ! -f running || unlink running ;;
    'shell am start '*)
        touch running
        if test -f replace; then echo 200 > start_ticks; fi
        if test -f next_media_logs; then cat next_media_logs >> media_logs && rm next_media_logs; fi
        echo 'Status: ok'
        cat launch
        echo 'TotalTime: 185' ;;
    'shell dumpsys power') echo mWakefulness=Awake ;;
    'shell cat /proc/uptime') echo '391.24 1000.00' ;;
    'shell cat /proc/4321/stat') echo "4321 (app) S 0 0 0 0 0 0 0 0 0 0 100 10 0 0 0 0 0 0 $(cat start_ticks)" ;;
    'shell dumpsys thermalservice') echo 'Thermal Status: 2' ;;
    'shell dumpsys meminfo '*) echo 'TOTAL PSS: 100,000' ;;
    'shell getconf CLK_TCK') echo 100 ;;
    'logcat '*'GiliGiliMedia:I '* ) test -f media_logs && cat media_logs ;;
    'logcat '*'GiliGiliLaunch:I '* ) cat home ;;
esac
exit 0
"#,
    )?;
    fs::set_permissions(&d.adb, fs::Permissions::from_mode(0o700))?;
    fs::write(dir.path().join("avd"), "GiliGiliTablet\n")?;
    fs::write(dir.path().join("launch"), "LaunchState: COLD\n")?;
    fs::write(dir.path().join("start_ticks"), "100\n")?;
    Ok((dir, d))
}

#[cfg(unix)]
#[test]
fn mutations_recheck_device_and_remove_reverse_on_failure() -> Result<()> {
    let (dir, device) = fake_adb()?;
    let root = dir.path();
    std::fs::write(root.join("avd"), "GiliGiliTablet\nsecret\n")?;
    assert!(device.stop().is_err());
    std::fs::write(root.join("avd"), "GiliGiliTablet\n")?;
    assert_eq!(device.verify()?, "GiliGiliTablet");
    assert!(device.reverse(80, || Ok(())).is_err());
    assert!(device.reverse(18901, || cool_down(&device, 0, 0.0)).is_err());
    std::fs::write(root.join("avd"), "GiliGiliTV\n")?;
    assert!(device.start(true).is_err());
    let calls = std::fs::read_to_string(root.join("calls"))?;
    assert!(!calls.contains("shell am"));
    assert!(calls.contains("reverse tcp:18901 tcp:18901"));
    assert!(calls.contains("reverse --remove tcp:18901"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn cold_start_prefers_home_and_warm_start_requires_matching_launch_state() -> Result<()> {
    let (dir, device) = fake_adb()?;
    let root = dir.path();
    let mut rows = Vec::new();
    sample::startup(&device, "cold", "recreate", 1, 0.0, &mut rows)?;
    assert_eq!(rows[0]["valid_for_requested_kind"], true);
    assert!(rows[0]["home"].is_null());
    assert_eq!(rows[0]["total_ms"], 185);
    std::fs::write(
        root.join("home"),
        "home boot=391245 source=snapshot prior=50 setup=20 ready=90 submitted=140\n",
    )?;
    sample::startup(&device, "cold", "recreate", 1, 0.0, &mut rows)?;
    assert_eq!(rows[1]["home"]["submitted_ms"], 140);
    std::fs::write(root.join("launch"), "LaunchState: WARM\n")?;
    sample::startup(&device, "warm", "recreate", 1, 0.0, &mut rows)?;
    sample::startup(&device, "warm", "resume", 1, 0.0, &mut rows)?;
    assert_eq!(rows[2]["process_identity_check"], "pid_and_start_ticks");
    assert_eq!(rows[2]["valid_for_requested_kind"], true);
    assert_eq!(rows[3]["valid_for_requested_kind"], false);
    std::fs::write(root.join("replace"), "")?;
    sample::startup(&device, "warm", "recreate", 1, 0.0, &mut rows)?;
    assert_eq!(rows[4]["same_process"], false);
    assert_eq!(rows[4]["valid_for_requested_kind"], false);
    assert!(std::fs::read_to_string(root.join("calls"))?.contains("-f 0x10008000"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn passive_sampling_skips_window_and_remote_heap_queries() -> Result<()> {
    let (dir, device) = fake_adb()?;
    let root = dir.path();
    std::fs::write(root.join("running"), "")?;
    for mode in ["passive", "window", "objects"] {
        std::fs::write(root.join("calls"), "")?;
        let mut rows = Vec::new();
        sample::collect(&device, mode, 0.001, 1.0, &mut rows, |_| Ok(()))?;
        assert_eq!(rows[0]["memory"]["pss_kib"], 100000);
        assert!(rows[0]["ui"]["new_frames"].is_null());
        let calls = std::fs::read_to_string(root.join("calls"))?;
        assert_eq!(calls.contains("gfxinfo"), mode != "passive");
        assert_eq!(calls.contains("meminfo --local"), mode != "objects");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn playback_ignores_stale_state_across_rounds_and_scenes() -> Result<()> {
    let (dir, device) = fake_adb()?;
    let root = dir.path();
    let stale_ready = "1790000000.125 1 2 I nsh: ui_nsh::features::player::session: media id=1 ready playing=true position=900 duration=123456 dropped=0 released=false\n";
    let stale_first = "1790000000.200 1 2 I nsh: ui_nsh::features::player::session: first frame id=1 ms=350 size=1920x1080 decoder=c2.android.avc.decoder candidate=0\n";
    std::fs::write(root.join("running"), "")?;
    std::fs::write(root.join("media_logs"), format!("{stale_ready}{stale_first}"))?;

    assert!(playback(&device, None, true, 0.05, "http://127.0.0.1:18901/video.mp4", false).is_err());
    let calls = std::fs::read_to_string(root.join("calls"))?;
    assert!(calls.contains("shell am force-stop"));

    std::fs::write(root.join("calls"), "")?;
    std::fs::write(root.join("running"), "")?;
    std::fs::write(
        root.join("next_media_logs"),
        "1790000010.000 1 2 I nsh: ui_nsh::features::player::session: media id=2 ready playing=true position=0 duration=30000 dropped=0 released=false\n",
    )?;
    assert_eq!(
        playback(&device, None, true, 0.05, "http://127.0.0.1:18902/video.mp4", false)?,
        None
    );

    let url = "https://www.bilibili.com/video/BV1GJ411x7h7";
    std::fs::write(root.join("calls"), "")?;
    std::fs::write(root.join("running"), "")?;
    assert!(
        playback(&device, Some(url), true, 0.05, "http://127.0.0.1:18902/video.mp4", false).is_err()
    );
    let calls = std::fs::read_to_string(root.join("calls"))?;
    let stop_pos = calls.find("shell am force-stop").context("missing force-stop")?;
    let start_pos = calls.find("shell am start").context("missing start")?;
    assert!(stop_pos < start_pos);

    std::fs::write(root.join("running"), "")?;
    std::fs::write(
        root.join("next_media_logs"),
        "1790000020.000 1 2 I nsh: ui_nsh::features::player::session: first frame id=3 ms=420 size=3840x2160 decoder=c2.android.avc.decoder candidate=0\n",
    )?;
    assert_eq!(
        playback(&device, Some(url), true, 0.05, "http://127.0.0.1:18902/video.mp4", false)?,
        None
    );
    Ok(())
}
