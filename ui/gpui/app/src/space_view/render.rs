use ui_nsh_widgets::status::Notice;
use std::num::NonZeroU64;

use app_core::{
    comments::Source as CommentSource,
    links::LinkTarget,
    messages::{ShareCard, ShareSource},
    space::content::{ContentItem, ContentKind, ItemTarget, Medal, Profile, SpaceTab},
};
use chrono::Local;
use gpui_kit::{
    Anchor, AnyElement, Context, Div, FontWeight, ObjectFit, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        tab::Tab,
    },
    div,
    prelude::*,
    black, px, rgb, white, linear_gradient, linear_color_stop, transparent_black,
};

use ui_core::snapshot::{Load, Read};
use ui_library::relations_view::OwnRelationsTab;
use ui_core::actions::ShareMessage;
use ui_kit::{
    gallery::{CardMenu, VideoCardMenu, VideoCreator, VideoTile},
    ui::{
        self,
        browse::CONTROL_HEIGHT,
        grid::Region,
        page::{
            MediaRail, banner_button_colors, banner_metric, icon_button, library_search,
            list_playback_button, more_button, segmented_filter, thumbnail,
        },
    },
};

use ui_core::space::upload_sections;
use super::{
    AccountSection, CardKey, FeedTab, Content, Mode, Panel, PlaylistPreparation, SpaceEvent,
    SpaceSubpage, SpaceView, grid, search_label,
};

const AVATAR_SIZE: f32 = 56.;
const MEDIA_AVATAR_SIZE: f32 = 36.;

const IDENTITY_GAP: f32 = 12.;
const NARROW_HEADER_WIDTH: f32 = 620.;

