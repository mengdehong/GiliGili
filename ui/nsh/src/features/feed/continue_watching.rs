use super::*;
use crate::kit::{
    controls::divider,
    focus::{reveal_focused, shows_focus},
    media::{TileState, Video, VideoCover, VideoTile},
};
use nsh_client::continue_watching::{self as source, Item, LocalData, RemoteData, ResumeAction};
use nsh_core::time::{Instant, now};

#[derive(Clone, Copy)]
pub(super) struct ContinueWatching {
    items: Signal<Rc<Vec<Item>>>,
    local: Stored<Option<LocalData>>,
    remote: Stored<Option<RemoteData>>,
    remote_loaded: Stored<Option<Instant>>,
    local_request: Task,
    remote_request: Task,
    last_index: Stored<usize>,
    initial_applied: Stored<bool>,
}

impl ContinueWatching {
    pub(super) fn new() -> Self {
        Self {
            items: signal(Rc::default()),
            local: stored(None),
            remote: stored(None),
            remote_loaded: stored(None),
            local_request: Task::new(),
            remote_request: Task::new(),
            last_index: stored(0),
            initial_applied: stored(false),
        }
    }

    pub(super) fn cancel(self) {
        self.local_request.cancel();
        self.remote_request.cancel();
    }

    pub(super) fn clear(self) {
        self.cancel();
        self.local.replace(None);
        self.remote.replace(None);
        self.remote_loaded.replace(None);
        self.last_index.replace(0);
        self.initial_applied.replace(false);
        self.items.set(Rc::default());
    }

    pub(super) fn invalidate(self, b: Browser) {
        self.remote_loaded.replace(None);
        if b.route.get_untracked() == Browse::Home(Home::Recommended) {
            self.load(b, true);
        }
    }

    pub(super) fn len(self) -> usize {
        self.items.with_untracked(|items| items.len())
    }

    pub(super) fn is_empty(self) -> bool {
        self.len() == 0
    }

    pub(super) fn has_items(self) -> bool {
        self.items.with(|items| !items.is_empty())
    }

    pub(super) fn remember_index(self, index: usize) {
        self.last_index.replace(index);
    }

    pub(super) fn entry_index(self) -> usize {
        let count = self.len();
        if count == 0 {
            0
        } else {
            self.last_index.get().min(count - 1)
        }
    }

    pub(super) fn resolve_focus(self, index: usize) -> Option<Focus> {
        let count = self.len();
        (count > 0).then(|| Focus::Continue(index.min(count - 1)))
    }

    pub(super) fn listen(self, b: Browser) {
        let was_open = stored(false);
        let was_series = stored(false);
        effect(move || {
            let open = b.detail.is_open();
            let series = b.detail.route.with(|route| {
                matches!(
                    route.target(),
                    Some(Target::Series(_) | Target::TimedSeries(_, _))
                )
            });
            if open {
                was_open.replace(true);
                if series {
                    was_series.replace(true);
                }
            } else if was_open.replace(false) {
                let series_closed = was_series.replace(false);
                if series_closed {
                    self.remote_loaded.replace(None);
                }
                if b.route.get_untracked() == Browse::Home(Home::Recommended) {
                    untracked(|| self.load(b, series_closed));
                } else {
                    self.local.replace(None);
                }
            }
        });
    }

    pub(super) fn load(self, b: Browser, force_remote: bool) {
        let shell = b.shell;
        if !shell.policy_untracked().is_tv() {
            return;
        }
        let epoch = shell.identity_epoch.get_untracked();
        let watch_sync = shell.preferences.with_untracked(|p| p.watch_sync);
        let client = shell.client.get();
        self.local_request.start(async move {
            let result = client.write(source::read_local).await;
            if epoch != shell.identity_epoch.get_untracked() {
                return;
            }
            match result {
                Ok(data) => {
                    self.local.replace(Some(data));
                    self.recompute(b);
                }
                Err(error) => log::warn!("continue watching local: {}", error.diagnostic()),
            }
        });
        if !shell.caps.secure_storage {
            return;
        }
        if !force_remote
            && self.remote_loaded.get().is_some_and(|t| {
                now().saturating_duration_since(t) < app_core::snapshots::FOLLOW_POLICY.fresh_for
            })
        {
            return;
        }
        shell.load(
            self.remote_request,
            Priority::Background,
            move |app| source::read_remote(app, watch_sync),
            move |result| {
                if epoch != shell.identity_epoch.get_untracked() {
                    return;
                }
                match result {
                    Ok(data) => {
                        self.remote_loaded.replace(Some(now()));
                        self.remote.replace(Some(data));
                        self.recompute(b);
                    }
                    Err(error) => log::warn!("continue watching remote: {}", error.diagnostic()),
                }
            },
        );
    }

