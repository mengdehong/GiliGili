mod actions;
mod finished;
mod panels;

use ui_core::network::{Priority, ReadExecutor};
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    time::Duration,
};

use app_core::{
    Application, RequestError, VideoCard, VideoDetail,
    links::{Bvid, SpaceLink, VideoLink},
    video::{Tag, VideoTarget},
};
use chrono::{DateTime, Local};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, AvailableSpace, ClipboardItem, Context, Div, FocusHandle,
    FontWeight, IntoElement, RenderOnce, Task, Window,
    component::{
        tooltip::{ManagedTooltipExt, Tooltip},
        ActiveTheme, Disableable, FocusableExt, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
    },
    canvas, div, size,
    prelude::*,
    px, rgb,
};

use ui_core::{
    accounts::VideoIdentity,
    actions::OpenSpace,
    preferences::feed::Filters,
    snapshot::{Load, Read},
    design::{ActionLeading, VideoActionLayout},
    shortcuts::Shortcut,
};
use ui_kit::ui::{
    self,
    player::shell::{details_chevron, details_drawer, footer_action_row},
};

use super::{DetailView, OpenRelated, SearchText, join_metadata};
use actions::{ActionState, Change};
pub(super) use panels::PanelOrigin;
use panels::{Panel, PanelLayout};

pub(super) fn related_videos(
    api: &Application,
    bvid: &Bvid,
    identity: ui_core::feed::BrowseIdentity,
    filters: &Filters,
    local: &BTreeMap<NonZeroU64, String>,
) -> Result<Vec<VideoCard>, RequestError> {
    Ok(identity
        .reader(api)?
        .related(api, bvid, filters, local)?
        .into_iter()
        .filter_map(|card| card.preview())
        .collect())
}

const ONLINE_VIEWERS_REFRESH: Duration = Duration::from_secs(30);

fn video_metadata_text(
    published: Option<String>,
    views: Option<u64>,
    danmaku: Option<u64>,
    part: Option<String>,
) -> Option<String> {
    join_metadata([
        published,
        views.map(|count| format!("{} 播放", ui::abbreviated_count(count))),
        danmaku.map(|count| format!("{} 弹幕", ui::abbreviated_count(count))),
        part,
    ])
}

pub(super) enum ActiveLoad<T> {
    Loading { _task: Task<()> },
    Ready(T),
    Failed(RequestError),
}

impl<T> From<Result<T, RequestError>> for ActiveLoad<T> {
    fn from(result: Result<T, RequestError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(error) => Self::Failed(error),
        }
    }
}

struct OpenPanel {
    panel: Panel,
    origin: PanelOrigin,
}

struct CopyFeedback {
    id: &'static str,
    _expiry: Task<()>,
}

struct OnlineViewers {
    cid: NonZeroU64,
    total: Option<String>,
    _refresh: Task<()>,
}

#[derive(Default)]
pub(super) struct VideoTools {
    pub(super) load_secondary_content: bool,
    online_viewers: Option<OnlineViewers>,
    tags: Read<Rc<[Tag]>>,
    tags_expanded: bool,
    panel: Option<OpenPanel>,
    panel_focus: OnceCell<FocusHandle>,
    panel_close: OnceCell<FocusHandle>,
    action_buttons: OnceCell<ActionButtons>,
    sidebar_buttons: OnceCell<ActionButtons>,
    fullscreen_buttons: OnceCell<ActionButtons>,
    action_layout: Rc<Cell<Option<PanelLayout>>>,
    folder_create_request: Option<Task<()>>,
    panel_revision: usize,
    cover_request: Option<Task<()>>,
    copy_feedback: Option<CopyFeedback>,
    error: Option<String>,
    related: Read<Vec<VideoCard>>,
    finished_recommendations_warmed: bool,
    actions: ActionState,
}

impl VideoTools {
    pub(super) fn history_related(&self) -> Option<Vec<VideoCard>> {
        match &self.related {
            Read::Ready(cards) => Some(cards.clone()),
            Read::Idle | Read::Loading { .. } | Read::Failed(_) => None,
        }
    }

    pub(super) fn set_history_related(&mut self, cards: Vec<VideoCard>) {
        self.related = Read::Ready(cards);
    }

    fn panel(&self) -> Option<&Panel> {
        self.panel.as_ref().map(|open| &open.panel)
    }

