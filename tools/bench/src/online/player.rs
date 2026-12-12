use crate::{
    adapters::{TargetName, chrome},
    platform::{
        macos::{capture, observation::check_interrupted},
    },
};
use anyhow::{Result, ensure};
use std::{
    thread,
    time::{Duration, Instant},
};

pub(super) const PAGE_POLL: Duration = Duration::from_millis(250);

pub(super) fn wait_for_playback(
    browser: &mut chrome::Browser,
    page: &chrome::Page,
    automatic: bool,
    timeout: Duration,
) -> Result<chrome::VideoState> {
    let deadline = Instant::now() + timeout;
    let mut previous = None;
    loop {
        check_interrupted()?;
        if let Some(video) = browser.video_state(page, automatic)? {
            if !video.paused && previous.is_some_and(|previous| video.time - previous >= 0.45) {
                return Ok(video);
            }
            if video.paused || previous.is_none_or(|previous| video.time < previous) {
                previous = Some(video.time);
            }
        }
        ensure!(
            Instant::now() < deadline,
            "no sustained player playback within {}s",
            timeout.as_secs()
        );
        thread::sleep(PAGE_POLL);
    }
}

pub(super) struct NativeClock {
    pub(super) pid: i32,
    pub(super) window: u32,
    pub(super) target: TargetName,
    pub(super) duration: Option<f64>,
}

impl NativeClock {
    pub(super) fn wait(&self, automatic: bool, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        let deadline = start + timeout;
        let mut previous: Option<(f64, Instant)> = None;
        let mut attempted = false;
        loop {
            check_interrupted()?;
            if let Some(position) = self.position()? {
                let now = Instant::now();
                if previous.is_some_and(|(before, observed)| {
                    position > before
                        && (self.target != TargetName::Piliplus
                            || position - before <= (now - observed).as_secs_f64() + 1.0)
                }) {
                    return Ok(());
                }
                previous = Some((position, now));
            }
            if self.target == TargetName::Giligili
                && (self.duration.is_none() || start.elapsed() >= Duration::from_secs(4))
                && capture::moving(self.pid, self.window)?
            {
                return Ok(());
            }
            if automatic && !attempted && start.elapsed() >= Duration::from_secs(3) {
                attempted = capture::start_playback(self.pid, self.target)?;
            }
            ensure!(
                Instant::now() < deadline,
                "no advancing native player clock within {}s; use --guided if playback needs interaction",
                timeout.as_secs()
            );
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn position(&self) -> Result<Option<f64>> {
        capture::position(self.pid, self.window, self.target, self.duration)
    }

    pub(super) fn reacquire(&self) -> Result<f64> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            check_interrupted()?;
            if let Some(seconds) = self.position()? {
                return Ok(seconds);
            }
            thread::sleep(PAGE_POLL);
        }
        anyhow::bail!("native playback clock disappeared during sampling")
    }
}
