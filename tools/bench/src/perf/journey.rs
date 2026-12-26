use super::{
    android::{self, ACTIVITY, Device, Logs, PACKAGE, Target},
    mobile,
};
use anyhow::{Context, Result, ensure, bail};
use clap::Args;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashMap, time::Instant};

#[derive(Args)]
pub(super) struct Options {
    #[command(flatten)]
    target: Target,
    #[arg(long, value_parser=clap::value_parser!(u64).range(1..=86400000), help="历史记录首条视频的精确时长（毫秒）")]
    history_first_ms: u64,
    #[arg(long, default_value_t = 1920)]
    width: u32,
    #[arg(long, default_value_t = 1080)]
    height: u32,
    #[arg(long,default_value_t=50,value_parser=clap::value_parser!(u32).range(10..=600))]
    seconds: u32,
}

fn focused(raw: &str) -> bool {
    raw.lines().any(|line| {
        line.trim()
            .strip_prefix("mCurrentFocus=Window{")
            .and_then(|s| s.strip_suffix('}'))
            .filter(|s| !s.contains(['{', '}']))
            .and_then(|s| s.rsplit_once(char::is_whitespace))
            .is_some_and(|(_, activity)| activity == ACTIVITY)
    })
}

fn controls(raw: &str) -> Result<HashMap<String, (u32, u32)>> {
    let (_, tree) = raw.split_once("<hierarchy").context("ui_missing")?;
    let (tree, _) = tree.split_once("</hierarchy>").context("ui_missing")?;
    let xml = format!("<hierarchy{tree}</hierarchy>");
    let doc = roxmltree::Document::parse(&xml).map_err(|_| anyhow::anyhow!("ui_unreadable"))?;
    let rect = Regex::new(r"^\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]$")?;
    let mut result = HashMap::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("node")) {
        if node.attribute("package") != Some(PACKAGE) || node.attribute("enabled") != Some("true") {
            continue;
        }
        let name = node.attribute("resource-id").unwrap_or_default();
        if !matches!(
            name,
            "nav-mine"
                | "mine-history"
                | "rail-account"
                | "history-heading"
                | "video-card-0"
                | "player-play"
                | "player-unmute"
                | "player"
                | "videos"
                | "rail-home"
        ) {
            continue;
        }
        let Some(bounds) = node.attribute("bounds").and_then(|s| rect.captures(s)) else {
            continue;
        };
        let [x1, y1, x2, y2] = bounds.extract().1.map(|n| n.parse::<u32>().unwrap_or(u32::MAX));
        if x1 < x2 && y1 < y2 && x2 <= 16384 && y2 <= 16384 {
            ensure!(
                result.insert(name.to_owned(), ((x1 + x2) / 2, (y1 + y2) / 2)).is_none(),
                "ambiguous_control"
            );
        }
    }
    Ok(result)
}

struct State {
    time: f64,
    position: u64,
    duration: u64,
    data: Value,
}

#[derive(Default)]
struct Playback {
    state: Option<State>,
    frame: Value,
    overlays: Vec<u64>,
}

fn playback(logs: &str) -> Playback {
    let mut result = Playback::default();
    for line in logs.lines() {
        if let Some((time, data)) = android::parse_log_line(line) {
            if data["kind"] == "first_frame" {
                result.frame = data;
            } else if data["kind"] == "media_state" {
                let field = |key| {
                    line.split_ascii_whitespace()
                        .find_map(|part| part.strip_prefix(key)?.parse::<u64>().ok())
                };
                if let (Some(position), Some(duration)) = (field("position="), field("duration=")) {
                    result.state = Some(State { time, data, position, duration });
                }
            }
        } else if let Some((_, fields)) =
            line.split_once("ui_nsh::features::player::layers: overlay id=")
            && let Some((id, rest)) = fields.split_once(" count=")
            && id.parse::<u64>().is_ok()
        {
            let count = rest
                .split_once(" captions=")
                .filter(|(_, n)| n.parse::<u64>().is_ok())
                .map_or(rest, |(n, _)| n);
            if let Ok(n) = count.parse() {
                result.overlays.push(n);
            }
        }
    }
    result
}

