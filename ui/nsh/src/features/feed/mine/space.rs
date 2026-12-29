pub(in crate::features::feed) mod account;

use super::*;
use crate::{
    kit::{
        controls,
        focus::{focus_border_width, shows_focus},
        tabs::{ScrollableTabs, TabItem},
    },
    picker::{Choice, Picker},
};
use app_core::space::content::{ContentKind, SpaceTab};
use mobile_client::creator::{self, Query, Section as AccountSection, Shelf};

const RECORD_SHELVES: [Shelf; 2] = [
    Shelf::Account(AccountSection::Coins),
    Shelf::Account(AccountSection::Experience),
];

pub(in crate::features::feed) fn secondary_slide(old: Shelf, new: Shelf) -> Option<f32> {
    if old == new {
        return None;
    }
    let pair = if RECORD_SHELVES.contains(&old) && RECORD_SHELVES.contains(&new) {
        Some((
            RECORD_SHELVES.iter().position(|shelf| *shelf == old)?,
            RECORD_SHELVES.iter().position(|shelf| *shelf == new)?,
        ))
    } else if matches!(old, Shelf::Fans | Shelf::MutualFans)
        && matches!(new, Shelf::Fans | Shelf::MutualFans)
    {
        Some((
            usize::from(old == Shelf::MutualFans),
            usize::from(new == Shelf::MutualFans),
        ))
    } else {
        None
    };
    let (old_index, new_index) = pair?;
    let delta = crate::kit::transition::ordered(&old_index, &new_index);
    (delta != 0.).then_some(delta)
}

pub(in crate::features::feed) fn own(route: &Browse) -> bool {
    matches!(route, Browse::Creator(q) if q.mine)
}

pub(in crate::features::feed) fn account(route: &Browse) -> Option<(NonZeroU64, AccountSection)> {
    if let Browse::Creator(q) = route
        && q.mine
        && let Shelf::Account(section) = q.at.shelf
    {
        Some((q.at.uid, section))
    } else {
        None
    }
}

#[derive(Default, Clone, PartialEq)]
struct Info {
    banner: Option<String>,
    uploads: Vec<Shelf>,
    dynamics: bool,
    medals: bool,
    loaded: bool,
}

