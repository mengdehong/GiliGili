mod account;

use super::*;
use crate::{
    kit::{controls, navigation::SectionBar},
    picker::{Choice, Picker},
};
use app_core::space::content::{ContentKind, SpaceTab};
use mobile_client::creator::{self, Query, Section as AccountSection, Shelf};
use nsh_core::element::{ClipboardWrite, set_clipboard_text};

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
    } else if s.directory() || matches!(s, Shelf::Account(_)) {
        s
    } else {
        Shelf::Uploads
    }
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

    fn actions(&self, s: Shelf, playable: bool, clipboard: bool) -> Vec<Action> {
        let mut result = vec![Action::Switch];
        if clipboard {
            result.push(Action::Uid);
        }
        if self.dynamics {
            result.push(Action::Metric(Shelf::Posts));
        }
        result.extend([
            Action::Metric(Shelf::Following),
            Action::Metric(Shelf::Fans),
            Action::More,
        ]);
        result.extend(self.tabs().into_iter().map(Action::Tab));
        let filters: &[Shelf] = match group(s) {
            Shelf::Posts => &[Shelf::Posts, Shelf::PostVideos, Shelf::PostPictures],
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
        if group(s) == Shelf::Uploads && !matches!(s, Shelf::List(_)) {
            result.push(Action::Submit);
        }
        result
    }
}

pub(in crate::features::feed) fn copy(b: Browser, value: String) {
    let result = set_clipboard_text(value);
    spawn(async move {
        b.notify(match result.await {
            ClipboardWrite::Written => "已复制",
            ClipboardWrite::Requested => "已请求复制",
            ClipboardWrite::Failed => "无法复制",
        });
    });
}

