use std::num::NonZeroU64;

use super::*;
use crate::{
    kit::focus::{focus_chrome, shows_focus},
    picker::{Choice, Picker},
    tokens::{self, ControlScale, TypeScale},
};
use app_core::space::content::{ContentKind, SpaceTab, Tab as SpaceSection};
use nsh_client::creator::{self, Location, Query, Shelf};

#[derive(Default, Clone, PartialEq, Eq)]
struct Profile {
    tabs: Vec<Section>,
    name: String,
    avatar: Option<String>,
    banner: Option<String>,
    level: Option<ui_nsh_widgets::space::Level>,
    stats: String,
    bio: String,
    subtitle: String,
    medals_visible: bool,
    room: Option<NonZeroU64>,
}

fn compact_stats(followers: Option<u64>, following: Option<u64>) -> String {
    [(followers, "粉丝"), (following, "关注")]
        .into_iter()
        .filter_map(|(value, label)| value.map(|n| format!("{} {label}", number(n))))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Clone, Copy)]
pub(super) struct Header {
    data: Signal<Profile>,
    recent: Stored<Option<Recent<Rc<creator::Profile>>>>,
    pub(super) owner: Stored<Option<NonZeroU64>>,
    request: Task,
}

const SHELVES: [Shelf; 9] = [
    Shelf::Videos,
    Shelf::Collections,
    Shelf::Articles,
    Shelf::Posts,
    Shelf::Books,
    Shelf::Favorites,
    Shelf::Subscriptions,
    Shelf::Series,
    Shelf::Cinema,
];

const TV_SHELVES: [Shelf; 6] = [
    Shelf::Videos,
    Shelf::Collections,
    Shelf::Favorites,
    Shelf::Subscriptions,
    Shelf::Series,
    Shelf::Cinema,
];

fn default_shelves(tv: bool) -> &'static [Shelf] {
    if tv { &TV_SHELVES } else { &SHELVES }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Section {
    tab: Option<SpaceTab>,
    shelves: Vec<Shelf>,
}

fn tv_allows_shelf(shelf: Shelf) -> bool {
    !matches!(
        shelf,
        Shelf::Articles
            | Shelf::Books
            | Shelf::Posts
            | Shelf::PostVideos
            | Shelf::PostPictures
            | Shelf::Audio
            | Shelf::Comics
            | Shelf::Courses
            | Shelf::Medals
    )
}

fn sections(tabs: &[SpaceSection], tv: bool) -> Vec<Section> {
    tabs.iter()
        .filter_map(|tab| {
            if tv && matches!(tab.kind, SpaceTab::Dynamics | SpaceTab::Courses) {
                return None;
            }
            let mut shelves = match tab.kind {
                SpaceTab::Home => vec![Shelf::Overview],
                SpaceTab::Dynamics => vec![Shelf::Posts, Shelf::PostVideos, Shelf::PostPictures],
                SpaceTab::Uploads => mine::space::uploads(&tab.sections),
                SpaceTab::Favorites => tab
                    .sections
                    .iter()
                    .filter_map(|s| match s {
                        ContentKind::Favorites => Some(Shelf::Favorites),
                        ContentKind::FavoriteSubscriptions => Some(Shelf::Subscriptions),
                        _ => None,
                    })
                    .collect(),
                SpaceTab::Bangumi => vec![Shelf::Series, Shelf::Cinema],
                SpaceTab::Courses => vec![Shelf::Courses],
            };
            if tv {
                shelves.retain(|&s| tv_allows_shelf(s));
            }
            (!shelves.is_empty()).then_some(Section {
                tab: Some(tab.kind),
                shelves,
            })
        })
        .collect()
}

#[derive(Default)]
struct Tabs {
    items: Vec<(Shelf, &'static str, bool)>,
    current: usize,
    primary: usize,
}

impl Tabs {
    fn new(sections: &[Section], shelf: Shelf, tv: bool) -> Self {
        let shelf = shelf.parent();
        if sections.is_empty() {
            let defaults = default_shelves(tv);
            let items = defaults
                .iter()
                .map(|&kind| (kind, kind.label(), kind == shelf))
                .collect();
            let current = defaults.iter().position(|&s| s == shelf).unwrap_or(0);
            return Self {
                items,
                current,
                primary: defaults.len(),
            };
        }
        let mut tabs = Self {
            primary: sections.len(),
            ..Default::default()
        };
        for (i, section) in sections.iter().enumerate() {
            let active = section.shelves.contains(&shelf);
            if active {
                tabs.current = i;
            }
            tabs.items.push((
                section.shelves[0],
                section.tab.map_or("粉丝勋章", SpaceTab::label),
                active,
            ));
        }
        if let Some(section) = sections
            .iter()
            .find(|s| s.shelves.contains(&shelf) && s.shelves.len() > 1)
        {
            for &kind in &section.shelves {
                let label = match kind {
                    Shelf::Posts => "全部",
                    Shelf::Collections => "合集与列表",
                    _ => kind.label(),
                };
                tabs.items.push((kind, label, kind == shelf));
            }
        }
        tabs
    }
}

impl Header {
    pub(super) fn new() -> Self {
        Self {
            data: signal(Profile::default()),
            recent: stored(None),
            owner: stored(None),
            request: Task::new(),
        }
    }
    pub(super) fn reset(self) {
        self.request.cancel();
        self.owner.replace(None);
        self.data.set(Profile::default());
    }

    pub(super) fn title(self, uid: NonZeroU64) -> String {
        let name = self.data.with_untracked(|p| p.name.clone());
        if self.owner.get() == Some(uid) && !name.is_empty() {
            name
        } else {
            uid.to_string()
        }
    }

    pub(super) fn avatar(self, uid: NonZeroU64) -> Option<String> {
        (self.owner.get() == Some(uid))
            .then(|| self.data.with_untracked(|p| p.avatar.clone()))
            .flatten()
    }