#[derive(Clone, Copy)]
struct Clock {
    uptime: f64,
    ticks: u64,
    start: u64,
}

impl Clock {
    fn cpu(self, next: Self, hz: u64) -> Result<f64> {
        ensure!(
            self.start == next.start
                && self.ticks <= next.ticks
                && self.uptime < next.uptime
                && self.uptime.is_finite()
                && next.uptime.is_finite()
                && hz > 0,
            "process_or_clock_changed"
        );
        Ok((next.ticks - self.ticks) as f64 * 100. / hz as f64 / (next.uptime - self.uptime))
    }
}

struct Journey {
    device: Device,
    pid: u32,
    hz: u64,
}

impl Journey {
    fn guard(&self) -> Result<()> {
        self.device.verify()?;
        ensure!(self.device.pid() == Some(self.pid), "process_changed");
        let window = self
            .device
            .capture(&["shell", "dumpsys window | grep -F mCurrentFocus="])?;
        ensure!(focused(&window), "foreground_changed");
        Ok(())
    }

    fn keys(&self, key: &str, count: usize) -> Result<()> {
        ensure!(
            matches!(key, "4" | "21" | "126" | "127") && (1..=30).contains(&count),
            "unavailable_key"
        );
        self.guard()?;
        let mut command = vec!["shell", "input", "keyevent"];
        command.extend(std::iter::repeat_n(key, count));
        self.device.capture(&command)?;
        Ok(())
    }

    fn visible(&self, names: &[&str]) -> Result<(u32, u32)> {
        self.guard()?;
        let nodes = controls(&self.device.capture(&["exec-out", "uiautomator", "dump", "/dev/tty"])?)?;
        self.guard()?;
        ensure!(names.iter().all(|name| nodes.contains_key(*name)), "unexpected_controls");
        Ok(nodes[names[0]])
    }

    fn activate(&self, name: &str, other: &str) -> Result<()> {
        let (x, y) = self.visible(&[name, other])?;
        self.device
            .capture(&["shell", "input", "tap", &x.to_string(), &y.to_string()])?;
        Ok(())
    }

    fn ready(&self, playing: bool, at_start: bool) -> Result<(State, Value, Vec<u64>)> {
        let start = Instant::now();
        while start.elapsed().as_secs() < 18 {
            self.guard()?;
            let p = playback(&self.device.logs(self.pid));
            if let Some(state) = p.state {
                ensure!(state.data["phase"] != "error", "media_error");
                if state.duration > 0
                    && state.data["phase"] == "ready"
                    && state.data["released"] == false
                {
                    ensure!(playing || state.data["playing"] == false, "autoplay_enabled");
                    if state.data["playing"] == playing && (!at_start || state.position <= 500) {
                        return Ok((state, p.frame, p.overlays));
                    }
                }
            }
            mobile::sleep(0.2)?;
        }
        bail!("unexpected_media_state")
    }

    fn prepare(&self, label: &str, options: &Options, startup: Value) -> Result<Value> {
        self.guard()?;
        mobile::sleep(0.9)?;
        let account = if matches!(label, "GiliGiliTV" | "GiliGiliTablet") {
            "rail-account"
        } else {
            "nav-mine"
        };
        self.activate(account, "rail-home")?;
        self.activate("mine-history", account)?;
        mobile::sleep(0.55)?;
        self.activate("video-card-0", "history-heading")?;
        let (state, frame, _) = self.ready(false, false)?;
        self.visible(&["player", "player-unmute", "player-play"])?;
        ensure!(
            state.duration == options.history_first_ms
                && frame["width"] == options.width
                && frame["height"] == options.height,
            "different_sample_or_resolution"
        );
        if state.position > 0 {
            self.keys("21", state.position.div_ceil(10000).min(30) as usize)?;
            mobile::sleep(0.6)?;
        }
        let (state, _, overlay) = self.ready(false, true)?;
        Ok(
            json!({"startup":startup,"frame":frame,"at_start_ms":state.position,"overlay_start_count":overlay.last()}),
        )
    }