    fn recompute(self, b: Browser) {
        let next = self.local.with(|local| {
            self.remote
                .with(|remote| source::merge(local.as_ref(), remote.as_ref()))
        });
        self.apply_items(b, next);
    }

    fn apply_items(self, b: Browser, next: Vec<Item>) {
        let current_focus = b.focus.get_untracked();
        let focused_key = match current_focus {
            Focus::Continue(i) => self
                .items
                .with_untracked(|items| items.get(i).map(|item| item.key.clone())),
            _ => None,
        };
        let rail_origin = b.rail_origin.get();
        let origin_key = match rail_origin {
            Focus::Continue(i) => self
                .items
                .with_untracked(|items| items.get(i).map(|item| item.key.clone())),
            _ => None,
        };
        self.items.set(Rc::new(next));
        if let Focus::Continue(old_idx) = current_focus {
            let resolved = self.resolve_by_key(focused_key.as_deref(), old_idx);
            match resolved {
                Some(index) => {
                    self.last_index.replace(index);
                    b.focus.set(Focus::Continue(index));
                }
                None => {
                    self.last_index.replace(0);
                    b.focus.set(Focus::Card(0));
                }
            }
        }
        if let Focus::Continue(old_idx) = rail_origin {
            let resolved = self
                .resolve_by_key(origin_key.as_deref(), old_idx)
                .map_or(Focus::Card(0), Focus::Continue);
            b.rail_origin.replace(resolved);
        }
        if !self.initial_applied.get() && !self.is_empty() {
            self.initial_applied.replace(true);
            if b.route.get_untracked() == Browse::Home(Home::Recommended)
                && b.focus.get_untracked() == Focus::Card(0)
                && !b.away.get_untracked()
                && !b.covered()
            {
                self.last_index.replace(0);
                b.focus.set(Focus::Continue(0));
            }
        }
    }

    fn resolve_by_key(self, key: Option<&str>, fallback: usize) -> Option<usize> {
        self.items.with_untracked(|items| {
            if items.is_empty() {
                return None;
            }
            if let Some(key) = key
                && let Some(pos) = items.iter().position(|item| item.key == key)
            {
                return Some(pos);
            }
            Some(fallback.min(items.len() - 1))
        })
    }

    pub(super) fn open(self, b: Browser, index: usize) {
        let Some(item) = self.items.with_untracked(|items| items.get(index).cloned()) else {
            return;
        };
        self.last_index.replace(index);
        b.focus.set(Focus::Continue(index));
        match item.action {
            ResumeAction::Video(link) => b.detail.start(Target::Online(link)),
            ResumeAction::Season { id, resume } => b.detail.resume_season(id, resume),
            ResumeAction::Target(target) => b.detail.start(target),
        }
    }

