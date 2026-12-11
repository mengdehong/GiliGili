use super::{Mode, Snapshot};
use crate::{
    adapters::{
        TargetName,
        chrome::{Browser, Page, VideoState},
    },
    platform::macos::{capture, observation::wait_until},
};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const WEB_PLAYER: &str = include_str!("player.js");

pub fn isolate_giligili(dir: &Path, mode: Mode) -> Result<tempfile::TempDir> {
    let home = tempfile::Builder::new().prefix("giligili-home-").tempdir_in(dir)?;
    let config = home.path().join("Library/Application Support/giligili");
    fs::create_dir_all(&config)?;
    let enabled = mode == Mode::Mask;
    fs::write(
        config.join("settings.json"),
        serde_json::to_vec(&json!({
            "danmaku": {"enabled": enabled, "avoid_subjects": enabled, "area": 100, "massive": true}
        }))?,
    )?;
    Ok(home)
}

pub fn web_state(browser: &mut Browser, page: &Page) -> Result<Snapshot> {
    let value = browser.evaluate(page, &format!("({WEB_PLAYER})('observe')"), false, false)?;
    serde_json::from_value(value).context("invalid player danmaku observation")
}

pub fn configure_web(browser: &mut Browser, page: &Page, mode: Mode) -> Result<Snapshot> {
    let enable = mode == Mode::Mask;
    let value = browser.evaluate(page, &format!("({WEB_PLAYER})('configure', {enable})"), true, true)?;
    serde_json::from_value(value).context("invalid player danmaku controls")
}

pub fn restore_web(browser: &mut Browser, page: &Page, before: &Snapshot) -> Result<()> {
    let danmaku = serde_json::to_string(&before.danmaku_enabled)?;
    let mask = serde_json::to_string(&before.smart_mask_enabled)?;
    let density = serde_json::to_string(&before.web_density)?;
    browser.evaluate(
        page,
        &format!("({WEB_PLAYER})('restore', {danmaku}, {mask}, {density})"),
        true,
        true,
    )?;
    Ok(())
}

pub fn web_transport(
    browser: &mut Browser,
    page: &Page,
    start: Option<u64>,
    playing: bool,
) -> Result<()> {
    let start = serde_json::to_string(&start)?;
    let value = browser.evaluate(
        page,
        &format!("({WEB_PLAYER})('transport', {start}, {playing})"),
        true,
        true,
    )?;
    ensure!(value.as_bool() == Some(true), "player refused requested seek or play state");
    Ok(())
}

pub fn seek_web(browser: &mut Browser, page: &Page, start: u64) -> Result<VideoState> {
    web_transport(browser, page, Some(start), false)?;
    if let Ok(state) = wait_for_web_seek(browser, page, start, Duration::from_secs(3)) {
        return Ok(state);
    }
    browser.evaluate(page, &format!("({WEB_PLAYER})('player-seek', {start})"), true, true)?;
    if let Ok(state) = wait_for_web_seek(browser, page, start, Duration::from_secs(3)) {
        return Ok(state);
    }
    let mut requested = start as f64;
    for _ in 0..3 {
        let point = browser.evaluate(
            page,
            &format!("({WEB_PLAYER})('seek-point', {requested})"),
            true,
            false,
        )?;
        let Ok([x, y]) = serde_json::from_value::<[f64; 2]>(point) else {
            break;
        };
        browser.click_point(page, x, y)?;
        wait_until(Instant::now() + Duration::from_millis(300))?;
        web_transport(browser, page, None, false)?;
        if let Ok(state) = wait_for_web_seek(browser, page, start, Duration::from_secs(2)) {
            return Ok(state);
        }
        let Some(actual) = browser.video_state(page, false)? else {
            break;
        };
        requested = (requested + start as f64 - actual.time).max(0.0);
    }
    wait_for_web_seek(browser, page, start, Duration::from_secs(2))
}

fn wait_for_web_seek(
    browser: &mut Browser,
    page: &Page,
    start: u64,
    timeout: Duration,
) -> Result<VideoState> {
    let deadline = Instant::now() + timeout;
    loop {
        let state = browser.video_state(page, false)?;
        let diagnostic = match state {
            Some(state)
                if (state.time - start as f64).abs() <= 0.3 && state.paused && !state.seeking =>
            {
                return Ok(state);
            }
            Some(state) => Some((state.time, state.paused, state.seeking)),
            None => None,
        };
        ensure!(
            Instant::now() < deadline,
            "player did not settle at {start}s (last time, paused, seeking: {diagnostic:?})"
        );
        wait_until(Instant::now() + Duration::from_millis(150))?;
    }
}

pub fn native_state(
    helper: &Path,
    pid: i32,
    target: TargetName,
    mode: Mode,
    time: Option<f64>,
) -> Snapshot {
    if target != TargetName::Giligili {
        return Snapshot { media_secs: time, ..Snapshot::default() };
    }
    let enabled = capture::probe(helper, "danmaku-giligili-state", pid, [])
        .ok()
        .and_then(|value| value.trim().parse().ok());
    Snapshot {
        danmaku_enabled: enabled,
        smart_mask_enabled: Some(mode == Mode::Mask),
        smart_mask_verified: if mode == Mode::Off {
            super::MaskVerification::Inactive
        } else {
            super::MaskVerification::Unverified
        },
        media_secs: time,
        evidence_source: Some(
            "GiliGili AX toggle + isolated profile; native mask rendering requires visual review".into(),
        ),
        ..Snapshot::default()
    }
}

pub fn wait_for_native_seek(helper: &Path, pid: i32, start: u64, duration: f64) -> Result<f64> {
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut position = None;
    while Instant::now() < deadline {
        position = capture::giligili_progress(helper, pid, duration)?;
        if let Some(secs) = position
            && (secs - start as f64).abs() <= 1.0
        {
            return Ok(secs);
        }
        wait_until(Instant::now() + Duration::from_millis(120))?;
    }
    anyhow::bail!("GiliGili did not settle at {start}s (last position {position:?})");
}

pub fn steady_screenshot(helper: &Path, pid: i32, window: u32, dir: &Path) -> Result<()> {
    let path = dir.join("steady.png");
    capture::probe(
        helper,
        "danmaku-evidence",
        pid,
        [window.to_string(), path.to_string_lossy().into_owned()],
    )?;
    ensure!(fs::metadata(path)?.len() > 0, "empty midpoint screenshot");
    Ok(())
}

pub fn native_transport(helper: &Path, pid: i32, playing: bool) -> Result<()> {
    capture::probe(helper, "danmaku-giligili-playing", pid, [playing.to_string()])?;
    Ok(())
}

pub fn native_seek(helper: &Path, pid: i32, start: u64, duration: f64) -> Result<()> {
    capture::probe(helper, "danmaku-giligili-seek", pid, [(start as f64 / duration).to_string()])?;
    Ok(())
}
