use std::{
    cell::Cell,
    io,
    num::NonZeroU64,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::{Application, NetworkPrefs, backup::LocalData};
use gpui_kit::{
    App, AsyncWindowContext, Bounds, Context, Entity, QuitMode, RenderImage, Result, WeakEntity, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use media_core::source::TrackVolume;
use media_output::Backend;

use crate::{MainView, Route, Settings, VideoId, VideoLink, VideoOpen, ui};

use super::{Clips, MediaInput, drawn};

const HIDDEN_GRACE_WAIT: Duration = Duration::from_millis(2500);
const HIDDEN_STEADY_HOLD: Duration = Duration::from_secs(8);
const HIDDEN_RESTORE_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_ANIM_SETTLE: Duration = Duration::from_millis(500);
const IDLE_ANIM_STEADY_HOLD: Duration = Duration::from_secs(6);
const IDLE_ANIM_FRAME_DELAY_MS: u32 = 200;
const DETAIL_UI_SETTLE: Duration = Duration::from_millis(350);
const JITTER_INTERVAL: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeScenario {
    Switch,
    Hidden,
    DetailUi,
    IdleAnim,
}

impl ProbeScenario {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "switch" => Some(Self::Switch),
            "hidden" => Some(Self::Hidden),
            "detail-ui" => Some(Self::DetailUi),
            "idle-anim" => Some(Self::IdleAnim),
            _ => None,
        }
    }
}

pub(super) fn sample_track_volume(cid: NonZeroU64) -> TrackVolume {
    match cid.get() % 3 {
        1 => TrackVolume {
            measured_i: -10.0,
            measured_tp: -1.0,
            target_i: -14.0,
            target_tp: -1.0,
        },
        2 => TrackVolume {
            measured_i: -16.5,
            measured_tp: -4.0,
            target_i: -14.0,
            target_tp: -1.0,
        },
        _ => TrackVolume {
            measured_i: -8.2,
            measured_tp: -1.0,
            target_i: -14.0,
            target_tp: -1.0,
        },
    }
}