fn rich_upload_title(tab: SpaceTab, title: &str) -> bool {
    tab == SpaceTab::Uploads
        && (ui_dynamics::has_emote_token(title)
            || (title.contains('#') && ui_dynamics::topic_ranges(title).next().is_some()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Header {
    Space,
    Media,
}

impl Render for SpaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let feed = matches!(self.panel, Panel::Dynamics { .. });
        let page = match &self.profile {
            Load::Loading => {
                ui_search::host::notice(self.palette, Notice::Loading, "正在加载用户空间…", None)
            }
            Load::Failed(error) => ui::request_notice(
                self.palette,
                "用户空间加载失败",
                error,
                Button::new("retry-space")
                    .label("重试")
                    .on_click(cx.listener(|view, _, window, cx| view.activate(window, cx))),
            ),
            Load::Ready(profile) => self.profile_page(profile, window, cx),
        };
        let page = div()
            .id("user-space")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(feed, |view| view.flex().flex_col().overflow_hidden())
            .when(self.mode == Mode::Mine && matches!(self.panel, Panel::Home), |page| {
                page.restrict_scroll_to_axis()
            })
            .px(px(self.layout.inset))
            .pt(px(12.))
            .pb_4()
            .child(
                div()
                    .w_full()
                    .max_w(px(self.layout.width))
                    .mx_auto()
                    .when(feed, |view| view.flex().flex_col().flex_1().min_h_0())
                    .child(page),
            );
        if feed {
            page.into_any_element()
        } else {
            ui::scroll_area_without_scrollbar(&self.scroll, page).into_any_element()
        }
    }
}

impl SpaceView {
    fn profile_page(&self, profile: &Profile, window: &Window, cx: &Context<Self>) -> Div {
        if self.mode == Mode::Mine
            && let Panel::Content(content) = &self.panel
            && content.tab == SpaceTab::Home
        {
            return self.content_panel(profile, content, window, cx);
        }
        let feed = matches!(self.panel, Panel::Dynamics { .. });
        let selected = match &self.panel {
            Panel::Home => Some(SpaceTab::Home),
            Panel::Content(content) => Some(content.tab),
            Panel::Dynamics { .. } => Some(SpaceTab::Dynamics),
            Panel::Medals(_) | Panel::Account => None,
        };
        let own = self.viewer == Some(profile.uid);
        let content_width = match &self.panel {
            Panel::Dynamics { .. } | Panel::Account => self.layout.content_width(),
            Panel::Content(_) if self.mode == Mode::Mine => self.layout.content_width(),
            _ => self.layout.width,
        };
        let controls = match &self.panel {
            Panel::Dynamics { feed, .. } => Some(self.dynamic_controls(feed, cx)),
            Panel::Content(content) if content.upload_overview() => {
                Some(self.content_controls(profile, content, cx))
            }
            _ => None,
        };
        let about: AnyElement = match &self.panel {
            Panel::Home => self.home(profile, own, window, cx).into_any_element(),
            Panel::Dynamics { feed, .. } => feed.clone().into_any_element(),
            Panel::Content(content) => self
                .content_panel(profile, content, window, cx)
                .w_full()
                .max_w(px(content_width))
                .mx_auto()
                .into_any_element(),
            Panel::Medals(medals) => self.medal_panel(medals, cx).into_any_element(),
            Panel::Account => div()
                .w_full()
                .max_w(px(content_width))
                .mx_auto()
                .children(self.account.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(feed, |view| view.flex_1().min_h_0())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .mb(px(4.))
                    .child(self.header(profile, Header::Space, window, cx))
                    .when(self.mode == Mode::User, |page| {
                        page.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_start()
                                .gap_x_2()
                                .when(self.viewer.is_some() && !own, |row| row.min_h(gpui::rems(2.25)))
                                .when(!profile.description.trim().is_empty(), |row| {
                                    row.child(
                                        self.muted(profile.description.clone())
                                            .mt_3()
                                            .max_w_full()
                                            .flex_grow(1.),
                                    )
                                })
                                .children(
                                    self.relations.as_ref().map(|relations| {
                                        div().max_w_full().child(relations.view.clone())
                                    }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap_x_2()
                    .w_full()
                    .max_w(px(content_width))
                    .mx_auto()
                    .child(
                        self.profile_tabs(profile, selected, own, cx)
                            .flex_1()
                            .min_w(ui::rem(204.))
                            .max_w_full(),
                    )
                    .children(controls.map(|row| row.ml_auto())),
            )
            .when(self.unavailable_tab, |view| view.child(self.muted("此用户空间未开放该栏目")))
            .children(self.profile_notice.as_ref().map(|error| self.muted(error.to_string())))
            .child(about)
    }

    fn profile_tabs(
        &self,
        profile: &Profile,
        selected: Option<SpaceTab>,
        own: bool,
        cx: &Context<Self>,
    ) -> Div {
        let mut entries = profile
            .tabs
            .iter()
            .filter(|tab| {
                self.mode != Mode::Mine || matches!(tab.kind, SpaceTab::Dynamics | SpaceTab::Uploads)
            })
            .map(|tab| {
                (
                    tab.kind.label(),
                    selected == Some(tab.kind),
                    SpaceSubpage::for_tab(tab.kind, &tab.sections),
                )
            })
            .collect::<Vec<_>>();
        if own {
            let target = SpaceSubpage::Account(AccountSection::Profile);
            entries.push((
                AccountSection::Profile.label(),
                self.subpage(cx).as_ref() == Some(&target),
                target,
            ));
        } else if profile.medals_visible {
            entries.push(("粉丝勋章", matches!(self.panel, Panel::Medals(_)), SpaceSubpage::Medals));
        }
        let labels = entries.iter().map(|e| e.0).collect::<Vec<_>>();
        let active = entries.iter().position(|e| e.1);
        let owner = cx.weak_entity();
        ui_search::host::underlined_tabs(
            "space-tabs",
            self.palette,
            labels,
            active,
            move |index, _, _, cx| {
                if let Some((_, _, target)) = entries.get(index) {
                    let _ = owner.update(cx, |_, cx| cx.emit(SpaceEvent::SelectSubpage(target.clone())));
                }
            },
        )
    }

    fn media_header(&self, identity: Div, metrics: Div) -> Div {
        let scale = self.layout.scale;
        let narrow = self.layout.width / scale < NARROW_HEADER_WIDTH;
        self.card()
            .p(px(8. * scale))
            .flex_row()
            .items_center()
            .gap_2()
            .when(narrow, |row| row.flex_col().items_stretch())
            .child(identity.when(narrow, |row| row.flex_none()))
            .child(metrics)
    }

    fn header(&self, profile: &Profile, header: Header, window: &Window, cx: &Context<Self>) -> Div {
        let scale = self.layout.scale;
        let narrow = self.layout.width / scale < NARROW_HEADER_WIDTH;
        let metrics = self
            .header_metrics(profile, header, window, cx)
            .child(self.header_actions(profile, header, window, cx));
        if header == Header::Media {
            return self.media_header(self.identity(profile, header, cx), metrics);
        }
        let mut slots = vec![metrics.into_any_element()];
        let identity = if self.accounts.is_some() {
            slots.push(self.identity(profile, header, cx).into_any_element());
            None
        } else {
            slots.push(self.uid_button(profile.uid, cx).into_any_element());
            if let Some(live) = self.live_badge(profile, cx) {
                slots.push(live.into_any_element());
            }
            Some(ui_nsh_widgets::space::Identity {
                name: profile.name.clone(),
                avatar: profile.avatar.clone(),
                level: profile.level,
                ..Default::default()
            })
        };
        let model = Banner {
            identity,
            narrow,
            scale,
            width: self.layout.width,
            sizes: vec![],
        };
        let radius = cx.theme().radius_lg;
        let mask = self.palette.wallpaper_mask_alpha().unwrap_or(0.24);
        div()
            .relative()
            .w_full()
            .flex_none()
            .rounded(radius)
            .bg(rgb(self.palette.player().surface))
            .when_some(profile.banner.as_deref(), |card, url| {
                card.child(div().absolute().inset_0().child(ui::display_cover(
                    Some(url),
                    ObjectFit::Cover,
                    radius,
                )))
                .when(mask > 0., |card| {
                    card.child(div().absolute().inset_0().rounded(radius).bg(linear_gradient(
                        180.,
                        linear_color_stop(transparent_black(), 0.35),
                        linear_color_stop(black().opacity(mask), 1.),
                    )))
                })
            })
            .child(ui::nsh_host::Surface {
                id: "creator-banner".into(),
                model,
                palette: self.palette,
                slots,
            })
    }

    fn live_badge(&self, profile: &Profile, cx: &Context<Self>) -> Option<Button> {
        let live = profile
            .live
            .as_ref()
            .filter(|live| live.online && self.viewer != Some(profile.uid))?;
        let target = live_target(live.room)?;
        Some(
            Button::new("space-live-badge")
                .small()
                .ghost()
                .compact()
                .flex_none()
                .icon(IconName::Radio)
                .label("直播中")
                .bg(rgb(self.palette.danger.tint))
                .text_color(rgb(self.palette.danger.ink))
                .tooltip("进入直播间")
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(SpaceEvent::Content(target.clone())))),
        )
    }

    fn header_actions(
        &self,
        profile: &Profile,
        header: Header,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let uid = profile.uid;
        let own = self.viewer == Some(uid);
        let medals = own && profile.medals_visible;
        let sections = own.then(|| {
            self.account
                .as_ref()
                .map(|(account, _)| account.read(cx).section())
                .unwrap_or_default()
                .menu_sections()
        });
        let view = cx.weak_entity();
        let relations = self.relations.as_ref().map(|relations| &relations.view);
        let weak = relations.map(|view| view.downgrade());
        self.flow()
            .flex_none()
            .gap_1()
            .justify_end()
            .children(relations.and_then(|view| view.read(cx).profile_controls(view, window)))
            .child(
                more_button("space-profile-menu")
                    .when(header == Header::Space, |button| button.custom(banner_button_colors(cx)))
                    .dropdown_menu_with_anchor(Anchor::TopCenter, move |menu, window, cx| {
                        let item = |label: &'static str, page: SpaceSubpage| {
                            let view = view.clone();
                            PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                let _ = view.update(cx, |_, cx| {
                                    cx.emit(SpaceEvent::SelectSubpage(page.clone()));
                                });
                            })
                        };
                        let menu = menu
                            .when_some(sections, |menu, sections| {
                                sections
                                    .into_iter()
                                    .fold(menu, |menu, section| {
                                        menu.item(item(section.label(), SpaceSubpage::Account(section)))
                                    })
                                    .separator()
                            })
                            .when(medals, |menu| menu.item(item("粉丝勋章", SpaceSubpage::Medals)))
                            .item(
                                ui_kit::ui::feedback::copy_text_item(
                                    "分享主页",
                                    LinkTarget::user_home(uid).into(),
                                )
                                .icon(IconName::Copy),
                            );
                        if let Some(view) = weak.as_ref().and_then(|view| view.upgrade()) {
                            view.read(cx).profile_menu(menu, &view, window)
                        } else {
                            menu
                        }
                    }),
            )
    }

    fn header_metrics(
        &self,
        profile: &Profile,
        header: Header,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let row = self.flow().gap_1().flex_none().max_w_full();
        if let Some(relations) = &self.relations {
            let view = &relations.view;
            row.children(view.read(cx).profile_metrics(view, window, cx))
        } else {
            let metric = |id, label, count| match header {
                Header::Media => ui::page::profile_metric(id, label, count, self.palette),
                Header::Space => banner_metric(id, label, count, cx),
            };
            row.child(metric("mine-dynamics", "动态", self.dynamic_count).on_click(cx.listener(
                |_, _, _, cx| {
                    cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Content {
                        tab: SpaceTab::Dynamics,
                        kind: ContentKind::Dynamics,
                    }));
                },
            )))
            .children(
                [
                    ("mine-following", "关注", profile.following, OwnRelationsTab::Following),
                    ("mine-fans", "粉丝", profile.followers, OwnRelationsTab::Fans),
                ]
                .map(|(id, label, count, tab)| {
                    metric(id, label, count)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(SpaceEvent::Relations(tab))))
                }),
            )
        }
    }

    fn uid_button(&self, uid: NonZeroU64, cx: &Context<Self>) -> impl IntoElement + use<> {
        let scale = self.layout.scale;
        let font = cx.theme().mono_font_family.clone();
        let colors = banner_button_colors(cx);
        div()
            .flex()
            .items_center()
            .min_w_0()
            .group("space-uid")
            .text_color(white())
            .child(ui::feedback::copy_button(
                format!("copy-space-uid-{uid}"),
                format!("UID {uid}"),
                uid.to_string(),
                move |button| {
                    button
                        .custom(colors)
                        .small()
                        .px_0()
                        .max_w_full()
                        .cursor_pointer()
                        .font_family(font)
                        .text_xs()
                        .tooltip(format!("复制 UID {uid}"))
                },
            ))
            .child(
                div()
                    .id("space-uid-icon")
                    .ml_1()
                    .flex_none()
                    .opacity(0.)
                    .group_hover("space-uid", |icon| icon.opacity(1.))
                    .child(Icon::new(IconName::Copy).size(px(13. * scale))),
            )
    }

    fn identity(&self, profile: &Profile, header: Header, cx: &Context<Self>) -> Div {
        let scale = self.layout.scale;
        let uid = profile.uid;
        let compact = header == Header::Media;
        let accounts = self.accounts.as_ref().map(|(accounts, _)| accounts);
        let summary = accounts
            .and_then(|accounts| accounts.read(cx).summary(app_core::accounts::Identity::Saved(uid)));
        let name = div()
            .min_w_0()
            .truncate()
            .when_else(compact, |name| name.text_lg(), |name| name.text_size(ui::rem(18.)))
            .font_weight(FontWeight::SEMIBOLD)
            .child(profile.name.clone());
        let name = if let Some(accounts) = accounts {
            let trigger = Button::new("mine-account")
                .ghost()
                .when(!compact, |button| button.custom(banner_button_colors(cx)))
                .px_1()
                .max_w_full()
                .accessibility_label(format!("切换账号 · {}", profile.name))
                .tooltip("切换账号")
                .child(name)
                .child(Icon::new(IconName::ChevronDown).size(px(14. * scale)).flex_none());
            div().min_w_0().max_w_full().child(ui_account::switcher(
                accounts.clone(),
                trigger,
                Anchor::TopCenter,
                gpui_kit::MouseButton::Left,
                scale,
                self.palette,
            ))
        } else {
            name
        };
        let palette = if compact {
            self.palette
        } else {
            self.palette.player()
        };
        let badge = |label: String, color| {
            div()
                .flex_none()
                .rounded_sm()
                .px_1()
                .bg(rgb(color).opacity(0.12))
                .when(!compact, |badge| badge.bg(black().opacity(0.46)))
                .text_color(rgb(color))
                .text_size(ui::rem(11.))
                .line_height(ui::rem(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
        };
        let details = self.flow().gap_y_0().when(accounts.is_some(), |row| {
            let coins = summary
                .and_then(|s| s.coin_balance)
                .map_or_else(|| "—".to_owned(), |value| value.to_string());
            let bcoin = summary.and_then(|s| s.bcoin_balance).filter(|v| !v.is_zero());
            if compact {
                return row
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(format!("硬币 {coins}"));
            }
            row.pl_1()
                .text_xs()
                .text_color(white())
                .child(format!("硬币 {coins}"))
                .when_some(bcoin, |row, value| row.child(format!("· B币 {value}")))
                .child("·")
        });
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(px(IDENTITY_GAP * scale))
            .items_center()
            .child(ui_account::avatar(
                profile.avatar.as_ref(),
                px(if compact {
                    MEDIA_AVATAR_SIZE * scale
                } else {
                    AVATAR_SIZE
                }),
                palette,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when_else(
                        compact,
                        |row| row.items_center().gap_1().flex_wrap(),
                        |row| row.flex_col(),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(name)
                            .children(
                                profile
                                    .level
                                    .map(|level| badge(format!("LV{level}"), palette.warning.ink)),
                            )
                            .children(ui_account::membership_label(summary).map(|_| {
                                badge(
                                    "大会员".to_owned(),
                                    if palette.is_dark() { 0xff91b6 } else { 0xb62860 },
                                )
                            }))
                            .children(self.live_badge(profile, cx)),
                    )
                    .child(details.when(!compact, |row| row.child(self.uid_button(uid, cx)))),
            )
    }

    pub fn media_sections(&self, window: &Window, cx: &Context<Self>) -> (Div, Option<Div>) {
        let profile = match &self.profile {
            Load::Loading => None,
            Load::Failed(error) => {
                return (
                    self.muted(error.to_string()).child(
                        Button::new("retry-media-profile")
                            .ghost()
                            .small()
                            .label("重试")
                            .on_click(cx.listener(|view, _, window, cx| view.refresh(window, cx))),
                    ),
                    None,
                );
            }
            Load::Ready(profile) => Some(profile),
        };
        let header = if let Some(profile) = profile {
            self.header(profile, Header::Media, window, cx)
        } else {
            let size = px(MEDIA_AVATAR_SIZE * self.layout.scale);
            let fill = cx.theme().skeleton;
            self.media_header(
                div()
                    .flex_1()
                    .flex()
                    .gap(px(IDENTITY_GAP * self.layout.scale))
                    .items_center()
                    .child(div().size(size).rounded_full().bg(fill))
                    .child(div().w_32().h_4().rounded_sm().bg(fill)),
                div()
                    .h_6()
                    .w_32()
                    .flex()
                    .items_center()
                    .child(div().w_full().h_3().rounded_sm().bg(fill)),
            )
        };
        let kinds = super::REACTIONS;
        let available = |kind| profile?.previews.iter().find(|(key, _)| *key == kind);
        let selected = available(self.reaction).or_else(|| kinds.into_iter().find_map(available));
        if profile.is_some() && selected.is_none() {
            return (
                header,
                Some(
                    self.flow()
                        .child(self.heading("最近投币与点赞"))
                        .child(self.muted("暂无内容")),
                ),
            );
        }
        let kind = selected.map_or(self.reaction, |(kind, _)| *kind);
        let index = usize::from(kind == ContentKind::RecentLikes);
        let settings = &cx.global::<ui_core::services::CurrentSettings>().0;
        let activity = &self.rails[index];
        let rail = MediaRail::preview(
            self.layout.width,
            settings,
            &activity.scroll,
            selected.map_or(0, |(_, page)| page.items.len()),
        );
        let tabs = segmented_filter("activity-kind")
            .children(kinds.map(|kind| {
                Tab::new()
                    .label(if kind == ContentKind::RecentCoins {
                        "最近投币"
                    } else {
                        "最近点赞"
                    })
                    .disabled(available(kind).is_none())
            }))
            .selected_index(index)
            .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                view.reaction = kinds[index];
                cx.notify();
            }));
        let all = Button::new("all-activity")
            .disabled(selected.is_none())
            .label("查看全部")
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Content { tab: SpaceTab::Home, kind }));
            }));
        let actions = div().when(matches!(activity.request, Read::Failed(_)), |row| {
            row.child(
                Button::new("retry-activity")
                    .ghost()
                    .small()
                    .disabled(self.refreshing())
                    .label("加载失败，重试")
                    .on_click(cx.listener(move |view, _, _, cx| view.append_reaction(index, cx))),
            )
        });
        let prefetch = !self.refreshing()
            && matches!(activity.request, Read::Idle)
            && selected.is_some_and(|(_, page)| page.next.is_some());
        let heading = |actions| rail.heading(tabs, actions, all);
        #[cfg(feature = "playback-test")]
        let heading =
            crate::playback_test::track_activity(heading, actions, kind, activity.scroll.clone());
        #[cfg(not(feature = "playback-test"))]
        let heading = heading(actions);
        let section = div()
            .when(prefetch, |section| {
                rail.on_near_end(section, cx, move |view, cx| view.append_reaction(index, cx))
            })
            .id("activity")
            .flex()
            .flex_col()
            .gap_1()
            .child(heading);
        let Some((_, page)) = selected else {
            return (header, Some(div().child(section.child(rail.placeholder(cx)))));
        };
        if page.items.is_empty() {
            return (header, Some(div().child(section.child(self.muted("暂无内容")))));
        }
        let region = Region::new(("space-reactions", kind as usize), cx);
        let cards = rail.region_items(region, cx, move |view, index, width, slot, cx| {
            let Load::Ready(profile) = &view.profile else {
                return None;
            };
            let (_, page) = profile.previews.iter().find(|(key, _)| *key == kind)?;
            let item = page.items.get(index)?;
            let metadata = item.video_metadata.as_ref();
            let cover = thumbnail(
                ui::cover(item.image.as_ref(), ObjectFit::Cover),
                metadata.and_then(|video| video.duration),
                None,
                view.palette,
            );
            #[cfg(feature = "playback-test")]
            let cover = match &item.target {
                ItemTarget::Link(link @ LinkTarget::Video(_)) => {
                    ui_kit::gallery::probe::Grid::track_region(
                        cover,
                        link,
                        Some(profile.uid),
                        view.palette.has_wallpaper(),
                        false,
                        cx,
                    )
                }
                _ => cover,
            };
            let (title, subtitle) = grid::rail_labels(item);
            let card = slot.media_card(("recent", index), title, subtitle, cover, width, view.palette);
            let ItemTarget::Link(link) = &item.target else {
                return Some(card.into_any_element());
            };
            let video = VideoCardMenu::from_link(link, &item.title, item.image.as_deref(), None);
            let target = link.clone();
            let palette = view.palette;
            let card = card
                .role(gpui_kit::accesskit::Role::Link)
                .aria_label(item.title.clone())
                .track_focus(&view.card_focus.handle((kind, CardKey::Reaction(link.clone())), cx))
                .cursor_pointer()
                .hover(move |card| card.text_color(rgb(palette.accent)))
                .focus_visible(move |card| card.bg(palette.hover_fill()))
                .on_click(cx.listener(move |_, event, window, cx| {
                    if !ui_kit::gallery::WindowOpener::click_target(&target, event, window, cx) {
                        cx.emit(SpaceEvent::Content(target.clone()));
                    }
                }));
            Some(match video {
                Some(video) => video.attach(card, view.layout.scale, cx),
                None => match CardMenu::managed(None, Some(link), None) {
                    Some(menu) => menu.attach(card),
                    None => card.into_any_element(),
                },
            })
        });
        (header, Some(div().child(section.child(cards))))
    }

    fn home(&self, profile: &Profile, own: bool, window: &Window, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_5()
            .children(self.live_info(profile, own, cx))
            .children(profile.previews.iter().map(|(kind, page)| {
                let items = &page.items;
                let kind = *kind;
                let tab = grid::preview_tab(profile, kind);
                let all = Button::new(("space-view-all", kind as usize))
                    .ghost()
                    .small()
                    .label("查看全部")
                    .child(Icon::new(IconName::ChevronRight).size(px(12. * self.layout.scale)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Content { tab, kind }));
                    }));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        self.flow()
                            .justify_between()
                            .child(self.heading(kind.label()))
                            .child(all),
                    )
                    .child(self.items(tab, kind, &items[..items.len().min(4)], window, cx))
            }))
    }

    fn live_info(&self, profile: &Profile, own: bool, cx: &Context<Self>) -> Option<Div> {
        let live = profile.live.as_ref().filter(|_| !own);
        if live.is_none() && profile.reservations.is_empty() {
            return None;
        }
        let scale = self.layout.scale;
        let narrow = self.layout.width / scale < NARROW_HEADER_WIDTH;
        let profile_live = live.map(|live| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(narrow, |info| info.flex_col().items_start().gap_1())
                        .child(
                            self.flow().flex_none().child(self.heading("直播间")).child(
                                ui::badge(
                                    self.palette,
                                    if live.online { "直播中" } else { "未开播" },
                                    live.online.then_some(self.palette.danger),
                                    false,
                                )
                                .when(!live.online, |badge| badge.bg(rgb(self.palette.chrome))),
                            ),
                        )
                        .when(!live.title.is_empty(), |info| {
                            info.child(div().min_w_0().line_clamp(2).child(live.title.clone()))
                        }),
                )
                .children(live_target(live.room).map(|target| {
                    Button::new("open-space-live")
                        .ghost()
                        .small()
                        .flex_none()
                        .label("进入直播间")
                        .child(Icon::new(IconName::ExternalLink).size(px(14. * scale)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SpaceEvent::Content(target.clone()));
                        }))
                }))
        });
        Some(self.card().p_3().gap_3().children(profile_live).when(
            !profile.reservations.is_empty(),
            |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(live.is_some(), |list| {
                            list.border_t_1().border_color(self.palette.panel_border()).pt_3()
                        })
                        .child(self.heading("直播预约"))
                        .children(profile.reservations.iter().enumerate().map(|(index, item)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().line_clamp(2).child(item.title.clone()))
                                        .children(
                                            item.time.as_ref().map(|time| self.muted(time.clone())),
                                        ),
                                )
                                .children(item.url.clone().map(|url| {
                                    Button::new(("space-reservation", index))
                                        .ghost()
                                        .small()
                                        .flex_none()
                                        .label("查看预约")
                                        .child(Icon::new(IconName::ExternalLink).size(px(14. * scale)))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(SpaceEvent::Content(LinkTarget::Page(url.clone())));
                                        }))
                                }))
                        })),
                )
            },
        ))
    }

    fn space_search(&self, kind: ContentKind, cx: &Context<Self>) -> Option<AnyElement> {
        let label = search_label(kind, self.viewer == Some(self.link.uid))?;
        if !self.search_open {
            return Some(
                icon_button("space-search", IconName::Search, label)
                    .track_focus(&self.search_trigger)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.search_open = true;
                        view.input.update(cx, |input, cx| input.focus(window, cx));
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .max_w_full()
                .on_action(cx.listener(|view, _: &gpui_kit::base::input::Escape, window, cx| {
                    view.input.update(cx, |input, cx| input.clean(window, cx));
                    view.search_open = false;
                    view.search_trigger.focus(window, cx);
                    cx.notify();
                }))
                .child(Styled::h(library_search(&self.input, cx), CONTROL_HEIGHT))
                .into_any_element(),
        )
    }

    fn dynamic_controls(
        &self,
        feed: &gpui_kit::Entity<ui_dynamics::DynamicsView>,
        cx: &Context<Self>,
    ) -> Div {
        let tabs = [FeedTab::All, FeedTab::Video, FeedTab::TextAndImage];
        let selected = tabs
            .iter()
            .position(|tab| Some(*tab) == feed.read(cx).space_filter())
            .unwrap_or_default();
        let owner = cx.weak_entity();
        let filter = ui_search::host::tabs(
            "space-dynamic-sections",
            self.palette,
            ["全部", "视频", "图文"],
            Some(selected),
            move |index, _, _, cx| {
                if index != selected
                    && let Some(&filter) = tabs.get(index)
                {
                    let _ = owner.update(cx, |view, cx| {
                        if let Panel::Dynamics { feed, .. } = &view.panel {
                            feed.update(cx, |feed, cx| {
                                feed.set_space_filter(filter, feed.space_keyword().to_owned(), cx)
                            });
                            cx.notify();
                        }
                    });
                }
            },
        )
        .w(ui::rem(154.))
        .max_w_full();
        self.flow()
            .justify_end()
            .child(filter)
            .children(self.space_search(ContentKind::Dynamics, cx))
    }

    fn content_controls(&self, profile: &Profile, content: &Content, cx: &Context<Self>) -> Div {
        let sections = profile
            .tabs
            .iter()
            .find(|entry| entry.kind == content.tab)
            .map(|entry| entry.sections.as_slice())
            .unwrap_or_default();
        let kind = content.kind;
        let tab = content.tab;
        let playlist = content.playlist_scope().map(|tooltip| {
            list_playback_button(
                "space-playback",
                content.playlist_page().is_some(),
                tooltip,
                self.palette,
                cx,
                Self::prepare_playlist,
            )
        });
        if let Some((_, title)) = &content.collection {
            return self
                .flow()
                .child(
                    Button::new("back-space-collections")
                        .ghost()
                        .icon(IconName::ArrowLeft)
                        .label("返回列表")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Content { tab, kind }));
                        })),
                )
                .child(self.heading(title.clone()))
                .children(playlist.map(|button| div().ml_auto().child(button)));
        }
        if tab == SpaceTab::Uploads {
            let sections = upload_sections(sections);
            let filter = (!sections.is_empty()).then(|| self.section_tabs(tab, kind, &sections, cx));
            let own = self.viewer == Some(self.link.uid);
            return self
                .flow()
                .justify_end()
                .children(filter)
                .children(playlist)
                .children(self.space_search(kind, cx))
                .when(own, |row| {
                    row.child(
                        Button::new("space-submit")
                            .small()
                            .label("网页投稿")
                            .child(Icon::new(IconName::ExternalLink).size(px(14. * self.layout.scale)))
                            .on_click(|_, _, cx| cx.open_url(app_core::space::account::SUBMISSION_URL)),
                    )
                });
        }
        if sections.len() > 1 {
            self.flow().child(self.section_tabs(tab, kind, sections, cx))
        } else {
            self.flow()
                .child(self.heading(kind.label()))
                .children(playlist.map(|button| div().ml_auto().child(button)))
        }
    }

    fn section_tabs(
        &self,
        tab: SpaceTab,
        kind: ContentKind,
        sections: &[ContentKind],
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.weak_entity();
        let selected = sections.iter().position(|&v| v == kind);
        let labels = sections
            .iter()
            .map(|&v| {
                if v == ContentKind::Collections {
                    "合集与列表"
                } else {
                    v.label()
                }
            })
            .collect::<Vec<_>>();
        let width = labels.iter().map(|s| ui_core::design::toolbar_tab_width(s)).sum();
        let sections = sections.to_vec();
        ui_search::host::tabs(
            "space-sections",
            self.palette,
            labels,
            selected,
            move |index, _, _, cx| {
                if let Some(&section) = sections.get(index)
                    && section != kind
                {
                    let _ = owner.update(cx, |_, cx| {
                        cx.emit(SpaceEvent::SelectSubpage(SpaceSubpage::Content { tab, kind: section }))
                    });
                }
            },
        )
        .w(ui::rem(width))
        .max_w_full()
    }

    fn content_panel(
        &self,
        profile: &Profile,
        content: &Content,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let kind = content.kind;
        let tab = content.tab;
        let entry = profile.tabs.iter().find(|entry| entry.kind == tab);
        let results = match &content.data {
            Read::Idle | Read::Loading { .. } => {
                ui_search::host::notice(self.palette, Notice::Loading, "正在加载…", None)
            }
            Read::Failed(error) => ui::request_notice(
                self.palette,
                "加载失败",
                error,
                Button::new("retry-space-content")
                    .label("重试")
                    .on_click(cx.listener(|view, _, _, cx| view.load_content(cx))),
            ),
            Read::Ready(page) if page.items.is_empty() => {
                let message = if content.keyword.is_empty() {
                    "暂无内容"
                } else {
                    "没有匹配的内容"
                };
                ui_search::host::notice(self.palette, Notice::Empty, message, None)
            }
            Read::Ready(page) => self.items(tab, kind, &page.items, window, cx),
        };
        let number = content.cursors.len();
        let next = matches!(&content.data, Read::Ready(page) if page.next.is_some());
        let playlist_notice = match &content.playlist {
            PlaylistPreparation::Idle => None,
            PlaylistPreparation::Loading { .. } => Some(self.muted("正在整理播放列表…")),
            PlaylistPreparation::Failed(error) => Some(self.muted(format!("播放列表加载失败。{error}"))),
            PlaylistPreparation::Empty => Some(self.muted("此列表没有可播放的视频")),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(
                !content.upload_overview() && (self.mode != Mode::Mine || tab != SpaceTab::Home),
                |panel| panel.child(self.content_controls(profile, content, cx)),
            )
            .children(playlist_notice)
            .when(kind == ContentKind::Collections && content.collection.is_none(), |panel| {
                let collections = entry.map(|entry| entry.collections.as_slice()).unwrap_or_default();
                if collections.is_empty() {
                    return panel;
                }
                panel.child(self.flow().children(collections.iter().enumerate().map(
                    |(index, (title, id))| {
                        let id = *id;
                        let title = title.clone();
                        Button::new(("space-collection-shortcut", index))
                            .ghost()
                            .label(title.clone())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.select_collection(tab, kind, id, &title, cx)
                            }))
                    },
                )))
            })
            .child(results)
            .when(next || number > 1, |panel| {
                let pager = self.flow().justify_center();
                #[cfg(feature = "playback-test")]
                let pager = crate::playback_test::track_pager(pager, number);
                panel.child(
                    pager
                        .child(
                            Button::new("space-prev")
                                .label("上一页")
                                .disabled(number == 1)
                                .on_click(cx.listener(|view, _, _, cx| view.paginate(false, cx))),
                        )
                        .child(self.muted(format!("第 {number} 页")))
                        .child(
                            Button::new("space-next")
                                .label("下一页")
                                .disabled(!next)
                                .on_click(cx.listener(|view, _, _, cx| view.paginate(true, cx))),
                        ),
                )
            })
    }

    #[cfg(feature = "playback-test")]
    pub(crate) fn has_plain_video_titles(&self) -> bool {
        let Panel::Content(content) = &self.panel else {
            return false;
        };
        let Read::Ready(page) = &content.data else {
            return false;
        };
        let recent = self.mode == Mode::Mine && super::REACTIONS.contains(&content.kind);
        page.items.iter().any(|item| {
            grid::video_labels(content.tab, content.kind, recent, item).is_some()
                && !rich_upload_title(content.tab, &item.title)
        })
    }

    fn items(
        &self,
        tab: SpaceTab,
        kind: ContentKind,
        items: &[ContentItem],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let accent = self.palette.accent;
        let emotes = match &self.emotes {
            Read::Ready(emotes) => Some(emotes),
            _ => None,
        };
        let grid = if self.mode == Mode::Mine && tab != SpaceTab::Home {
            let settings = &cx.global::<ui_core::services::CurrentSettings>().0;
            ui::grid::CardGrid::library(self.layout.content_width(), settings)
        } else {
            self.layout.grid
        };
        let width = grid.width;
        let recent = self.mode == Mode::Mine && super::REACTIONS.contains(&kind);
        let cover_height = px((width * 9. / 16.).min(200. * self.layout.scale));
        let now = Local::now();
        let tile = VideoTile::feed(width, self.layout.scale, window);
        let background = ui::wallpaper::card_backgrounds(self.palette);
        let hover = self.palette.hover_fill();
        let border = rgb(self.palette.input);
        let row_gap = if matches!(
            kind,
            ContentKind::AllUploads | ContentKind::Videos | ContentKind::ChargingVideos
        ) || recent
        {
            window.pixel_snap(px(tile.row_gap()))
        } else {
            px(grid.gap)
        };
        let id = ("space-items", kind as usize);
        let region = Region::new(id, cx);
        let cards = items.iter().enumerate().map(|(index, item)| {
            let target = item.target.clone();
            let labels = grid::video_labels(tab, kind, recent, item);
            let title = item.title.clone();
            let clickable = !matches!(target, ItemTarget::None);
            let collection = matches!(target, ItemTarget::Collection(_));
            let share = share_card(kind, item);
            let creator = match (kind, &self.profile) {
                (
                    ContentKind::AllUploads | ContentKind::Videos | ContentKind::ChargingVideos,
                    Load::Ready(profile),
                ) => VideoCreator::known(Some(profile.uid), &profile.name),
                _ => None,
            };
            let video = match &target {
                ItemTarget::Link(link) => {
                    VideoCardMenu::from_link(link, &title, item.image.as_deref(), creator)
                }
                _ => None,
            };
            let page_menu = match &target {
                ItemTarget::Link(link_target @ (LinkTarget::Page(url) | LinkTarget::Short(url))) => {
                    let link = url.to_string();
                    Some(
                        CardMenu::new(None, move |mut menu, _, _| {
                            if let Some(share) = &share {
                                menu =
                                    menu.menu("分享至站内私信", Box::new(ShareMessage(share.clone())));
                            }
                            menu.item(ui::feedback::copy_text_item("复制链接", link.clone()))
                        })
                        .with_target(Some(link_target)),
                    )
                }
                _ => None,
            };
            let original = || {
                if tab == SpaceTab::Uploads {
                    ui_dynamics::upload_title(&item.title, emotes, self.palette)
                } else {
                    item.title.clone().into_any_element()
                }
            };
            let content = div();
            #[cfg(feature = "playback-test")]
            let content = match &target {
                ItemTarget::Link(link @ LinkTarget::Video(_)) if labels.is_some() => {
                    ui_kit::gallery::probe::Grid::track_region(
                        content,
                        link,
                        Some(self.link.uid),
                        self.palette.has_wallpaper(),
                        false,
                        cx,
                    )
                }
                _ => content,
            };
            let content = content
                .id(("space-item-content", index))
                .text_color(rgb(self.palette.ink))
                .when(clickable, |card| {
                    let card = match &target {
                        ItemTarget::Link(link) => card.track_focus(
                            &self.card_focus.handle((kind, CardKey::Link(link.clone())), cx),
                        ),
                        ItemTarget::Collection(id) => card
                            .track_focus(&self.card_focus.handle((kind, CardKey::Collection(*id)), cx)),
                        _ => card.focusable().tab_stop(true),
                    };
                    card.cursor_pointer()
                        .hover(move |card| card.text_color(rgb(accent)))
                        .focus_visible(move |card| card.text_color(rgb(accent)))
                        .on_click(cx.listener(move |view, event, window, cx| match &target {
                            ItemTarget::Link(target) => {
                                if !ui_kit::gallery::WindowOpener::click_target(
                                    target, event, window, cx,
                                ) {
                                    cx.emit(SpaceEvent::Content(target.clone()))
                                }
                            }
                            ItemTarget::Collection(id) => {
                                view.select_collection(tab, kind, *id, &title, cx)
                            }
                            ItemTarget::None => {}
                        }))
                });
            if let Some((text, author)) = labels {
                let (label, owner) = if !rich_upload_title(tab, text) {
                    let mut slot = region.title(index);
                    let height = tile.title_line * tile.title_lines as f32;
                    if recent && !author.is_empty() {
                        slot.render_with_owner(tile, text, height, author, original)
                    } else {
                        (
                            slot.render(tile, text, height, original),
                            author.to_owned().into_any_element(),
                        )
                    }
                } else {
                    (original(), author.to_owned().into_any_element())
                };
                let metadata = item.video_metadata.as_ref();
                let cover = tile.cover(item.image.as_deref(), None, metadata.and_then(|m| m.duration));
                let later = video.as_ref().map(|video| video.later(cx).overlay(tile.scale));
                let menu = video.map(VideoCardMenu::menu).or(page_menu);
                let details = tile.video_metadata_at(
                    self.palette,
                    owner,
                    metadata.and_then(|m| m.views),
                    metadata.and_then(|m| m.published_at).map(|date| (date, now)),
                    menu.as_ref(),
                );
                let card = tile
                    .card(content, self.palette, background(), cover, (text, label), details)
                    .children(later);
                return match menu {
                    Some(menu) => menu.bind(card),
                    None => card.into_any_element(),
                };
            }
            let cover = if kind == ContentKind::Favorites {
                Some(
                    div()
                        .w_full()
                        .h(cover_height)
                        .child(ui::collection_cover(item.image.as_ref(), self.palette)),
                )
            } else {
                item.image.as_ref().map(|image| {
                    div()
                        .w_full()
                        .h(cover_height)
                        .child(ui::cover(Some(image), ObjectFit::Cover))
                })
            };
            let rich = rich_upload_title(tab, &item.title);
            let model = Collection {
                entry: ui_nsh_widgets::space::Collection {
                    title: item.title.clone(),
                    description: item.description.clone(),
                    uploads: tab == SpaceTab::Uploads,
                    menu: video.is_some() || page_menu.is_some(),
                    scale: self.layout.scale,
                },
                cover: cover.as_ref().map(|_| cover_height.into()),
                rich,
            };
            let mut slots = cover.into_iter().map(IntoElement::into_any_element).collect::<Vec<_>>();
            if rich {
                slots.push(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .child(original())
                        .into_any_element(),
                );
            }
            let content = content.child(ui::nsh_host::Surface {
                id: "collection".into(),
                palette: self.palette,
                model,
                slots,
            });
            let content = if let Some(video) = video {
                video.attach(content, self.layout.scale, cx)
            } else if let Some(menu) = page_menu {
                menu.attach(content)
            } else {
                content.into_any_element()
            };
            let colors = if tab == SpaceTab::Uploads {
                Some(self.palette.card_colors())
            } else {
                None
            };
            let hover = colors.map_or(hover.into(), |(_, hover)| self.palette.card_material(hover));
            self.card()
                .id(("space-item", index))
                .when_some(colors, |card, (fill, _)| {
                    card.bg(self.palette.card_material(fill))
                        .border_color(self.palette.card_edge(fill))
                })
                .min_w_0()
                .overflow_hidden()
                .when(collection, |card| {
                    card.bg(rgb(self.palette.chrome).opacity(0.5 * self.palette.interface_alpha()))
                })
                .when(clickable, |card| card.hover(move |card| card.bg(hover).border_color(border)))
                .child(content)
                .into_any_element()
        });
        let cards = cards.collect::<Vec<_>>();
        div().child(grid.region(region, row_gap, cards))
    }

    fn medal_panel(&self, medals: &Read<Vec<Medal>>, cx: &Context<Self>) -> Div {
        match medals {
            Read::Idle | Read::Loading { .. } => {
                ui_search::host::notice(self.palette, Notice::Loading, "正在加载粉丝勋章…", None)
            }
            Read::Failed(error) => ui::request_notice(
                self.palette,
                "粉丝勋章加载失败",
                error,
                Button::new("retry-space-medals")
                    .label("重试")
                    .on_click(cx.listener(|view, _, _, cx| view.load_medals(cx))),
            ),
            Read::Ready(medals) if medals.is_empty() => ui::status_panel(
                self.palette,
                IconName::Medal,
                rgb(self.palette.muted).into(),
                "暂无粉丝勋章",
                Some(if self.viewer == Some(self.link.uid) {
                    "在直播间开通粉丝团后将展示在这里"
                } else {
                    "暂未展示粉丝勋章"
                }),
            ),
            Read::Ready(medals) => {
                let scale = self.layout.scale;
                let columns = ((self.layout.width / scale + 10.) / 265.).floor().clamp(1., 4.) as u16;
                let grid = ui::grid::CardGrid::fit(self.layout.width, 10. * scale, columns);
                let palette = self.palette;
                grid.container()
                    .gap_y(px(grid.gap))
                    .children(medals.iter().enumerate().map(|(index, medal)| {
                        let name = medal.creator.clone().unwrap_or_else(|| {
                            medal.user.map_or_else(|| "UP 主".into(), |uid| format!("UID {uid}"))
                        });
                        self.card()
                            .id(("space-medal", index))
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .child(ui_account::avatar(medal.avatar.as_ref(), px(32. * scale), palette))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(rgb(palette.ink))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .rounded_md()
                                    .overflow_hidden()
                                    .bg(palette.accent_fill(0.14))
                                    .text_color(rgb(palette.accent))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(
                                        div()
                                            .max_w(px(84. * scale))
                                            .truncate()
                                            .px_2()
                                            .py_1()
                                            .child(medal.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .bg(palette.accent_fill(0.16))
                                            .px_1()
                                            .py_1()
                                            .child(format!("Lv.{}", medal.level)),
                                    ),
                            )
                            .when_some(medal.user, |card, uid| {
                                card.focusable()
                                    .tab_stop(true)
                                    .cursor_pointer()
                                    .hover(move |card| card.bg(palette.hover_fill()))
                                    .focus_visible(move |card| card.border_color(rgb(palette.accent)))
                                    .on_click(
                                        cx.listener(move |_, _, _, cx| {
                                            cx.emit(SpaceEvent::Profile(uid))
                                        }),
                                    )
                            })
                    }))
            }
        }
    }

    fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(self.palette.panel_border())
            .bg(self.palette.surface_fill())
    }

    fn flow(&self) -> Div {
        div().flex().flex_wrap().items_center().gap_2()
    }

    fn heading(&self, text: impl Into<gpui_kit::SharedString>) -> Div {
        div().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }

    fn muted(&self, text: impl Into<gpui_kit::SharedString>) -> Div {
        ui::caption(self.palette).text_sm().child(text.into())
    }
}