    pub(super) fn room(self) -> Option<NonZeroU64> {
        self.data.with_untracked(|profile| profile.room)
    }

    fn read(
        self,
        shell: Shell,
        task: Task,
        uid: NonZeroU64,
        refresh: bool,
        done: impl FnOnce(Result<Rc<creator::Profile>, RequestError>) + 'static,
    ) {
        let owner = shell.identity_epoch.get_untracked();
        let epoch = nsh_client::snapshots::epoch();
        if !refresh
            && let Some(profile) = self.recent.with(|cache| {
                cache
                    .as_ref()?
                    .get(owner)
                    .filter(|profile| profile.uid == uid)
                    .cloned()
            })
        {
            task.cancel();
            done(Ok(profile));
            return;
        }
        shell.load(
            task,
            Priority::Interactive,
            move |app| creator::profile(app, uid),
            move |result| {
                if shell.identity_epoch.get_untracked() != owner || self.owner.get() != Some(uid) {
                    return;
                }
                let result = result.and_then(|profile| {
                    if profile.uid != uid {
                        return Err(RequestError::InvalidResponse("UP 主资料与请求不符".into()));
                    }
                    let profile = Rc::new(profile);
                    self.recent
                        .replace(Some(Recent::new(owner, epoch, profile.clone())));
                    Ok(profile)
                });
                done(result);
            },
        );
    }

    pub(super) fn load(self, shell: Shell, uid: NonZeroU64, refresh: bool) {
        if self.owner.get() == Some(uid) && !refresh {
            return;
        }
        if self.owner.replace(Some(uid)) != Some(uid) {
            self.data.set(Profile::default());
        }
        self.read(
            shell,
            self.request,
            uid,
            refresh,
            move |result| match result {
                Ok(profile) => self.apply(&profile, shell.tv),
                Err(e) => self.failed(&e),
            },
        );
    }

    pub(super) fn medals_hidden(self, uid: NonZeroU64) -> bool {
        self.owner.get() == Some(uid) && self.data.with(|p| !p.name.is_empty() && !p.medals_visible)
    }

    fn failed(self, e: &RequestError) {
        log::warn!("creator profile unavailable ({})", e.diagnostic());
        self.data.set(Profile {
            name: "UP 主空间".into(),
            bio: "资料暂时无法加载".into(),
            subtitle: "资料暂时无法加载".into(),
            ..Default::default()
        });
    }

    pub(super) fn apply(self, profile: &creator::Profile, tv: bool) {
        let avatar = profile
            .avatar
            .as_deref()
            .and_then(|url| nsh_client::rich::thumbnail(url, 160));
        let name = profile.name.clone();
        let room = profile
            .live
            .as_ref()
            .filter(|room| room.online)
            .map(|room| room.room);
        let stats = compact_stats(profile.followers, profile.following);
        let bio = profile.description.trim().to_owned();
        let subtitle = ui_nsh_widgets::space::Stats {
            following: profile.following,
            fans: profile.followers,
            likes: None,
        }
        .summary(&profile.description, |n| number(n).to_string());
        let mut tabs = sections(&profile.tabs, tv);
        if tabs.is_empty() {
            tabs.push(Section {
                tab: Some(SpaceTab::Home),
                shelves: vec![Shelf::Overview],
            });
        }
        if !tv && profile.medals_visible {
            tabs.push(Section {
                tab: None,
                shelves: vec![Shelf::Medals],
            });
        }
        self.data.set(Profile {
            tabs,
            name,
            banner: profile
                .banner
                .as_deref()
                .and_then(|url| nsh_client::rich::width_thumbnail(url, 1280)),
            level: profile.level.and_then(crate::kit::user_level),
            avatar,
            stats,
            bio,
            subtitle,
            medals_visible: profile.medals_visible,
            room,
        });
    }

    pub(super) fn enter(self, b: Browser, mut q: Query, mode: Load) {
        let uid = q.at.uid;
        self.request.cancel();
        if self.owner.replace(Some(uid)) != Some(uid) {
            self.data.set(Profile::default());
        }
        b.load.set(FeedLoad::Loading {
            mode: Load::Refresh,
            refreshing: mode == Load::Refresh && b.count.get_untracked() > 0,
        });
        self.read(
            b.shell,
            b.request,
            uid,
            mode == Load::Refresh,
            move |result| {
                let profile = match result {
                    Ok(profile) => {
                        self.apply(&profile, b.shell.tv);
                        if q.at.shelf == Shelf::Start {
                            q.at.shelf = self.data.with_untracked(|p| {
                                p.tabs
                                    .iter()
                                    .find(|t| t.tab.is_some() && t.tab == profile.default_tab)
                                    .or_else(|| p.tabs.first())
                                    .map_or(Shelf::Videos, |t| t.shelves[0])
                            });
                        }
                        Some(profile)
                    }
                    Err(e) => {
                        self.failed(&e);
                        if q.at.shelf == Shelf::Overview {
                            b.load.set(FeedLoad::Failed {
                                mode: Load::Refresh,
                                message: describe(&e),
                                needs_sign_in: false,
                            });
                            return;
                        }
                        q.at.shelf = Shelf::Videos;
                        None
                    }
                };
                let shelf = q.at.shelf;
                b.route.set(Browse::Creator(q));
                if let Some(profile) = profile
                    && shelf == Shelf::Overview
                {
                    b.display(creator::overview(Rc::unwrap_or_clone(profile)).into(), mode);
                    b.load.set(FeedLoad::Idle);
                } else {
                    b.fetch(Load::Open);
                }
            },
        );
    }

    fn tabs(self, b: Browser, shelf: Shelf) -> Tabs {
        self.data.with_untracked(|p| {
            Tabs::new(if !b.shell.tv { &p.tabs } else { &[] }, shelf, b.shell.tv)
        })
    }

