use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, divider},
    focus::reveal_focused,
    media::{TileState, Video, VideoCover, VideoTile},
};
use mobile_client::series::{self, RecentAnime};
use std::{num::NonZeroU64, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    All,
    Season(NonZeroU64),
    Index,
}

#[derive(Clone, Copy)]
pub(super) struct Featured {
    items: Signal<Rc<Vec<RecentAnime>>>,
    loaded: Stored<Option<Instant>>,
    request: Task,
}

impl Featured {
    pub(super) fn new() -> Self {
        Self {
            items: signal(Rc::default()),
            loaded: stored(None),
            request: Task::new(),
        }
    }

    pub(super) fn cancel(self) {
        self.request.cancel();
    }

    pub(super) fn clear(self) {
        self.request.cancel();
        self.loaded.replace(None);
        self.items.set(Rc::default());
    }

    pub(super) fn listen(self, b: Browser) {
        let watching = stored(false);
        effect(move || {
            let series = b
                .detail
                .current
                .with(|target| matches!(target, Some(Target::Series(_))));
            if watching.replace(series) && !series {
                self.loaded.replace(None);
                if b.route.get_untracked() == Browse::Home(Home::Anime) {
                    self.load(b, true);
                }
            }
        });
    }

    pub(super) fn load(self, b: Browser, refresh: bool) {
        let shell = b.shell;
        if !shell.secure_storage || !shell.policy_untracked().is_tablet() {
            return;
        }
        if !refresh
            && self
                .loaded
                .get()
                .is_some_and(|t| t.elapsed() < app_core::snapshots::FOLLOW_POLICY.fresh_for)
        {
            return;
        }
        let epoch = shell.identity_epoch.get_untracked();
        shell.load(
            self.request,
            Priority::Background,
            series::recent_anime,
            move |result| {
                if epoch != shell.identity_epoch.get_untracked() {
                    return;
                }
                match result {
                    Ok(items) => {
                        self.loaded.replace(Some(Instant::now()));
                        self.items.set(Rc::new(items));
                    }
                    Err(e) if e.needs_sign_in() => self.clear(),
                    Err(e) => log::warn!("continue anime: {}", e.diagnostic()),
                }
                if let Focus::Anime(entry) = b.focus.get_untracked()
                    && !self.entries().contains(&Focus::Anime(entry))
                {
                    b.focus.set(Focus::Anime(Entry::Index));
                }
            },
        );
    }

    pub(super) fn entries(self) -> Vec<Focus> {
        self.items.with_untracked(|items| {
            let mut entries = Vec::new();
            if !items.is_empty() {
                entries.push(Focus::Anime(Entry::All));
                entries.extend(
                    items
                        .iter()
                        .map(|item| Focus::Anime(Entry::Season(item.id))),
                );
            }
            entries.push(Focus::Anime(Entry::Index));
            entries
        })
    }

    pub(super) fn step(self, entry: Entry, key: &str, rail: Focus) -> Focus {
        use Entry::{All, Index, Season};
        let current = Focus::Anime(entry);
        let entries = self.entries();
        let Some(at) = entries.iter().position(|&e| e == current) else {
            return Focus::Anime(Index);
        };
        match (entry, key) {
            (Season(_), "left") if at > 1 => entries[at - 1],
            (_, "left") => rail,
            (Season(_), "right") if at + 2 < entries.len() => entries[at + 1],
            (All, "down") => entries[1],
            (Season(_), "up") => Focus::Anime(All),
            (Season(_), "down") => Focus::Anime(Index),
            (Index, "up") if at > 0 => entries[1],
            (_, "up") => Focus::Filter(0),
            (Index, "down") => Focus::Card(0),
            _ => current,
        }
    }

    pub(super) fn open(self, b: Browser, entry: Entry) {
        match entry {
            Entry::All => channels::activate(b, Home::Anime, 1),
            Entry::Index => channels::activate(b, Home::Anime, 3),
            Entry::Season(id) => {
                if let Some(item) = self.items.get_untracked().iter().find(|item| item.id == id) {
                    b.focus.set(Focus::Anime(entry));
                    b.detail.resume_season(id, item.resume);
                }
            }
        }
    }