    fn refresh(&self) -> Value {
        android::parse_refresh(
            &self.device.read(&["shell", "dumpsys", "SurfaceFlinger", "--latency"]),
            "",
        )
    }

    fn snapshot(&self) -> Result<Value> {
        self.guard()?;
        Ok(json!({
            "memory":android::parse_memory(&self.device.read(&["shell","dumpsys","meminfo",PACKAGE])),
            "thermal":android::parse_thermal(&self.device.read(&["shell","dumpsys","thermalservice"])),
            "refresh":self.refresh()
        }))
    }

    fn clock(&self) -> Result<Clock> {
        let raw = self.device.capture(&[
            "shell",
            &format!("read now idle < /proc/uptime && echo $now && cat /proc/{}/stat", self.pid),
        ])?;
        let (at, stat) = raw.split_once('\n').context("process_stats_unavailable")?;
        let (ticks, start) = android::parse_proc(stat).context("process_stats_unavailable")?;
        Ok(Clock { uptime: at.trim().parse()?, ticks, start })
    }

    fn sample(&self, duration: u32) -> Result<Value> {
        let before = self.snapshot()?;
        let mut history = Logs::default();
        history.consume(&self.device.logs(self.pid), true);
        self.keys("126", 1)?;
        let (active, _, _) = self.ready(true, false)?;
        ensure!(active.position <= 1000, "unexpected_start");
        self.guard()?;
        let origin = Instant::now();
        let first = self.clock()?;
        let mut previous = first;
        let mut rows = Vec::new();
        for i in 1..=duration {
            mobile::sleep((f64::from(i) - origin.elapsed().as_secs_f64()).max(0.))?;
            let now = self.clock()?;
            let hz = if i % 5 == 0 {
                self.guard()?;
                self.refresh()["hz"].as_f64()
            } else {
                None
            };
            rows.push(json!({"s":((now.uptime-first.uptime)*1000.).round()/1000.,"sf_hz":hz,"cpu_percent_single_core":previous.cpu(now,self.hz)?}));
            previous = now;
        }
        self.keys("127", 1)?;
        mobile::sleep(0.35)?;
        let logs = self.device.logs(self.pid);
        let mut events = history.consume(&logs, false);
        let paused = playback(&logs);
        let last = paused
            .state
            .filter(|s| s.data["playing"] == false && s.data["phase"] == "ready")
            .context("pause_not_observed")?;
        let after = self.snapshot()?;
        self.keys("4", 1)?;
        mobile::sleep(0.6)?;
        events.extend(history.consume(&self.device.logs(self.pid), false));
        let buffering = events.iter().any(|e| e["phase"] == "buffering");
        let errors = events.iter().any(|e| e["kind"] == "error");
        let release = events.iter().rev().find(|e| e["kind"] == "release");
        let elapsed = last.time - active.time;
        let advanced = (last.position as f64 - active.position as f64) / 1000.;
        let duration = f64::from(duration);
        let faithful = (advanced - elapsed).abs() < 0.4_f64.max(0.015 * duration)
            && (elapsed - duration).abs() < 1.5;
        let stats = |key: &str| android::distribution(rows.iter().filter_map(|row| row[key].as_f64()));
        Ok(
            json!({"before":before,"after":after,"frames":release,"media_events":events,"ticks_per_s":self.hz,
            "clock_duration_s":previous.uptime-first.uptime,"media_advanced_s":advanced,"overlay_windows":paused.overlays,
            "buffering":buffering,"continuous_1x":faithful && !buffering && !errors && release.is_some(),
            "mean_cpu":first.cpu(previous,self.hz)?,"per_second_cpu":stats("cpu_percent_single_core"),
            "refresh_hz":stats("sf_hz"),"observations":rows}),
        )
    }