    pub(super) fn swipe(self, b: Browser, shelf: Shelf, swipe: Swipe) {
        let tabs = self.tabs(b, shelf);
        let items = &tabs.items[..tabs.primary];
        let index = items
            .get(tabs.current)
            .and_then(|&current| swipe.index(items, current));
        if let Some(i) = index {
            self.activate(b, i);
        }
    }

    fn banner_actions(
        self,
        browser: Browser,
        uid: NonZeroU64,
        room: Option<NonZeroU64>,
        top: bool,
    ) -> Option<View> {
        let ctx = browser.shell.ui_ctx;
        let other = browser.main_uid() != Some(uid);
        let show_follow = !top && other && browser.shell.caps.secure_storage;
        let show_whisper = !browser.shell.tv && other && browser.shell.caps.secure_storage;
        let show_more = browser.shell.caps.clipboard || browser.shell.caps.secure_storage;
        if !(show_follow || show_whisper || room.is_some() || show_more) {
            return None;
        }
        let follow = show_follow.then(|| browser.follows.creator_button(browser, uid, true));
        let whisper = show_whisper.then(|| {
            let press = move || {
                browser.shell.note_touch_input();
                browser.sheet.set(Some(Sheet::Chat(uid)));
            };
            ui_nsh_widgets::space::scrim_button(
                ctx,
                Some(CHAT),
                "私信",
                || false,
                || false,
                || true,
                press,
            )
            .test_id("creator-whisper")
        });
        let live = room.map(|room| {
            let focused = move || {
                let shelf = browser.route.with(|route| match route {
                    Browse::Creator(q) => q.at.shelf,
                    _ => Shelf::Videos,
                });
                browser.focused(Focus::Filter(
                    self.tabs(browser, shelf).items.len() + usize::from(shelf.playable()),
                ))
            };
            let press = move || browser.open(Target::Live(room));
            ui_nsh_widgets::space::scrim_button(
                ctx,
                Some(LIVE),
                "直播中",
                focused,
                || false,
                || true,
                press,
            )
            .test_id("creator-live")
        });
        let more = show_more.then(|| {
            let press = move || {
                browser.shell.note_touch_input();
                browser.sheet.set(Some(Sheet::Space));
            };
            ui_nsh_widgets::space::scrim_icon_button(ctx, MORE_HORIZ, "空间操作", || false, press)
                .test_id("creator-actions")
        });
        let show_dock_stats = move || {
            !top && ctx.get().content_height() > 460. && self.data.with(|p| !p.stats.is_empty())
        };
        Some(
            ui_nsh_widgets::space::scrim_actions()
                .test_id("creator-banner-actions")
                .child(when(show_dock_stats, move || {
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .pl(px(6.))
                        .child(
                            text(move || self.data.with(|p| p.stats.clone()))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(tokens::player::INK))
                                .number_of_lines(1)
                                .test_id("creator-stats"),
                        )
                        .child(ui_nsh_widgets::space::scrim_divider())
                }))
                .child(follow)
                .child(whisper)
                .child(live)
                .child(more),
        )
    }