fn live_target(room: NonZeroU64) -> Option<LinkTarget> {
    LinkTarget::parse(&format!("https://live.bilibili.com/{room}"))
}

fn share_card(kind: ContentKind, item: &ContentItem) -> Option<ShareCard> {
    let ItemTarget::Link(LinkTarget::Page(url)) = &item.target else {
        return None;
    };
    if !matches!(
        kind,
        ContentKind::AllUploads | ContentKind::Articles | ContentKind::ArticleCollections
    ) {
        return None;
    }
    let source = match CommentSource::from_url(url)? {
        CommentSource::Article(id) => ShareSource::Article(id),
        CommentSource::Dynamic(_) => item.article_id.map_or(ShareSource::Dynamic, ShareSource::Article),
        _ => return None,
    };
    Some(ShareCard {
        title: item.title.clone(),
        description: item.description.clone(),
        cover: item.image.clone(),
        url: url.to_string(),
        source,
    })
}

#[derive(PartialEq)]
struct Banner {
    identity: Option<ui_nsh_widgets::space::Identity>,
    narrow: bool,
    scale: f32,
    width: f32,
    sizes: Vec<gpui::Size<gpui::Pixels>>,
}

impl ui::nsh_host::Widget for Banner {
    fn measure_slots(&mut self, items: &mut [AnyElement], window: &mut Window, cx: &mut gpui::App) {
        self.sizes = items
            .iter_mut()
            .enumerate()
            .map(|(i, item)| {
                window.with_element_namespace(("desktop-slot", i), |window| {
                    use gpui::AvailableSpace::{Definite, MaxContent};
                    let natural = item.layout_as_root(gpui::size(MaxContent, MaxContent), window, cx);
                    let limit = px((self.width - 32. * self.scale).max(1.));
                    if i == 0 && natural.width > limit {
                        item.layout_as_root(gpui::size(Definite(limit), MaxContent), window, cx)
                    } else {
                        natural
                    }
                })
            })
            .collect();
    }
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let part = |i: usize| {
            ui::nsh_host::slot(i)
                .w(px(self.sizes[i].width.into()))
                .h(px(self.sizes[i].height.into()))
                .max_w_full()
                .flex_none()
        };
        let identity = match &self.identity {
            Some(info) => info.view(self.scale, part(1), (self.sizes.len() > 2).then(|| part(2))),
            None => view().min_w_0().child(part(1)),
        };
        view().w_full().min_h(px(150. * self.scale)).justify_end().child(
            ui_nsh_widgets::space::profile(self.narrow, identity, view().max_w_full().child(part(0)))
                .px(px(16. * self.scale))
                .py(px(12. * self.scale)),
        )
    }
}

