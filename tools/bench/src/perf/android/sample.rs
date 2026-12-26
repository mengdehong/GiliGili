use super::{Device, PACKAGE, Logs, frames::Frames, parse, mobile};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Default)]
struct Sampler {
    frames: Frames,
    logs: Logs,
    previous: Option<(u64, u64, Instant)>,
    pid: Option<u32>,
    generation: u64,
}

impl Sampler {
    fn cpu(
        &self,
        d: &Device,
        pid: u32,
        proc: Option<(u64, u64, Instant)>,
        hz: Option<u64>,
        baseline: bool,
    ) -> Value {
        if let (Some((old, start, at)), Some((ticks, current, now)), Some(hz)) =
            (self.previous, proc, hz)
            && start == current
            && old <= ticks
            && now > at
        {
            let window = (now - at).as_secs_f64();
            return json!({"single_core_percent":(ticks-old) as f64/hz as f64/window*100.0,
                "source":"proc","window_s":window});
        }
        if !baseline || proc.is_none() {
            if let Some(cpu) = d.top(pid) {
                return json!({"single_core_percent":cpu,"source":"top_estimate","window_s":null});
            }
            if let Some(cpu) = parse::cpuinfo(&d.read(&["shell", "dumpsys", "cpuinfo"]), pid) {
                return json!({"single_core_percent":cpu,"source":"cpuinfo_estimate","window_s":null});
            }
        }
        unavailable_cpu()
    }

    fn sample(&mut self, d: &Device, profile: &str, hz: Option<u64>, baseline: bool) -> Result<Value> {
        let before = Instant::now();
        let calls = d.collector()["adb_calls"].as_u64().unwrap_or_default();
        d.verify()?;
        let pid = d.pid();
        let mut state = d.state(pid.is_some());
        let refresh = d.refresh();
        let process = pid
            .zip(hz)
            .and_then(|(pid, _)| d.process(pid))
            .map(|(ticks, start)| (ticks, start, Instant::now()));
        let changed =
            pid != self.pid || process.zip(self.previous).is_some_and(|(new, old)| new.1 != old.1);
        if changed {
            *self = Self {
                pid,
                generation: self.generation + 1,
                ..Self::default()
            };
        }
        let reset = baseline || changed;
        let mut memory = String::new();
        let mut gfx = String::new();
        let mut events = Vec::new();
        let mut cpu = unavailable_cpu();
        let mut log_limit = false;
        if let Some(pid) = pid {
            cpu = self.cpu(d, pid, process, hz, baseline);
            self.previous = process;
            memory = if profile == "objects" {
                d.read(&["shell", "dumpsys", "meminfo", PACKAGE])
            } else {
                d.read(&["shell", "dumpsys", "meminfo", "--local", PACKAGE])
            };
            if profile != "passive" {
                gfx = d.read(&["shell", "dumpsys", "gfxinfo", PACKAGE, "framestats"]);
            }
            let logs = d.logs(pid);
            log_limit = logs.lines().count() >= 500;
            events = self.logs.consume(&logs, reset);
        }
        let ui = self.frames.consume(&gfx, refresh["hz"].as_f64(), reset);
        let thermal = d.thermal();
        for field in ["phase", "playing", "released"] {
            state[field] = self.logs.state[field].clone();
        }
        let calls = d.collector()["adb_calls"].as_u64().unwrap_or_default() - calls;
        ensure!(!mobile::interrupted(), "interrupted");
        Ok(
            json!({"process_generation":self.generation,"process_changed":changed,"state":state,
            "cpu":cpu,"memory":parse::parse_memory(&memory),"ui":ui,"refresh":refresh,"thermal":thermal,
            "media_events":events,"log_window_limit_reached":log_limit,
            "collection":{"wall_ms":before.elapsed().as_secs_f64()*1000.0,"adb_calls":calls}}),
        )
    }
}

fn unavailable_cpu() -> Value {
    json!({"single_core_percent":null,"source":"unavailable","window_s":null})
}