    fn tablet(self, browser: Browser) -> View {
        let ctx = browser.shell.ui_ctx;
        let primary_tabs = crate::kit::tabs::ScrollableTabs::new().leading(true);
        let margin = move || ctx.get().grid_margin();
        let right_margin = move || space_nav_right_margin(ctx.get());
        let row_width = signal(0.0_f32);
        let available_width = move || {
            let policy = ctx.get();
            policy.content_width()
                - if browser.geometry.get().bottom {
                    0.
                } else {
                    policy.rail_width()
                }
        };
        let narrow = computed(move || available_width() < 650.);
        let attached = computed(move || narrow.get() && ctx.get().content_height() > 460.);
        let inline_subfilters = computed(move || {
            let Browse::Creator(q) = browser.route.get() else {
                return false;
            };
            let inner =
                space_nav_inner_width(ctx.get(), browser.geometry.get().bottom, row_width.get());
            let has_queue = q.at.shelf.playable() && browser.count.get() > 0;
            let trailing: &[&str] = if has_queue { &["连播"] } else { &[] };
            self.data.with(|p| {
                let tabs = Tabs::new(&p.tabs, q.at.shelf, browser.shell.tv);
                if tabs.items.len() <= tabs.primary {
                    return false;
                }
                let primary_labels: Vec<&str> = tabs.items[..tabs.primary]
                    .iter()
                    .map(|&(_, label, _)| label)
                    .collect();
                let filter_labels: Vec<&str> = tabs.items[tabs.primary..]
                    .iter()
                    .map(|&(_, label, _)| label)
                    .collect();
                subfilter_fits_inline(ctx.get(), inner, &primary_labels, &filter_labels, trailing)
            })
        });
        let uid = computed(move || match browser.route.get() {
            Browse::Creator(q) => Some(q.at.uid),
            _ => None,
        });
        let actions_key = computed(move || Some((uid.get()?, self.data.with(|p| p.room))));
        let height = move || {
            let policy = ctx.get();
            px(if policy.content_height() < 460. {
                86.
            } else if narrow.get() {
                if policy.content_width() < 360. {
                    122.
                } else {
                    132.
                }
            } else {
                150.
            })
        };
        view()
            .w_full()
            .flex_none()
            .on_layout(move |bounds: &Bounds<Points>| {
                if bounds.size.width.0 > 0.
                    && (row_width.get_untracked() - bounds.size.width.0).abs() > 0.5
                {
                    row_width.set(bounds.size.width.0);
                }
            })
            .test_id("creator-section")
            .child(view().px(move || px(margin())).pt(px(12.)).child(when(
                move || uid.with(Option::is_some),
                move || {
                    let can_copy = browser.shell.caps.clipboard;
                    let uid_meta =
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .self_start()
                            .min_w_0()
                            .max_w_full()
                            .rounded(px(tokens::radius::XS))
                            .when(can_copy, |v| {
                                v.hit_slop(EdgeInsets {
                                    top: px(6.),
                                    bottom: px(8.),
                                    left: px(4.),
                                    right: px(8.),
                                })
                                .role(AccessibilityRole::Button)
                                .label("复制 UID")
                                .tooltip(ui_nsh_widgets::controls::icon_hint("复制 UID"))
                                .active(|s| s.opacity(0.72))
                                .on_press(move || {
                                    browser.shell.note_touch_input();
                                    if let Some(uid) = uid.get_untracked() {
                                        browser.copy(uid.to_string());
                                    }
                                })
                            })
                            .test_id("creator-banner-meta")
                            .child(
                                text(move || {
                                    let Some(uid) = uid.get() else {
                                        return String::new();
                                    };
                                    let compact_height = ctx.get().content_height() <= 460.;
                                    self.data.with(|p| {
                                        if compact_height && !p.stats.is_empty() {
                                            format!("UID {uid} · {}", p.stats)
                                        } else {
                                            format!("UID {uid}")
                                        }
                                    })
                                })
                                .min_w_0()
                                .flex_shrink(1.)
                                .text_size(px(12.))
                                .text_color(rgb(tokens::player::INK))
                                .number_of_lines(1),
                            )
                            .child(can_copy.then(|| {
                                icon(COPY, 11.5, || rgb(tokens::player::INK).opacity(0.75))
                            }));
                    let identity = ui_nsh_widgets::space::Identity::reactive_view(
                        move || {
                            self.data.with(|p| {
                                if p.name.is_empty() {
                                    "正在加载资料…".into()
                                } else {
                                    p.name.clone()
                                }
                            })
                        },
                        move || self.data.with(|p| p.avatar.clone()),
                        move || self.data.with(|p| p.level),
                        uid_meta,
                    );
                    let banner_actions = when(
                        move || !narrow.get(),
                        move || {
                            dynamic(move || {
                                let (uid, room) = actions_key.get()?;
                                self.banner_actions(browser, uid, room, false)
                            })
                        },
                    );
                    let top_actions = when(
                        move || attached.get(),
                        move || {
                            dynamic(move || {
                                let (uid, room) = actions_key.get()?;
                                let actions = self.banner_actions(browser, uid, room, true)?;
                                Some(
                                    actions
                                        .absolute()
                                        .top(px(tokens::space::XS))
                                        .right(px(tokens::space::XS)),
                                )
                            })
                        },
                    );
                    let banner = ui_nsh_widgets::space::reactive_banner(
                        move || self.data.with(|p| p.banner.clone()),
                        narrow,
                        identity,
                        banner_actions,
                    )
                    .rounded(px(0.))
                    .test_id("creator-banner")
                    .min_h(height)
                    .h(height)
                    .child(top_actions);
                    let footer = when(
                        move || attached.get(),
                        move || {
                            ui_nsh_widgets::space::attached_footer()
                                .gap(px(6.))
                                .test_id("creator-summary")
                                .child(dynamic(move || {
                                    let Some(uid) = uid.get() else {
                                        return view();
                                    };
                                    let stats = when(
                                        move || self.data.with(|p| !p.stats.is_empty()),
                                        move || {
                                            text(move || self.data.with(|p| p.stats.clone()))
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens::INK)
                                                .number_of_lines(1)
                                                .test_id("creator-stats")
                                        },
                                    );
                                    let bio = when(
                                        move || self.data.with(|p| !p.bio.is_empty()),
                                        move || {
                                            text(move || self.data.with(|p| p.bio.clone()))
                                                .text_size(px(12.))
                                                .text_color(tokens::MUTED)
                                                .number_of_lines(2)
                                                .test_id("creator-bio")
                                        },
                                    );
                                    let follow =
                                        browser.follows.creator_button(browser, uid, false);
                                    view()
                                        .w_full()
                                        .gap(px(6.))
                                        .child(
                                            view()
                                                .w_full()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.))
                                                .child(view().flex_1().min_w_0().child(stats))
                                                .child(follow),
                                        )
                                        .child(bio)
                                }))
                        },
                    );
                    ui_nsh_widgets::space::profile_card(move || attached.get(), banner, footer)
                        .test_id("creator-card")
                },
            )))
            .child(when(
                move || {
                    !narrow.get()
                        && ctx.get().content_height() > 460.
                        && self.data.with(|p| !p.bio.is_empty())
                },
                move || {
                    view()
                        .px(move || px(margin()))
                        .pt(px(8.))
                        .pb(px(2.))
                        .test_id("creator-summary")
                        .child(
                            text(move || self.data.with(|p| p.bio.clone()))
                                .text_size(px(12.))
                                .text_color(tokens::MUTED)
                                .number_of_lines(2)
                                .test_id("creator-bio"),
                        )
                },
            ))
            .child(
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .min_w_0()
                    .gap(px(8.))
                    .pl(move || px(margin()))
                    .pr(move || px(right_margin()))
                    .border_b_1()
                    .border_color(tokens::hairline)
                    .test_id("creator-primary-tabs")
                    .child(primary_tabs.view(
                        ctx,
                        move || {
                            let Browse::Creator(q) = browser.route.get() else {
                                return Vec::new();
                            };
                            self.data.with(|p| {
                                let tabs = Tabs::new(&p.tabs, q.at.shelf, browser.shell.tv);
                                tabs.items[..tabs.primary]
                                    .iter()
                                    .enumerate()
                                    .map(|(i, &(_, label, _))| {
                                        crate::kit::tabs::TabItem::new(label)
                                            .with_test_id(format!("space-tab-{i}"))
                                    })
                                    .collect()
                            })
                        },
                        move || {
                            let Browse::Creator(q) = browser.route.get() else {
                                return None;
                            };
                            Some(
                                self.data.with(|p| {
                                    Tabs::new(&p.tabs, q.at.shelf, browser.shell.tv).current
                                }),
                            )
                        },
                        move || match browser.focus.get() {
                            Focus::Filter(i) => {
                                let primary = browser.route.with(|r| match r {
                                    Browse::Creator(q) => self.tabs(browser, q.at.shelf).primary,
                                    _ => 0,
                                });
                                (i < primary).then_some(i)
                            }
                            _ => None,
                        },
                        move |i| {
                            browser.shell.note_touch_input();
                            self.activate(browser, i);
                        },
                    ))
                    .child(dynamic(move || {
                        let Browse::Creator(q) = browser.route.get() else {
                            return None;
                        };
                        let tabs = self
                            .data
                            .with(|p| Tabs::new(&p.tabs, q.at.shelf, browser.shell.tv));
                        if tabs.items.len() > tabs.primary {
                            if !inline_subfilters.get() {
                                return None;
                            }
                            return Some(self.subfilters_group(browser, &tabs, q.at.shelf, true));
                        }
                        (q.at.shelf.playable() && browser.count.get() > 0)
                            .then(|| playlist::button(browser, tabs.items.len()))
                    })),
            )
            .child(dynamic(move || {
                let Browse::Creator(q) = browser.route.get() else {
                    return None;
                };
                if inline_subfilters.get() {
                    return None;
                }
                let tabs = self
                    .data
                    .with(|p| Tabs::new(&p.tabs, q.at.shelf, browser.shell.tv));
                if tabs.items.len() <= tabs.primary {
                    return None;
                }
                Some(
                    self.subfilters_group(browser, &tabs, q.at.shelf, false)
                        .pl(move || px(margin()))
                        .pr(move || px(right_margin())),
                )
            }))
    }

    fn subfilters_group(self, browser: Browser, tabs: &Tabs, shelf: Shelf, inline: bool) -> View {
        let ctx = browser.shell.ui_ctx;
        let filter_items: Vec<_> = tabs
            .items
            .iter()
            .enumerate()
            .skip(tabs.primary)
            .map(|(i, &(_, title, active))| SubfilterItem {
                id: format!("space-tab-{i}").into(),
                label: title,
                active,
                focus_index: i,
            })
            .collect();
        let filters = subfilter_bar(
            ctx,
            filter_items,
            inline,
            move |index| browser.focused(Focus::Filter(index)),
            move |index| {
                browser.shell.note_touch_input();
                self.activate(browser, index);
            },
        );
        let queue = (shelf.playable() && browser.count.get() > 0)
            .then(|| playlist::button(browser, tabs.items.len()));
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .when(!inline, |v| v.min_w_0())
            .gap(px(6.))
            .test_id("creator-subfilters")
            .child(filters)
            .child(queue)
    }

    pub(super) fn view(self, browser: Browser) -> View {
        if !browser.shell.tv {
            return self.tablet(browser);
        }
        let ctx = browser.shell.ui_ctx;
        let shelf = move || {
            browser.route.with(|route| match route {
                Browse::Creator(q) => q.at.shelf,
                _ => Shelf::Videos,
            })
        };
        let desktop = browser.shell.family == UiFamily::LargeScreen;
        let shelves = default_shelves(browser.shell.tv);
        let count = if desktop { shelves.len() } else { 5 };
        let focused =
            move || browser.focused(Focus::Filter(count + usize::from(shelf().playable())));
        view()
            .flex_none()
            .bg(tokens::CHROME)
            .test_id("creator-section")
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .flex_none()
                    .h(move || px(if ctx.get().is_tv() { 76. } else { 64. }))
                    .pl(move || {
                        px(browser.left_inset()
                            + if ctx.get().is_tv() { 24. } else { 16. })
                    })
                    .pr(move || {
                        px(ctx.get().overscan_padding().right
                            + if ctx.get().is_tv() { 24. } else { 16. })
                    })
                    .gap(px(tokens::space::MD))
                    .bg(tokens::CHROME)
                    .border_b_1()
                    .border_color(tokens::hairline)
                    .child(ui_nsh_widgets::UserCard::reactive_avatar(
                        move || self.data.with(|profile| profile.avatar.clone()),
                        move || if ctx.get().is_tv() { 54. } else { 44. },
                    ))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                text(move || {
                                    self.data.with(|p| {
                                        if p.name.is_empty() {
                                            "正在加载资料…".into()
                                        } else {
                                            p.name.clone()
                                        }
                                    })
                                })
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).section)
                                })
                                .text_color(tokens::INK)
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1)
                                .test_id("creator-name"),
                            )
                            .child(
                                text(move || self.data.with(|p| p.subtitle.clone()))
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(tokens::MUTED)
                                    .number_of_lines(1),
                            ),
                    )
                    .child(when(
                        move || {
                            !desktop
                                && !ctx.get().is_tv()
                                && matches!(browser.route.get(), Browse::Creator(q) if !q.mine)
                        },
                        move || {
                            dynamic(move || {
                                let Browse::Creator(q) = browser.route.get() else {
                                    return None;
                                };
                                Some(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(browser.follows.button(browser, q.at.uid))
                                        .child(
                                            (browser.shell.caps.clipboard
                                                || browser.shell.caps.secure_storage)
                                                .then(|| {
                                                    crate::kit::controls::icon_button(
                                                        ctx,
                                                        MORE_HORIZ,
                                                        "空间操作",
                                                        || false,
                                                        || false,
                                                        move || {
                                                            browser.shell.note_touch_input();
                                                            browser.sheet.set(Some(Sheet::Space));
                                                        },
                                                    )
                                                    .test_id("creator-actions")
                                                }),
                                        ),
                                )
                            })
                        },
                    ))
                    .child(when(
                        move || shelf().playable(),
                        move || playlist::button(browser, count),
                    ))
                    .child(when(
                        move || self.data.with(|p| p.room.is_some()),
                        move || {
                            let base = view()
                                .flex_row()
                                .items_center()
                                .gap(px(tokens::space::XS))
                                .px(px(tokens::space::MD))
                                .h(move || {
                                    px(ControlScale::for_distance(ctx.get().distance).pill_height)
                                })
                                .role(AccessibilityRole::Button)
                                .label("进入直播间")
                                .accessibility_state(move || {
                                    selection(shows_focus(ctx.get(), focused()))
                                })
                                .on_press(move || {
                                    browser.shell.note_touch_input();
                                    if let Some(room) = self.room() {
                                        browser.open(Target::Live(room));
                                    }
                                })
                                .child(icon(LIVE, 17., || tokens::ACCENT.rgba()))
                                .child(
                                    text("直播中")
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).label)
                                        })
                                        .text_color(tokens::ACCENT)
                                        .number_of_lines(1),
                                );
                            focus_chrome(base, ctx, focused, || true, tokens::radius::MD)
                        },
                    )),
            )
            .child(if desktop {
                let bar = crate::kit::navigation::SectionBar::new(browser.shell);
                bar.view(move||browser.geometry.get().margin+TileMetrics::INSET,dynamic(move||{
                    let active=shelf().parent();
                    view().flex_row().items_center().gap(px(3.)).children(shelves.iter().copied().enumerate().map(move |(index,kind)|bar.tab(&format!("space-tab-{index}"),kind.label(),active==kind,move||browser.focused(Focus::Filter(index)),move||self.activate(browser,index))))
                }))
            } else {view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::XS))
                    .h(move || px(if ctx.get().is_tv() { 58. } else { 48. }))
                    .pl(move || px(browser.left_inset() + tokens::space::SM))
                    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
                    .border_b_1()
                    .border_color(tokens::hairline)
                    .children((0..=4).map(move |i| {
                        let title = move || {
                            if i < 4 {
                                Shelf::MAIN[i].label()
                            } else if shelf().index() == 4 {
                                shelf().parent().label()
                            } else {
                                "更多"
                            }
                        };
                        let active = move || shelf().index() == i;
                        let focus = move || browser.focused(Focus::Filter(i));
                        crate::kit::tabs::section_tab(browser.shell,title,active,focus,move||self.activate(browser,i)).test_id(&format!("space-tab-{i}"))

                    }))
            })
    }

    pub(super) fn controls(self, b: Browser, shelf: Shelf) -> (usize, usize) {
        let tabs = self.tabs(b, shelf);
        (
            tabs.current,
            tabs.items.len().saturating_sub(1)
                + usize::from(shelf.playable())
                + usize::from(self.room().is_some()),
        )
    }

    pub(super) fn activate(self, b: Browser, index: usize) {
        let Browse::Creator(query) = b.route.get_untracked() else {
            return;
        };
        let tabs = self.tabs(b, query.at.shelf);
        if let Some(&(shelf, _, _)) = tabs.items.get(index) {
            b.change_shelf(shelf);
        } else if index == tabs.items.len() && query.at.shelf.playable() {
            b.offer_queue(None);
        } else if let Some(room) = self.room() {
            b.open(Target::Live(room));
        }
    }
}