#[derive(PartialEq)]
struct Collection {
    entry: ui_nsh_widgets::space::Collection,
    cover: Option<f32>,
    rich: bool,
}
impl ui::nsh_host::Widget for Collection {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        self.entry.view(
            self.cover.map(|h| ui::nsh_host::slot(0).w_full().h(px(h))),
            self.rich.then(|| {
                ui::nsh_host::slot(usize::from(self.cover.is_some()))
                    .w_full()
                    .h(px(36. * self.entry.scale))
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn narrow_banner_reserves_the_wrapped_metrics_height() {
        use super::*;
        use gpui_kit::{TestAppContext, TestDispatcher};
        use ui::nsh_host::Widget;
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let cx = app.add_empty_window();
        cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(300.), px(230.)), |window, cx| {
            let mut banner = Banner {
                identity: None,
                narrow: true,
                scale: 1.5,
                width: 300.,
                sizes: vec![],
            };
            let metrics = div()
                .flex()
                .flex_wrap()
                .max_w_full()
                .children((0..3).map(|_| div().flex_none().w(px(120.)).h(px(40.))));
            let mut items = [div().size_full().child(metrics).into_any_element()];
            banner.measure_slots(&mut items, window, cx);
            assert_eq!(banner.sizes[0], gpui::size(px(252.), px(80.)));
            div()
        });
    }

    #[test]
    fn upload_filters_require_multiple_sections() {
        use super::{ContentKind::*, upload_sections};
        assert!(upload_sections(&[]).is_empty());
        assert!(upload_sections(&[Articles]).is_empty());
        assert!(upload_sections(&[Videos]).is_empty());
        assert_eq!(upload_sections(&[Articles, Videos]), [AllUploads, Videos, Articles]);
        assert_eq!(upload_sections(&[Videos, Collections]), [AllUploads, Videos, Collections]);
    }

    #[test]
    fn topics_have_complete_utf8_ranges() {
        let title = "正文 #2 #崩坏三##话题二# #未闭合";
        let tags: Vec<_> = ui_dynamics::topic_ranges(title).map(|range| &title[range]).collect();
        assert_eq!(tags, ["#崩坏三#", "#话题二#"]);
    }
}
