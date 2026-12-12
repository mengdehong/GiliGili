use super::{
    Fullscreen, NativeClock, Observation, PLAYER_FADE, Progress, ProgressEvidence, RunContext,
    SampleWindow, Session, TargetName, capture, chrome, dm, host_clock_ns, metrics,
    observe_browser_video, power, trace, wait_for_playback, wait_until,
};
use crate::{danmaku_mask, local::Power};
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};

impl<'a> RunContext<'a> {
    pub(super) fn start_danmaku_power(&self, state: &mut Observation) -> Result<()> {
        if let Some(sampler) = power::start(
            &self.helpers.power,
            self.config.power_backend,
            self.metadata.parameters.sample_ms,
            self.directory,
            &mut state.playback.power,
        ) {
            let baseline = power::baseline(Some(&sampler), power::BASELINE_SECS, || Ok(()))?;
            state.danmaku_power = Some((sampler, baseline));
        }
        Ok(())
    }

    pub(super) fn observe_danmaku(
        &self,
        session: &mut Session,
        state: &mut Observation,
        root: metrics::ProcessIdentity,
        mut clock: NativeClock<'_>,
        page: Option<&chrome::Page>,
        fullscreen: &mut Option<Fullscreen<'a>>,
    ) -> Result<()> {
        let scene = self
            .config
            .danmaku_mask
            .as_ref()
            .context("missing danmaku-mask configuration")?;
        let timeout = Duration::from_secs(self.metadata.parameters.startup_timeout_secs);
        let play = self.config.play_secs;
        let sampling_duration = Duration::from_secs(play);
        let beginning = if let Some((browser, page)) = session.devtools.as_mut().zip(page) {
            let initial = wait_for_playback(browser, page, true, timeout)?;
            if initial.width < 1920 && browser.select_quality(page, 80).unwrap_or(false) {
                wait_until(Instant::now() + Duration::from_millis(900))?;
            }
            let original = dm::configure_web(browser, page, scene.mode)?;
            if clock.target == TargetName::Bilibili {
                state.restore_web = Some((page.clone(), original));
            }
            let initial = dm::seek_web(browser, page, scene.start_secs)?;
            observe_browser_video(&mut state.playback, &initial);
            Progress::Clock(
                initial.time,
                if clock.target == TargetName::Bilibili {
                    ProgressEvidence::Desktop
                } else {
                    ProgressEvidence::Browser
                },
            )
        } else if clock.target == TargetName::Giligili {
            let _ = clock.wait(true, timeout)?;
            match capture::giligili_decode(clock.helper, clock.pid, clock.window) {
                Ok(Some(decoder)) => {
                    state.playback.video_width = Some(decoder.width);
                    state.playback.video_height = Some(decoder.height);
                    if scene.greybox {
                        state
                            .playback
                            .danmaku_mask
                            .as_mut()
                            .context("missing danmaku evidence")?
                            .greybox = Some(decoder);
                    }
                }
                Ok(None) => {}
                Err(error) => eprintln!("  decoder evidence unavailable · {error:#}"),
            }
            dm::native_transport(clock.helper, clock.pid, false)?;
            let duration = clock
                .duration
                .context("GiliGili source duration unavailable for exact seeking")?;
            dm::native_seek(clock.helper, clock.pid, scene.start_secs, duration)?;
            let position =
                dm::wait_for_native_seek(clock.helper, clock.pid, scene.start_secs, duration)?;
            Progress::Clock(position, ProgressEvidence::Accessibility)
        } else {
            self.observe_native_quality(state, &clock, false)?;
            clock.wait(!self.config.guided, timeout)?
        };
        self.apply_viewport(session, &mut state.playback, &mut clock, page, fullscreen)?;
        let bounds = state.playback.window.context("missing aligned playback window")?;
        if fullscreen.is_some() {
            wait_until(Instant::now() + PLAYER_FADE)?;
        }
        let Progress::Clock(beginning, progress_evidence) = beginning else {
            anyhow::bail!("the danmaku-mask scene requires a media clock, not motion alone");
        };
        state.playback.progress_evidence = Some(progress_evidence);
        state.playback.video_start_secs = Some(beginning);
        let tolerance = if page.is_some() { 0.3 } else { 1.0 };
        ensure!(
            (beginning - scene.start_secs as f64).abs() <= tolerance,
            "seek mismatch: observed {beginning:.3}s, expected {}s (±{tolerance}s)",
            scene.start_secs
        );
        state.playback.initial_progress_confirmed = true;
        let before = if let Some((browser, page)) = session.devtools.as_mut().zip(page) {
            dm::web_state(browser, page)?
        } else {
            danmaku_mask::Snapshot {
                video_width: state.playback.video_width,
                video_height: state.playback.video_height,
                ..dm::native_state(clock.helper, clock.pid, clock.target, scene.mode, Some(beginning))
            }
        };
        state
            .playback
            .danmaku_mask
            .as_mut()
            .context("missing danmaku evidence")?
            .before = before;
        if clock.target != TargetName::Piliplus {
            self.start_danmaku_power(state)?;
        }
        let (mut recorder, unavailable) = trace::begin(scene.xctrace, self.directory, play + 10);
        state.playback.xctrace = unavailable;
        if let Some(recorder) = &mut recorder {
            recorder.wait_ready()?;
        }
        if let Some((browser, page)) = session.devtools.as_mut().zip(page) {
            dm::web_transport(browser, page, None, true)?;
        } else if clock.target == TargetName::Giligili {
            dm::native_transport(clock.helper, clock.pid, true)?;
        }
        let started = Instant::now();
        let begin_ns = host_clock_ns();
        state.playback.steady_start_host_ns = Some(begin_ns);
        let observed = self.sample(
            session,
            state,
            root,
            page,
            SampleWindow {
                started,
                duration: sampling_duration,
                screenshot: Some(clock.window),
            },
        );
        let end_ns = begin_ns + sampling_duration.as_nanos() as u64;
        state.playback.steady_end_host_ns = Some(end_ns);
        let end = (|| -> Result<f64> {
            if let Some((browser, page)) = session.devtools.as_mut().zip(page) {
                let video = browser
                    .video_state(page, false)?
                    .context("video disappeared during steady sampling")?;
                observe_browser_video(&mut state.playback, &video);
                let evidence = state
                    .playback
                    .danmaku_mask
                    .as_mut()
                    .context("missing danmaku evidence")?;
                evidence.after = dm::web_state(browser, page)?;
                Ok(video.time)
            } else {
                let end = clock.reacquire();
                let evidence = state
                    .playback
                    .danmaku_mask
                    .as_mut()
                    .context("missing danmaku evidence")?;
                evidence.after = dm::native_state(
                    clock.helper,
                    clock.pid,
                    clock.target,
                    scene.mode,
                    end.as_ref().ok().copied(),
                );
                if evidence.steady_screenshot.is_some() {
                    let off = evidence.before.danmaku_enabled == Some(false)
                        && evidence.after.danmaku_enabled == Some(false)
                        && scene.mode == danmaku_mask::Mode::Off;
                    evidence.middle = danmaku_mask::Snapshot {
                        smart_mask_verified: if off {
                            danmaku_mask::MaskVerification::Inactive
                        } else {
                            danmaku_mask::MaskVerification::Unverified
                        },
                        evidence_source: Some(
                            "midpoint window screenshot, visual review required".into(),
                        ),
                        ..danmaku_mask::Snapshot::default()
                    };
                }
                end
            }
        })();
        let final_geometry = capture::geometry(&self.helpers.window, root.pid, clock.window);
        if let Some((sampler, baseline)) = state.danmaku_power.take() {
            state.playback.power = sampler
                .finish(Some(baseline), Some((begin_ns, end_ns)))
                .unwrap_or_else(|error| Power {
                    unavailable_reason: Some(format!("{error:#}")),
                    ..Power::default()
                });
        }
        if let Some(mut recorder) = recorder {
            let saved = recorder.save();
            state.trace = Some((recorder, saved));
        }
        observed?;
        let end = end?;
        let advanced = end - beginning;
        state.playback.video_end_secs = Some(end);
        state.playback.video_advanced_secs = Some(advanced);
        ensure!(
            (play as f64 * 0.88..=play as f64 + 1.5).contains(&advanced),
            "video advanced {advanced:.3}s in {play}s; steady playback could not be verified"
        );
        ensure!(final_geometry? == bounds, "danmaku playback window changed during sampling");
        Ok(())
    }
}