pub fn run_probe(
    scenario: ProbeScenario,
    local: impl LocalData<Settings> + 'static,
    backend: impl Backend + 'static,
    connect: impl FnOnce(&NetworkPrefs) -> std::result::Result<Application, String> + Send + 'static,
    url: Option<String>,
) {
    if scenario == ProbeScenario::IdleAnim {
        run_idle_anim_probe();
        return;
    }
    let Some(url) = url.filter(|url| !url.is_empty()) else {
        eprintln!("探针场景缺少测试视频地址");
        std::process::exit(2);
    };
    let backend = Clips::with_distinct_volume(backend, MediaInput::Http(url));
    let backend = move |_: Application| backend;
    crate::run_with(local, backend, connect, false, move |window, cx| {
        cx.spawn_in(window, async move |main, cx| {
            let result = match scenario {
                ProbeScenario::Switch => run_switch(main, cx).await,
                ProbeScenario::Hidden => run_hidden(main, cx).await,
                ProbeScenario::DetailUi => run_detail_ui(main, cx).await,
                ProbeScenario::IdleAnim => Ok(()),
            };
            if let Err(error) = result {
                eprintln!("性能探针中止，{error:#}");
                std::process::exit(1);
            }
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
    });
}

fn emit_probe_sample_start() {
    println!("probe-sample-start");
    let _ = io::Write::flush(&mut io::stdout());
}

fn format_probe_metrics(metrics: &[(&str, f64)]) -> io::Result<String> {
    let mut map = serde_json::Map::with_capacity(metrics.len());
    for &(key, value) in metrics {
        let number = serde_json::Number::from_f64(value)
            .ok_or_else(|| io::Error::other(format!("指标 {key} 非有限数值: {value}")))?;
        map.insert(key.to_owned(), serde_json::Value::Number(number));
    }
    Ok(format!("probe {}", serde_json::Value::Object(map)))
}

fn emit_probe_metrics(metrics: &[(&str, f64)]) -> Result<()> {
    let line = format_probe_metrics(metrics)?;
    println!("{line}");
    let _ = io::Write::flush(&mut io::stdout());
    Ok(())
}

async fn wait_for_home(cx: &mut AsyncWindowContext) -> Result<()> {
    cx.update(|_, cx| ui::take_painted_covers(cx))?;
    drawn(cx).await?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|_, cx| ui::take_painted_covers(cx).is_empty())? {
        if Instant::now() >= deadline {
            return Err(io::Error::other("首页封面未绘制").into());
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    Ok(())
}

fn open_video(
    main: &WeakEntity<MainView>,
    id: NonZeroU64,
    cx: &mut AsyncWindowContext,
) -> Result<Duration> {
    let start = Instant::now();
    main.update_in(cx, |main, window, cx| {
        let link = VideoLink { id: VideoId::Av(id), part: None, start: None };
        main.open_detail(link, VideoOpen { play_now: true, ..Default::default() }, window, cx);
    })?;
    Ok(start.elapsed())
}

async fn wait_for_playing_sample(
    main: &WeakEntity<MainView>,
    id: NonZeroU64,
    measure_jitter: bool,
    cx: &mut AsyncWindowContext,
) -> Result<Duration> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut max_delay = Duration::ZERO;
    loop {
        let ready = main.update_in(cx, |main, _, cx| {
            matches!(
                main.history.current(),
                Route::Detail { view, .. }
                    if view.read(cx).playing_sample(id, cx)
                        && view.read(cx).received_frame_count(cx) > 0
            )
        })?;
        if ready {
            drawn(cx).await?;
            return Ok(max_delay);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other(format!("视频 av{id} 首帧或播放未就绪")).into());
        }
        let interval = if measure_jitter {
            JITTER_INTERVAL
        } else {
            Duration::from_millis(20)
        };
        let due = Instant::now() + interval;
        cx.background_executor().timer(interval).await;
        if measure_jitter {
            max_delay = max_delay.max(Instant::now().saturating_duration_since(due));
        }
    }
}

fn with_detail<R>(
    main: &WeakEntity<MainView>,
    cx: &mut AsyncWindowContext,
    f: impl FnOnce(&mut crate::detail::DetailView, &mut Window, &mut Context<crate::detail::DetailView>) -> R,
) -> Result<R> {
    main.update_in(cx, |main, window, cx| {
        let Route::Detail { view, .. } = main.history.current() else {
            return Err(io::Error::other("当前页面不是详情页"));
        };
        Ok(view.update(cx, |detail, cx| f(detail, window, cx)))
    })?
    .map_err(Into::into)
}

async fn run_switch(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    wait_for_home(cx).await?;
    let av1 = NonZeroU64::MIN;
    let av2 = NonZeroU64::new(2).ok_or_else(|| io::Error::other("无效视频编号"))?;
    let av3 = NonZeroU64::new(3).ok_or_else(|| io::Error::other("无效视频编号"))?;

    open_video(&main, av1, cx)?;
    wait_for_playing_sample(&main, av1, false, cx).await?;

    let mut max_delay = Duration::ZERO;
    for id in [av2, av3] {
        max_delay = max_delay.max(open_video(&main, id, cx)?);
        max_delay = max_delay.max(wait_for_playing_sample(&main, id, true, cx).await?);
    }

    emit_probe_metrics(&[("Max UI delay ms", max_delay.as_secs_f64() * 1000.0)])
}

fn hidden_position(status: Option<&media_core::playback::Status>) -> io::Result<Duration> {
    status
        .filter(|s| {
            s.phase == media_core::playback::Phase::Playing && s.video_track_enabled == Some(false)
        })
        .and_then(|s| s.confirmed_position)
        .ok_or_else(|| io::Error::other("隐藏期间视频轨未关闭或播放进度不可用"))
}

async fn run_hidden(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    wait_for_home(cx).await?;
    let av1 = NonZeroU64::MIN;
    open_video(&main, av1, cx)?;
    wait_for_playing_sample(&main, av1, false, cx).await?;

    with_detail(&main, cx, |detail, window, cx| {
        detail.force_video_visible(Some(false), window, cx);
    })?;
    cx.background_executor().timer(HIDDEN_GRACE_WAIT).await;

    let (frames_before, start) = with_detail(&main, cx, |detail, _, cx| {
        (detail.received_frame_count(cx), hidden_position(detail.sample_status()))
    })?;
    let start = start?;
    emit_probe_sample_start();
    let deadline = Instant::now() + HIDDEN_STEADY_HOLD;
    let (frames_after, end) = loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let (frames, position) = with_detail(&main, cx, |detail, _, cx| {
            (detail.received_frame_count(cx), hidden_position(detail.sample_status()))
        })?;
        let position = position?;
        if Instant::now() >= deadline {
            break (frames, position);
        }
    };
    let hidden_frames = frames_after.saturating_sub(frames_before);
    if hidden_frames != 0 {
        return Err(io::Error::other(format!("隐藏期间仍收到 {hidden_frames} 帧视频")).into());
    }
    let progress = end.saturating_sub(start);
    if progress < HIDDEN_STEADY_HOLD / 2 {
        return Err(io::Error::other("隐藏期间播放进度不足").into());
    }

    let restore_start = Instant::now();
    with_detail(&main, cx, |detail, window, cx| {
        detail.force_video_visible(None, window, cx);
    })?;
    let deadline = Instant::now() + HIDDEN_RESTORE_TIMEOUT;
    let restore_ms = loop {
        let restored = with_detail(&main, cx, |detail, _, cx| {
            detail.received_frame_count(cx) > frames_after
                && detail
                    .sample_status()
                    .is_some_and(|s| s.video_track_enabled == Some(true))
        })?;
        if restored {
            drawn(cx).await?;
            break restore_start.elapsed().as_secs_f64() * 1000.0;
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("恢复可见后超时未收到新视频帧").into());
        }
        cx.background_executor().timer(Duration::from_millis(5)).await;
    };

    emit_probe_metrics(&[
        ("Hidden video frames", hidden_frames as f64),
        ("Hidden playback seconds", progress.as_secs_f64()),
        ("Restore to frame ms", restore_ms),
    ])
}

