use std::num::NonZeroU64;

use super::*;
use crate::{
    kit::focus::{focus_chrome, shows_focus},
    picker::{Choice, Picker},
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::creator::{self, Location, Query, Shelf};

#[derive(Default, Clone, PartialEq, Eq)]
struct Profile {
    name: String,
    avatar: Option<String>,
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

fn selected(shelf: Shelf) -> usize {
    SHELVES
        .iter()
        .position(|s| *s == shelf.parent())
        .unwrap_or(0)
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
                Ok(profile) => {
                    let avatar = profile
                        .avatar
                        .as_deref()
                        .and_then(|url| mobile_client::rich::thumbnail(url, 160));
                    let name = profile.name;
                    let room = profile
                        .live
                        .filter(|room| room.online)
                        .map(|room| room.room);
                    let subtitle = [
                        profile.followers.map(|n| format!("{} 粉丝", number(n))),
                        profile.following.map(|n| format!("{} 关注", number(n))),
                        (!profile.description.trim().is_empty()).then_some(profile.description),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("   ·   ");
                    self.data.set(Profile {
                        name,
                        avatar,
                        subtitle,
                        room,
                    });
                }
                Err(e) => {
                    log::warn!("creator profile unavailable ({})", e.diagnostic());
                    self.data.set(Profile {
                        name: "UP 主空间".into(),
                        subtitle: "资料暂时无法加载".into(),
                        ..Default::default()
                    });
                }
            },
        );
    }

    pub(super) fn view(self, browser: Browser) -> View {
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
            .bg(rgb(tokens::CHROME))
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
                    .bg(rgb(tokens::CHROME))
                    .border_b_1()
                    .border_color(tokens::hairline())
                    .child(
                        view()
                            .size(move || px(if ctx.get().is_tv() { 54. } else { 44. }))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(rgb(tokens::RAISED))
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
                                .text_color(rgb(tokens::INK))
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1)
                                .test_id("creator-name"),
                            )
                            .child(
                                text(move || self.data.with(|p| p.subtitle.clone()))
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(rgb(tokens::MUTED))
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
                                .child(icon(LIVE, 17., || rgb(tokens::ACCENT)))
                                .child(
                                    text("直播中")
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).label)
                                        })
                                        .text_color(rgb(tokens::ACCENT))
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
                    .border_color(tokens::hairline())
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

    pub(super) fn controls(self, shelf: Shelf, family: UiFamily) -> (usize, usize) {
        if family == UiFamily::LargeScreen {
            return (
                selected(shelf),
                SHELVES.len() - 1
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
            if let Some(shelf) = SHELVES.get(index) {
                b.change_shelf(*shelf);
            } else if index == SHELVES.len() && query.at.shelf.playable() {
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

pub(super) fn shelves() -> &'static [Shelf] {
    &SHELVES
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
            selected(shelf)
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
    on_host_event("lab.key", move |event| {
        if let Some(key) = event.as_str() {
            picker.key(key, close, choose)
        }
    });
    picker.view(close, choose)
}