    fn pause_if_active(&mut self) {
        self.device.cleanup_mode();
        if self.guard().is_ok()
            && playback(&self.device.logs(self.pid))
                .state
                .is_some_and(|s| s.data["playing"] == true)
        {
            let _ = self.keys("127", 1);
        }
    }
}

pub(super) fn run(options: Options) -> Result<()> {
    let device = Device::new(&options.target)?;
    let label = device.verify()?;
    let hz = device.tick_hz().context("tick_frequency_missing")?;
    device.stop()?;
    device.verify()?;
    device.capture(&["shell", "input", "keyevent", "224"])?;
    let startup = device.start(false)?;
    let pid = device.pid().context("missing_process")?;
    let mut journey = Journey { device, pid, hz };
    let result = (|| {
        let preparation = journey.prepare(&label, &options, startup)?;
        let playback = journey.sample(options.seconds)?;
        let (id, dir) = android::allocate()?;
        let report = json!({"schema":1,"id":id,"mode":"history","device":label,"preparation":preparation,"playback":playback});
        serde_json::to_writer_pretty(android::private_file(&dir.join("report.json"))?, &report)?;
        println!(
            "已保存 {id} · continuous={} mean_cpu={:.2}",
            playback["continuous_1x"], playback["mean_cpu"]
        );
        Ok(())
    })();
    if result.is_err() {
        journey.pause_if_active();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_requires_the_current_window_and_unique_visible_controls() -> Result<()> {
        assert!(focused(&format!("  mCurrentFocus=Window{{12 u0 {ACTIVITY}}}\n")));
        for other in [
            format!("mFocusedApp={ACTIVITY}"),
            format!("mCurrentFocus=Window{{x prefix{ACTIVITY}}}"),
            format!("mCurrentFocus=Window{{x other}}\n{ACTIVITY}"),
        ] {
            assert!(!focused(&other));
        }
        let node = r#"<node package="io.github.giligili" resource-id="player-play" enabled="true" bounds="[9,33][120,302]" text="private"/>"#;
        let other = node.replace(PACKAGE, "other");
        let off = node.replace("true", "false");
        let nodes = controls(&format!("<hierarchy>{node}{other}{off}</hierarchy>done"))?;
        assert_eq!(nodes, HashMap::from([("player-play".into(), (64, 167))]));
        assert!(controls(&format!("<hierarchy>{node}{node}</hierarchy>")).is_err());
        Ok(())
    }

    #[test]
    fn cpu_is_single_core_and_process_scoped() -> Result<()> {
        let a = Clock { uptime: 11.5, ticks: 110, start: 90 };
        let b = Clock { uptime: 13., ticks: 310, start: 90 };
        assert!((a.cpu(b, 100)? - 133.333333).abs() < 1e-5);
        assert!(a.cpu(Clock { start: 91, ..b }, 100).is_err());
        assert!(a.cpu(a, 100).is_err());
        assert!(b.cpu(a, 100).is_err());
        Ok(())
    }

    #[test]
    fn extracts_timing_without_private_fields() {
        let prefix = "200.125 5 8 I nsh : ui_nsh::features::player::session:";
        let p = playback(&format!(
            "{prefix} first frame id=1 ms=112 size=640x360 decoder=synthetic candidate=0\n{prefix} media id=1 ready playing=false position=101 duration=9999 dropped=1 released=false\n{prefix} media id=1 ready playing=true position=799 duration=9999 dropped=1 released=false private\n200.125 5 8 I nsh : ui_nsh::features::player::layers: overlay id=1 count=78 captions=0"
        ));
        assert_eq!(p.frame["width"], 640);
        assert_eq!(p.overlays, [78]);
        let state = p.state.unwrap();
        assert_eq!((state.position, state.duration), (101, 9999));
        assert!(!state.data.to_string().contains("private"));
    }
}