async fn measure_yield(cx: &mut AsyncWindowContext, max_delay: &mut Duration) -> Result<()> {
    drawn(cx).await?;
    let due = Instant::now() + JITTER_INTERVAL;
    cx.background_executor().timer(JITTER_INTERVAL).await;
    *max_delay = (*max_delay).max(Instant::now().saturating_duration_since(due));
    Ok(())
}

async fn run_detail_ui(main: WeakEntity<MainView>, cx: &mut AsyncWindowContext) -> Result<()> {
    wait_for_home(cx).await?;
    let av1 = NonZeroU64::MIN;
    open_video(&main, av1, cx)?;
    wait_for_playing_sample(&main, av1, false, cx).await?;
    drawn(cx).await?;
    cx.background_executor().timer(DETAIL_UI_SETTLE).await;

    let detail_notifies = Rc::new(Cell::new(0u64));
    let _detail_observer = main.update_in(cx, |main, _, cx| {
        let Route::Detail { view, .. } = main.history.current() else {
            return Err(io::Error::other("当前页面不是详情页"));
        };
        let count = detail_notifies.clone();
        Ok(cx.observe(view, move |_, _, _| {
            count.set(count.get().saturating_add(1));
        }))
    })??;

    let mut max_delay = Duration::ZERO;

    with_detail(&main, cx, |detail, window, cx| {
        detail.probe_show_controls(window, cx);
    })?;
    drawn(cx).await?;
    let hover_before = detail_notifies.get();
    for step in 0..30usize {
        let fraction = 0.05 + (step as f32) * (0.90 / 29.0);
        let started = Instant::now();
        with_detail(&main, cx, |detail, _, cx| {
            detail.probe_timeline_hover(Some(fraction), cx);
        })?;
        max_delay = max_delay.max(started.elapsed());
        if (step + 1) % 5 == 0 {
            measure_yield(cx, &mut max_delay).await?;
        }
    }
    let started = Instant::now();
    with_detail(&main, cx, |detail, _, cx| {
        detail.probe_timeline_hover(None, cx);
    })?;
    max_delay = max_delay.max(started.elapsed());
    measure_yield(cx, &mut max_delay).await?;
    let hover_redraws = detail_notifies.get().saturating_sub(hover_before);

    with_detail(&main, cx, |detail, window, cx| {
        detail.probe_show_controls(window, cx);
    })?;
    drawn(cx).await?;
    let subtitle_before = detail_notifies.get();
    for step in 0..15usize {
        let cue = (step < 14).then(|| format!("字幕隔离探针 {step}"));
        let started = Instant::now();
        with_detail(&main, cx, |detail, window, cx| {
            detail.probe_subtitle_cue(cue.as_deref(), window, cx);
        })?;
        max_delay = max_delay.max(started.elapsed());
        if (step + 1) % 3 == 0 {
            measure_yield(cx, &mut max_delay).await?;
        }
    }
    let subtitle_redraws = detail_notifies.get().saturating_sub(subtitle_before);

    with_detail(&main, cx, |detail, window, cx| {
        detail.probe_show_controls(window, cx);
    })?;
    drawn(cx).await?;
    let scrub_before = detail_notifies.get();
    let mut last_fraction = 0.05_f32;
    for step in 0..15usize {
        let fraction = 0.05 + (step as f32) * (0.90 / 14.0);
        last_fraction = fraction;
        let started = Instant::now();
        with_detail(&main, cx, |detail, window, cx| {
            detail.probe_scrub_drag(fraction, window, cx);
        })?;
        max_delay = max_delay.max(started.elapsed());
        if (step + 1) % 3 == 0 {
            measure_yield(cx, &mut max_delay).await?;
        }
    }
    let scrub_redraws = detail_notifies.get().saturating_sub(scrub_before);

    let started = Instant::now();
    with_detail(&main, cx, |detail, window, cx| {
        detail.probe_scrub_release(last_fraction, window, cx);
    })?;
    max_delay = max_delay.max(started.elapsed());
    drawn(cx).await?;

    emit_probe_metrics(&[
        ("Hover outer redraws", hover_redraws as f64),
        ("Subtitle outer redraws", subtitle_redraws as f64),
        ("Scrub outer redraws", scrub_redraws as f64),
        ("Max UI delay ms", max_delay.as_secs_f64() * 1000.0),
    ])
}