pub(super) fn searchable(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Creator(query)
            if !query.at.shelf.is_following()
                && !query.at.shelf.is_fans()
                && !matches!(
                    query.at.shelf,
                    Shelf::Blacklist | Shelf::Mutual | Shelf::Account(_)
                )
    )
}

#[derive(Clone)]
pub(in crate::features::feed) struct SubfilterItem {
    pub(in crate::features::feed) id: SharedString,
    pub(in crate::features::feed) label: &'static str,
    pub(in crate::features::feed) active: bool,
    pub(in crate::features::feed) focus_index: usize,
}

const SPACE_SUBFILTER_INLINE_GAP: f32 = 20.;

fn measured_label_width(font: &str, size: f32, label: &str) -> f32 {
    let floor: f32 = label
        .chars()
        .map(|ch| {
            if ch.is_ascii() {
                0.58 * size
            } else {
                1.08 * size
            }
        })
        .sum();
    measure_text(font, label).0.max(floor)
}

pub(in crate::features::feed) fn space_nav_right_margin(ctx: crate::policy::UiContext) -> f32 {
    ctx.grid_margin()
        + if ctx.is_phone() {
            0.
        } else {
            ctx.overscan_padding().right
        }
}

pub(in crate::features::feed) fn space_nav_inner_width(
    ctx: crate::policy::UiContext,
    bottom_nav: bool,
    measured_width: f32,
) -> f32 {
    let width = if measured_width > 0. {
        measured_width
    } else {
        ctx.content_width() - if bottom_nav { 0. } else { ctx.rail_width() }
    };
    (width - ctx.grid_margin() - space_nav_right_margin(ctx)).max(0.)
}