pub(in crate::features::feed) fn uploads(kinds: &[ContentKind]) -> Vec<Shelf> {
    if kinds == [ContentKind::Articles] {
        return vec![Shelf::Uploads];
    }
    let filters = ui_model::space::upload_sections(kinds);
    let sections = if filters.is_empty() { kinds } else { &filters };
    sections
        .iter()
        .filter_map(|kind| {
            Some(match kind {
                ContentKind::AllUploads => Shelf::Uploads,
                ContentKind::Videos => Shelf::Videos,
                ContentKind::Articles => Shelf::Articles,
                ContentKind::Collections => Shelf::Collections,
                ContentKind::ArticleCollections => Shelf::Books,
                ContentKind::ChargingVideos => Shelf::Charging,
                ContentKind::Audio => Shelf::Audio,
                ContentKind::Comics => Shelf::Comics,
                _ => return None,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct Space {
    info: Signal<Info>,
    total: Signal<Option<u64>>,
    profile: Task,
    count: Task,
    loaded: Stored<Option<NonZeroU64>>,
    refresh: Signal<u64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Switch,
    Uid,
    Metric(Shelf),
    More,
    Tab(Shelf),
    Filter(Shelf),
    Queue,
    Submit,
}

fn group(s: Shelf) -> Shelf {
    if s.posts() {
        Shelf::Posts
    } else if s.is_following() {
        Shelf::Following
    } else if s.is_fans() {
        Shelf::Fans
    } else if s.directory() || matches!(s, Shelf::Account(_) | Shelf::Series | Shelf::Cinema) {
        s
    } else {
        Shelf::Uploads
    }
}

fn is_secondary(s: Shelf) -> bool {
    s.directory()
        || matches!(
            s,
            Shelf::Series
                | Shelf::Cinema
                | Shelf::Account(
                    AccountSection::Privacy
                        | AccountSection::Security
                        | AccountSection::Coins
                        | AccountSection::Experience
                )
        )
}

impl Info {
    fn tabs(&self) -> Vec<Shelf> {
        let mut tabs = Vec::new();
        if self.dynamics {
            tabs.push(Shelf::Posts);
        }
        if let Some(&s) = self.uploads.first() {
            tabs.push(s);
        }
        tabs.push(Shelf::Account(AccountSection::Profile));
        tabs
    }

    fn actions(
        &self,
        s: Shelf,
        playable: bool,
        clipboard: bool,
        submit: bool,
        tv: bool,
    ) -> Vec<Action> {
        let mut result = vec![Action::Switch];
        if clipboard {
            result.push(Action::Uid);
        }
        if self.dynamics && !tv {
            result.push(Action::Metric(Shelf::Posts));
        }
        result.push(Action::Metric(Shelf::Following));
        if !tv {
            result.push(Action::Metric(Shelf::Fans));
            result.push(Action::More);
        }
        result.extend(self.tabs().into_iter().map(Action::Tab));
        let filters: &[Shelf] = match group(s) {
            Shelf::Posts if !tv => &[Shelf::Posts, Shelf::PostVideos, Shelf::PostPictures],
            Shelf::Uploads if matches!(s, Shelf::List(_)) => std::slice::from_ref(&s),
            Shelf::Uploads if self.uploads.len() > 1 => &self.uploads,
            Shelf::Account(AccountSection::Coins | AccountSection::Experience) => &[
                Shelf::Account(AccountSection::Coins),
                Shelf::Account(AccountSection::Experience),
            ],
            _ => &[],
        };
        result.extend(filters.iter().copied().map(Action::Filter));
        if s.playable() && playable {
            result.push(Action::Queue);
        }
        if !tv && submit && group(s) == Shelf::Uploads && !matches!(s, Shelf::List(_)) {
            result.push(Action::Submit);
        }
        result
    }
}

pub(in crate::features::feed) fn profile_banner(
    ctx: Memo<UiContext>,
    narrow: Memo<bool>,
    banner: Memo<Option<String>>,
    row: impl Fn() -> View + Copy + 'static,
    metrics: impl Fn() -> View + Copy + 'static,
) -> View {
    view()
        .w_full()
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .bg(tokens::CHROME)
        .h(move || {
            px(if ctx.get().content_height() < 460. {
                if narrow.get() { 118. } else { 86. }
            } else if ctx.get().content_width() < 360. {
                132.
            } else {
                150.
            })
        })
        .justify_end()
        .child(view().absolute().inset_0().child(when(
            move || banner.with(Option::is_some),
            move || {
                image(move || ImageSrc::from(banner.get().unwrap_or_default()))
                    .size_full()
                    .object_fit(ResizeMode::Cover)
            },
        )))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_t()
                .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
                .gradient_via(rgb(tokens::player::SCRIM).opacity(0.5))
                .gradient_via_position(move || Percentage(if narrow.get() { 0.6 } else { 0.35 }))
                .gradient_to(tokens::transparent())
                .pointer_events(PointerEvents::None),
        )
        .child(
            when(
                move || narrow.get(),
                move || {
                    view()
                        .w_full()
                        .px(move || {
                            px(if ctx.get().safe_width() < 360. {
                                12.
                            } else {
                                16.
                            })
                        })
                        .pb(px(12.))
                        .gap(px(4.))
                        .child(row())
                        .child(metrics())
                },
            )
            .otherwise(move || {
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .px(move || {
                        px(if ctx.get().safe_width() < 360. {
                            12.
                        } else {
                            16.
                        })
                    })
                    .pb(px(12.))
                    .gap(px(4.))
                    .child(row().flex_1())
                    .child(metrics())
            }),
        )
}
impl Space {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            info: signal(Info {
                dynamics: true,
                ..Default::default()
            }),
            total: signal(None),
            profile: Task::new(),
            count: Task::new(),
            loaded: stored(None),
            refresh: signal(0),
        }
    }
    pub(in crate::features::feed) fn clear(self) {
        self.profile.cancel();
        self.count.cancel();
        self.loaded.replace(None);
        self.info.set(Info {
            dynamics: true,
            ..Default::default()
        });
        self.total.set(None);
    }
    pub(in crate::features::feed) fn load(self, b: Browser, uid: NonZeroU64, refresh: bool) {
        if self.loaded.get() == Some(uid) && !refresh {
            return;
        }
        self.loaded.replace(Some(uid));
        b.shell.load(
            self.profile,
            Priority::Interactive,
            move |app| creator::profile(app, uid),
            move |result| match result {
                Ok(profile) if profile.uid == uid => self.apply_profile(b, profile),
                Err(e) => {
                    self.loaded.replace(None);
                    log::warn!("own space profile: {}", e.diagnostic());
                }
                _ => {
                    self.loaded.replace(None);
                }
            },
        );
        b.shell.load(
            self.count,
            Priority::Background,
            move |app| {
                let space = app.space_client()?;
                if space.uid() != Some(uid) {
                    return Err(RequestError::Unavailable("主账号已变更".into()));
                }
                let total = space.mine_dynamic_count()?;
                app.verify_reader(
                    app_core::accounts::Purpose::Main,
                    app_core::accounts::Identity::Saved(uid),
                )?;
                Ok(total)
            },
            move |result| {
                if let Ok(total) = result {
                    self.total.set(Some(total))
                }
            },
        );
    }

    pub(super) fn start(self, uid: NonZeroU64) -> Browse {
        let shelf = if self.info.with_untracked(|info| info.dynamics) {
            Shelf::Posts
        } else {
            Shelf::Account(AccountSection::Profile)
        };
        Browse::Creator(Query::mine(uid, shelf))
    }

    pub(in crate::features::feed) fn medals_hidden(self) -> bool {
        self.info.with(|info| info.loaded && !info.medals)
    }

    pub(in crate::features::feed) fn apply_profile(self, b: Browser, profile: creator::Profile) {
        let uid = profile.uid;
        let user = b.mine_state.user;
        if user.with_untracked(|u| u.id) != Some(uid) {
            return;
        }
        let tv = b.shell.tv;
        self.profile.cancel();
        self.loaded.replace(Some(uid));
        let mut info = Info {
            banner: profile
                .banner
                .as_deref()
                .and_then(|url| mobile_client::rich::width_thumbnail(url, 1280)),
            medals: !tv && profile.medals_visible,
            loaded: true,
            ..Default::default()
        };
        for tab in profile.tabs {
            match tab.kind {
                SpaceTab::Dynamics if !tv => info.dynamics = true,
                SpaceTab::Uploads => {
                    let mut list = uploads(&tab.sections);
                    if tv {
                        list.retain(|s| {
                            !matches!(
                                s,
                                Shelf::Articles | Shelf::Books | Shelf::Audio | Shelf::Comics
                            )
                        });
                    }
                    info.uploads = list;
                }
                _ => {}
            }
        }
        user.update(|u| {
            u.name = profile.name;
            u.level = profile.level.and_then(crate::kit::user_level);
            u.following = profile.following;
            u.followers = profile.followers;
            if let Some(avatar) = profile
                .avatar
                .as_deref()
                .and_then(|url| mobile_client::rich::thumbnail(url, 160))
            {
                u.avatar = Some(avatar);
            }
        });
        let fallback = !info.dynamics;
        self.info.set(info);
        if fallback && b.route.with_untracked(|r|matches!(r, Browse::Creator(q) if q.mine && q.at.uid == uid && q.at.shelf.posts())){
            b.reset_grid();
            b.route.set(self.start(uid));
            b.fetch(Load::Open);
        }
    }

    fn actions(self, b: Browser, q: &Query) -> Vec<Action> {
        let playable = q.at.shelf.playable()
            && b.count.get() > 0
            && b.rows.with(|rows| {
                rows.items
                    .iter()
                    .any(|c| matches!(c.target, Target::Online(_)))
            });
        self.info.with(|info| {
            info.actions(
                q.at.shelf,
                playable,
                b.shell.clipboard,
                b.shell.ui_ctx.get().is_tablet(),
                b.shell.tv,
            )
        })
    }

    pub(in crate::features::feed) fn controls(self, b: Browser, q: &Query) -> (usize, usize) {
        let actions = untracked(|| self.actions(b, q));
        let selected = actions
            .iter()
            .position(|a| matches!(a,Action::Tab(s) if group(*s)==group(q.at.shelf)))
            .unwrap_or_else(|| actions.iter().position(|a| *a == Action::More).unwrap_or(0));
        (selected, actions.len() - 1)
    }

    pub(in crate::features::feed) fn swipe(self, b: Browser, q: &Query, swipe: Swipe) {
        let tabs = self.info.get_untracked().tabs();
        if let Some(index) = tabs.iter().position(|s| group(*s) == group(q.at.shelf)) {
            if let Some(next) = swipe.adjacent(index, tabs.len()) {
                self.visit(b, q, tabs[next], false);
            }
            return;
        }
        if RECORD_SHELVES.contains(&q.at.shelf) {
            if let Some(next) = swipe.index(&RECORD_SHELVES, q.at.shelf) {
                self.visit(b, q, RECORD_SHELVES[next], true);
            }
            return;
        }
        let shelves = b.follows.swipe_shelves(q.at.shelf);
        if let Some(next) = swipe.index(&shelves, q.at.shelf) {
            self.visit(b, q, shelves[next], false);
        }
    }

    fn visit(self, b: Browser, q: &Query, s: Shelf, filter: bool) {
        let mut next = Query::mine(q.at.uid, s);
        if filter && s.searchable() {
            next = next.search(&q.keyword);
        }
        if q != &next {
            if b.shell.family == UiFamily::Phone {
                if !is_secondary(q.at.shelf) && is_secondary(s) {
                    b.open_grid(Browse::Creator(next.clone()), None);
                } else if is_secondary(q.at.shelf) && is_secondary(s) {
                    b.reset_grid();
                    b.route.set(Browse::Creator(next.clone()));
                    b.fetch(Load::Open);
                } else {
                    b.go(Browse::Creator(next.clone()));
                }
            } else {
                b.go(Browse::Creator(next.clone()));
            }
        }
        let focus = if filter {
            untracked(|| self.actions(b, &next))
                .iter()
                .position(|a| *a == Action::Filter(s))
        } else {
            None
        };
        b.focus.set(Focus::Filter(
            focus.unwrap_or_else(|| self.controls(b, &next).0),
        ));
    }

    pub(in crate::features::feed) fn activate(self, b: Browser, index: usize) {
        let Browse::Creator(q) = b.route.get_untracked() else {
            return;
        };
        let Some(action) = untracked(|| self.actions(b, &q)).get(index).copied() else {
            return;
        };
        match action {
            Action::Switch => b.sheet.set(Some(Sheet::Account)),
            Action::Uid => b.copy(q.at.uid.to_string()),
            Action::More => b.sheet.set(Some(Sheet::Space)),
            Action::Metric(s) | Action::Tab(s) => self.visit(b, &q, s, false),
            Action::Filter(Shelf::List(_)) => {
                if b.shell.family == UiFamily::Phone
                    && b.previous.with(|p| {
                        p.front().is_some_and(|o| {
                            matches!(
                                &o.grid.route,
                                Browse::Creator(parent) if parent.mine && parent.at.uid == q.at.uid
                            )
                        })
                    })
                {
                    b.back();
                } else {
                    b.go(Browse::Creator(Query::mine(q.at.uid, q.at.shelf.parent())));
                }
            }
            Action::Filter(s) => self.visit(b, &q, s, true),
            Action::Queue => b.offer_queue(None),
            Action::Submit => {
                b.shell.open_web(
                    crate::features::web::WebRequest::bilibili(
                        app_core::space::account::SUBMISSION_URL,
                    )
                    .title("创作中心")
                    .on_error(move |msg| b.notify(msg.to_owned())),
                );
            }
        }
    }

    pub(in crate::features::feed) fn menu(self, b: Browser) -> View {
        let Browse::Creator(q) = b.route.get_untracked() else {
            return view();
        };
        let picker = Picker::for_shell(b.shell);
        let mut sections = vec![
            Shelf::Series,
            Shelf::Cinema,
            Shelf::Account(AccountSection::Privacy),
            Shelf::Account(AccountSection::Security),
            Shelf::Account(AccountSection::Coins),
            Shelf::Blacklist,
        ];
        if self.info.get_untracked().medals {
            sections.push(Shelf::Medals);
        }
        let mut rows: Vec<_> = sections
            .iter()
            .map(|&s| {
                Choice::new(
                    if s == Shelf::Account(AccountSection::Coins) {
                        "硬币与经验"
                    } else {
                        s.label()
                    },
                    "",
                    s == q.at.shelf,
                )
            })
            .collect();
        if b.shell.clipboard {
            rows.push(Choice::new("分享主页", "复制链接", false));
        }
        picker.set("空间", rows, None);
        let close = move || b.sheet.set(None);
        let sections = stored(sections);
        let uid = q.at.uid;
        let choose = move |index: usize| {
            close();
            if let Some(s) = sections.with(|v| v.get(index).copied()) {
                self.visit(b, &Query::mine(uid, q.at.shelf), s, false);
            } else if b.shell.clipboard {
                b.copy(app_core::links::LinkTarget::user_home(uid).into());
            }
        };
        on_back_press(move || {
            close();
            true
        });

        b.shell.on_key(move |key| picker.key(key, close, choose));
        picker.view(close, choose)
    }

    pub(in crate::features::feed) fn header(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        let available = move || {
            let policy = ctx.get();
            policy.content_width()
                - if b.geometry.get().bottom {
                    0.
                } else {
                    policy.rail_width()
                }
        };
        let narrow = computed(move || available() < 650.);
        let compact = computed(move || available() <= 360.);
        let banner = computed(move || self.info.with(|info| info.banner.clone()));
        let avatar = computed(move || {
            b.mine_state.user.with(|user| {
                user.avatar
                    .as_deref()
                    .and_then(|s| mobile_client::rich::thumbnail(s, 96))
            })
        });
        let hide_hero = computed(move || {
            b.route.with(|r| {
                matches!(
                    r,
                    Browse::Creator(q) if matches!(q.at.shelf, Shelf::Account(AccountSection::Profile))
                )
            }) && keyboard_height().0 > 0.
        });
        let margin = move || ctx.get().grid_margin();
        let row = move || {
            view()
                .flex_row()
                .items_center()
                .gap(move || px(if compact.get() { 8. } else { 12. }))
                .min_w_0()
                .child(ui_nsh_widgets::UserCard::reactive_avatar(
                    move || avatar.get(),
                    move || if compact.get() { 48. } else { 56. },
                ))
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .child(dynamic(move || self.hero_identity(b, available() >= 360.))),
                )
        };
        let metrics = move || view().child(dynamic(move || self.hero_metrics(b, compact.get())));
        view()
            .w_full()
            .flex_none()
            .test_id("mine-space")
            .child(when(
                move || !hide_hero.get(),
                move || {
                    view()
                        .test_id("space-hero")
                        .px(move || px(margin()))
                        .pt(px(12.))
                        .child(profile_banner(ctx, narrow, banner, row, metrics))
                },
            ))
            .child(dynamic(move || self.nav_rows(b)))
            .child(when(
                move || {
                    !ctx.get().is_tv()
                        && b.route.with(|r| {
                            matches!(r, Browse::Creator(q) if q.at.shelf.supports_relation_batch())
                        })
                },
                move || view().px(move || px(margin())).child(b.follows.toolbar(b)),
            ))
    }

    fn hero_identity(self, b: Browser, show_bcoins: bool) -> View {
        let Browse::Creator(q) = b.route.get() else {
            return view();
        };
        let ctx = b.shell.ui_ctx;
        let user = b.mine_state.user.get();
        let actions = self.actions(b, &q);
        let mut title = view().flex_row().items_center().gap(px(5.)).min_w_0();
        let mut details = view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .pl(px(5.));
        let white = tokens::player::INK;
        let badge = |id: &'static str, title: String, color: Rgba| {
            view()
                .test_id(id)
                .rounded(px(4.))
                .px(px(5.))
                .py(px(1.5))
                .bg(rgb(tokens::player::SCRIM).opacity(0.62))
                .child(
                    text(title)
                        .text_size(px(11.))
                        .text_color(color)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
        };
        for (index, action) in actions.into_iter().enumerate() {
            let focused = move || b.focused(Focus::Filter(index));
            let press = move || {
                b.shell.note_touch_input();
                self.activate(b, index)
            };
            let button = |row: View, name: &'static str| {
                focus_chrome(
                    row.role(AccessibilityRole::Button)
                        .label(name)
                        .on_press(press),
                    ctx,
                    focused,
                    || false,
                    tokens::radius::SM,
                )
            };
            match action {
                Action::Switch => {
                    title = title
                        .child(
                            button(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.))
                                    .px(px(3.))
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .child(
                                        label(user.name.clone(), 18., white)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .number_of_lines(1)
                                            .flex_shrink(1.)
                                            .min_w_0(),
                                    )
                                    .child(icon(CHEVRON_DOWN, 14., move || rgb(white))),
                                "切换账号",
                            )
                            .test_id("space-name"),
                        )
                        .child(
                            user.level
                                .map(|lv| lv.view(11.).test_id("space-level-badge")),
                        )
                        .child(
                            user.vip
                                .then(|| badge("space-vip-badge", "大会员".into(), rgb(0xff91b6))),
                        );
                    let mut coins = format!("硬币 {}", user.coins.as_deref().unwrap_or("—"));
                    if show_bcoins && let Some(n) = &user.bcoins {
                        coins.push_str(&format!("  ·  B币 {n}"));
                    }
                    details = details.child(
                        label(format!("{coins}  ·"), 12., white)
                            .number_of_lines(1)
                            .flex_shrink(1.)
                            .min_w_0(),
                    );
                }
                Action::Uid => {
                    details = details.child(
                        button(
                            view().px(px(2.)).min_w_0().child(
                                label(format!("UID {}", q.at.uid), 12., white).number_of_lines(1),
                            ),
                            "复制 UID",
                        )
                        .test_id("space-uid")
                        .tooltip(controls::icon_hint("复制 UID")),
                    )
                }
                _ => {}
            }
        }
        if !b.shell.clipboard {
            details = details.child(label(format!("UID {}", q.at.uid), 12., white));
        }
        view()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(title)
            .child(details)
    }

    fn hero_metrics(self, b: Browser, compact: bool) -> View {
        let Browse::Creator(q) = b.route.get() else {
            return view();
        };
        let ctx = b.shell.ui_ctx;
        let user = b.mine_state.user.get();
        let actions = self.actions(b, &q);
        let white = tokens::player::INK;
        let mut metrics = view().flex_row().items_center().gap(px(4.));
        for (index, action) in actions.into_iter().enumerate() {
            let focused = move || b.focused(Focus::Filter(index));
            let press = move || {
                b.shell.note_touch_input();
                self.activate(b, index)
            };
            let button = |row: View, name: &'static str| {
                focus_chrome(
                    row.role(AccessibilityRole::Button)
                        .label(name)
                        .on_press(press),
                    ctx,
                    focused,
                    || false,
                    tokens::radius::SM,
                )
            };
            match action {
                Action::Metric(kind) => {
                    let n = match kind {
                        Shelf::Posts => self.total.get(),
                        Shelf::Following => user.following,
                        _ => user.followers,
                    };
                    metrics = metrics.child(
                        button(
                            view()
                                .when(compact, |v| v.flex_1().min_w_0().items_center())
                                .px(px(if compact { 1. } else { 8. }))
                                .h(px(36.))
                                .justify_center()
                                .child(
                                    label(
                                        format!(
                                            "{} {}",
                                            n.map(number).unwrap_or_else(|| "—".into()),
                                            kind.label()
                                        ),
                                        if compact { 12. } else { 14. },
                                        white,
                                    )
                                    .number_of_lines(1),
                                ),
                            kind.label(),
                        )
                        .test_id(&format!("space-metric-{kind:?}")),
                    );
                }
                Action::More => {
                    metrics = metrics.child(
                        view()
                            .flex_none()
                            .size(px(34.))
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens::radius::PILL))
                            .hit_slop(move || {
                                if ctx.get().is_phone() {
                                    EdgeInsets {
                                        top: px(5.),
                                        bottom: px(5.),
                                        left: px(5.),
                                        right: px(5.),
                                    }
                                } else {
                                    EdgeInsets::default()
                                }
                            })
                            .bg(move || {
                                if shows_focus(ctx.get(), focused()) {
                                    tokens::FOCUS_SURFACE.rgba()
                                } else {
                                    rgb(tokens::player::SCRIM).opacity(0.62)
                                }
                            })
                            .border(move || {
                                px(if shows_focus(ctx.get(), focused()) {
                                    focus_border_width(ctx.get())
                                } else {
                                    1.
                                })
                            })
                            .border_color(move || {
                                if shows_focus(ctx.get(), focused()) {
                                    tokens::FOCUS_RING.rgba()
                                } else {
                                    rgb(white).opacity(0.28)
                                }
                            })
                            .hover(|s| s.bg(rgb(tokens::player::SCRIM).opacity(0.76)))
                            .active(|s| s.opacity(0.76))
                            .role(AccessibilityRole::Button)
                            .label("更多空间操作")
                            .accessibility_state(move || {
                                selection(shows_focus(ctx.get(), focused()))
                            })
                            .on_press(press)
                            .tooltip(controls::icon_hint("更多空间操作"))
                            .test_id("space-more")
                            .child(icon(MORE_HORIZ, 18., move || {
                                if shows_focus(ctx.get(), focused()) {
                                    tokens::ACCENT.rgba()
                                } else {
                                    rgb(white)
                                }
                            })),
                    )
                }
                _ => {}
            }
        }
        metrics
    }

    fn nav_rows(self, b: Browser) -> View {
        let Browse::Creator(q) = b.route.get() else {
            return view();
        };
        let ctx = b.shell.ui_ctx;
        let s = q.at.shelf;
        let actions = self.actions(b, &q);
        let primary_tabs = ScrollableTabs::new().leading(true);
        let mut primary_items = Vec::new();
        let mut primary_indices = Vec::new();
        let mut primary_selected = None;
        let mut filter_items = Vec::new();
        let mut trailing_controls = Vec::new();
        for (index, action) in actions.into_iter().enumerate() {
            let focused = move || b.focused(Focus::Filter(index));
            let press = move || {
                b.shell.note_touch_input();
                self.activate(b, index)
            };
            match action {
                Action::Tab(kind) => {
                    let (id, name) = match kind {
                        Shelf::Posts => ("space-dynamics", "动态"),
                        Shelf::Account(_) => ("space-profile", "账号资料"),
                        _ => ("space-uploads", "投稿"),
                    };
                    if group(kind) == group(s) {
                        primary_selected = Some(primary_items.len());
                    }
                    primary_items.push(TabItem::new(name).with_test_id(id));
                    primary_indices.push(index);
                }
                Action::Filter(kind) => {
                    let label = match kind {
                        Shelf::Posts => "全部",
                        Shelf::Collections => "合集与列表",
                        Shelf::List(_) => "返回列表",
                        _ => kind.label(),
                    };
                    filter_items.push(crate::features::feed::creator::SubfilterItem {
                        id: format!("space-filter-{index}").into(),
                        label,
                        active: s == kind && !matches!(s, Shelf::List(_)),
                        focus_index: index,
                    });
                }
                Action::Queue => trailing_controls.push(playlist::button(b, index)),
                Action::Submit => trailing_controls.push(
                    controls::pill_button(ctx, Some(EDIT), "网页投稿", focused, || false, press)
                        .test_id("space-submit"),
                ),
                _ => {}
            }
        }
        let has_filters = !filter_items.is_empty();
        let secondary_label = (!has_filters
            && (s.directory()
                || matches!(s, Shelf::Account(section) if section != AccountSection::Profile)))
        .then(|| label(s.label(), 14., tokens::MUTED));
        let primary_items = stored(primary_items);
        let primary_indices = stored(primary_indices);
        let margin = move || ctx.get().grid_margin();
        let primary_trailing = (!has_filters && !trailing_controls.is_empty()).then(|| {
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .children(std::mem::take(&mut trailing_controls))
        });
        let primary_row = view()
            .flex_none()
            .flex_row()
            .items_center()
            .min_w_0()
            .gap(px(8.))
            .pl(move || px(margin()))
            .pr(move || px(margin() + ctx.get().overscan_padding().right))
            .border_b_1()
            .border_color(tokens::hairline)
            .test_id("own-space-primary-tabs")
            .child(primary_tabs.view(
                ctx,
                move || primary_items.with(|items| items.clone()),
                move || primary_selected,
                move || match b.focus.get() {
                    Focus::Filter(i) => {
                        primary_indices.with(|indices| indices.iter().position(|&idx| idx == i))
                    }
                    _ => None,
                },
                move |i| {
                    b.shell.note_touch_input();
                    if let Some(action_index) =
                        primary_indices.with(|indices| indices.get(i).copied())
                    {
                        self.activate(b, action_index);
                    }
                },
            ))
            .child(secondary_label)
            .child(primary_trailing);
        let subfilter_row = has_filters.then(|| {
            let filters = crate::features::feed::creator::subfilter_bar(
                ctx,
                filter_items,
                move |index| b.focused(Focus::Filter(index)),
                move |index| {
                    b.shell.note_touch_input();
                    self.activate(b, index);
                },
            );
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap(px(6.))
                .pl(move || px(margin()))
                .pr(move || px(margin() + ctx.get().overscan_padding().right))
                .test_id("own-space-subfilters")
                .child(filters)
                .children(trailing_controls)
        });
        view().w_full().child(primary_row).child(subfilter_row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_tabs_follow_available_sections_and_omit_empty_playlists() {
        assert_eq!(uploads(&[ContentKind::Articles]), [Shelf::Uploads]);
        assert_eq!(uploads(&[ContentKind::Videos]), [Shelf::Videos]);
        let info = Info {
            dynamics: true,
            uploads: uploads(&[
                ContentKind::Articles,
                ContentKind::Videos,
                ContentKind::Collections,
            ]),
            ..Default::default()
        };
        assert_eq!(
            info.tabs(),
            [
                Shelf::Posts,
                Shelf::Uploads,
                Shelf::Account(AccountSection::Profile)
            ]
        );
        assert_eq!(
            info.uploads,
            [
                Shelf::Uploads,
                Shelf::Videos,
                Shelf::Articles,
                Shelf::Collections
            ]
        );
        assert!(
            !info
                .actions(Shelf::Videos, false, true, true, false)
                .contains(&Action::Queue)
        );
        assert!(
            info.actions(Shelf::Videos, true, true, true, false)
                .contains(&Action::Queue)
        );
        assert!(
            !info
                .actions(Shelf::Videos, true, true, false, true)
                .contains(&Action::Metric(Shelf::Fans))
        );
        assert!(
            info.actions(Shelf::Videos, false, true, true, false)
                .contains(&Action::Submit)
        );
        assert!(
            !info
                .actions(Shelf::Videos, false, true, false, false)
                .contains(&Action::Submit)
        );
        assert_eq!(
            Info::default().tabs(),
            [Shelf::Account(AccountSection::Profile)]
        );
    }
}