pub(in crate::features::feed) fn profile_banner(
    ctx: Memo<UiContext>,
    banner: Option<String>,
    row: View,
    metrics: View,
) -> View {
    let narrow = move || ctx.get().content_width() - ctx.get().rail_width() < 650.;
    view()
        .w_full()
        .rounded(px(tokens::radius::MD))
        .overflow_hidden()
        .bg(tokens::CHROME)
        .h(move || {
            px(if ctx.get().content_height() < 460. {
                if narrow() { 118. } else { 86. }
            } else {
                150.
            })
        })
        .justify_end()
        .child(banner.map(|url| {
            image(ImageSrc::from(url))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
        }))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_t()
                .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::HUD_BAR_ALPHA))
                .gradient_via(rgb(tokens::player::SCRIM).opacity(0.5))
                .gradient_via_position(Percentage(if narrow() { 0.6 } else { 0.35 }))
                .gradient_to(tokens::transparent())
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .w_full()
                .px(px(16.))
                .pb(px(12.))
                .gap(px(4.))
                .when(!narrow(), |v| v.flex_row().items_center())
                .child(row.when(!narrow(), |v| v.flex_1()))
                .child(metrics),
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

    fn apply_profile(self, b: Browser, profile: creator::Profile) {
        let uid = profile.uid;
        let user = b.mine_state.user;
        if user.with_untracked(|u| u.id) != Some(uid) {
            return;
        }
        let mut info = Info {
            banner: profile.banner.as_deref().and_then(catalog::image_source),
            medals: profile.medals_visible,
            ..Default::default()
        };
        for tab in profile.tabs {
            match tab.kind {
                SpaceTab::Dynamics => info.dynamics = true,
                SpaceTab::Uploads => info.uploads = uploads(&tab.sections),
                _ => {}
            }
        }
        user.update(|u| {
            u.name = profile.name;
            u.level = profile.level.map(u32::from);
            u.following = profile.following;
            u.followers = profile.followers;
            if profile.avatar.is_some() {
                u.avatar = profile.avatar;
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
        self.info
            .with(|info| info.actions(q.at.shelf, playable, b.shell.clipboard))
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
        if let Some(index) = tabs.iter().position(|s| group(*s) == group(q.at.shelf))
            && let Some(next) = swipe.adjacent(index, tabs.len())
        {
            self.visit(b, q, tabs[next], false);
        }
    }

    fn visit(self, b: Browser, q: &Query, s: Shelf, filter: bool) {
        let mut next = Query::mine(q.at.uid, s);
        if filter && s.searchable() {
            next = next.search(&q.keyword);
        }
        if q != &next {
            b.go(Browse::Creator(next.clone()));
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
            Action::Uid => copy(b, q.at.uid.to_string()),
            Action::More => b.sheet.set(Some(Sheet::Space)),
            Action::Metric(s) | Action::Tab(s) => self.visit(b, &q, s, false),
            Action::Filter(Shelf::List(_)) => {
                b.go(Browse::Creator(Query::mine(q.at.uid, q.at.shelf.parent())))
            }
            Action::Filter(s) => self.visit(b, &q, s, true),
            Action::Queue => b.offer_queue(None),
            Action::Submit => {
                spawn(async move {
                    if !open_url(app_core::space::account::SUBMISSION_URL).await {
                        b.notify("无法打开浏览器");
                    }
                });
            }
        }
    }

    pub(in crate::features::feed) fn menu(self, b: Browser) -> View {
        let Browse::Creator(q) = b.route.get_untracked() else {
            return view();
        };
        let picker = Picker::for_shell(b.shell);
        let mut sections = vec![
            Shelf::Account(AccountSection::Privacy),
            Shelf::Account(AccountSection::Security),
            Shelf::Account(AccountSection::Coins),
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
                copy(b, app_core::links::LinkTarget::user_home(uid).into());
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

    pub(in crate::features::feed) fn header(self, b: Browser) -> View {
        let Browse::Creator(q) = b.route.get() else {
            return view();
        };
        let ctx = b.shell.ui_ctx;
        let info = self.info.get();
        let user = b.mine_state.user.get();
        let s = q.at.shelf;
        let actions = self.actions(b, &q);
        let bar = SectionBar::new(b.shell);
        let mut tabs = bar.line();
        let mut metrics = view().flex_row().items_center().gap(px(4.));
        let mut identity = view().flex_1().min_w_0().gap(px(2.));
        let mut title = view().flex_row().items_center().gap(px(5.)).min_w_0();
        let mut details = view().flex_row().items_center().gap(px(4.)).pl(px(5.));
        let mut controls_started = false;
        let white = tokens::player::INK;
        let badge = |title: String, color| {
            view()
                .rounded(px(tokens::radius::SM))
                .px(px(5.))
                .py(px(2.))
                .bg(rgb(tokens::player::SCRIM).opacity(0.58))
                .child(label(title, 11., color).font_weight(FontWeight::MEDIUM))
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
            if !controls_started
                && matches!(action, Action::Filter(_) | Action::Queue | Action::Submit)
            {
                controls_started = true;
                tabs = tabs.child(view().flex_1().min_w(px(14.)));
            }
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
                                .map(|lv| badge(format!("LV{lv}"), tokens::status::WARNING)),
                        )
                        .child(
                            user.vip
                                .then(|| badge("大会员".into(), tokens::status::DANGER)),
                        );
                    let mut coins = format!("硬币 {}", user.coins.as_deref().unwrap_or("—"));
                    if let Some(n) = &user.bcoins {
                        coins.push_str(&format!("  ·  B币 {n}"));
                    }
                    details = details.child(label(format!("{coins}  ·"), 12., white));
                }
                Action::Uid => {
                    details = details.child(
                        button(
                            view()
                                .px(px(2.))
                                .child(label(format!("UID {}", q.at.uid), 12., white)),
                            "复制 UID",
                        )
                        .test_id("space-uid")
                        .tooltip(controls::icon_hint("复制 UID")),
                    )
                }
                Action::Metric(kind) => {
                    let n = match kind {
                        Shelf::Posts => self.total.get(),
                        Shelf::Following => user.following,
                        _ => user.followers,
                    };
                    metrics = metrics.child(
                        button(
                            view().px(px(8.)).h(px(36.)).justify_center().child(label(
                                format!(
                                    "{} {}",
                                    n.map(number).unwrap_or_else(|| "—".into()),
                                    kind.label()
                                ),
                                14.,
                                white,
                            )),
                            kind.label(),
                        )
                        .test_id(&format!("space-metric-{kind:?}")),
                    );
                }
                Action::More => {
                    metrics = metrics.child(
                        controls::icon_button(
                            ctx,
                            MORE_HORIZ,
                            "更多空间操作",
                            focused,
                            || false,
                            press,
                        )
                        .test_id("space-more"),
                    )
                }
                Action::Tab(kind) => {
                    if matches!(kind, Shelf::Account(_)) {
                        tabs = tabs.child(bar.divider());
                    }
                    let (id, name) = match kind {
                        Shelf::Posts => ("space-dynamics", "动态"),
                        Shelf::Account(_) => ("space-profile", "账号资料"),
                        _ => ("space-uploads", "投稿"),
                    };
                    tabs = tabs.child(bar.tab(id, name, group(kind) == group(s), focused, press));
                }
                Action::Filter(kind) => {
                    let label = match kind {
                        Shelf::Posts => "全部",
                        Shelf::Collections => "合集与列表",
                        Shelf::List(_) => "返回列表",
                        _ => kind.label(),
                    };
                    tabs = tabs.child(bar.tab(
                        &format!("space-filter-{index}"),
                        label,
                        s == kind && !matches!(s, Shelf::List(_)),
                        focused,
                        press,
                    ));
                }
                Action::Queue => tabs = tabs.child(playlist::button(b, index)),
                Action::Submit => {
                    tabs = tabs.child(
                        controls::pill_button(
                            ctx,
                            Some(EDIT),
                            "网页投稿",
                            focused,
                            || false,
                            press,
                        )
                        .test_id("space-submit"),
                    )
                }
            }
        }
        if !b.shell.clipboard {
            details = details.child(label(format!("UID {}", q.at.uid), 12., white));
        }
        if (s.directory()
            || matches!(s,Shelf::Account(section) if section!=AccountSection::Profile))
            && !controls_started
        {
            tabs = tabs
                .child(view().flex_1())
                .child(label(s.label(), 14., tokens::MUTED));
        }
        identity = identity.child(title).child(details);
        let row = view()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .child(crate::kit::media::avatar(user.avatar.as_deref(), 56.))
            .child(identity);
        let hero = profile_banner(ctx, info.banner, row, metrics);
        let margin = move || ctx.get().grid_margin();
        view()
            .w_full()
            .flex_none()
            .test_id("mine-space")
            .child(view().px(move || px(margin())).pt(px(12.)).child(hero))
            .child(bar.view(margin, tabs))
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
                .actions(Shelf::Videos, false, true)
                .contains(&Action::Queue)
        );
        assert!(
            info.actions(Shelf::Videos, true, true)
                .contains(&Action::Queue)
        );
        assert_eq!(
            Info::default().tabs(),
            [Shelf::Account(AccountSection::Profile)]
        );
    }
}