pub(in crate::features::feed) fn subfilter_fits_inline(
    ctx: crate::policy::UiContext,
    inner_width: f32,
    primary_labels: &[&str],
    filter_labels: &[&str],
    trailing_labels: &[&str],
) -> bool {
    use ui_nsh_widgets::tokens::{ControlContext, ControlLayout};
    if filter_labels.is_empty() || ctx.is_tv() || inner_width <= 0. {
        return false;
    }
    let style = ctx.controls();
    let tab_style = ctx.tabs();
    let scale = font_scale().max(0.5);
    let tab_size = tab_style.font * scale;
    let tab_font = format!("{} {tab_size}px sans-serif", tab_style.selected_weight.0);
    let (tab_pad, tab_gap) = match style.layout {
        ControlLayout::Desktop => (20., 3.),
        _ => (tokens::space::MD * 2., tokens::space::XS),
    };
    let primary_width: f32 = primary_labels
        .iter()
        .map(|label| measured_label_width(&tab_font, tab_size, label) + tab_pad)
        .sum::<f32>()
        + tab_gap * primary_labels.len().saturating_sub(1) as f32;

    let filter_width = if (2..=4).contains(&filter_labels.len()) {
        let seg_size = 12.5 * scale;
        let seg_font = format!("500 {seg_size}px sans-serif");
        4. + filter_labels
            .iter()
            .map(|label| measured_label_width(&seg_font, seg_size, label) + 16.)
            .sum::<f32>()
            + 2. * filter_labels.len().saturating_sub(1) as f32
    } else {
        let chip_size = tokens::TypeScale::HANDHELD.label * scale;
        let chip_font = format!("500 {chip_size}px sans-serif");
        let chip_pad = if style.layout == ControlLayout::Desktop {
            16.
        } else {
            20.
        };
        filter_labels
            .iter()
            .map(|label| measured_label_width(&chip_font, chip_size, label) + chip_pad)
            .sum::<f32>()
            + tokens::space::XS * filter_labels.len().saturating_sub(1) as f32
    };

    let trailing_width: f32 = if trailing_labels.is_empty() {
        0.
    } else {
        let btn_size = style.typography.label * scale;
        let btn_font = format!("500 {btn_size}px sans-serif");
        let icon_and_pad = style.scale.icon * 0.82 + tokens::space::SM + tokens::space::MD * 2.;
        trailing_labels
            .iter()
            .map(|label| 6. + measured_label_width(&btn_font, btn_size, label) + icon_and_pad)
            .sum()
    };

    primary_width + SPACE_SUBFILTER_INLINE_GAP + filter_width + trailing_width <= inner_width
}

