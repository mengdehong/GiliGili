use std::num::NonZeroU64;

use super::*;
use crate::{
    kit::focus::{focus_chrome, shows_focus},
    picker::{Choice, Picker},
    tokens::{self, ControlScale, TypeScale},
};
use app_core::space::content::{ContentKind, SpaceTab, Tab as SpaceSection};
use mobile_client::creator::{self, Location, Query, Shelf};

#[derive(Default, Clone, PartialEq, Eq)]
struct Profile {
    tabs: Vec<Section>,
    name: String,
    avatar: Option<String>,
    banner: Option<String>,
    level: Option<u8>,
    subtitle: String,
    room: Option<NonZeroU64>,
}

#[derive(Clone, Copy)]
pub(super) struct Header {
    data: Signal<Profile>,
    owner: Stored<Option<NonZeroU64>>,
    request: Task,
}

const SHELVES: [Shelf; 8] = [
    Shelf::Videos,
    Shelf::Collections,
    Shelf::Articles,
    Shelf::Posts,
    Shelf::Books,
    Shelf::Favorites,
    Shelf::Subscriptions,
    Shelf::Series,
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Section {
    tab: Option<SpaceTab>,
    shelves: Vec<Shelf>,
}

fn sections(tabs: &[SpaceSection]) -> Vec<Section> {
    tabs.iter()
        .filter_map(|tab| {
            let shelves = match tab.kind {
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
                SpaceTab::Bangumi => vec![Shelf::Series],
                SpaceTab::Courses => vec![Shelf::Courses],
            };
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
    fn new(sections: &[Section], shelf: Shelf) -> Self {
        let shelf = shelf.parent();
        if sections.is_empty() {
            let items = SHELVES
                .iter()
                .map(|&kind| (kind, kind.label(), kind == shelf))
                .collect();
            let current = SHELVES.iter().position(|&s| s == shelf).unwrap_or(0);
            return Self {
                items,
                current,
                primary: SHELVES.len(),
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

    pub(super) fn room(self) -> Option<NonZeroU64> {
        self.data.with_untracked(|profile| profile.room)
    }

    pub(super) fn load(self, shell: Shell, uid: NonZeroU64, refresh: bool) {
        if self.owner.get() == Some(uid) && !refresh {
            return;
        }
        if self.owner.replace(Some(uid)) != Some(uid) {
            self.data.set(Profile::default());
        }
        shell.load(
            self.request,
            Priority::Interactive,
            move |app| creator::profile(app, uid),
            move |result| match result {
                Ok(profile) => self.apply(&profile),
                Err(e) => self.failed(&e),
            },
        );
    }

    fn failed(self, e: &RequestError) {
        log::warn!("creator profile unavailable ({})", e.diagnostic());
        self.data.set(Profile {
            name: "UP 主空间".into(),
            subtitle: "资料暂时无法加载".into(),
            ..Default::default()
        });
    }

    fn apply(self, profile: &creator::Profile) {
        let avatar = profile
            .avatar
            .as_deref()
            .and_then(|url| mobile_client::rich::thumbnail(url, 160));
        let name = profile.name.clone();
        let room = profile
            .live
            .as_ref()
            .filter(|room| room.online)
            .map(|room| room.room);
        let subtitle = ui_nsh_widgets::space::Stats {
            following: profile.following,
            fans: profile.followers,
            likes: None,
        }
        .summary(&profile.description, |n| number(n).to_string());
        let mut tabs = sections(&profile.tabs);
        if tabs.is_empty() {
            tabs.push(Section {
                tab: Some(SpaceTab::Home),
                shelves: vec![Shelf::Overview],
            });
        }
        if profile.medals_visible {
            tabs.push(Section {
                tab: None,
                shelves: vec![Shelf::Medals],
            });
        }
        self.data.set(Profile {
            tabs,
            name,
            banner: profile.banner.as_deref().and_then(catalog::image_source),
            level: profile.level,
            avatar,
            subtitle,
            room,
        });
    }

    pub(super) fn enter(self, b: Browser, mut q: Query, mode: Load) {
        let uid = q.at.uid;
        self.request.cancel();
        if self.owner.replace(Some(uid)) != Some(uid) {
            self.data.set(Profile::default());
        }
        b.error.set(None);
        b.retry.replace(Load::Refresh);
        b.loading.set(true);
        b.refreshing
            .set(mode == Load::Refresh && b.count.get_untracked() > 0);
        b.shell.load(
            b.request,
            Priority::Interactive,
            move |app| creator::profile(app, uid),
            move |result| {
                let profile = match result {
                    Ok(profile) => {
                        self.apply(&profile);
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
                            b.error.set(Some(describe(&e)));
                            b.refreshing.set(false);
                            b.loading.set(false);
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
                    b.display(creator::overview(profile).into(), mode);
                    b.refreshing.set(false);
                    b.loading.set(false);
                } else {
                    b.fetch(Load::Open);
                }
            },
        );
    }

    fn tabs(self, b: Browser, shelf: Shelf) -> Tabs {
        self.data.with_untracked(|p| {
            Tabs::new(
                if b.shell.policy_untracked().is_tablet() {
                    &p.tabs
                } else {
                    &[]
                },
                shelf,
            )
        })
    }

    pub(super) fn swipe(self, b: Browser, shelf: Shelf, swipe: Swipe) {
        let index = if b.shell.family == UiFamily::LargeScreen {
            let tabs = self.tabs(b, shelf);
            let items = &tabs.items[..tabs.primary];
            swipe.index(items, items[tabs.current])
        } else {
            swipe.index(&Shelf::MAIN, shelf.parent())
        };
        if let Some(i) = index {
            self.activate(b, i);
        }
    }

    fn tablet(self, browser: Browser) -> View {
        let ctx = browser.shell.ui_ctx;
        let bar = crate::kit::navigation::SectionBar::new(browser.shell);
        let margin = move || ctx.get().grid_margin();
        view()
            .w_full()
            .flex_none()
            .test_id("creator-section")
            .child(
                view()
                    .px(move || px(margin()))
                    .pt(px(12.))
                    .child(dynamic(move || {
                        let Browse::Creator(q) = browser.route.get() else {
                            return None;
                        };
                        let profile = self.data.get();
                        let uid = q.at.uid;
                        let white = tokens::player::INK;
                        let name = if profile.name.is_empty() {
                            "正在加载资料…".into()
                        } else {
                            profile.name
                        };
                        let row = ui_nsh_widgets::space::Identity {
                            name,
                            avatar: profile.avatar,
                            level: profile.level,
                            ..Default::default()
                        }
                        .view(
                            1.,
                            label(format!("UID {uid}"), 12., white),
                            None::<View>,
                        );
                        let metrics = view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(6.))
                            .bg(tokens::CHROME)
                            .child(browser.follows.button(browser, uid))
                            .child(
                                (browser.shell.secure_storage
                                    && browser.main_uid() != Some(uid)
                                    && ctx.get().content_width() - ctx.get().rail_width() >= 650.)
                                    .then(|| {
                                        ui_nsh_widgets::space::Action::Whisper.view(
                                            ctx,
                                            false,
                                            || false,
                                            move || {
                                                browser.shell.note_touch_input();
                                                browser.sheet.set(Some(Sheet::Chat(uid)));
                                            },
                                        )
                                    }),
                            )
                            .child(profile.room.map(|room| {
                                crate::kit::controls::pill_button(
                                    ctx,
                                    Some(LIVE),
                                    "直播中",
                                    move || {
                                        browser.focused(Focus::Filter(
                                            self.tabs(browser, q.at.shelf).items.len()
                                                + usize::from(q.at.shelf.playable()),
                                        ))
                                    },
                                    || false,
                                    move || browser.open(Target::Live(room)),
                                )
                            }))
                            .child(
                                (browser.shell.clipboard || browser.shell.secure_storage).then(
                                    || {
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
                                    },
                                ),
                            );
                        let policy = ctx.get();
                        let narrow = policy.content_width() - policy.rail_width() < 650.;
                        let height = if policy.content_height() < 460. {
                            if narrow { 118. } else { 86. }
                        } else {
                            150.
                        };
                        Some(
                            ui_nsh_widgets::space::banner(profile.banner, narrow, row, metrics)
                                .min_h(px(height))
                                .h(px(height)),
                        )
                    })),
            )
            .child(when(
                move || {
                    self.data.with(|p| !p.subtitle.is_empty()) && ctx.get().content_height() > 460.
                },
                move || {
                    label(
                        move || self.data.with(|p| p.subtitle.clone()),
                        13.,
                        tokens::MUTED,
                    )
                    .px(move || px(margin()))
                    .pt(px(6.))
                },
            ))
            .child(bar.view(
                margin,
                dynamic(move || {
                    let Browse::Creator(q) = browser.route.get() else {
                        return view();
                    };
                    let tabs = self.data.with(|p| Tabs::new(&p.tabs, q.at.shelf));
                    let mut line = bar.line();
                    for (i, &(_, label, active)) in tabs.items.iter().enumerate() {
                        if i == tabs.primary {
                            line = line.child(view().flex_1().min_w(px(12.)));
                        }
                        line = line.child(ui_nsh_widgets::browse::tab(
                            ctx,
                            &format!("space-tab-{i}"),
                            label,
                            active,
                            move || browser.focused(Focus::Filter(i)),
                            move || {
                                browser.shell.note_touch_input();
                                self.activate(browser, i)
                            },
                        ));
                    }
                    if q.at.shelf.playable() && browser.count.get() > 0 {
                        if tabs.primary == tabs.items.len() {
                            line = line.child(view().flex_1());
                        }
                        line = line.child(playlist::button(browser, tabs.items.len()));
                    }
                    line
                }),
            ))
    }

    pub(super) fn view(self, browser: Browser) -> View {
        if browser.shell.policy_untracked().is_tablet() {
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
        let count = if desktop { SHELVES.len() } else { 5 };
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
                    .child(
                        view()
                            .size(move || px(if ctx.get().is_tv() { 54. } else { 44. }))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(tokens::RAISED)
                            .child(
                                image(move || {
                                    ImageSrc::from(
                                        self.data.with(|profile| {
                                            profile.avatar.clone().unwrap_or_default()
                                        }),
                                    )
                                })
                                .size_full()
                                .object_fit(ResizeMode::Cover),
                            ),
                    )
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
                    view().flex_row().items_center().gap(px(3.)).children(SHELVES.iter().copied().enumerate().map(move |(index,kind)|bar.tab(&format!("space-tab-{index}"),kind.label(),active==kind,move||browser.focused(Focus::Filter(index)),move||self.activate(browser,index))))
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
        if b.shell.family == UiFamily::LargeScreen {
            let tabs = self.tabs(b, shelf);
            return (
                tabs.current,
                tabs.items.len() - 1
                    + usize::from(shelf.playable())
                    + usize::from(self.room().is_some()),
            );
        }
        (
            shelf.index(),
            4 + usize::from(shelf.playable()) + usize::from(self.room().is_some()),
        )
    }

    pub(super) fn activate(self, b: Browser, index: usize) {
        let Browse::Creator(query) = b.route.get_untracked() else {
            return;
        };
        if b.shell.family == UiFamily::LargeScreen {
            let tabs = self.tabs(b, query.at.shelf);
            if let Some(&(shelf, _, _)) = tabs.items.get(index) {
                b.change_shelf(shelf);
            } else if index == tabs.items.len() && query.at.shelf.playable() {
                b.offer_queue(None);
            } else if let Some(room) = self.room() {
                b.open(Target::Live(room));
            }
            return;
        }
        if let Some(shelf) = Shelf::MAIN.get(index) {
            b.change_shelf(*shelf);
        } else if index == 4 {
            b.sheet.set(Some(Sheet::Space));
        } else if index == 5 && query.at.shelf.playable() {
            b.offer_queue(None);
        } else if let Some(room) = self.room() {
            b.open(Target::Live(room));
        }
    }
}

pub(super) fn searchable(route: &Browse) -> bool {
    matches!(route,Browse::Creator(query) if query.at.shelf.searchable())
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
        if let Browse::Creator(query) = self.route.get_untracked()
            && query.at.shelf.searchable()
        {
            self.view_space(query.search(term), Focus::Card(0));
        }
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
        let focus = Focus::Filter(if self.shell.family == UiFamily::LargeScreen {
            self.creator.tabs(self, shelf).current
        } else {
            shelf.index()
        });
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
    if b.shell.policy_untracked().is_tablet()
        && let Browse::Creator(q) = b.route.get_untracked()
    {
        let uid = q.at.uid;
        let picker = Picker::for_shell(b.shell);
        let can_chat = b.shell.secure_storage && b.main_uid() != Some(uid);
        let mut items = if b.shell.clipboard {
            vec![
                Choice::new("分享主页", "复制链接", false),
                Choice::new("复制 UID", uid.to_string(), false),
            ]
        } else {
            Vec::new()
        };
        let chat_index = items.len();
        if can_chat {
            items.push(Choice::new("发私信", "", false));
        }
        picker.set("空间操作", items, None);
        let close = move || b.sheet.set(None);
        let choose = move |index| {
            if index == chat_index && can_chat {
                b.sheet.set(Some(Sheet::Chat(uid)));
                return;
            }
            close();
            mine::space::copy(
                b,
                if index == 0 {
                    app_core::links::LinkTarget::user_home(uid).into()
                } else {
                    uid.to_string()
                },
            );
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |event| {
            if let Some(key) = event.as_str() {
                picker.key(key, close, choose)
            }
        });
        return picker.view(close, choose);
    }
    let current = b.route.with_untracked(|r| {
        if let Browse::Creator(q) = r {
            q.at.shelf.parent()
        } else {
            Shelf::Videos
        }
    });
    let picker = Picker::for_shell(b.shell);
    picker.set(
        "空间栏目",
        Shelf::EXTRA
            .into_iter()
            .map(|s| {
                Choice::new(
                    s.label(),
                    match s {
                        Shelf::Books => "专栏文集",
                        Shelf::Favorites => "公开的收藏夹",
                        Shelf::Subscriptions => "收藏的公开合集和列表",
                        Shelf::Series => "公开的追番记录",
                        _ => "",
                    },
                    s == current,
                )
            })
            .collect(),
        None,
    );
    let close = move || b.sheet.set(None);
    let choose = move |i| {
        close();
        if let Some(s) = Shelf::EXTRA.get(i).copied() {
            b.change_shelf(s);
        }
    };
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            picker.key(key, close, choose)
        }
    });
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
        let sections = sections(&[
            input(SpaceTab::Home, vec![]),
            input(SpaceTab::Dynamics, vec![ContentKind::Dynamics]),
            input(
                SpaceTab::Uploads,
                vec![ContentKind::Articles, ContentKind::Videos],
            ),
            input(SpaceTab::Favorites, vec![]),
        ]);
        let posts = Tabs::new(&sections, Shelf::PostPictures);
        assert_eq!(posts.primary, 3);
        assert_eq!(posts.current, 1);
        assert_eq!(posts.items[2], (Shelf::Uploads, "投稿", false));
        assert_eq!(posts.items[5], (Shelf::PostPictures, "图文", true));
        let uploads = Tabs::new(&sections, Shelf::Videos);
        assert_eq!(uploads.current, 2);
        assert_eq!(uploads.items[4], (Shelf::Videos, "视频", true));
        assert_eq!(Tabs::new(&sections, Shelf::Overview).items.len(), 3);
    }
}