    fn panel_mut(&mut self) -> Option<&mut Panel> {
        self.panel.as_mut().map(|open| &mut open.panel)
    }

    pub(super) fn panel_open(&self) -> bool {
        self.panel.is_some()
    }

    pub(super) fn close_panel(&mut self) {
        self.panel_revision = self.panel_revision.wrapping_add(1);
        self.tags_expanded = false;
        self.panel = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionSite {
    Video,
    Sidebar,
    Fullscreen,
}

impl ActionSite {
    pub(super) fn palette(self, view: &DetailView) -> ui::Palette {
        match self {
            Self::Video => view.palette,
            Self::Sidebar => view.sidebar_palette(),
            Self::Fullscreen => view.palette.player(),
        }
    }
}

struct ActionButtons {
    more: FocusHandle,
    details: FocusHandle,
    share: FocusHandle,
    cache: FocusHandle,
    like: FocusHandle,
    coin: FocusHandle,
    favorite: FocusHandle,
    folders: FocusHandle,
}

impl DetailView {
    fn action_buttons(&self, site: ActionSite, cx: &App) -> &ActionButtons {
        let buttons = match site {
            ActionSite::Video => &self.tools.action_buttons,
            ActionSite::Sidebar => &self.tools.sidebar_buttons,
            ActionSite::Fullscreen => &self.tools.fullscreen_buttons,
        };
        buttons.get_or_init(|| ActionButtons {
            more: cx.focus_handle(),
            details: cx.focus_handle(),
            share: cx.focus_handle(),
            cache: cx.focus_handle(),
            like: cx.focus_handle(),
            coin: cx.focus_handle(),
            favorite: cx.focus_handle(),
            folders: cx.focus_handle(),
        })
    }

    pub(super) fn shortcut_panel_origin(&self, window: &Window) -> PanelOrigin {
        let site = if self.is_player_fullscreen(window) {
            ActionSite::Fullscreen
        } else if self.is_theater(window) {
            ActionSite::Sidebar
        } else {
            ActionSite::Video
        };
        PanelOrigin::new(site)
    }

    fn video(&self) -> Option<&VideoDetail> {
        match &self.detail {
            Load::Ready(video) if self.playback_kind().is_online() => Some(&video.detail),
            _ => None,
        }
    }

    pub(super) fn owner_profile_available(&self) -> bool {
        self.video().and_then(|video| video.owner_id).is_some()
    }

    pub(super) fn open_owner_profile(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mid) = self.video().and_then(|video| video.owner_id) else {
            return false;
        };
        window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(mid))), cx);
        true
    }

    pub(super) fn owner_follow_shortcut_available(&self) -> bool {
        self.video()
            .and_then(|video| video.owner_id)
            .is_some_and(|owner| self.can_follow_owner(owner))
            && !self.owner_follow_pending()
    }

    pub(super) fn video_details_available(&self) -> bool {
        self.video().is_some()
    }

    pub(super) fn video_details_open_at(&self, site: ActionSite) -> bool {
        matches!(self.video_panel_at(site), Some(Panel::Details))
    }

    pub(super) fn toggle_video_details(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.video_panel_at(origin.site), Some(Panel::Details)) {
            self.dismiss_video_panel(window, cx);
            false
        } else {
            self.show_video_panel(Panel::Details, Some(origin), window, cx);
            true
        }
    }

    fn video_target(&self) -> Option<VideoTarget> {
        if !self.playback_kind().supports_video_actions() {
            return None;
        }
        self.video()?.target()
    }

    pub(super) fn video_preview_byline(&self, logical_width: f32, cx: &Context<Self>) -> Option<Div> {
        if self.playback_kind() != super::PlaybackKind::Vod || !matches!(self.detail, Load::Loading) {
            return None;
        }
        let fill = cx.theme().skeleton;
        let layout = VideoActionLayout::new(logical_width, Some(ActionLeading::Owner));
        let owner = self.card.as_ref().filter(|card| !card.owner.is_empty()).map_or_else(
            || div().w_24().h_3().rounded_sm().bg(fill),
            |card| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(card.owner.clone())
            },
        );
        let byline = div()
            .h(px(32.))
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(div().size(px(28.)).flex_none().rounded_full().bg(fill))
            .child(owner);
        let actions = div()
            .flex()
            .h(px(32.))
            .items_center()
            .ml_auto()
            .gap_3()
            .children((0..3).map(|_| div().w_12().h_3().rounded_sm().bg(fill)));
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(footer_action_row(layout.inline).child(byline).child(actions))
                .child(
                    div()
                        .flex()
                        .h_5()
                        .items_center()
                        .child(div().w_40().h_2().rounded_sm().bg(fill)),
                ),
        )
    }

    pub(super) fn video_actions(
        &self,
        logical_width: f32,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        let video = self.video()?;
        let site = ActionSite::Video;
        let action_buttons = self.action_buttons(site, cx);
        let details_open = matches!(self.video_panel_at(site), Some(Panel::Details));
        let leading = match self.mode.season() {
            Some(_) => self.season_byline(cx),
            None => self.video_byline(video, cx),
        };
        let kind = if self.mode.season().is_some_and(|season| season.is_course()) {
            ActionLeading::Instructor
        } else {
            ActionLeading::Owner
        };
        let layout = VideoActionLayout::new(logical_width, leading.as_ref().map(|_| kind));
        let details = Button::new("video-info")
            .ghost()
            .h(px(32.))
            .rounded(px(16.))
            .px_2()
            .text_sm()
            .label("详情")
            .accessibility_label(if details_open { "收起详情" } else { "详情" })
            .aria_expanded(details_open)
            .child(self.shortcut_hints.icon(
                Shortcut::VideoDetails,
                details_chevron("video-details-chevron", details_open),
                14.,
                cx,
            ))
            .track_focus(&action_buttons.details)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.toggle_video_details(PanelOrigin::new(site), window, cx);
            }));
        let tools = button_row()
            .relative()
            .when(layout.inline, |row| row.flex_none().flex_nowrap())
            .children(
                self.reaction_buttons(site, layout.compact, cx)
                    .map(|reactions| reactions.when(layout.inline, |row| row.flex_none().flex_nowrap())),
            )
            .child(
                button_row()
                    .ml_auto()
                    .gap_1()
                    .when(layout.inline, |row| row.flex_none().flex_nowrap())
                    .children(self.dislike_button(cx))
                    .children(self.download_button(cx))
                    .child(self.video_share_button(video, cx))
                    .child(self.video_more_button(ActionSite::Video, cx))
                    .child(details),
            );
        let buttons = footer_action_row(layout.inline)
            .children(leading.map(|lead| lead.when(layout.inline, |lead| lead.flex_1())))
            .child(tools);
        Some(self.video_panel_region(buttons, self.video_metadata(video, self.palette, false), cx))
    }

    pub(super) fn video_feedback(&self) -> Option<Div> {
        self.video_feedback_for(self.palette)
    }

    pub(super) fn video_feedback_for(&self, palette: ui::Palette) -> Option<Div> {
        let notices = [self.season_feedback(), self.tools.error.as_deref()];
        notices.iter().any(Option::is_some).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(notices.into_iter().flatten().map(|notice| {
                    self.video_caption_for(notice, palette)
                        .text_color(rgb(palette.danger.ink))
                }))
        })
    }

    fn video_metadata(&self, video: &VideoDetail, palette: ui::Palette, compact: bool) -> Option<Div> {
        let text = match self.mode.season() {
            Some(_) => self.season_caption(),
            None => {
                let published = video
                    .published_at
                    .and_then(|unix| i64::try_from(unix).ok())
                    .and_then(|unix| DateTime::from_timestamp(unix, 0))
                    .map(|date| date.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string());
                let part = self.interaction.active_title().map(str::to_owned).or_else(|| {
                    self.selected_part()
                        .filter(|_| video.parts.len() > 1)
                        .map(|part| format!("第 {part} P"))
                });
                let stats = video.stats.as_ref();
                video_metadata_text(
                    published,
                    stats.and_then(|stats| stats.views),
                    stats.and_then(|stats| stats.danmaku),
                    part,
                )
            }
        };
        let badge = |icon, ink, tint| {
            div()
                .min_w_0()
                .max_w_full()
                .rounded_full()
                .px_2()
                .py_0p5()
                .text_xs()
                .line_height(gpui_kit::relative(1.4))
                .text_color(rgb(ink))
                .bg(rgb(tint).opacity(palette.interface_alpha()))
                .flex()
                .items_center()
                .gap_1()
                .child(video_icon(icon, 12.).flex_none())
        };
        let warning = video.warning.as_ref().map(|message| {
            badge("info-circle", palette.warning.ink, palette.warning.tint)
                .child(div().min_w_0().child(message.clone()))
        });
        let supporter = ui_core::format::supporter_info(video.supporter, self.media.stream_access())
            .map(|info| {
                badge("flash", palette.info.ink, palette.info.tint)
                    .id(("supporter-badge", usize::from(compact)))
                    .child("充电专属")
                    .managed_tooltip(move |window, cx| Tooltip::new(info.clone()).build(window, cx))
            });
        (text.is_some() || warning.is_some() || supporter.is_some()).then(|| {
            button_row()
                .gap_y_1()
                .children(text.map(|text| {
                    self.video_caption_for(&text, palette)
                        .when(compact, |caption| caption.text_xs())
                        .min_w_0()
                        .max_w_full()
                }))
                .children(supporter)
                .children(warning)
        })
    }

    pub(super) fn video_owner_button_for(
        &self,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let video = self.video()?;
        (!video.owner.trim().is_empty()).then(|| {
            let mut author = Button::new("up-owner")
                .ghost()
                .min_w_0()
                .flex_shrink(1.)
                .overflow_hidden()
                .px_0()
                .h(px(32.))
                .rounded(px(6.))
                .accessibility_label(video.owner.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            self.shortcut_hints.icon(
                                Shortcut::OwnerProfile,
                                div()
                                    .size(px(28.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(palette.subtle_fill())
                                    .child(if let Some(url) = &video.owner_avatar {
                                        ui::avatar(self.tools.load_secondary_content.then_some(url))
                                            .into_any_element()
                                    } else {
                                        video_icon("user", 18.).into_any_element()
                                    }),
                                28.,
                                cx,
                            ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(video.owner.clone()),
                        ),
                );
            if video.owner_id.is_some() {
                author = author.on_click(cx.listener(|view, _, window, cx| {
                    view.open_owner_profile(window, cx);
                }));
            }
            author
        })
    }

    pub(super) fn video_follow_button_for(
        &self,
        video: &VideoDetail,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        video.owner_id.filter(|&owner| self.can_follow_owner(owner)).map(|_| {
            let status = self.owner_following();
            let following = matches!(status, Read::Ready(true));
            let label = match status {
                Read::Loading { .. } => "查询中",
                Read::Failed(_) => "重试",
                Read::Ready(true) => "已关注",
                _ => "关注",
            };
            let button = ui::player::follow_chip("follow-owner", label, following, palette)
                .disabled(self.owner_follow_pending())
                .toggled(following)
                .when_some(
                    match status {
                        Read::Failed(error) => Some(error.to_string()),
                        _ => None,
                    },
                    |button, error| button.accessibility_label("重试查询关注状态").tooltip(error),
                )
                .on_click(cx.listener(|view, event, window, cx| {
                    ui_kit::ui::player::input::focus_after_pointer(event, &view.focus, window, cx);
                    view.toggle_owner_follow(window, cx);
                }));
            self.shortcut_hints.beside(Shortcut::ToggleOwnerFollow, button, cx)
        })
    }

    fn video_byline(&self, video: &VideoDetail, cx: &Context<Self>) -> Option<Div> {
        let owner = self.video_owner_button_for(self.palette, cx);
        let follow = self.video_follow_button_for(video, self.palette, cx);
        (owner.is_some() || follow.is_some()).then(|| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .children(owner)
                .children(follow)
        })
    }

    fn video_details(
        &self,
        video: &VideoDetail,
        compact: bool,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mut ids = div()
            .flex()
            .items_center()
            .gap_1()
            .ml_auto()
            .child(self.copy_video_button(
                "copy-bv",
                video.bvid.as_str(),
                video.bvid.as_str(),
                compact,
                palette,
                cx,
            ));
        if let Some(aid) = video.aid {
            ids = ids.child(self.copy_video_button(
                "copy-av",
                "av",
                &format!("av{aid}"),
                compact,
                palette,
                cx,
            ));
        }
        let viewers = self
            .tools
            .online_viewers
            .as_ref()
            .and_then(|viewers| viewers.total.as_ref());
        let shares = video.stats.as_ref().and_then(|stats| stats.shares);
        let meta = viewers
            .map(|total| format!("{total} 人在看"))
            .into_iter()
            .chain(shares.map(|count| format!("分享 {}", ui::abbreviated_count(count))))
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .flex()
            .flex_col()
            .gap(if compact { px(10.) } else { px(12.) })
            .when(!compact, |panel| {
                panel.child(
                    div()
                        .min_w_0()
                        .text_base()
                        .font_weight(FontWeight::MEDIUM)
                        .child(self.playback_title()),
                )
            })
            .children(self.season_metadata(palette, cx))
            .child(self.description(video.description.trim(), palette, compact, cx))
            .when(!video.staff.is_empty(), |panel| {
                panel
                    .child(
                        div()
                            .when(compact, |heading| heading.text_xs().text_color(rgb(palette.muted)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("联合投稿与制作人员"),
                    )
                    .child(button_row().gap(if compact { px(6.) } else { px(8.) }).children(
                        video.staff.iter().enumerate().map(|(index, staff)| {
                            self.person(
                                ("staff", index),
                                &staff.role,
                                &staff.name,
                                staff.mid,
                                compact,
                                palette,
                            )
                        }),
                    ))
            })
            .children(match &self.tools.tags {
                Read::Idle => None,
                Read::Loading { .. } => Some(
                    self.video_caption_for("正在读取标签…", palette)
                        .when(compact, |caption| caption.text_xs()),
                ),
                Read::Failed(error) => Some(
                    button_row()
                        .child(
                            self.video_caption_for(&error.to_string(), palette)
                                .when(compact, |caption| caption.text_xs()),
                        )
                        .child(
                            ui::button("retry-tags", "重试标签", false)
                                .on_click(cx.listener(|view, _, _, cx| view.load_video_tags(cx))),
                        ),
                ),
                Read::Ready(tags) => Some(self.video_tags(tags.clone(), compact, palette, cx)),
            })
            .child(
                button_row()
                    .border_t_1()
                    .border_color(palette.panel_border().opacity(if compact || self.is_anime() {
                        0.55
                    } else {
                        1.
                    }))
                    .pt(if compact { px(6.) } else { px(8.) })
                    .children((!meta.is_empty()).then(|| {
                        self.video_caption_for(&meta, palette)
                            .when(compact, |caption| caption.text_xs())
                    }))
                    .child(ids),
            )
    }

    fn video_tags(
        &self,
        tags: Rc<[Tag]>,
        compact: bool,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Div {
        if tags.is_empty() {
            return div();
        }
        let height = ui::rem(if compact { 22. } else { 26. });
        let gap = gpui_kit::rems(if compact { 0.375 } else { 0.5 });
        let search = cx.weak_entity();
        let pill = move |tag: &Tag| {
            let search = search.clone();
            let name = tag.name.clone();
            ui::soft_pill(("video-tag", tag.id.get() as usize), format!("# {name}"), palette)
                .h(height)
                .on_click(move |_, _, cx| {
                    let _ = search.update(cx, |_, cx| cx.emit(SearchText(name.clone())));
                })
        };
        let view = cx.weak_entity();
        let toggle = move |hidden: usize| {
            let expanded = hidden == 0;
            let label = if expanded {
                "收起".into()
            } else {
                format!("+{hidden}")
            };
            let view = view.clone();
            ui::chip("video-tags-toggle", label, true, palette)
                .rounded_full()
                .h(height)
                .aria_expanded(expanded)
                .accessibility_label(if expanded {
                    "收起标签".into()
                } else {
                    format!("展开其余 {hidden} 个标签")
                })
                .child(details_chevron("video-tags-chevron", expanded))
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.tools.tags_expanded = !expanded;
                        cx.notify();
                    });
                })
        };
        if self.tools.tags_expanded {
            return button_row().gap(gap).children(tags.iter().map(pill)).child(toggle(0));
        }

        let total = tags.len();
        div().w_full().overflow_hidden().child(
            canvas(
                move |bounds, window, cx| {
                    let available = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
                    let gap = gap.to_pixels(window.rem_size());
                    let mut row = Vec::new();
                    let mut origin = bounds.origin;
                    for tag in tags.iter() {
                        let mut pill = pill(tag).into_any_element();
                        let width = pill.layout_as_root(available, window, cx).width;
                        if origin.x + width > bounds.right() {
                            break;
                        }
                        row.push((origin, pill));
                        origin.x += width + gap;
                    }
                    while row.len() < total {
                        let mut more = toggle(total - row.len()).into_any_element();
                        let width = more.layout_as_root(available, window, cx).width;
                        if origin.x + width > bounds.right()
                            && let Some((previous_origin, _)) = row.pop()
                        {
                            origin = previous_origin;
                            continue;
                        }
                        row.push((origin, more));
                        break;
                    }
                    for (origin, element) in &mut row {
                        element.prepaint_at(*origin, window, cx);
                    }
                    row
                },
                |_, row, window, cx| {
                    for (_, mut element) in row {
                        element.paint(window, cx);
                    }
                },
            )
            .w_full()
            .h(height),
        )
    }

    pub(super) fn browse_context_changed(&mut self, cx: &mut Context<Self>) {
        self.watched_context_changed(cx);
        self.next_episode = None;
        let recommendations = ui_core::feed::BrowseIdentity::recommendations(cx);
        let playback = ui_core::feed::BrowseIdentity::playback(cx);
        if self.recommendations != recommendations {
            let privacy_changed = self.recommendations.privacy_changed(recommendations);
            self.recommendations = recommendations;
            self.episode_queue.cancel_related();
            if !privacy_changed || !matches!(self.tools.related, Read::Ready(_)) {
                self.reset_related_videos();
            }
        }
        if self.metadata_identity != playback {
            self.metadata_identity = playback;
            self.tools.online_viewers = None;
            self.tools.tags = Read::Idle;
            if matches!(self.tools.panel(), Some(Panel::Details)) {
                self.load_video_tags(cx);
            }
        }
        cx.notify();
    }

    fn show_viewer_overlay(&self) -> bool {
        use media_core::playback::Phase;

        self.media_prefs.show_online_viewers
            && !self.media.audio_only
            && !self.player_window.shows_placeholder()
            && self.playback.active().is_some_and(|active| {
                matches!(active.status.phase, Phase::Playing | Phase::Paused | Phase::Buffering)
            })
    }

    pub(super) fn overlay_viewer_count(&self) -> Option<&str> {
        let viewers = self.tools.online_viewers.as_ref()?;
        viewers.total.as_deref().filter(|_| self.show_viewer_overlay())
    }

    pub(super) fn sync_online_viewers(&mut self, visible: bool, cx: &mut Context<Self>) {
        let selection = match &self.detail {
            Load::Ready(video)
                if visible
                    && self.playback_kind().is_online()
                    && (self.show_viewer_overlay()
                        || matches!(self.tools.panel(), Some(Panel::Details))) =>
            {
                self.interaction
                    .active_cid()
                    .or_else(|| video.start.as_ref().ok().map(|start| start.cid))
                    .map(|cid| (&video.detail.bvid, cid))
            }
            _ => None,
        };
        let Some((bvid, cid)) = selection else {
            self.tools.online_viewers = None;
            return;
        };
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        if self
            .tools
            .online_viewers
            .as_ref()
            .is_some_and(|viewers| viewers.cid == cid)
        {
            return;
        }

        let bvid = bvid.clone();
        let api = self.api.clone();
        self.tools.online_viewers = Some(OnlineViewers {
            cid,
            total: None,
            _refresh: cx.spawn(async move |view, cx| {
                let executor = cx.background_executor().clone();
                loop {
                    let request_bvid = bvid.clone();
                    let api = api.clone();
                    let result = executor
                        .spawn_read(Priority::Background, async move {
                            api.video_actions().video_online_total(
                                &request_bvid,
                                cid,
                                identity.cookie(&api)?.as_ref(),
                            )
                        })
                        .await;
                    match result {
                        Ok(total) => {
                            if view
                                .update(cx, |view, cx| {
                                    if let Some(viewers) = &mut view.tools.online_viewers
                                        && viewers.total.as_ref() != Some(&total)
                                    {
                                        viewers.total = Some(total);
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(error) => {
                            let reason = error.diagnostic();
                            eprintln!("读取 {bvid}（CID {cid}）的在看人数失败。{reason}。");
                        }
                    }
                    executor.timer(ONLINE_VIEWERS_REFRESH).await;
                }
            }),
        });
    }

    fn load_video_tags(&mut self, cx: &mut Context<Self>) {
        let Some(bvid) = self.video().map(|video| video.bvid.clone()) else {
            return;
        };
        self.tools.tags_expanded = false;
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        let task = cx.spawn(async move |view, cx| {
            let tags = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    api.video_actions().video_tags(&bvid, identity.cookie(&api)?.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.tags = tags.map(Rc::from).into();
                cx.notify();
            });
        });
        self.tools.tags = Read::Loading { _task: task };
        cx.notify();
    }

    fn person(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        role: &str,
        name: &str,
        mid: Option<NonZeroU64>,
        compact: bool,
        palette: ui::Palette,
    ) -> gpui_kit::base::Button {
        let accent: gpui_kit::Hsla = rgb(palette.accent).into();
        let chip = gpui_kit::base::Button::new(id)
            .h(ui::rem(if compact { 24. } else { 26. }))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(5.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .bg(palette.subtle_fill())
            .text_xs()
            .when(!role.is_empty(), |chip| {
                chip.child(div().text_color(rgb(palette.muted)).child(role.to_owned()))
                    .child(div().text_color(rgb(palette.muted).opacity(0.6)).child("·"))
            })
            .child(div().text_color(rgb(palette.ink)).child(name.to_owned()));
        match mid {
            Some(mid) => chip
                .cursor_pointer()
                .hover(move |chip| chip.bg(accent.opacity(0.1)).border_color(accent.opacity(0.25)))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(mid))), cx);
                }),
            None => chip.tab_stop(false).cursor_default(),
        }
    }

    fn copy_video_button(
        &self,
        id: &'static str,
        label: &str,
        value: &str,
        compact: bool,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Button {
        let copied = self
            .tools
            .copy_feedback
            .as_ref()
            .is_some_and(|feedback| feedback.id == id);
        let value = value.to_owned();
        Button::new(id)
            .ghost()
            .h(px(if compact { 22. } else { 26. }))
            .px_1p5()
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(rgb(if copied { palette.accent } else { palette.meta }))
            .tooltip(format!("复制 {value}"))
            .accessibility_label(format!("复制 {value}"))
            .child(if copied {
                ui_kit::ui::feedback::COPIED_LABEL.to_owned()
            } else {
                label.to_owned()
            })
            .when(!copied, |button| button.child(video_icon("copy", 13.)))
            .on_click(cx.listener(move |view, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                view.tools.copy_feedback = Some(CopyFeedback {
                    id,
                    _expiry: cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(Duration::from_millis(950)).await;
                        let _ = view.update(cx, |view, cx| {
                            view.tools.copy_feedback = None;
                            cx.notify();
                        });
                    }),
                });
                cx.notify();
            }))
    }

    pub(super) fn copy_video_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.player_hint(ui_kit::ui::feedback::COPIED_LABEL, window, cx);
    }

    fn save_video_cover(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.tools.cover_request.is_some() {
            return;
        }
        let Some(video) = self.video() else { return };
        let Some(cover) = video.cover.clone() else {
            return;
        };
        let name = ui_core::export::cover_filename(Some(&video.title), video.bvid.as_str(), "png");
        let directory = ui_kit::ui::export::prompt_directory(ui_kit::ui::export::ExportKind::Cover);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let api = self.api.clone();
        self.tools.error = None;
        self.tools.cover_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if !path
                                .extension()
                                .and_then(|value| value.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                            {
                                return Err("文件名需以 .png 结尾。".into());
                            }
                            let bytes = api
                                .catalog()
                                .original_cover(&cover)
                                .map_err(|error| error.to_string())?;
                            let image =
                                image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
                            let directory = path.parent().ok_or("找不到保存目录。")?;
                            let mut file = tempfile::NamedTempFile::new_in(directory)
                                .map_err(|error| error.to_string())?;
                            image
                                .write_to(file.as_file_mut(), image::ImageFormat::Png)
                                .map_err(|error| error.to_string())?;
                            file.persist(&path).map_err(|error| error.to_string())?;
                            Ok::<_, String>(format!(
                                "封面已保存到 {}",
                                ui_kit::ui::export::display_path(&path)
                            ))
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err("无法打开保存封面对话框。".into())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.tools.cover_request = None;
                match result {
                    Some(Ok(message)) => window.push_notification(message, cx),
                    Some(Err(error)) => view.tools.error = Some(format!("保存封面失败。{error}")),
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn share_link(
        &self,
        part: Option<NonZeroU32>,
        start: Option<Duration>,
    ) -> Option<VideoLink> {
        Some(self.video()?.share_link(part, start))
    }

    pub(super) fn time_link(&self) -> Option<VideoLink> {
        self.share_position()
            .and_then(|position| self.share_link(self.selected_part(), Some(position)))
    }

    pub(super) fn copy_time_link(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(link) = self.time_link() else {
            return false;
        };
        self.copy_video_text(link.to_url().to_string(), window, cx);
        true
    }

    pub(super) fn share_position(&self) -> Option<Duration> {
        let active = self.playback.active()?;
        (!self.video()?.interactive)
            .then_some(active.status.confirmed_position)
            .flatten()
    }

    pub(super) fn tool_button(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        icon: &'static str,
        label: &str,
        selected: bool,
    ) -> Button {
        self.tool_button_for(id, icon, label, selected, self.palette)
    }

    pub(super) fn tool_button_for(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        icon: &'static str,
        label: &str,
        selected: bool,
        palette: ui::Palette,
    ) -> Button {
        ui::player::detail_tool_button(id, icon, label).when(selected, |button| {
            button
                .bg(palette.selection_fill())
                .text_color(rgb(palette.selection_ink()))
        })
    }

    fn video_caption(&self, text: &str) -> Div {
        self.video_caption_for(text, self.palette)
    }

    fn video_caption_for(&self, text: &str, palette: ui::Palette) -> Div {
        ui::caption(palette)
            .text_sm()
            .font_features(ui::tabular_numbers())
            .text_color(rgb(palette.meta))
            .child(text.to_owned())
    }

    fn panel_box(&self, palette: ui::Palette) -> Div {
        details_drawer(palette).gap_3().rounded_lg()
    }
}

fn fade_in<E: IntoElement + Styled + 'static>(
    element: E,
    id: (&'static str, usize),
    duration: Duration,
) -> AnyElement {
    if duration.is_zero() {
        return element.into_any_element();
    }
    element
        .with_animation(
            id,
            Animation::new(duration).with_easing(gpui_kit::base::animation::ease_out_cubic),
            |element, opacity| element.opacity(opacity),
        )
        .into_any_element()
}

fn button_row() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

const SIDEBAR_ACTION: &str = "sidebar-video-action";

#[derive(IntoElement)]
struct SidebarActionContent {
    focus: FocusHandle,
    palette: ui::Palette,
    icon: AnyElement,
    caption: Div,
}

impl RenderOnce for SidebarActionContent {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let hover = self.palette.hover_fill().opacity(0.7);
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_0p5()
            .min_w_0()
            .px(px(5.))
            .py(px(3.))
            .rounded(px(6.))
            .group_hover(SIDEBAR_ACTION, |style| style.bg(hover))
            .when(focused, |content| {
                content.bg(hover).shadow(vec![
                    gpui_kit::BoxShadow::new(px(0.), px(0.), rgb(self.palette.focus_ring()).into())
                        .spread_radius(px(1.))
                        .inset(),
                ])
            })
            .child(self.icon)
            .child(self.caption.text_xs())
    }
}

fn sidebar_action_button(
    button: Button,
    focus: &FocusHandle,
    palette: ui::Palette,
    icon: AnyElement,
    caption: Div,
) -> Button {
    button
        .small()
        .group(SIDEBAR_ACTION)
        .track_focus(focus)
        .focus_ring(false)
        .w_full()
        .h(px(48.))
        .px_1()
        .child(SidebarActionContent { focus: focus.clone(), palette, icon, caption })
}

fn video_icon(name: &str, size: f32) -> Icon {
    Icon::empty().path(format!("iconoir/{name}.svg")).size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_metadata_abbreviates_counts_and_joins_only_present_fields() {
        assert_eq!(
            video_metadata_text(
                Some("2026-12-09 12:41".into()),
                Some(583_000),
                Some(484_410),
                Some("第 2 P".into())
            )
            .as_deref(),
            Some("2026-12-09 12:41 · 58.3万 播放 · 48.4万 弹幕 · 第 2 P"),
        );
        assert_eq!(
            video_metadata_text(None, None, Some(0), Some("分支 B".into())).as_deref(),
            Some("0 弹幕 · 分支 B")
        );
        assert_eq!(video_metadata_text(None, None, None, Some("  ".into())), None);
    }
}
