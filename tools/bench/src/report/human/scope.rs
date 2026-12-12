use super::{Column, Scene, failure, metrics};
use crate::{
    adapters::{ChromeLoginSource, TargetName},
    local::{OpenMethod, PowerBackend, TraceMode},
    online::ProgressEvidence,
    report::{NativeSession, ResultFile, RunRecord},
    viewport::{Evidence, Plan},
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Fact {
    Chip,
    System,
    Display,
    Window,
    Rounds,
    Git,
}

pub(super) fn viewport_evidence(run: &RunRecord) -> Option<&Evidence> {
    run.playback
        .as_ref()
        .and_then(|p| p.viewport.as_ref())
        .or_else(|| run.online.as_ref().and_then(|p| p.viewport.as_ref()))
}

fn viewport_label(plan: &Plan, result: &ResultFile) -> String {
    let mut sizes = Vec::new();
    for size in result
        .measurements
        .runs
        .iter()
        .filter(|r| failure(r).is_none())
        .filter_map(viewport_evidence)
        .map(|e| e.actual_backing_px)
    {
        if !sizes.contains(&size) {
            sizes.push(size);
        }
    }
    let observed = (!sizes.is_empty())
        .then(|| sizes.iter().map(ToString::to_string).collect::<Vec<_>>().join(" / "));
    viewport_label_for(plan, observed.as_deref())
}

pub(super) fn viewport_label_for(plan: &Plan, observed: Option<&str>) -> String {
    let mode = plan.viewport_mode.label();
    match (plan.clamped, observed) {
        (true, Some(actual)) => {
            format!("{mode} 请求 {} → 实测 {actual}（夹紧）", plan.requested_backing_px)
        }
        (false, Some(actual)) => format!("{mode} {actual}"),
        (true, None) => format!(
            "{mode} 请求 {} → 计划 {}（夹紧，未核验）",
            plan.requested_backing_px, plan.planned_backing_px
        ),
        (false, None) => format!("{mode}计划 {}（未核验）", plan.planned_backing_px),
    }
}

#[derive(PartialEq)]
pub(super) struct EnvironmentLine(Vec<(Fact, String)>);

impl EnvironmentLine {
    pub(super) fn from_result(result: &ResultFile) -> Self {
        let meta = &result.metadata;
        let env = &meta.environment;
        let os = env
            .os_version
            .as_ref()
            .map_or_else(|| env.os.clone(), |version| format!("{} {version}", env.os));
        let window = || {
            if let Some(plan) = &meta.viewport {
                return Some(viewport_label(plan, result));
            }
            let mut values = result
                .measurements
                .runs
                .iter()
                .filter(|run| failure(run).is_none())
                .map(window);
            if let Some(Some(first)) = values.next()
                && values.all(|size| size == Some(first))
            {
                return Some(
                    format!(
                        "窗口 {}×{} pt",
                        metrics::decimal(first.0, 1).trim_end_matches(".0"),
                        metrics::decimal(first.1, 1).trim_end_matches(".0")
                    )
                    .replace(',', ""),
                );
            }
            let requested = meta
                .startup_window_size
                .or_else(|| meta.playback.as_ref()?.window_size)
                .or_else(|| meta.online.as_ref().map(|p| p.window_size))?;
            Some(format!("窗口设定 {}×{} pt", requested.width_pt, requested.height_pt))
        };
        Self(
            [
                (Fact::Chip, env.chip.as_ref().or(env.machine.as_ref()).cloned()),
                (Fact::System, Some(os)),
                (
                    Fact::Display,
                    if let Some(plan) = &meta.viewport {
                        let d = &plan.display;
                        Some(format!(
                            "显示器 #{} {} · 背板 {} · {}× · {}",
                            d.index,
                            d.name,
                            d.backing_px,
                            d.scale,
                            d.refresh_hz
                                .map_or_else(|| "刷新率未知".into(), |hz| format!("{hz} Hz"))
                        ))
                    } else {
                        env.primary_display
                            .as_ref()
                            .map(|d| format!("显示 {}×{} px", d.width_px, d.height_px))
                    },
                ),
                (Fact::Window, window()),
                (Fact::Rounds, Some(format!("{} 轮", meta.parameters.runs))),
                (
                    Fact::Git,
                    meta.git_revision
                        .as_ref()
                        .map(|git| format!("Git {}", git.chars().take(7).collect::<String>())),
                ),
            ]
            .into_iter()
            .filter_map(|(key, value)| Some((key, value?)))
            .collect(),
        )
    }

    pub(super) fn comparison(baseline: &ResultFile, candidate: &ResultFile) -> Self {
        let before = Self::from_result(baseline);
        let after = Self::from_result(candidate);
        let mut facts = Vec::new();
        for fact in [
            Fact::Chip,
            Fact::System,
            Fact::Display,
            Fact::Window,
            Fact::Rounds,
            Fact::Git,
        ] {
            let value = |line: &Self| {
                line.0
                    .iter()
                    .find(|(key, _)| fact == *key)
                    .map(|(_, value)| value.clone())
            };
            let old = value(&before);
            let new = value(&after);
            if old == new {
                if let Some(text) = old {
                    facts.push((fact, text));
                }
            } else {
                facts.push((
                    fact,
                    format!("{} → {}", old.as_deref().unwrap_or("—"), new.as_deref().unwrap_or("—")),
                ));
            }
        }
        Self(facts)
    }

    pub(super) fn shared<'a>(lines: impl Iterator<Item = &'a Self> + Clone) -> Self {
        let Some(first) = lines.clone().next() else {
            return Self(Vec::new());
        };
        Self(
            first
                .0
                .iter()
                .filter(|entry| lines.clone().all(|line| line.0.contains(entry)))
                .cloned()
                .collect(),
        )
    }

    pub(super) fn full(&self) -> String {
        self.0
            .iter()
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(super) fn without(&self, shared: &Self) -> String {
        self.0
            .iter()
            .filter(|entry| !shared.0.contains(entry))
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

fn window(run: &RunRecord) -> Option<(f64, f64)> {
    let bounds = run
        .startup_window
        .or_else(|| run.playback.as_ref()?.window?.bounds)
        .or_else(|| run.playback.as_ref()?.final_window_bounds)
        .or_else(|| run.online.as_ref()?.window)?;
    Some((bounds.width_pt, bounds.height_pt))
}

pub(super) fn matched_media(result: &ResultFile) -> bool {
    let Some(config) = result.metadata.playback.as_ref() else {
        return false;
    };
    let Some(cache) = &config.piliplus_offline else {
        return false;
    };
    if config.guided
        || cache.video_packets_verified == 0
        || (cache.audio_path.is_some() && !cache.audio_packets_verified.is_some_and(|n| n > 0))
    {
        return false;
    }
    let mut offline = result
        .measurements
        .runs
        .iter()
        .filter(|run| run.target == TargetName::Piliplus)
        .filter_map(|run| run.playback.as_ref())
        .filter(|p| p.failure.is_none());
    let matches_cache = |p: &crate::local::Playback| {
        p.open_method == OpenMethod::PiliplusOfflineCache
            && p.offline.as_ref().is_some_and(|e| e.matched_file_handles)
    };
    offline.next().is_some_and(matches_cache) && offline.all(matches_cache)
}

pub(super) fn observed_4k(result: &ResultFile) -> bool {
    !result.aggregates.is_empty()
        && result.aggregates.iter().all(|target| {
            let mut runs = result
                .measurements
                .runs
                .iter()
                .filter(|run| run.target == target.target)
                .filter_map(|run| run.online.as_ref())
                .filter(|p| p.failure.is_none());
            let is_4k = |p: &crate::online::Playback| {
                p.video_width
                    .zip(p.video_height)
                    .is_some_and(|(width, height)| width >= 3840 && height >= 2160)
            };
            runs.next().is_some_and(is_4k) && runs.all(is_4k)
        })
}

pub(super) fn cache_summary(result: &ResultFile) -> &'static str {
    match Scene::detect(result) {
        Scene::Cold if result.metadata.chrome_startup.is_some() => {
            "缓存口径：重启进程，不清缓存。Chrome 每轮使用隔离的浏览器配置。"
        }
        Scene::Cold => "缓存口径：重启进程，不清缓存。",
        Scene::Warm if result.metadata.chrome_startup.is_some() => {
            "缓存口径：预热一轮后退出进程再重启，保留缓存。Chrome 仅沿用本次测试的隔离配置。"
        }
        Scene::Warm => "缓存口径：预热一轮后退出进程再重启，保留缓存。",
        Scene::ChromeCold => {
            "缓存口径：重启 Chrome 进程，保留真实浏览器配置、扩展、网页缓存及系统页缓存。"
        }
        Scene::ChromeResident => "缓存口径：Chrome 保持运行，以空白页为基线，另开哔哩哔哩标签页。",
        Scene::Local { .. } | Scene::Metal { .. } => {
            "缓存口径：重启目标，等待窗口就绪并空闲后打开媒体，不清系统或媒体缓存。"
        }
        Scene::DanmakuMask(_) => {
            "观测口径：相同 BV 和媒体区间在线播放，缓存仅用于密度统计，未证明码流逐比特一致。"
        }
        Scene::Online { .. } => {
            "观测口径：在线播放，网络、登录及媒体条件未统一控制，不与本地播放直接对比。"
        }
    }
}

pub(super) fn notes(scene: Scene, baseline: Option<Scene>, columns: &[Column<'_>]) -> Vec<String> {
    let before = columns[0].input.result;
    let after = columns[columns.len() - 1].input.result;
    let mut notes = Vec::new();
    if let Some(plan) = &after.metadata.viewport {
        let d = &plan.display;
        let physical = d.physical_px.map_or_else(|| "未报告".into(), |p| p.to_string());
        let used_safe_area = plan.player_fullscreen
            && after
                .measurements
                .runs
                .iter()
                .filter_map(viewport_evidence)
                .any(|e| e.sampling_bounds_pt != d.bounds_pt);
        let boundary = if used_safe_area {
            "播放器进入系统全屏后重锁窗口，等待控件淡出再采样。实测窗口避开刘海安全区，视频按比例留黑边。"
        } else if plan.player_fullscreen {
            "确认出画后触发播放器全屏，重锁目标窗口，等待动画和控件淡出再采样。视频保留源比例，可能有黑边。"
        } else if plan.clamped {
            "背板按物理面板和可用桌面较小的容量夹紧。实测尺寸为外窗背板，不等于纯视频视口。"
        } else {
            "采样尺寸是实测外窗背板，不等于去除应用界面后的内容视口。"
        };
        notes.push(format!(
            "显示器 #{} {} 的面板为 {physical}，当前背板为 {}（{}×）。{boundary}",
            d.index, d.name, d.backing_px, d.scale
        ));
    }
    if let Some(baseline) = baseline {
        compare_notes(&mut notes, baseline, scene, before, after, columns);
    }
    let mut add = |note: &str| notes.push(note.into());
    match scene {
        Scene::Cold | Scene::Warm => {
            if scene == Scene::Cold {
                add("只重启进程，不清系统页缓存或原生应用缓存。");
            } else {
                add("每个目标先预热一轮，之后退出进程重启，保留缓存。");
            }
            if after
                .metadata
                .chrome_startup
                .as_ref()
                .is_some_and(|chrome| chrome.login_source == ChromeLoginSource::CookieFile)
            {
                add("Chrome 在导入登录 Cookie 并发起导航后才观察首窗。此项与原生应用首窗不计算倍数。");
            } else if after.metadata.chrome_startup.is_some() {
                add("Chrome 使用独立 Profile 加载网站，首窗时间不等于首页加载时间。");
            }
        }
        Scene::ChromeCold => {
            add("Chrome 进程重新启动，保留真实 Profile、扩展及网页缓存。");
            add("首页可见以 macOS 辅助功能树中首个进入视口的 B 站视频链接为准，不是首帧绘制。");
        }
        Scene::ChromeResident => {
            add("Chrome 保持运行，从空白页另开 B 站标签。新增 Footprint 扣除空白页基线，不是进程冷启。");
            add("首页可见以 macOS 辅助功能树中首个进入视口的 B 站视频链接为准，不是首帧绘制。");
        }
        Scene::Local { same_stream } | Scene::Metal { same_stream } => {
            if same_stream {
                let has_audio = after
                    .metadata
                    .playback
                    .as_ref()
                    .and_then(|p| p.piliplus_offline.as_ref())
                    .and_then(|cache| cache.audio_packets_verified)
                    .is_some_and(|n| n > 0);
                if has_audio {
                    add("PiliPlus 使用已校验的离线缓存，其音视频包与其他目标打开的 MP4 逐包字节一致。");
                } else {
                    add("PiliPlus 使用已校验的离线缓存，其视频包与其他目标打开的 MP4 逐包字节一致。");
                }
            } else if columns.iter().any(|column| column.target() == TargetName::Chrome) {
                add("Chrome 使用本地 HTML5 播放器，不经过 B 站网页。");
            }
            if matches!(scene, Scene::Metal { .. }) {
                add(
                    "GPU 合计为两段各自的轮次中位数之和。各引擎时段可重叠，不是墙钟时间、占用率或功耗。",
                );
                add(
                    "xctrace 在播放前已启用，可能改变采样读数。WindowServer 段是系统合成工作，不单独归因给应用。",
                );
            } else if after
                .metadata
                .playback
                .as_ref()
                .is_some_and(|p| p.xctrace == TraceMode::Hitches)
            {
                add("Hitches 仅统计能关联到目标进程的显示交换，不等同视频丢帧。");
            } else if columns
                .iter()
                .flat_map(|column| column.runs())
                .filter_map(|run| run.playback.as_ref())
                .any(|p| p.open_method == OpenMethod::PiliplusOfflineCache)
            {
                add("PiliPlus 与其他目标的打开方式不同，首帧时间包含各自的打开流程。");
            }
        }
        Scene::DanmakuMask(trace) => {
            if let Some(p) = after.metadata.online.as_ref()
                && let Some(config) = &p.danmaku_mask
            {
                add(&config.caption(p.video.bvid(), p.play_secs));
            }
            if columns.iter().flat_map(|c| c.runs()).any(|run| {
                run.online
                    .as_ref()
                    .and_then(|p| p.danmaku_mask.as_ref())
                    .is_some_and(|d| d.rendering.is_some())
            }) {
                add("原生防挡核验要求同帧有弹幕且遮罩生效、像素数大于零。命中比例按稳态诊断帧统计。");
            } else {
                add("防挡蒙版只在观察到生效证据时标为已验证。开关、远端轨道、画面截图均分别记录。");
            }
            match trace {
                TraceMode::Metal => {
                    add("Metal 引擎时长可重叠，WindowServer 是系统合成工作，不能归给单个应用。")
                }
                TraceMode::Hitches => {
                    add("Hitch ratio 为动画卡顿毫秒/秒，只统计可匹配的交换，不等同视频丢帧率。")
                }
                _ => add("外窗尺寸不等于视频视口；缓存条数不等于实际渲染条数。"),
            }
        }
        Scene::Online { observed_4k } => {
            if observed_4k {
                add("各端均观测到 4K，未校验码流一致。网络、CDN 和编解码设置没有统一控制。");
            } else {
                add("各端的网络、CDN、清晰度和编解码设置未统一控制，未校验码流一致。");
            }
            let runs: Vec<_> = columns
                .iter()
                .flat_map(|column| column.runs())
                .filter(|r| failure(r).is_none())
                .collect();
            if !runs.is_empty() && runs.iter().all(|run| session_known(run)) {
                if runs
                    .iter()
                    .any(|run| matches!(run.native_session, Some(NativeSession::AccountSelected)))
                {
                    add("有的原生端仅确认已选保存账号，其余目标确认已登录。");
                } else {
                    add("各目标均确认已登录。");
                }
            }
            if runs.iter().any(|run| {
                run.online
                    .as_ref()
                    .is_some_and(|p| matches!(p.progress_evidence, Some(ProgressEvidence::ScreenMotion)))
            }) {
                add("部分轮次仅验证画面有变化，不是媒体时钟计时。");
            }
        }
    }
    let mut power = columns
        .iter()
        .filter_map(|column| metrics::power_backend(*column))
        .peekable();
    if power.peek().is_some() {
        if power.all(|backend| backend == PowerBackend::Ioreport) {
            add("IOReport 功耗是整机轨道读数，不是目标进程功耗。");
        } else {
            add("GPU 功耗是系统级读数，不是目标进程功耗。");
        }
    }
    if notes.len() < 4
        && after.metadata.viewport.is_none()
        && columns
            .iter()
            .flat_map(|column| column.runs())
            .any(|r| window(r).is_some())
    {
        let mut sizes = columns
            .iter()
            .flat_map(|column| column.runs())
            .filter(|run| failure(run).is_none())
            .map(window);
        if let Some(Some(first)) = sizes.next()
            && sizes.all(|size| size == Some(first))
        {
            notes.push("实测外窗尺寸一致，外窗不等于视频视口。".into());
        } else {
            notes.push("实测外窗尺寸不一致或记录不全，窗口设定不代表实际视口。".into());
        }
    }
    if columns.iter().flat_map(|c| c.runs()).any(|run| {
        run.playback
            .as_ref()
            .map(|p| &p.power)
            .or_else(|| run.online.as_ref().map(|p| &p.power))
            .is_some_and(|power| power.baseline_quiet == Some(false))
    }) {
        notes.push("部分轮次的空载基线未完全静默，增量功耗仅供核查。".into());
    }
    if columns.iter().copied().any(metrics::motion_onset) {
        notes.push("未用条码确认出画时，静帧或黑场会推迟运动检测，稳态窗口锁定点仅列入明细。".into());
    }
    if after.metadata.scenario == crate::scenarios::Scenario::ColdStart {
        for column in columns {
            let count = column
                .input
                .result
                .measurements
                .warmups
                .iter()
                .filter(|r| r.target == column.target())
                .count();
            if count > 0 {
                let prefix = if column.version.is_some() {
                    format!("{} · ", column.label())
                } else {
                    String::new()
                };
                let note = format!("{prefix}含 {count} 轮未计入的首次预热。");
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
    }
    notes
}

fn session_known(run: &RunRecord) -> bool {
    match run.target {
        TargetName::Chrome => run
            .chrome_web
            .as_ref()
            .is_some_and(|web| web.web_logged_in == Some(true)),
        _ => matches!(
            run.native_session,
            Some(NativeSession::SignedIn | NativeSession::AccountSelected)
        ),
    }
}

fn compare_notes(
    notes: &mut Vec<String>,
    baseline: Scene,
    candidate: Scene,
    before: &ResultFile,
    after: &ResultFile,
    columns: &[Column<'_>],
) {
    if before.metadata.environment.machine != after.metadata.environment.machine
        || before.metadata.environment.chip != after.metadata.environment.chip
        || before.metadata.environment.os_version != after.metadata.environment.os_version
        || before.metadata.environment.os_build != after.metadata.environment.os_build
        || before
            .metadata
            .environment
            .primary_display
            .as_ref()
            .map(|d| (d.width_px, d.height_px, d.refresh_hz))
            != after
                .metadata
                .environment
                .primary_display
                .as_ref()
                .map(|d| (d.width_px, d.height_px, d.refresh_hz))
    {
        notes.push("两份结果的设备、系统或显示条件不同，差值包含环境变化。".into());
    }
    let a = &before.metadata;
    let b = &after.metadata;
    if a.viewport != b.viewport {
        notes.push("视口模式、背板尺寸或目标显示器的设置有变化。".into());
    }

    if let Some((a, b)) = a.playback.as_ref().zip(b.playback.as_ref()) {
        if a.media.sha256 != b.media.sha256 {
            notes.push("媒体 SHA-256 不同，差值包含媒体或编码变化。".into());
        }
        let opening = |column: Column<'_>| {
            let mut values: Vec<_> = column
                .runs()
                .filter_map(|run| {
                    let p = run.playback.as_ref()?;
                    Some((p.open_method, p.window.map(|w| (w.width_px, w.height_px))))
                })
                .collect();
            values.dedup();
            values
        };
        let old = opening(columns[0]);
        let new = opening(columns[1]);
        if (
            a.play_secs,
            a.play_warmup_secs,
            a.window_size,
            a.baseline_secs,
            a.xctrace,
            a.power_backend,
            a.guided,
        ) != (
            b.play_secs,
            b.play_warmup_secs,
            b.window_size,
            b.baseline_secs,
            b.xctrace,
            b.power_backend,
            b.guided,
        ) || !old.iter().all(|value| new.contains(value))
            || !new.iter().all(|value| old.contains(value))
        {
            notes.push("播放采样、打开方式或窗口背板尺寸变化，差值并非严格同口径。".into());
        }
    }
    if let Some((old, new)) = a.online.as_ref().zip(b.online.as_ref())
        && (
            old.video.web_url(),
            old.play_secs,
            old.window_size,
            old.power_backend,
            old.guided,
            old.chrome_login_source,
        ) != (
            new.video.web_url(),
            new.play_secs,
            new.window_size,
            new.power_backend,
            new.guided,
            new.chrome_login_source,
        )
    {
        notes.push("视频、观察时长、窗口或登录设置有变化，不能只把差值归因于版本。".into());
    }
    let chrome = |result: &ResultFile| {
        result
            .metadata
            .chrome_startup
            .as_ref()
            .map(|c| (c.mode, c.official_home, c.login_requested, c.login_source))
    };
    if (chrome(before), a.startup_window_size) != (chrome(after), b.startup_window_size)
        || baseline.family() != candidate.family()
    {
        notes.push("场景口径、Chrome 配置或窗口设定有变化，不同起点的 Chrome 耗时不计算变化。".into());
    }
}