struct AnimGroupView {
    ids: [&'static str; 2],
    images: [Arc<RenderImage>; 2],
    renders: Rc<Cell<u64>>,
}

impl Render for AnimGroupView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get().saturating_add(1));
        div()
            .flex()
            .gap_2()
            .child(div().size(px(32.)).child(ui::emote::probe_animated_image(
                self.ids[0],
                self.images[0].clone(),
                true,
            )))
            .child(div().size(px(32.)).child(ui::emote::probe_animated_image(
                self.ids[1],
                self.images[1].clone(),
                true,
            )))
    }
}

struct IdleAnimProbeView {
    visible: Entity<AnimGroupView>,
    offscreen: Entity<AnimGroupView>,
}

impl IdleAnimProbeView {
    fn new(
        visible_renders: Rc<Cell<u64>>,
        offscreen_renders: Rc<Cell<u64>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let visible_a = ui::emote::probe_animation(IDLE_ANIM_FRAME_DELAY_MS, 4);
        let visible_b = ui::emote::probe_animation(IDLE_ANIM_FRAME_DELAY_MS, 4);
        let offscreen_a = ui::emote::probe_animation(IDLE_ANIM_FRAME_DELAY_MS, 4);
        let offscreen_b = ui::emote::probe_animation(IDLE_ANIM_FRAME_DELAY_MS, 4);
        let visible = cx.new(|_| AnimGroupView {
            ids: ["probe-visible-0", "probe-visible-1"],
            images: [visible_a, visible_b],
            renders: visible_renders,
        });
        let offscreen = cx.new(|_| AnimGroupView {
            ids: ["probe-offscreen-0", "probe-offscreen-1"],
            images: [offscreen_a, offscreen_b],
            renders: offscreen_renders,
        });
        Self { visible, offscreen }
    }
}