    pub(super) fn header(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        let heading = move |title, action, entry, id| {
            view()
                .flex_row()
                .items_center()
                .px(px(TileMetrics::INSET))
                .child(
                    label(
                        title,
                        TypeScale::for_distance(ctx.get_untracked().distance).section,
                        tokens::INK,
                    )
                    .font_weight(FontWeight::MEDIUM),
                )
                .child(view().flex_1())
                .child(
                    button(
                        ctx,
                        None,
                        action,
                        ButtonVariant::Ghost,
                        move || b.focused(Focus::Anime(entry)),
                        || false,
                        || true,
                        move || {
                            b.shell.note_touch_input();
                            self.open(b, entry);
                        },
                    )
                    .test_id(id),
                )
        };
        view()
            .w_full()
            .gap(px(tokens::space::SM))
            .child(dynamic(move || {
                let items = self.items.get();
                if items.is_empty() {
                    return None;
                }
                let geo = b.geometry;
                let single = computed({
                    let items = items.clone();
                    move || {
                        items
                            .iter()
                            .all(|item| geo.get().metrics.fits_title(&item.title))
                    }
                });
                let cards = items.iter().enumerate().map(|(i, item)| {
                    let entry = Entry::Season(item.id);
                    let focused = move || b.focused(Focus::Anime(entry));
                    let items = items.clone();
                    let cover = VideoCover::new(ctx, move || {
                        let item = &items[i];
                        Video {
                            title: item.title.clone(),
                            owner: item.progress.clone(),
                            badge: item.badge.clone(),
                            cover: catalog::cover_url(item.cover.as_deref(), 480, true),
                            ..Default::default()
                        }
                    });
                    VideoTile {
                        cover,
                        metrics: computed(move || geo.get().metrics),
                    }
                    .grid(
                        move || MAX_CARDS + i,
                        move || TileState {
                            focused: focused(),
                            single_line: single.get(),
                            ..Default::default()
                        },
                        move || {
                            b.shell.note_touch_input();
                            self.open(b, entry);
                        },
                        || {},
                        || {},
                    )
                    .test_id(&format!("continue-anime-{i}"))
                    .element_ref(&reveal_focused(ctx, focused))
                    .w(move || px(geo.get().width))
                    .flex_none()
                });
                Some(
                    view()
                        .gap(px(tokens::space::SM))
                        .child(heading("继续追番", "全部", Entry::All, "anime-follows"))
                        .child(
                            scroll()
                                .horizontal()
                                .scrollbar(false)
                                .test_id("continue-anime")
                                .w_full()
                                .h(move || px(geo.get().estimated))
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
            .child(heading(
                "精选推荐",
                "查看全部 ›",
                Entry::Index,
                "anime-index",
            ))
            .pb(px(tokens::space::XS))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::pgc_browse::{FollowPosition, FollowResume};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{DragOptions, Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn FeaturedPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            b.route.set(Browse::Home(Home::Anime));
            b.anime.items.set(Rc::new(
                (1..=8)
                    .map(|i| RecentAnime {
                        id: NonZeroU64::new(i).unwrap(),
                        title: format!("第{i}部超长标题的番剧 第三季"),
                        cover: None,
                        badge: None,
                        progress: "第3话 / 共12话".into(),
                        resume: FollowResume {
                            account: NonZeroU64::MIN,
                            position: Some(FollowPosition {
                                episode: 3.try_into().unwrap(),
                                elapsed: None,
                            }),
                            watch: None,
                        },
                    })
                    .collect(),
            ));
            on_host_event("giligili.key", move |value| b.key(value.as_str().unwrap()));
            view()
                .size_full()
                .child(b.large_workspace())
                .child(dynamic(move || {
                    let Target::Series(app_core::pgc::SeasonLink::Season(id)) =
                        b.detail.current.get()?
                    else {
                        return None;
                    };
                    Some(text(format!("ss{id}")))
                }))
        })
    }

    #[test]
    fn tablet_scrolls_recent_anime_and_opens_the_focused_season() -> Result<(), String> {
        let private = tempfile::tempdir().unwrap();
        let dir = private.path();
        let root = windowed_root::<FeaturedPage>()
            .app_id("io.github.giligili.anime")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(800.),
            height: px(840.),
        };
        cfg.support_dir = Some(dir.join("runtime"));
        cfg.data_dir = Some(dir.join("state"));
        let launch = json!({
            "tv": false, "smallest_width_dp": 800, "secure_storage": false,
            "files": crate::fixture_storage().join("files"), "cache": crate::fixture_storage().join("cache")
        });
        cfg.host.send("giligili.environment", launch).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        ui.wait_for("id:continue-anime-0")?;
        assert!(ui.shows("继续追番") && ui.shows("第3话 / 共12话"));
        let first = |ui: &Headless| {
            ui.screen()
                .layout("id:continue-anime-0")
                .unwrap()
                .unwrap()
                .bounds
                .origin
                .x
                .0
        };
        let x = first(&ui);
        ui.drag(
            "id:continue-anime",
            point(px(-200.), px(2.)),
            DragOptions::default(),
        )?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-0")?
                .selected
        );
        assert!(first(&ui) < x);
        for key in ["up", "up"].into_iter().chain(["right"; 7]) {
            ui.send_host_event("giligili.key", json!(key))?;
        }
        ui.set_viewport(Size {
            width: px(480.),
            height: px(740.),
        })?;
        ui.send_host_event("giligili.key", json!("left"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:ss7")?;
        ui.press("id:anime-follows")?;
        assert!(
            ui.screen()
                .accessibility_state("id:channel-option-1")?
                .selected
        );
        assert!(!ui.shows("继续追番"));
        Ok(())
    }
}