pub(in crate::features::feed) fn subfilter_bar(
    ctx: Memo<crate::policy::UiContext>,
    items: Vec<SubfilterItem>,
    inline: bool,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> View {
    let selected = items.iter().position(|item| item.active);
    let focus_indices: Vec<usize> = items.iter().map(|item| item.focus_index).collect();
    let focus_indices = stored(focus_indices);
    let item_focused = move |index: usize| {
        focus_indices
            .with(|indices| indices.get(index).copied())
            .is_some_and(focused)
    };
    let select = move |index: usize| {
        if let Some(focus_index) = focus_indices.with(|indices| indices.get(index).copied()) {
            on_select(focus_index);
        }
    };
    if (2..=4).contains(&items.len()) {
        let seg_items = items
            .into_iter()
            .map(|item| crate::kit::controls::SegmentedItem::new(item.label).with_test_id(item.id))
            .collect();
        let control = crate::kit::controls::SegmentedControl::new()
            .compact(inline)
            .role(AccessibilityRole::Tab)
            .view(
                ctx,
                seg_items,
                move || selected,
                item_focused,
                || true,
                select,
            )
            .test_id("space-subfilters-segmented");
        if inline {
            return control;
        }
        return view().flex_1().min_w_0().child(
            scroll().horizontal().scrollbar(false).w_full().child(
                view()
                    .flex_row()
                    .items_center()
                    .min_h(px(tokens::MIN_TOUCH_TARGET))
                    .py(px(tokens::space::XS))
                    .child(control),
            ),
        );
    }
    let filter_items: Vec<_> = items
        .into_iter()
        .map(|item| crate::kit::controls::FilterItem::new(item.label).with_test_id(item.id))
        .collect();
    let filter_items = stored(filter_items);
    let strip = crate::kit::controls::FilterStrip::new()
        .inline(inline)
        .role(AccessibilityRole::Tab)
        .view(
            ctx,
            move || filter_items.with(|items| items.clone()),
            move || selected,
            item_focused,
            select,
        );
    if inline {
        return view()
            .flex_none()
            .test_id("space-subfilters-strip")
            .child(strip);
    }
    view()
        .flex_1()
        .min_w_0()
        .test_id("space-subfilters-strip")
        .child(strip)
}

impl Browser {
    fn view_space(self, query: Query, focus: Focus) {
        if self.shell.family == UiFamily::LargeScreen {
            self.go(Browse::Creator(query));
            self.focus.set(focus);
            return;
        }
        self.reset_grid();
        self.route.set(Browse::Creator(query));
        self.focus.set(focus);
        self.fetch(Load::Open);
    }

    pub(super) fn search_space(self, term: &str) {
        let Browse::Creator(query) = self.route.get_untracked() else {
            return;
        };
        let target = if query.at.shelf.searchable() {
            query
        } else {
            let shelf = if self.shell.tv {
                Shelf::Videos
            } else {
                Shelf::Uploads
            };
            Query {
                at: Location {
                    uid: query.at.uid,
                    shelf,
                },
                ..query
            }
        };
        self.view_space(target.search(term), Focus::Card(0));
    }

    fn change_shelf(self, shelf: Shelf) {
        let Browse::Creator(query) = self.route.get_untracked() else {
            return;
        };
        if matches!(query.at.shelf, Shelf::List(_)) {
            let parent = self.previous.with(|prior| {
                let origin = prior.front()?;
                let Browse::Creator(parent) = &origin.grid.route else {
                    return None;
                };
                if origin.video.is_some() || parent.at.uid != query.at.uid {
                    return None;
                }
                let selected = parent.at.shelf;
                if selected != shelf {
                    prior.pop_front();
                }
                Some(selected)
            });
            if parent == Some(shelf) {
                self.back();
                return;
            }
        }
        let focus = Focus::Filter(self.creator.tabs(self, shelf).current);
        if query.at.shelf == shelf && query.keyword.is_empty() {
            self.list.scroll_to_offset(px(0.), true);
            self.anchor.replace(0);
            self.focus.set(focus);
        } else {
            self.view_space(
                Location {
                    uid: query.at.uid,
                    shelf,
                }
                .into(),
                focus,
            );
        }
    }
}

pub(super) fn more(b: Browser) -> View {
    #[derive(Clone, Copy)]
    enum SpaceChoice {
        Shelf(Shelf),
        MineShelf(Shelf),
        Mutual,
        ToggleSpecial,
        Chat,
        Report,
        CopyHome,
    }
    let Browse::Creator(q) = b.route.get_untracked() else {
        return view();
    };
    let uid = q.at.uid;
    let tablet = b.shell.policy_untracked().is_tablet();
    let tv = b.shell.policy_untracked().is_tv();
    let main_uid = b.main_uid();
    let is_self = main_uid == Some(uid);
    let signed_in = main_uid.is_some();
    let mut items = Vec::new();
    let mut actions = Vec::new();
    let mut push = |choice: Choice, action: SpaceChoice| {
        items.push(choice);
        actions.push(action);
    };
    if tv {
        let current = q.at.shelf.parent();
        for s in Shelf::EXTRA {
            push(
                Choice::new(
                    s.label(),
                    match s {
                        Shelf::Books => "专栏文集",
                        Shelf::Favorites => "公开的收藏夹",
                        Shelf::Subscriptions => "收藏的公开合集和列表",
                        Shelf::Series => "公开的追番记录",
                        Shelf::Cinema => "公开的追剧记录",
                        _ => "",
                    },
                    s == current,
                ),
                SpaceChoice::Shelf(s),
            );
        }
    }
    if !tv {
        if !is_self {
            if signed_in {
                push(
                    Choice::new(
                        "共同关注",
                        "查看你们共同关注的 UP 主",
                        q.at.shelf == Shelf::Mutual,
                    ),
                    SpaceChoice::Mutual,
                );
                if b.follows.is_following(uid) {
                    let special = b.follows.is_special(uid);
                    push(
                        Choice::new(
                            if special {
                                "取消特别关注"
                            } else {
                                "设为特别关注"
                            },
                            "",
                            special,
                        ),
                        SpaceChoice::ToggleSpecial,
                    );
                }
            }
            if b.shell.caps.secure_storage {
                push(Choice::new("发私信", "", false), SpaceChoice::Chat);
            }
            if signed_in {
                push(Choice::new("举报用户", "", false), SpaceChoice::Report);
            }
        } else if !tablet {
            push(
                Choice::new("关注管理", "关注分组与特别关注", false),
                SpaceChoice::MineShelf(Shelf::Following),
            );
            push(
                Choice::new("我的粉丝", "粉丝列表与移除粉丝", false),
                SpaceChoice::MineShelf(Shelf::Fans),
            );
            push(
                Choice::new("互相关注", "", false),
                SpaceChoice::MineShelf(Shelf::MutualFans),
            );
            push(
                Choice::new("平台黑名单", "", false),
                SpaceChoice::MineShelf(Shelf::Blacklist),
            );
        }
        if b.shell.caps.clipboard {
            push(
                Choice::new("分享主页", "复制链接", false),
                SpaceChoice::CopyHome,
            );
        }
    }
    let picker = Picker::for_shell(b.shell);
    picker.set(if tv { "空间栏目" } else { "空间操作" }, items, None);
    let actions = stored(actions);
    let close = move || b.sheet.set(None);
    let choose = move |index| {
        let Some(action) = actions.with(|list| list.get(index).copied()) else {
            close();
            return;
        };
        match action {
            SpaceChoice::Shelf(s) => {
                close();
                b.change_shelf(s);
            }
            SpaceChoice::MineShelf(s) => {
                close();
                b.go(Browse::Creator(Query::mine(uid, s)));
            }
            SpaceChoice::Mutual => {
                close();
                b.change_shelf(Shelf::Mutual);
            }
            SpaceChoice::ToggleSpecial => {
                close();
                b.follows.toggle_special(b, uid);
            }
            SpaceChoice::Chat => b.sheet.set(Some(Sheet::Chat(uid))),
            SpaceChoice::Report => b.sheet.set(Some(Sheet::ReportUser(uid))),
            SpaceChoice::CopyHome => {
                close();
                b.copy(app_core::links::LinkTarget::user_home(uid).into());
            }
        }
    };
    on_back_press(move || {
        close();
        true
    });
    b.shell.on_key(move |key| picker.key(key, close, choose));
    picker.view(close, choose)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_space_tabs_follow_the_profile_and_scope_filters_to_the_selected_tab() {
        let input = |kind, sections| SpaceSection {
            kind,
            sections,
            collections: Vec::new(),
        };
        let sections = sections(
            &[
                input(SpaceTab::Home, vec![]),
                input(SpaceTab::Dynamics, vec![ContentKind::Dynamics]),
                input(
                    SpaceTab::Uploads,
                    vec![ContentKind::Articles, ContentKind::Videos],
                ),
                input(SpaceTab::Favorites, vec![]),
            ],
            false,
        );
        let posts = Tabs::new(&sections, Shelf::PostPictures, false);
        assert_eq!(posts.primary, 3);
        assert_eq!(posts.current, 1);
        assert_eq!(posts.items[2], (Shelf::Uploads, "投稿", false));
        assert_eq!(posts.items[5], (Shelf::PostPictures, "图文", true));
        let uploads = Tabs::new(&sections, Shelf::Videos, false);
        assert_eq!(uploads.current, 2);
        assert_eq!(uploads.items[4], (Shelf::Videos, "视频", true));
        assert_eq!(Tabs::new(&sections, Shelf::Overview, false).items.len(), 3);
    }

    #[test]
    fn tv_default_shelves_omit_articles_posts_and_books_and_align_with_tabs() {
        let shelves = default_shelves(true);
        assert_eq!(shelves, &TV_SHELVES);
        assert!(!shelves.contains(&Shelf::Articles));
        assert!(!shelves.contains(&Shelf::Posts));
        assert!(!shelves.contains(&Shelf::Books));
        for (index, &shelf) in shelves.iter().enumerate() {
            let tabs = Tabs::new(&[], shelf, true);
            assert_eq!(tabs.items.len(), shelves.len());
            assert_eq!(tabs.current, index);
            assert_eq!(tabs.items[index].0, shelf);
        }
    }
}