impl Render for IdleAnimProbeView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(
                div().w(px(128.)).h(px(64.)).child(
                    self.visible
                        .clone()
                        .cached(gpui_kit::StyleRefinement::default().size_full()),
                ),
            )
            .child(
                div().relative().w(px(128.)).h(px(64.)).overflow_hidden().child(
                    div()
                        .absolute()
                        .top(px(400.))
                        .left(px(0.))
                        .w(px(128.))
                        .h(px(64.))
                        .child(
                            self.offscreen
                                .clone()
                                .cached(gpui_kit::StyleRefinement::default().size_full()),
                        ),
                ),
            )
    }
}

fn idle_anim_app() -> gpui_kit::Application {
    #[cfg(target_os = "linux")]
    let app = {
        let (platform, ()) = gpui_platform_linux::current_platform_with_startup(false, || ());
        gpui_kit::Application::with_platform(platform)
    };
    #[cfg(windows)]
    let app = {
        let platform =
            gpui_platform_windows::WindowsPlatform::with_initial_window().unwrap_or_else(|error| {
                eprintln!("无法初始化 Windows 窗口：{error}");
                std::process::exit(1);
            });
        gpui_kit::Application::with_platform(Rc::new(platform))
    };
    #[cfg(target_os = "macos")]
    let app = {
        let platform = gpui_platform_macos::MacPlatform::with_initial_window();
        gpui_kit::Application::with_platform(Rc::new(platform))
            .with_windowing(gpui::WindowingRequest::Headless)
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let app = gpui_kit::application();
    app.with_quit_mode(QuitMode::Explicit)
}

pub fn run_idle_anim_probe() {
    let app = idle_anim_app();
    app.run(move |cx: &mut App| {
        #[cfg(target_os = "windows")]
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        gpui_kit::init(cx);
        let passive = cfg!(any(target_os = "macos", windows));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(480.), px(320.)),
                cx,
            ))),
            focus: !passive,
            show: !passive,
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            #[cfg(any(target_os = "macos", windows))]
            platform::desktop::present_in_background(window, cx);
            ui::emote::set_probe_window_active(window, true, cx);
            let visible_renders = Rc::new(Cell::new(0u64));
            let offscreen_renders = Rc::new(Cell::new(0u64));
            cx.new(|cx| {
                let view =
                    IdleAnimProbeView::new(visible_renders.clone(), offscreen_renders.clone(), cx);
                cx.spawn_in(window, async move |_, cx| {
                    let result: Result<()> = async {
                        drawn(cx).await?;
                        cx.background_executor().timer(IDLE_ANIM_SETTLE).await;
                        visible_renders.set(0);
                        offscreen_renders.set(0);
                        let t0 = Instant::now();
                        emit_probe_sample_start();
                        cx.background_executor().timer(IDLE_ANIM_STEADY_HOLD).await;
                        let elapsed_s = t0.elapsed().as_secs_f64().max(f64::EPSILON);
                        let visible_wakes_per_s = visible_renders.get() as f64 / elapsed_s;
                        let offscreen_wakes_per_s = offscreen_renders.get() as f64 / elapsed_s;
                        emit_probe_metrics(&[
                            ("Visible wakes / s", visible_wakes_per_s),
                            ("Offscreen wakes / s", offscreen_wakes_per_s),
                        ])
                    }
                    .await;
                    if let Err(error) = result {
                        eprintln!("动画探针中止，{error:#}");
                        std::process::exit(1);
                    }
                    let _ = cx.update(|_, cx| cx.quit());
                })
                .detach();
                view
            })
        });
        cx.spawn(async move |_| {
            if let Err(error) = opening.await {
                eprintln!("无法打开动画探针窗口：{error:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};

    #[test]
    fn hidden_sample_requires_disabled_track_and_confirmed_playback() {
        use media_core::playback::{Phase, Status};

        let mut status = Status {
            phase: Phase::Playing,
            confirmed_position: Some(Duration::from_secs(3)),
            ..Status::default()
        };
        assert!(hidden_position(Some(&status)).is_err());
        status.video_track_enabled = Some(true);
        assert!(hidden_position(Some(&status)).is_err());
        status.video_track_enabled = Some(false);
        assert_eq!(hidden_position(Some(&status)).unwrap(), Duration::from_secs(3));
        status.phase = Phase::Paused;
        assert!(hidden_position(Some(&status)).is_err());
    }

    #[test]
    fn scenario_parser_accepts_known_probes_and_rejects_unknown() {
        assert_eq!(ProbeScenario::parse("switch"), Some(ProbeScenario::Switch));
        assert_eq!(ProbeScenario::parse("hidden"), Some(ProbeScenario::Hidden));
        assert_eq!(ProbeScenario::parse("detail-ui"), Some(ProbeScenario::DetailUi));
        assert_eq!(ProbeScenario::parse("idle-anim"), Some(ProbeScenario::IdleAnim));
        assert_eq!(ProbeScenario::parse(""), None);
        assert_eq!(ProbeScenario::parse("unknown"), None);
    }

    #[test]
    fn sample_track_volumes_assign_distinct_nonzero_gains_across_first_three_videos() {
        let g1 = sample_track_volume(NonZeroU64::new(1).unwrap()).gain();
        let g2 = sample_track_volume(NonZeroU64::new(2).unwrap()).gain();
        let g3 = sample_track_volume(NonZeroU64::new(3).unwrap()).gain();
        assert_ne!(g1, 0.0);
        assert_ne!(g2, 0.0);
        assert_ne!(g3, 0.0);
        assert_ne!(g1, g2);
        assert_ne!(g2, g3);
        assert_ne!(g1, g3);
    }

    #[test]
    fn format_probe_metrics_emits_flat_json_and_rejects_non_finite() {
        let line =
            format_probe_metrics(&[("Max UI delay ms", 1.5), ("Hidden video frames", 0.0)]).unwrap();
        assert!(line.starts_with("probe "));
        let parsed: serde_json::Value =
            serde_json::from_str(line.strip_prefix("probe ").unwrap()).unwrap();
        assert_eq!(parsed["Max UI delay ms"].as_f64(), Some(1.5));
        assert_eq!(parsed["Hidden video frames"].as_f64(), Some(0.0));
        assert!(format_probe_metrics(&[("Bad", f64::NAN)]).is_err());
        assert!(format_probe_metrics(&[("Bad", f64::INFINITY)]).is_err());
    }

    #[test]
    fn idle_anim_probe_view_wakes_visible_group_at_delay_cadence_and_never_wakes_offscreen() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let visible_renders = Rc::new(Cell::new(0u64));
        let offscreen_renders = Rc::new(Cell::new(0u64));
        let (_view, cx) = app.add_window_view({
            let visible_renders = visible_renders.clone();
            let offscreen_renders = offscreen_renders.clone();
            move |window, cx| {
                ui::emote::set_probe_window_active(window, true, cx);
                IdleAnimProbeView::new(visible_renders, offscreen_renders, cx)
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        visible_renders.set(0);
        offscreen_renders.set(0);

        for _ in 0..5 {
            cx.dispatcher.advance_clock(Duration::from_millis(200));
            cx.run_until_parked();
        }
        assert_eq!(visible_renders.get(), 5);
        assert_eq!(offscreen_renders.get(), 0);
    }
}