pub(super) fn collect(
    d: &Device,
    profile: &str,
    duration: f64,
    interval: f64,
    rows: &mut Vec<Value>,
    mut checkpoint: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    let hz = d.tick_hz();
    let mut sampler = Sampler::default();
    let origin = Instant::now();
    let elapsed = || origin.elapsed().as_secs_f64();
    let mut next = 0.0_f64;
    loop {
        let baseline = rows.is_empty();
        if !baseline {
            mobile::sleep((next.min(duration) - elapsed()).max(0.0))?;
        }
        let mut row = sampler.sample(d, profile, hz, baseline)?;
        row["baseline"] = json!(baseline);
        row["time_s"] = json!(if baseline { 0.0 } else { elapsed() });
        if let Some(previous) = rows.last() {
            row["state_changed"] = json!(row["state"] != previous["state"]);
            if ["app", "screen"]
                .iter()
                .any(|&field| row["state"][field] != previous["state"][field])
            {
                eprintln!("测量状态变化，应用 {}，屏幕 {}", row["state"]["app"], row["state"]["screen"]);
            }
        }
        checkpoint(&row)?;
        rows.push(row);
        let now = elapsed();
        if now >= duration {
            return Ok(());
        }
        next += interval;
        if baseline || next < now {
            next = now + interval;
        }
    }
}

pub(super) fn startup(
    d: &Device,
    kind: &str,
    warm_mode: &str,
    runs: u32,
    settle: f64,
    rows: &mut Vec<Value>,
) -> Result<()> {
    let cold = kind == "cold";
    let expected = if !cold && warm_mode == "resume" {
        "hot"
    } else {
        kind
    };
    if !cold && d.pid().is_none() {
        d.start(false)?;
        mobile::sleep(settle)?;
    }
    for index in 1..=runs {
        if cold {
            d.stop()?;
        }
        let pid = d.pid();
        let process = pid.and_then(|pid| d.process(pid));
        let state = d.state(pid.is_some());
        let uptime = || parse::uptime(&d.read(&["shell", "cat", "/proc/uptime"]));
        let boot_before = uptime();
        let start = Instant::now();
        let mut row = d.start(expected == "warm")?;
        let wall = start.elapsed().as_secs_f64() * 1000.0;
        let boot_after = uptime();
        let after = d.pid();
        let identity = process.zip(after.and_then(|pid| d.process(pid)));
        let same = pid.is_some() && pid == after && identity.is_none_or(|(old, new)| old.1 == new.1);
        let screen = parse::state(&d.read(&["shell", "dumpsys", "power"]), "", after.is_some());
        let valid = row["status"] == "ok"
            && row["launch_state"] == expected
            && state["screen"] == "on"
            && screen["screen"] == "on"
            && after.is_some()
            && if cold { pid.is_none() } else { same };
        row["round"] = json!(index);
        row["command_wall_ms"] = json!(wall);
        row["same_process"] = json!(same);
        row["screen_before"] = state["screen"].clone();
        row["screen_after"] = screen["screen"].clone();
        row["process_identity_check"] = json!(if identity.is_some() {
            "pid_and_start_ticks"
        } else {
            "pid_only"
        });
        row["activity_transition"] = json!(match row["launch_state"].as_str() {
            Some("cold") => "process_started",
            Some("warm") => "activity_created",
            Some("hot") => "activity_reused",
            _ => "unknown",
        });
        row["foreground_before"] = json!(state["app"] == "foreground");
        row["valid_for_requested_kind"] = json!(valid);
        row["home"] = Value::Null;
        rows.push(row);
        mobile::sleep(settle)?;
        if valid
            && expected != "hot"
            && let Some(pid) = after
            && let Some(row) = rows.last_mut()
        {
            row["home"] = json!(parse::home(&d.launch_log(pid), boot_before, boot_after, cold));
        }
    }
    Ok(())
}