    pub(super) fn header(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        view().w_full().child(dynamic(move || {
            let items = self.items.get();
            if items.is_empty() {
                return None;
            }
            let geo = b.geometry;
            let cards = items.iter().enumerate().map(|(i, _)| {
                let focused = move || b.focused(Focus::Continue(i));
                let items = items.clone();
                let cover = VideoCover::new(ctx, move || {
                    let item = &items[i];
                    Video {
                        title: item.title.clone(),
                        owner: item.subtitle.clone(),
                        cover: catalog::thumbnail(item.cover.as_deref(), 480),
                        duration: item.duration,
                        progress: item.progress,
                        history: true,
                        badge: item.badge.clone(),
                        fallback: Some((PLAY, "继续观看".into())),
                        ..Default::default()
                    }
                });
                VideoTile {
                    cover,
                    metrics: computed(move || geo.get().metrics),
                }
                .grid(
                    move || MAX_CARDS + 100 + i,
                    move || TileState {
                        focused: focused(),
                        single_line: true,
                        ..Default::default()
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.open(b, i);
                    },
                    || {},
                    || {},
                )
                .test_id(&format!("continue-watching-{i}"))
                .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                .element_ref(&reveal_focused(ctx, focused))
                .w(move || px(geo.get().width))
                .flex_none()
            });
            Some(
                view()
                    .w_full()
                    .gap(px(tokens::space::XS))
                    .pb(px(tokens::space::XS))
                    .child(
                        text("继续观看")
                            .test_id("continue-watching-heading")
                            .px(px(TileMetrics::INSET))
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).section)
                            })
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::MEDIUM)
                            .number_of_lines(1),
                    )
                    .child(
                        scroll()
                            .horizontal()
                            .scrollbar(false)
                            .test_id("continue-watching")
                            .w_full()
                            .h(move || px(geo.get().estimated - geo.get().metrics.title_line))
                            .on_scroll_drag_start(move |_: &Point<Points>| {
                                b.shell.note_touch_input()
                            })
                            .child(
                                view()
                                    .flex_row()
                                    .gap(move || px(geo.get().spacing))
                                    .children(cards),
                            ),
                    )
                    .child(divider()),
            )
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::{
        links::{Bvid, VideoId, VideoLink},
        list::Progress,
        pgc::SeasonLink,
        pgc_browse::{FollowPosition, FollowResume},
    };
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;
    use std::{
        num::{NonZeroU32, NonZeroU64},
        time::Duration,
    };

    fn sample_items() -> Vec<Item> {
        let mut items = vec![
            Item {
                key: "video:BV1B7411m7LV".into(),
                title: "超长标题测试视频用于验证电视大屏两行截断不会撑破布局也不遮挡进度标签"
                    .into(),
                subtitle: "测试作者".into(),
                cover: None,
                duration: Some(Duration::from_secs(600)),
                progress: Some(Progress::Elapsed(Duration::from_secs(125))),
                badge: None,
                is_update: false,
                action: ResumeAction::Video(VideoLink {
                    id: VideoId::Bv(Bvid::parse("BV1B7411m7LV").unwrap()),
                    part: NonZeroU32::new(2),
                    start: Some(Duration::from_secs(125)),
                }),
            },
            Item {
                key: "season:42".into(),
                title: "追番更新测试动画 第二季".into(),
                subtitle: "更新至第6话 · 看到第5话".into(),
                cover: None,
                duration: Some(Duration::from_secs(1440)),
                progress: Some(Progress::Elapsed(Duration::from_secs(300))),
                badge: Some("有更新".into()),
                is_update: true,
                action: ResumeAction::Season {
                    id: NonZeroU64::new(42).unwrap(),
                    resume: FollowResume {
                        account: NonZeroU64::MIN,
                        watch: None,
                        position: Some(FollowPosition {
                            episode: Some(NonZeroU32::new(5).unwrap()),
                            elapsed: Some(Duration::from_secs(300)),
                        }),
                    },
                },
            },
        ];
        for i in 2..=6 {
            items.push(Item {
                key: format!("season:{}", 100 + i),
                title: format!("第{i}部番剧"),
                subtitle: "第3话 / 共12话".into(),
                cover: None,
                duration: None,
                progress: None,
                badge: Some("追番".into()),
                is_update: false,
                action: ResumeAction::Season {
                    id: NonZeroU64::new(100 + i).unwrap(),
                    resume: FollowResume {
                        account: NonZeroU64::MIN,
                        watch: None,
                        position: Some(FollowPosition {
                            episode: Some(NonZeroU32::new(3).unwrap()),
                            elapsed: None,
                        }),
                    },
                },
            });
        }
        items
    }

    #[component]
    fn TvHomePage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            b.route.set(Browse::Home(Home::Recommended));
            b.display(
                catalog::Page {
                    items: (1..=16)
                        .map(|id| {
                            let mut card = super::super::tests::sample_page(id).items.remove(0);
                            card.title = format!(
                                "第{id}个视频的长标题，用于验证两行文字和播放信息能否完整显示"
                            );
                            card.owner = "测试作者".into();
                            card.views = Some(123456);
                            card
                        })
                        .collect(),
                    next: None,
                }
                .into(),
                Load::Open,
            );
            b.continue_watching.apply_items(b, sample_items());
            crate::host::on_event(crate::host::KEY, move |value| {
                let key = value.as_str().unwrap();
                if key == "reorder" {
                    let mut list = sample_items();
                    list.swap(0, 1);
                    b.continue_watching.apply_items(b, list);
                } else if key == "clear" {
                    b.continue_watching.apply_items(b, vec![]);
                } else {
                    b.key(key);
                }
            });
            view()
                .size_full()
                .child(b.large_workspace())
                .child(dynamic(move || {
                    let target = b.detail.route.with(|r| r.target().cloned())?;
                    let label = match target {
                        Target::Online(link) => format!(
                            "video:{}:{}:{}",
                            link.id.bvid().unwrap(),
                            link.part.map_or(1, NonZeroU32::get),
                            link.start.map_or(0, |d| d.as_secs())
                        ),
                        Target::Series(SeasonLink::Season(id)) => format!("season:{id}"),
                        _ => return None,
                    };
                    Some(text(label).test_id("launched-target"))
                }))
        })
    }

    fn start_tv(
        device_kind: &str,
        os: Os,
    ) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<TvHomePage>()
            .app_id("io.github.giligili.tvhome")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","giligili.canBack","giligili.fullscreen","giligili.finish"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = os;
        cfg.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        let launch = json!({
            "tv": true,
            "device_kind": device_kind,
            "smallest_width_dp": 540,
            "secure_storage": false,
            "offline_replay": true,
            "files": private.files(),
            "cache": private.cache()
        });
        cfg.host.send("giligili.environment", launch).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
            cfg.host.handle(name, |call| call.resolve(Value::Null));
        }
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        Ok((private, ui))
    }

    #[test]
    fn tv_home_fits_four_cards_across_and_two_complete_rows() -> Result<(), String> {
        for (device_kind, os) in [("android_tv", Os::Android), ("apple_tv", Os::Ios)] {
            let (_dir, mut ui) = start_tv(device_kind, os)?;
            ui.wait_for("id:continue-watching-0")?;
            let fourth = ui.screen().layout("id:continue-watching-3")?.unwrap();
            let below = ui.screen().layout("id:video-card-3")?.unwrap();
            assert!(
                !fourth.clipped && !below.clipped,
                "{device_kind}: {fourth:?} {below:?}"
            );
            assert_eq!(fourth.bounds.origin.x, below.bounds.origin.x);

            ui.send_host_event("giligili.key", json!("clear"))?;
            let first = ui.screen().layout("id:video-card-0")?.unwrap();
            let fourth = ui.screen().layout("id:video-card-3")?.unwrap();
            let eighth = ui.screen().layout("id:video-card-7")?.unwrap();
            assert_eq!(first.bounds.origin.y, fourth.bounds.origin.y);
            assert_eq!(fourth.bounds.origin.x, eighth.bounds.origin.x);
            assert!(
                !first.clipped && !eighth.clipped,
                "{device_kind}: {first:?} {eighth:?}"
            );
            for key in ["right", "right", "right", "down"] {
                ui.send_host_event("giligili.key", json!(key))?;
            }
            assert!(ui.screen().accessibility_state("id:video-card-7")?.selected);
            ui.send_host_event("giligili.key", json!("down"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:video-card-11")?
                    .selected
            );
            for index in [4, 11] {
                let card = ui
                    .screen()
                    .layout(&format!("id:video-card-{index}"))?
                    .unwrap();
                assert!(!card.clipped, "{device_kind}: {index} {card:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn tv_home_continue_row_navigates_restores_focus_and_resumes_on_android_and_apple_tv()
    -> Result<(), String> {
        for (device_kind, os) in [("android_tv", Os::Android), ("apple_tv", Os::Ios)] {
            let (_dir, mut ui) = start_tv(device_kind, os)?;
            ui.wait_for("id:continue-watching-0")?;
            assert!(ui.shows("继续观看"));
            assert!(ui.shows("有更新"));
            assert!(ui.shows("02:05/10:00"));
            assert!(ui.shows("更新至第6话 · 看到第5话"));
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-0")?
                    .selected
            );
            let card0 = ui.screen().layout("id:continue-watching-0")?.unwrap();
            let card1 = ui.screen().layout("id:continue-watching-1")?.unwrap();
            assert!(!card0.clipped && card0.bounds.size.width.0 > 120.);
            assert!(card1.bounds.origin.x.0 > card0.bounds.origin.x.0);

            ui.send_host_event("giligili.key", json!("left"))?;
            assert!(ui.screen().accessibility_state("id:rail-home")?.selected);
            ui.send_host_event("giligili.key", json!("back"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-0")?
                    .selected
            );

            ui.send_host_event("giligili.key", json!("right"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-1")?
                    .selected
            );
            ui.send_host_event("giligili.key", json!("reorder"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-0")?
                    .selected
            );
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.wait_for("text:season:42")?;
            ui.send_host_event("giligili.key", json!("back"))?;

            ui.send_host_event("giligili.key", json!("right"))?;
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.wait_for("text:video:BV1B7411m7LV:2:125")?;
            ui.send_host_event("giligili.key", json!("back"))?;

            ui.send_host_event("giligili.key", json!("up"))?;
            assert!(ui.screen().accessibility_state("id:home-tab-0")?.selected);
            ui.send_host_event("giligili.key", json!("down"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-1")?
                    .selected
            );
            ui.send_host_event("giligili.key", json!("down"))?;
            assert!(ui.screen().accessibility_state("id:video-card-1")?.selected);
            ui.send_host_event("giligili.key", json!("up"))?;
            assert!(
                ui.screen()
                    .accessibility_state("id:continue-watching-1")?
                    .selected
            );

            ui.send_host_event("giligili.key", json!("clear"))?;
            assert!(ui.screen().id("id:continue-watching").is_err());
            assert!(!ui.shows("继续观看"));
            assert!(ui.screen().accessibility_state("id:video-card-0")?.selected);
        }
        Ok(())
    }
}
