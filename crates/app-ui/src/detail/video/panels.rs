use std::{
    cell::Cell,
    collections::BTreeSet,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use app_core::{
    Application, RequestError, VideoCard, VideoDetail,
    article::ArticleSource,
    favorites::{Folder, FolderDraft},
    links::{VideoId, VideoLink},
    messages::{ShareCard, ShareSource},
    space::account::CoinBalance,
    video::{AiSummary, CoinAmount, NotePage, Vote},
};
use gpui_kit::{
    Anchor, AnyElement, AvailableSpace, Context, Div, Entity, FocusHandle, Focusable, FontWeight,
    Pixels, RenderImage, Stateful, Subscription, Window,
    assets::IconName,
    base::{Button as SurfaceButton, POPUP_PRIORITY, Placement, Positioner, actions::Cancel},
    canvas,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, ThemeStyled, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
    },
    div, img, point,
    prelude::*,
    px, rgb,
};
use media_core::playback::{Phase, Status};
use qrcode::QrCode;

use crate::{
    LocalHistory, OpenContentLink, ShareMessage,
    account_view::AccountChanges,
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, Load},
};

use super::{
    ActionSite, Change, DetailView, OpenRelated, VideoIdentity, actions::Reaction, button_row,
    fade_in, video_icon,
};
use crate::detail::{Playback, Progress, episodes::SidebarRow, timestamp};

pub(super) enum Panel {
    Details,
    Report,
    Coins(CoinPicker),
    Folders(FolderPicker),
    Share(Share),
    Notes(Notes),
    Summary(Load<AiSummary>),
}

pub(super) struct CoinPicker {
    also_like: bool,
    balance: Load<Option<CoinBalance>>,
}

#[derive(Debug, PartialEq, Eq)]
enum CoinChoice {
    Waiting,
    Available,
    Insufficient,
    Limit { remaining: u8 },
}

impl CoinPicker {
    fn choice(&self, submitted: Option<u8>, amount: CoinAmount) -> CoinChoice {
        let Some(submitted) = submitted else {
            return CoinChoice::Waiting;
        };
        if !amount.fits(submitted) {
            return CoinChoice::Limit {
                remaining: CoinAmount::LIMIT.saturating_sub(submitted),
            };
        }
        if matches!(self.balance, Load::Ready(Some(balance)) if !balance.covers(amount)) {
            return CoinChoice::Insufficient;
        }
        CoinChoice::Available
    }
}

pub(super) struct Share {
    link: VideoLink,
    code: Option<Arc<RenderImage>>,
    reveal_below: Rc<Cell<bool>>,
}

const SHARE_MENU_GAP: Pixels = px(6.);
const FOLDER_MENU_GAP: Pixels = px(6.);
const FOLDER_SEARCH_THRESHOLD: usize = 6;
const MAX_FINISHED_RECOMMENDATIONS: usize = 3;
const FINISHED_RECOMMENDATIONS_WARMUP_SECONDS: f64 = 25.;

impl Share {
    fn new(link: VideoLink) -> Self {
        Self {
            link,
            code: None,
            reveal_below: Rc::new(Cell::new(true)),
        }
    }

    fn toggle_code(&mut self) {
        if self.code.take().is_some() {
            return;
        }
        self.code = QrCode::new(self.link.to_url().as_str()).ok().map(|code| {
            let pixels = code
                .render::<image::Luma<u8>>()
                .min_dimensions(140, 140)
                .build();
            let image = image::DynamicImage::ImageLuma8(pixels).into_rgba8();
            Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
                image
            )]))
        });
        self.reveal_below.set(self.code.is_some());
    }
}

pub(super) struct FolderPicker {
    selection: Load<FolderSelection>,
    query: Entity<InputState>,
    _events: Subscription,
    editor: Option<FolderEditor>,
    error: Option<String>,
}

struct FolderEditor {
    title: Entity<InputState>,
    _events: Subscription,
    public: bool,
}

struct FolderSelection {
    mid: NonZeroU64,
    folders: Vec<Folder>,
    selected: BTreeSet<NonZeroU64>,
}

impl FolderSelection {
    fn searchable(&self) -> bool {
        self.folders.len() >= FOLDER_SEARCH_THRESHOLD
    }

    fn changed_count(&self) -> usize {
        self.folders
            .iter()
            .filter(|folder| folder.contains_video != self.selected.contains(&folder.id))
            .count()
    }

    fn matching(&self, query: &str) -> impl Iterator<Item = &Folder> {
        let query = query.trim().to_lowercase();
        self.folders
            .iter()
            .filter(move |folder| query.is_empty() || folder.title.to_lowercase().contains(&query))
    }
}

pub(super) struct Notes {
    page: NonZeroU32,
    data: Load<NotePage>,
}

pub(in crate::detail) struct PanelOrigin {
    pub(super) site: ActionSite,
    focus: FocusHandle,
}

impl PanelOrigin {
    pub(super) fn new(site: ActionSite, focus: &FocusHandle) -> Self {
        Self {
            site,
            focus: focus.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PanelLayout {
    height: Pixels,
    bottom: Pixels,
    buttons_bottom: Pixels,
    scroll_y: Pixels,
}

impl DetailView {
    pub(super) fn show_video_panel(
        &mut self,
        panel: Panel,
        origin: Option<PanelOrigin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = origin.or_else(|| self.tools.panel_origin.take()) else {
            return;
        };
        self.tools.close_panel();
        if matches!(panel, Panel::Details) && self.tools.tags.is_none() {
            self.load_video_tags(cx);
        }
        let has_close_button =
            !matches!(panel, Panel::Details | Panel::Coins(_) | Panel::Folders(_));
        self.tools.panel = Some(panel);
        self.tools.panel_origin = Some(origin);
        self.tools.error = None;
        if has_close_button {
            let focus = self.tools.panel_close.get_or_init(|| cx.focus_handle());
            window.focus(focus, cx);
        }
        cx.notify();
    }

    pub(in crate::detail) fn dismiss_video_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.tools.panel_origin.take();
        self.tools.close_panel();
        if let Some(origin) = origin {
            window.focus(&origin.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn close_video_panel_after_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .tools
            .panel_focus
            .get()
            .is_some_and(|focus| focus.contains_focused(window, cx))
        {
            self.dismiss_video_panel(window, cx);
        } else {
            self.tools.close_panel();
        }
    }

    pub(super) fn video_panel_at(&self, site: ActionSite) -> Option<&Panel> {
        let origin = self.tools.panel_origin.as_ref()?;
        self.tools.panel.as_ref().filter(|_| origin.site == site)
    }

    pub(in crate::detail) fn reaction_popover_open(&self, site: ActionSite) -> bool {
        matches!(
            self.video_panel_at(site),
            Some(Panel::Coins(_) | Panel::Folders(_))
        )
    }

    pub(in crate::detail) fn video_panel_region(
        &self,
        buttons: Div,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let site = ActionSite::Video;
        let layout = self.tools.action_layout.clone();
        let scroll = self.scroll.clone();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(buttons.relative())
            .children(self.video_feedback())
            .children(self.video_panel(site, cx))
            .on_children_prepainted(move |bounds, window, _| {
                let (Some(first), Some(last)) = (bounds.first(), bounds.last()) else {
                    return;
                };
                let offset = scroll.offset();
                let current = PanelLayout {
                    height: last.bottom() - first.top(),
                    bottom: last.bottom() - offset.y,
                    buttons_bottom: first.bottom() - offset.y,
                    scroll_y: offset.y,
                };
                let Some(previous) = layout.replace(Some(current)) else {
                    return;
                };
                let height_change = current.height - previous.height;
                let original_y = if height_change < px(0.) && offset.y == -scroll.max_offset().y {
                    previous.scroll_y.min(offset.y)
                } else {
                    offset.y
                };
                let adjustment = original_y - offset.y - height_change;
                if adjustment != px(0.) && previous.bottom + original_y <= scroll.bounds().top() {
                    let scroll = scroll.clone();
                    window.on_next_frame(move |window, _| {
                        let mut offset = scroll.offset();
                        offset.y += adjustment;
                        scroll.set_offset(offset);
                        window.refresh();
                    });
                }
            })
            .id("video-actions")
    }

    fn request_panel<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        request: impl FnOnce(Application) -> Result<T, RequestError> + Send + 'static,
        finish: impl FnOnce(&mut Panel, Load<T>) + 'static,
    ) {
        let api = self.api.clone();
        self.tools.panel_request = Some(cx.spawn(async move |view, cx| {
            let data = cx
                .background_executor()
                .spawn(async move { request(api) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.panel_request = None;
                if let Some(panel) = &mut view.tools.panel {
                    finish(panel, data.into());
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(in crate::detail) fn video_panel(
        &self,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let video = self.video()?;
        let panel = self.video_panel_at(site)?;
        let (title, body) = match panel {
            Panel::Details => (None, self.video_details(video, cx)),
            Panel::Report => (Some("举报视频"), self.video_report(video, cx)),
            Panel::Coins(_) | Panel::Folders(_) | Panel::Share(_) => return None,
            Panel::Notes(notes) => (Some("视频笔记"), self.video_notes(notes, cx)),
            Panel::Summary(summary) if self.video_prefs.ai_summary => (
                Some("AI 总结"),
                self.panel_load(summary, "正在获取 AI 总结…", |summary| {
                    self.video_summary(summary, cx)
                }),
            ),
            Panel::Summary(_) => return None,
        };
        let panel = self
            .panel_box()
            .children(title.map(|title| {
                button_row()
                    .child(div().font_weight(FontWeight::BOLD).child(title))
                    .child(
                        self.video_button("close-video-panel", "关闭", false)
                            .ml_auto()
                            .track_focus(self.tools.panel_close.get_or_init(|| cx.focus_handle()))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dismiss_video_panel(window, cx);
                            })),
                    )
            }))
            .child(body);
        let focus = self.tools.panel_focus.get_or_init(|| cx.focus_handle());
        let duration = cx.theme().motion_tokens().duration_fast;
        Some(fade_in(
            panel.id("video-action-panel").track_focus(focus),
            ("video-panel-entrance", self.tools.panel_revision),
            duration,
        ))
    }

    fn panel_load<T>(&self, data: &Load<T>, loading: &str, ready: impl FnOnce(&T) -> Div) -> Div {
        match data {
            Load::Loading => self.video_caption(loading),
            Load::Failed(error) => self
                .video_caption(&error.to_string())
                .text_color(rgb(self.palette.accent)),
            Load::Ready(data) => ready(data),
        }
    }

    pub(super) fn video_more_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let focus = &self.action_buttons(ActionSite::Video, cx).more;
        let owner = cx.weak_entity();
        self.tool_button("video-more", "ellipsis", "更多操作", false)
            .track_focus(focus)
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, cx| {
                let Some(entity) = owner.upgrade() else {
                    return menu;
                };
                let view = entity.read(cx);
                let Some(video) = view.video() else {
                    return menu;
                };
                let item = |label, icon, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let owner = owner.clone();
                    PopupMenuItem::new(label)
                        .icon(icon)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| action(view, window, cx));
                        })
                };
                menu = menu.accessibility_label("更多操作").max_w(px(216.));
                if let Some((season, _, label)) = view.collection_subscription_option() {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .icon(IconName::Bookmark)
                            .disabled(view.video_busy())
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.run_video_change(
                                        Change::SeasonSubscription(season),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                if video.target().is_some() {
                    menu = menu
                        .item(
                            item("加入稍后再看", IconName::Clock, Self::add_to_watch_later)
                                .disabled(view.video_busy()),
                        )
                        .item(item(
                            "查看笔记",
                            IconName::StickyNote,
                            |view, window, cx| {
                                let origin = view.more_panel_origin(cx);
                                view.open_video_notes(NonZeroU32::MIN, Some(origin), window, cx);
                            },
                        ))
                        .item(item("举报视频", IconName::Flag, |view, window, cx| {
                            let origin = view.more_panel_origin(cx);
                            view.show_video_panel(Panel::Report, Some(origin), window, cx);
                        }));
                }
                if video.cover.is_some() {
                    let saving = view.tools.cover_request.is_some();
                    menu = menu.item(
                        item(
                            if saving {
                                "正在保存封面…"
                            } else {
                                "保存封面"
                            },
                            IconName::ImageDown,
                            |view, window, cx| view.save_video_cover(window, cx),
                        )
                        .disabled(saving),
                    );
                }
                if view.video_prefs.ai_summary {
                    menu = menu.item(item("AI 总结", IconName::Sparkles, |view, window, cx| {
                        let origin = view.more_panel_origin(cx);
                        view.open_ai_summary(origin, window, cx);
                    }));
                }
                menu
            })
    }

    fn more_panel_origin(&self, cx: &Context<Self>) -> PanelOrigin {
        let site = ActionSite::Video;
        PanelOrigin::new(site, &self.action_buttons(site, cx).more)
    }

    fn video_report(&self, video: &VideoDetail, cx: &Context<Self>) -> Div {
        button_row()
            .children(video.owner_id.map(|uid| {
                let name = video.owner.clone();
                self.video_button("report-video-local-block", "本地屏蔽 UP 主", false)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let result = cx.global::<LocalHistory>().store().and_then(|store| {
                            store
                                .block_author(uid, &name)
                                .map_err(|error| error.to_string())
                        });
                        match result {
                            Ok(()) => {
                                view.dismiss_video_panel(window, cx);
                                window.push_notification("已在本地屏蔽该 UP 主。", cx);
                            }
                            Err(error) => view.tools.error = Some(error),
                        }
                        cx.notify();
                    }))
            }))
            .children(video.target().map(|target| {
                self.video_button("report-video-web", "打开网页举报", false)
                    .on_click(move |_, _, cx| cx.open_url(&target.report_url()))
            }))
    }

    pub(in crate::detail) fn ensure_related_videos(&mut self, cx: &mut Context<Self>) {
        if self.tools.related.is_some() || self.season.is_some() {
            return;
        }
        self.load_related_videos(cx);
    }

    fn load_related_videos(&mut self, cx: &mut Context<Self>) {
        let Some(bvid) = self.video().map(|video| video.bvid.clone()) else {
            return;
        };
        let api = self.api.clone();
        let filters = self.related_filters.clone();
        let local = crate::content::local_blocks(cx);
        self.tools.related = Some(Load::Loading);
        self.tools.related_request = Some(cx.spawn(async move |view, cx| {
            let data = cx
                .background_executor()
                .spawn(
                    async move { crate::content::related_videos(&api, &bvid, &filters, &local?) },
                )
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.related_request.take();
                view.tools.related = Some(data.into());
                view.warm_finished_recommendations(cx);
                cx.notify();
            });
        }));
    }

    pub(in crate::detail) fn reset_related_videos(&mut self) {
        self.tools.related_request = None;
        self.tools.related = None;
        self.tools.finished_recommendations_warmed = false;
    }

    pub(in crate::detail) fn warm_finished_recommendations(&mut self, cx: &mut Context<Self>) {
        if self.tools.finished_recommendations_warmed || self.season.is_some() {
            return;
        }
        let Playback::Active {
            status, progress, ..
        } = &self.playback
        else {
            return;
        };
        if !near_playback_end(status, progress) {
            return;
        }
        let Some(Load::Ready(cards)) = &self.tools.related else {
            return;
        };
        for url in cards
            .iter()
            .take(MAX_FINISHED_RECOMMENDATIONS)
            .filter_map(|card| card.cover.as_deref())
        {
            ui::warm_finished_recommendation_cover(url, cx);
        }
        self.tools.finished_recommendations_warmed = true;
    }

    pub(in crate::detail) fn related_cards(&self) -> &[VideoCard] {
        match &self.tools.related {
            Some(Load::Ready(cards)) if self.season.is_none() => cards,
            _ => &[],
        }
    }

    pub(in crate::detail) fn related_videos(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        self.video()?;
        let content = match self.tools.related.as_ref()? {
            Load::Loading => self.video_caption("加载中"),
            Load::Ready(cards) => self.related_video_cards(cards, window, cx),
            Load::Failed(_) => return None,
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("相关推荐"),
                )
                .child(content),
        )
    }

    pub(in crate::detail) fn playback_finished(&self, size: [f32; 2], cx: &Context<Self>) -> Div {
        let [width, height] = size;
        let count =
            (((width - 40.) / 180.).floor() as usize).clamp(1, MAX_FINISHED_RECOMMENDATIONS);
        let recommendations = match &self.tools.related {
            Some(Load::Ready(cards)) if !cards.is_empty() && height >= 210. => {
                let card_width =
                    ((width - 40. - (count - 1) as f32 * 12.) / count as f32).clamp(1., 206.);
                let cover_height = (card_width * 9. / 16.).min(height * 0.44);
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().text_sm().child("相关推荐"))
                        .child(div().flex().gap_3().children(cards.iter().take(count).map(
                            |card| {
                                let target = card.clone();
                                div()
                                    .id(format!("after-play-{}", card.bvid))
                                    .w(px(card_width))
                                    .p_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .focusable()
                                    .tab_stop(true)
                                    .role(gpui_kit::accesskit::Role::Button)
                                    .aria_label(format!("播放 {}", card.title))
                                    .hover(|row| row.bg(gpui_kit::white().opacity(0.12)))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(cover_height))
                                            .rounded_md()
                                            .overflow_hidden()
                                            .child(ui::finished_recommendation_cover(
                                                card.cover.as_ref(),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .mt_1()
                                            .text_sm()
                                            .line_clamp(2)
                                            .child(card.title.clone()),
                                    )
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(OpenRelated {
                                            card: target.clone(),
                                            play_now: true,
                                        });
                                    }))
                            },
                        ))),
                )
            }
            _ => None,
        };
        div()
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(0.78))
            .text_color(gpui_kit::white())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                ui::button("playback-replay", "重播", true)
                    .icon(IconName::RotateCcw)
                    .on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx))),
            )
            .children(recommendations)
    }

    pub(crate) fn hide_blocked_related_creator(
        &mut self,
        creator: NonZeroU64,
        cx: &mut Context<Self>,
    ) {
        if let Some(Load::Ready(cards)) = &mut self.tools.related {
            cards.retain(|card| card.owner_id != Some(creator));
            self.tools.finished_recommendations_warmed = false;
            self.warm_finished_recommendations(cx);
            cx.notify();
        }
    }

    fn related_video_cards(&self, cards: &[VideoCard], window: &Window, cx: &Context<Self>) -> Div {
        if cards.is_empty() {
            return self.video_caption("暂无相关推荐");
        }
        let hover = self.palette.hover;
        let accent = rgb(self.palette.accent);
        let selected = self.keyboard_sidebar_row(window).and_then(|row| {
            let SidebarRow::Related(id) = row else {
                return None;
            };
            cards.iter().position(|card| card.bvid == id)
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when_some(selected, |list, index| {
                let pending = self.reveal_related_row.clone();
                let scroll = self.scroll.clone();
                let row = SidebarRow::Related(cards[index].bvid.clone());
                let view = cx.weak_entity();
                list.on_children_prepainted(move |bounds, window, _| {
                    if !pending.replace(false) {
                        return;
                    }
                    let Some(bounds) = bounds.get(index) else {
                        return;
                    };
                    let viewport = scroll.bounds();
                    let offset = scroll.offset();
                    let delta = if bounds.top() < viewport.top() {
                        viewport.top() - bounds.top()
                    } else if bounds.bottom() > viewport.bottom() {
                        (viewport.bottom() - bounds.bottom()).max(viewport.top() - bounds.top())
                    } else {
                        return;
                    };
                    let row = row.clone();
                    let view = view.clone();
                    window.on_next_frame(move |window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            if view.episodes_focus.is_focused(window)
                                && view.sidebar_cursor.as_ref() == Some(&row)
                                && view.scroll.offset() == offset
                            {
                                let mut next = offset;
                                next.y =
                                    (next.y + delta).clamp(-view.scroll.max_offset().y, px(0.));
                                view.scroll.set_offset(next);
                                cx.notify();
                            }
                        });
                    });
                })
            })
            .children(cards.iter().enumerate().map(|(index, card)| {
                let data = card.clone();
                let target = VideoLink {
                    id: VideoId::Bv(card.bvid.clone()),
                    part: None,
                    start: None,
                };
                let video = VideoCardMenu::new(
                    target,
                    &card.title,
                    card.cover.as_deref(),
                    VideoCreator::known(card.owner_id, &card.owner),
                );
                let element = div()
                    .id(format!("related-{}", card.bvid))
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .p_1()
                    .rounded_md()
                    .border_1()
                    .border_color(accent.opacity(0.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .hover(move |row| row.bg(rgb(hover)))
                    .when(selected == Some(index), |row| {
                        row.border_color(accent).bg(accent.opacity(0.12))
                    })
                    .child(ui::related_cover(card.cover.as_ref(), window))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_clamp(2)
                                    .text_size(px(14.))
                                    .line_height(px(22.))
                                    .child(card.title.clone()),
                            )
                            .child(self.video_caption(&card.owner)),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(OpenRelated {
                            card: data.clone(),
                            play_now: false,
                        })
                    }));
                let data = card.clone();
                VideoCardMenu::bind(
                    element,
                    Some(video.on_play(cx.listener(move |_, _, _, cx| {
                        cx.emit(OpenRelated {
                            card: data.clone(),
                            play_now: true,
                        })
                    }))),
                )
            }))
    }

    pub(in crate::detail) fn open_coins(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_target().is_none() || self.video_busy() {
            return;
        }
        if self
            .relation()
            .is_some_and(|relation| !CoinAmount::One.fits(relation.coins))
        {
            self.reject_reaction(
                Reaction::Coin,
                RequestError::Unavailable(format!("已投满 {} 枚", CoinAmount::LIMIT)),
                window,
                cx,
            );
            return;
        }
        let identity = match VideoIdentity::required(&self.api) {
            Ok(identity) => identity,
            Err(error) => return self.reject_reaction(Reaction::Coin, error, window, cx),
        };
        let mid = identity.mid();
        if self.relation().is_none() {
            self.refresh_coin_relation(identity, cx);
        }
        self.show_video_panel(
            Panel::Coins(CoinPicker {
                also_like: true,
                balance: Load::Loading,
            }),
            Some(origin),
            window,
            cx,
        );
        self.request_panel(
            cx,
            move |api| Ok(api.own_space_client(mid)?.summary()?.coin_balance),
            |panel, balance| {
                if let Panel::Coins(picker) = panel {
                    picker.balance = balance;
                }
            },
        );
    }

    pub(super) fn coin_popover(
        &self,
        site: ActionSite,
        trigger: Button,
        cx: &Context<Self>,
    ) -> AnyElement {
        let picker = match self.video_panel_at(site) {
            Some(Panel::Coins(picker)) => Some(picker),
            _ => None,
        };
        let open = picker.is_some();
        let focus = self.action_buttons(site, cx).coin.clone();
        if !open
            && self
                .relation()
                .is_some_and(|relation| !CoinAmount::One.fits(relation.coins))
        {
            return trigger
                .tooltip(format!("已投满 {} 枚", CoinAmount::LIMIT))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_coins(PanelOrigin::new(site, &focus), window, cx);
                }))
                .into_any_element();
        }
        Popover::new("video-coin-popover")
            .anchor(Anchor::BottomCenter)
            .offset(px(8.))
            .arrow(true)
            .open(open)
            .track_focus(self.tools.panel_focus.get_or_init(|| cx.focus_handle()))
            .trigger(trigger.aria_expanded(open))
            .on_open_change(cx.listener(move |view, open: &bool, window, cx| {
                if *open {
                    view.open_coins(PanelOrigin::new(site, &focus), window, cx);
                } else if matches!(view.video_panel_at(site), Some(Panel::Coins(_))) {
                    view.dismiss_video_panel(window, cx);
                }
            }))
            .children(picker.map(|picker| self.coin_options(picker, cx)))
            .into_any_element()
    }

    fn coin_options(&self, picker: &CoinPicker, cx: &Context<Self>) -> Stateful<Div> {
        let relation = self.relation();
        let submitted = relation.map(|relation| relation.coins);
        let liked = relation.is_some_and(|relation| relation.vote == Vote::Like);
        let accent: gpui_kit::Hsla = rgb(self.palette.accent).into();
        let options = [CoinAmount::One, CoinAmount::Two].map(|amount| {
            let count = amount.count();
            let choice = picker.choice(submitted, amount);
            let subtitle = match (&choice, amount) {
                (CoinChoice::Waiting, _) => "正在确认额度…",
                (CoinChoice::Limit { remaining: 1 }, _) => "还可补投 1 枚",
                (CoinChoice::Limit { .. }, _) => "已达投币上限",
                (CoinChoice::Insufficient, _) => "余额不足",
                (CoinChoice::Available, CoinAmount::One) => "小小心意",
                (CoinChoice::Available, CoinAmount::Two) => "大力支持 · 推荐",
            };
            let enabled = !self.video_busy()
                && matches!(choice, CoinChoice::Available | CoinChoice::Insufficient);
            SurfaceButton::new(("coin-amount", count as usize))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .h(px(76.))
                .rounded_md()
                .border_1()
                .border_color(rgb(self.palette.border))
                .bg(rgb(self.palette.surface))
                .hover(move |style| {
                    style
                        .border_color(accent)
                        .bg(accent.opacity(0.1))
                        .text_color(accent)
                })
                .disabled(!enabled)
                .when(!enabled || choice == CoinChoice::Insufficient, |card| {
                    card.opacity(0.5)
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(video_icon("coins", 18.))
                        .child(format!("{count} 枚")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(self.palette.muted))
                        .child(subtitle),
                )
                .on_click(
                    cx.listener(move |view, _, window, cx| view.submit_coins(amount, window, cx)),
                )
        });
        let balance_text = match &picker.balance {
            Load::Ready(Some(balance)) => format!("余额 {balance}"),
            Load::Loading => "余额查询中…".to_owned(),
            _ => "余额暂不可用".to_owned(),
        };
        div()
            .id("video-coin-options")
            .track_focus(self.tools.panel_focus.get_or_init(|| cx.focus_handle()))
            .w(px(252.))
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("投币支持 UP 主"),
                    )
                    .child(self.video_caption(&balance_text)),
            )
            .child(div().flex().gap_2().children(options))
            .when(!liked, |panel| {
                panel.child(
                    div()
                        .border_t_1()
                        .border_color(rgb(self.palette.border))
                        .pt_2()
                        .child(
                            Checkbox::new("coin-also-like")
                                .label("同时点赞视频")
                                .checked(picker.also_like)
                                .on_change(cx.listener(|view, checked: &bool, _, cx| {
                                    if let Some(Panel::Coins(picker)) = &mut view.tools.panel {
                                        picker.also_like = *checked;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .on_key_down(
                cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() || event.is_held {
                        return;
                    }
                    let amount = match event.keystroke.key.as_str() {
                        "1" => CoinAmount::One,
                        "2" => CoinAmount::Two,
                        _ => return,
                    };
                    view.submit_coins(amount, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    fn submit_coins(&mut self, amount: CoinAmount, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(Panel::Coins(picker)), Some(relation)) = (&self.tools.panel, self.relation())
        else {
            return;
        };
        if self.video_busy() {
            return;
        }
        let error = match picker.choice(Some(relation.coins), amount) {
            CoinChoice::Waiting => return,
            CoinChoice::Available => None,
            CoinChoice::Insufficient => Some("硬币余额不足。".into()),
            CoinChoice::Limit { remaining: 0 } => Some(format!("已投满 {} 枚", CoinAmount::LIMIT)),
            CoinChoice::Limit { remaining } => Some(format!("还可补投 {remaining} 枚")),
        };
        if let Some(error) = error {
            self.reject_reaction(Reaction::Coin, RequestError::Unavailable(error), window, cx);
            return;
        }
        self.run_video_change(
            Change::Coin {
                amount,
                also_like: picker.also_like && relation.vote != Vote::Like,
            },
            window,
            cx,
        );
    }

    pub(super) fn open_video_folders(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_busy() {
            return;
        }
        let Some(target) = self.video_target() else {
            return;
        };
        let identity = match VideoIdentity::required(&self.api) {
            Ok(identity) => identity,
            Err(error) => return self.show_video_error(error, cx),
        };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("筛选收藏夹…"));
        let events = cx.subscribe_in(&query, window, |view, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => view.apply_video_folders(true, window, cx),
            _ => {}
        });
        self.show_video_panel(
            Panel::Folders(FolderPicker {
                selection: Load::Loading,
                query,
                _events: events,
                editor: None,
                error: None,
            }),
            Some(origin),
            window,
            cx,
        );
        window.focus(self.tools.panel_focus.get_or_init(|| cx.focus_handle()), cx);
        self.request_panel(
            cx,
            move |api| {
                let folders = api
                    .video_actions()
                    .video_folders(&target, &identity.account())?;
                let selected = folders
                    .iter()
                    .filter(|folder| folder.contains_video)
                    .map(|folder| folder.id)
                    .collect();
                Ok(FolderSelection {
                    mid: identity.mid(),
                    folders,
                    selected,
                })
            },
            |panel, data| {
                if let Panel::Folders(picker) = panel {
                    picker.selection = data;
                }
            },
        );
    }

    pub(super) fn folders_popover(
        &self,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let Some(Panel::Folders(picker)) = self.video_panel_at(site) else {
            return None;
        };
        let owner = cx.weak_entity();
        let options = self.folder_options(picker, cx);
        Some(
            canvas(
                move |trigger, window, cx| {
                    let surface = options
                        .popover_style(cx)
                        .p_3()
                        .role(gpui_kit::Role::Dialog)
                        .tab_group()
                        .key_context("PopoverContent")
                        .on_action({
                            let owner = owner.clone();
                            move |_: &Cancel, window, cx| {
                                _ = owner.update(cx, |view, cx| {
                                    view.dismiss_video_panel(window, cx);
                                });
                            }
                        })
                        .on_mouse_down_out(move |event, window, cx| {
                            if !trigger.contains(&event.position) {
                                _ = owner.update(cx, |view, cx| {
                                    view.dismiss_video_panel(window, cx);
                                });
                            }
                        });
                    let mut popup = Positioner::side(trigger)
                        .placement(Placement::Bottom)
                        .margin(px(8.))
                        .occlude()
                        .child(div().py(FOLDER_MENU_GAP).child(surface))
                        .into_any_element();
                    popup.layout_as_root(AvailableSpace::min_size(), window, cx);
                    window.defer_draw(popup, point(px(0.), px(0.)), POPUP_PRIORITY, None);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    fn folder_options(&self, picker: &FolderPicker, cx: &Context<Self>) -> Stateful<Div> {
        let busy = self.video_busy();
        let searchable =
            matches!(&picker.selection, Load::Ready(selection) if selection.searchable());
        let query = searchable
            .then(|| picker.query.read(cx).value())
            .unwrap_or_default();
        let (rows, changes, ready) = match &picker.selection {
            Load::Loading => (self.video_caption("正在加载收藏夹…"), 0, false),
            Load::Failed(error) => (self.video_caption(&error.to_string()), 0, false),
            Load::Ready(selection) => (
                self.folder_rows(selection, &query, cx),
                selection.changed_count(),
                true,
            ),
        };
        div()
            .id("video-folder-picker")
            .track_focus(self.tools.panel_focus.get_or_init(|| cx.focus_handle()))
            .w(px(180.))
            .flex()
            .flex_col()
            .gap_2()
            .children(searchable.then(|| {
                Input::new(&picker.query)
                    .small()
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .prefix(video_icon("search", 14.))
            }))
            .child(ui::nested_vertical_scroll(
                div()
                    .id("video-folder-list")
                    .max_h(px(238.))
                    .when(searchable, |list| {
                        list.border_t_1().border_color(rgb(self.palette.border))
                    })
                    .child(rows),
            ))
            .children(picker.error.as_ref().map(|error| {
                self.video_caption(error)
                    .text_color(rgb(self.palette.danger.ink))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(self.palette.border))
                    .map(|footer| match &picker.editor {
                        Some(editor) => footer
                            .child(
                                Input::new(&editor.title)
                                    .small()
                                    .flex_1()
                                    .min_w_0()
                                    .disabled(busy),
                            )
                            .child(
                                self.tool_button(
                                    "new-folder-privacy",
                                    "folder",
                                    if editor.public {
                                        "公开 · 点击设为私密"
                                    } else {
                                        "私密 · 点击设为公开"
                                    },
                                    !editor.public,
                                )
                                .icon(if editor.public {
                                    IconName::LockOpen
                                } else {
                                    IconName::Lock
                                })
                                .disabled(busy)
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        if let Some(Panel::Folders(picker)) = &mut view.tools.panel
                                            && let Some(editor) = &mut picker.editor
                                        {
                                            editor.public = !editor.public;
                                            cx.notify();
                                        }
                                    },
                                )),
                            )
                            .child(
                                self.tool_button(
                                    "create-video-folder",
                                    "check",
                                    "创建并勾选",
                                    true,
                                )
                                .disabled(busy || editor.title.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(
                                    |view, _, window, cx| view.create_video_folder(window, cx),
                                )),
                            ),
                        None => footer
                            .child(
                                Button::new("new-video-folder")
                                    .ghost()
                                    .small()
                                    .label("新建")
                                    .icon(IconName::Plus)
                                    .disabled(!ready || busy)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.edit_video_folder(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("apply-video-folders")
                                    .when(changes == 0, |button| button.ghost())
                                    .when(changes > 0, |button| button.primary())
                                    .small()
                                    .label(if changes == 0 {
                                        "保存".into()
                                    } else {
                                        format!("保存 {changes}")
                                    })
                                    .child(div().text_xs().opacity(0.65).child("↵"))
                                    .disabled(changes == 0 || busy)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.apply_video_folders(false, window, cx)
                                    })),
                            ),
                    }),
            )
            .on_key_down(
                cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.is_held
                        || event.keystroke.modifiers.modified()
                        || event.keystroke.key != "enter"
                    {
                        return;
                    }
                    if let Some(Panel::Folders(picker)) = &view.tools.panel
                        && picker.editor.is_none()
                        && !picker.query.read(cx).focus_handle(cx).is_focused(window)
                    {
                        view.apply_video_folders(false, window, cx);
                    }
                }),
            )
    }

    fn folder_rows(&self, selection: &FolderSelection, query: &str, cx: &Context<Self>) -> Div {
        let mut folders = selection.matching(query).peekable();
        if folders.peek().is_none() {
            return self
                .video_caption(if selection.folders.is_empty() {
                    "暂无收藏夹"
                } else {
                    "没有匹配的收藏夹"
                })
                .py_2();
        }
        let hover = self.palette.hover;
        div().flex().flex_col().children(folders.map(|folder| {
            let id = folder.id;
            Checkbox::new(("video-folder", id.get() as usize))
                .accessibility_label(folder.title.clone())
                .checked(selection.selected.contains(&id))
                .disabled(self.video_busy() || folder.is_full() && !folder.contains_video)
                .h(px(34.))
                .px_1()
                .w_full()
                .min_w_0()
                .items_center()
                .hover(move |row| row.bg(rgb(hover)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(folder.title.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .flex_none()
                                .when(!folder.public, |row| {
                                    row.text_color(rgb(self.palette.muted))
                                        .child(Icon::new(IconName::Lock).size(px(12.)))
                                })
                                .child(self.video_caption(&format!(
                                    "{} · {}",
                                    if folder.public { "公开" } else { "私密" },
                                    if folder.is_full() {
                                        "已满".into()
                                    } else {
                                        ui::reaction_count(folder.media_count)
                                    },
                                ))),
                        ),
                )
                .on_change(cx.listener(move |view, checked: &bool, _, cx| {
                    if !view.video_busy()
                        && let Some(Panel::Folders(picker)) = &mut view.tools.panel
                        && let Load::Ready(selection) = &mut picker.selection
                    {
                        if *checked {
                            selection.selected.insert(id);
                        } else {
                            selection.selected.remove(&id);
                        }
                        cx.notify();
                    }
                }))
        }))
    }

    fn edit_video_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Folders(picker)) = &mut self.tools.panel else {
            return;
        };
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("新建收藏夹名称…"));
        let events = cx.subscribe_in(&title, window, |view, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => view.create_video_folder(window, cx),
            _ => {}
        });
        picker.editor = Some(FolderEditor {
            title: title.clone(),
            _events: events,
            public: true,
        });
        picker.error = None;
        title.update(cx, |title, cx| title.focus(window, cx));
        cx.notify();
    }

    fn create_video_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.video_busy() {
            return;
        }
        let Some(Panel::Folders(picker)) = &mut self.tools.panel else {
            return;
        };
        let (Load::Ready(selection), Some(editor)) = (&picker.selection, &picker.editor) else {
            return;
        };
        let title = editor.title.read(cx).value().trim().to_owned();
        if title.is_empty() || title.chars().count() > 20 {
            picker.error = Some("名称须为 1–20 个字符。".into());
            cx.notify();
            return;
        }
        let identity = match VideoIdentity::required(&self.api) {
            Ok(identity) if identity.mid() == selection.mid => identity,
            _ => return self.show_video_error("主账号已切换，请重新选择。", cx),
        };
        picker.error = None;
        let draft = FolderDraft {
            title,
            public: editor.public,
            intro: String::new(),
            cover: None,
        };
        let api = self.api.clone();
        let revision = self.tools.panel_revision;
        let account = AccountChanges::revision(cx, app_core::accounts::Purpose::Main);
        self.tools.folder_create_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.favorites()
                        .save_favorite_folder(&identity.account(), None, draft)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.tools.folder_create_request = None;
                if account == AccountChanges::revision(cx, app_core::accounts::Purpose::Main) {
                    if view.tools.panel_revision == revision
                        && let Some(Panel::Folders(picker)) = &mut view.tools.panel
                        && let Load::Ready(selection) = &mut picker.selection
                    {
                        match result {
                            Ok(folder) => {
                                selection.selected.insert(folder.id);
                                selection.folders.insert(0, folder);
                                picker.editor = None;
                                picker.query.update(cx, |query, cx| {
                                    query.set_value("", window, cx);
                                    if selection.searchable() {
                                        query.focus(window, cx);
                                    }
                                });
                                if !selection.searchable() {
                                    window.focus(
                                        view.tools.panel_focus.get_or_init(|| cx.focus_handle()),
                                        cx,
                                    );
                                }
                            }
                            Err(error) => picker.error = Some(error.to_string()),
                        }
                    } else {
                        match result {
                            Ok(folder) => {
                                window.push_notification(format!("已新建 {}", folder.title), cx)
                            }
                            Err(error) => view.tools.error = Some(error.to_string()),
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn apply_video_folders(
        &mut self,
        from_filter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_busy() {
            return;
        }
        let Some(Panel::Folders(picker)) = &mut self.tools.panel else {
            return;
        };
        let Load::Ready(selection) = &mut picker.selection else {
            return;
        };
        if picker.editor.is_some() {
            return;
        }
        if from_filter && selection.changed_count() == 0 {
            let query = picker.query.read(cx).value();
            if !query.trim().is_empty() {
                let only_match = {
                    let mut matches = selection.matching(&query);
                    match (matches.next(), matches.next()) {
                        (Some(folder), None) if !folder.is_full() => Some(folder.id),
                        _ => None,
                    }
                };
                if let Some(id) = only_match {
                    selection.selected.insert(id);
                }
            }
        }
        let mut add = Vec::new();
        let mut remove = Vec::new();
        let mut added = Vec::new();
        let mut removed = Vec::new();
        for folder in &selection.folders {
            match (
                folder.contains_video,
                selection.selected.contains(&folder.id),
            ) {
                (false, true) if !folder.is_full() => {
                    add.push(folder.id);
                    added.push(folder.title.as_str());
                }
                (true, false) => {
                    remove.push(folder.id);
                    removed.push(folder.title.as_str());
                }
                _ => (),
            }
        }
        if add.is_empty() && remove.is_empty() {
            return;
        }
        let summary = match (added.is_empty(), removed.is_empty()) {
            (false, true) => format!("已收藏到 {}", added.join("、")),
            (true, false) => format!("已从 {} 取消收藏", removed.join("、")),
            _ => format!(
                "已收藏到 {}，已从 {} 取消收藏",
                added.join("、"),
                removed.join("、")
            ),
        };
        let change = Change::Folders {
            mid: selection.mid,
            add,
            remove,
            favorited: !selection.selected.is_empty(),
            summary,
        };
        self.run_video_change(change, window, cx);
    }

    pub(super) fn video_share_button(&self, video: &VideoDetail, cx: &Context<Self>) -> Popover {
        let site = ActionSite::Video;
        let share = match self.video_panel_at(site) {
            Some(Panel::Share(share)) => Some(share),
            _ => None,
        };
        let focus = &self.action_buttons(site, cx).share;
        let trigger = self
            .tool_button("share-video", "share-ios", "分享", share.is_some())
            .track_focus(focus)
            .aria_expanded(share.is_some());
        Popover::new("video-share")
            .anchor(Anchor::TopRight)
            .offset(SHARE_MENU_GAP)
            .open(share.is_some())
            .trigger(trigger)
            .on_open_change(cx.listener(move |view, open: &bool, window, cx| {
                if *open {
                    let origin = PanelOrigin::new(site, &view.action_buttons(site, cx).share);
                    view.open_video_share(origin, cx);
                } else if matches!(view.video_panel_at(site), Some(Panel::Share(_))) {
                    view.dismiss_video_panel(window, cx);
                }
            }))
            .children(share.map(|share| self.video_share(share, video, cx)))
    }

    pub(in crate::detail) fn open_video_share(
        &mut self,
        origin: PanelOrigin,
        cx: &mut Context<Self>,
    ) {
        let part = self
            .video()
            .and_then(|video| self.selected_part().filter(|_| video.parts().len() > 1));
        if let Some(link) = self.share_link(part, None) {
            self.tools.close_panel();
            self.tools.panel = Some(Panel::Share(Share::new(link)));
            self.tools.panel_origin = Some(origin);
            cx.notify();
        }
    }

    fn select_share(
        &mut self,
        part: Option<NonZeroU32>,
        position: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        if let Some(link) = self.share_link(part, position)
            && let Some(Panel::Share(share)) = &mut self.tools.panel
        {
            let show_code = share.code.is_some();
            *share = Share::new(link);
            if show_code {
                share.toggle_code();
            }
            cx.notify();
        }
    }

    fn video_share(&self, share: &Share, video: &VideoDetail, cx: &Context<Self>) -> Div {
        let parts = video.parts();
        let selected = share.link.part;
        let position = share
            .link
            .start
            .or_else(|| self.share_position())
            .filter(|_| parts.len() <= 1 || selected.is_some() && selected == self.selected_part());
        let current = share.link.start;
        let address = share.link.to_url().to_string();
        let message = self.season_share_card().or_else(|| {
            Some(ShareCard {
                title: video.title.clone(),
                description: video.description.clone(),
                cover: video.cover.clone(),
                url: address.clone(),
                source: ShareSource::Video(video.aid()?),
            })
        });
        let copy = address.clone();
        let external = address.clone();
        let scroll = self.scroll.clone();
        let layout = self.tools.action_layout.clone();
        let reveal_below = share.reveal_below.clone();
        let row = |id, label: &str, icon| {
            Button::new(id)
                .ghost()
                .label(label.to_owned())
                .icon(icon)
                .w_full()
                .justify_start()
        };
        let options = std::iter::once((None, "整个视频".to_owned()))
            .chain(parts.iter().map(|part| {
                let title = if part.title.is_empty() {
                    format!("P{}", part.number)
                } else {
                    format!("P{} · {}", part.number, part.title)
                };
                (Some(part.number), title)
            }))
            .enumerate()
            .map(|(index, (part, title))| {
                self.video_button(("share-part", index), &title, part == selected)
                    .on_click(cx.listener(move |view, _, _, cx| view.select_share(part, None, cx)))
            });
        div()
            .w(px(188.))
            .max_w_full()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                row("copy-link", "复制链接", IconName::Link2).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.copy_video_text(copy.clone(), window, cx);
                        view.dismiss_video_panel(window, cx);
                    },
                )),
            )
            .child(
                row("external-video", "在浏览器打开", IconName::ExternalLink).on_click(
                    cx.listener(move |view, _, window, cx| {
                        view.dismiss_video_panel(window, cx);
                        cx.open_url(&external);
                    }),
                ),
            )
            .children(message.map(|card| {
                row("share-message", "分享至站内私信", IconName::Send).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.dismiss_video_panel(window, cx);
                        window.dispatch_action(Box::new(ShareMessage(card.clone())), cx);
                    },
                ))
            }))
            .children(position.map(|time| {
                let label = format!("包含当前时间 {}", timestamp(time.as_secs_f64()));
                row("share-position", &label, IconName::Clock)
                    .toggled(current.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.select_share(selected, current.is_none().then_some(time), cx);
                    }))
            }))
            .when(parts.len() > 1, |panel| {
                panel.child(ui::nested_vertical_scroll(
                    div()
                        .id("share-parts")
                        .max_h(px(112.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(options),
                ))
            })
            .child(div().border_t_1().border_color(rgb(self.palette.border)))
            .child(
                row("share-qr-code", "二维码分享", IconName::QrCode)
                    .aria_expanded(share.code.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(Panel::Share(share)) = &mut view.tools.panel {
                            share.toggle_code();
                            cx.notify();
                        }
                    })),
            )
            .children(share.code.clone().map(|code| {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(img(code).size(px(114.)).rounded_sm())
                    .child(self.video_caption("手机扫码观看"))
            }))
            .child(
                canvas(
                    move |bounds, window, _| {
                        let Some(layout) = layout.get() else {
                            return;
                        };
                        if !reveal_below.replace(false) {
                            return;
                        }
                        let viewport = scroll.bounds();
                        let offset = scroll.offset();
                        let buttons_bottom = layout.buttons_bottom + offset.y;
                        let menu_height =
                            bounds.size.height + window.rem_size() * 1.5 + SHARE_MENU_GAP + px(8.);
                        let adjustment = (buttons_bottom + menu_height - viewport.bottom())
                            .min(offset.y + scroll.max_offset().y)
                            .min(buttons_bottom - viewport.top() - px(36.));
                        if adjustment > px(0.) {
                            let scroll = scroll.clone();
                            window.on_next_frame(move |window, _| {
                                let mut offset = scroll.offset();
                                offset.y -= adjustment;
                                scroll.set_offset(offset);
                                window.refresh();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
    }

    fn open_video_notes(
        &mut self,
        page: NonZeroU32,
        origin: Option<PanelOrigin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(video) = self.video() else { return };
        let Some(target) = video.target() else { return };
        let owner = video.owner_id;
        self.show_video_panel(
            Panel::Notes(Notes {
                page,
                data: Load::Loading,
            }),
            origin,
            window,
            cx,
        );
        self.request_panel(
            cx,
            move |api| {
                let identity = VideoIdentity::selected(&api)?;
                let account = identity.as_ref().map(VideoIdentity::account);
                api.video_insights()
                    .video_notes(&target, owner, page, account.as_ref())
            },
            move |panel, data| *panel = Panel::Notes(Notes { page, data }),
        );
    }

    fn video_notes(&self, notes: &Notes, cx: &Context<Self>) -> Div {
        let hover = self.palette.hover;
        let editor = self
            .video()
            .filter(|_| self.tools.actions.signed_in())
            .and_then(VideoDetail::note_editor_url);
        self.panel_load(&notes.data, "正在加载笔记…", |data| {
            let rows = data.notes.iter().enumerate().map(|(index, note)| {
                let id = note.id;
                let title = if note.summary.is_empty() {
                    "打开笔记".into()
                } else {
                    note.summary.clone()
                };
                let byline = [note.author.as_str(), note.published_at.as_str()]
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                div()
                    .id(("video-note", index))
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .rounded_md()
                    .p_2()
                    .border_1()
                    .border_color(rgb(self.palette.border))
                    .hover(move |row| row.bg(rgb(hover)))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .children((!byline.is_empty()).then(|| self.video_caption(&byline)))
                    .on_click(move |_, window, cx| {
                        let url = ArticleSource::Read(id).url();
                        window.dispatch_action(Box::new(OpenContentLink(url)), cx);
                    })
            });
            div()
                .flex()
                .flex_col()
                .gap_2()
                .when(data.notes.is_empty(), |list| {
                    list.child(self.video_caption("暂无笔记"))
                })
                .children(rows)
                .child(
                    button_row().children(page_choices(notes.page, data.has_more).map(
                        |(label, page)| {
                            self.video_button(label, label, false).on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.open_video_notes(page, None, window, cx)
                                },
                            ))
                        },
                    )),
                )
        })
        .children(editor.map(|url| {
            self.video_button("start-video-note", "开始记笔记", true)
                .on_click(move |_, _, cx| cx.open_url(url.as_str()))
        }))
    }

    fn open_ai_summary(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let Ok(start) = video.start else {
            return self.show_video_error("此分 P 暂无可用于 AI 总结的视频信息。", cx);
        };
        let (bvid, owner) = (video.detail.bvid.clone(), video.detail.owner_id);
        self.show_video_panel(Panel::Summary(Load::Loading), Some(origin), window, cx);
        self.request_panel(
            cx,
            move |api| {
                let identity = VideoIdentity::selected(&api)?;
                let account = identity.as_ref().map(VideoIdentity::account);
                api.video_insights().video_ai_summary(
                    &bvid,
                    start.cid,
                    owner,
                    account.as_ref().map(|account| account.cookie),
                )
            },
            |panel, data| *panel = Panel::Summary(data),
        );
    }

    fn video_summary(&self, summary: &AiSummary, cx: &Context<Self>) -> Div {
        if summary.summary.is_empty() && summary.sections.is_empty() {
            return self.video_caption("此分 P 暂无 AI 总结。");
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children((!summary.summary.is_empty()).then(|| self.video_caption(&summary.summary)))
            .children(summary.sections.iter().enumerate().map(|(index, section)| {
                let row = button_row()
                    .children(
                        section
                            .seconds
                            .map(|seconds| self.summary_time(("ai-section", index), seconds, cx)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(section.title.clone()),
                    );
                div()
                    .id(("ai-outline", index))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(row)
                    .children(section.points.iter().enumerate().map(|(point, details)| {
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(self.summary_time(("ai-point", point), details.seconds, cx))
                            .child(self.video_caption(&details.text).min_w_0())
                    }))
            }))
    }

    fn summary_time(
        &self,
        id: (&'static str, usize),
        seconds: u64,
        cx: &Context<Self>,
    ) -> gpui_kit::component::button::Button {
        self.video_button(id, &timestamp(seconds as f64), false)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.seek_to_timestamp(seconds, window, cx);
            }))
    }
}

fn near_playback_end(status: &Status, progress: &Progress) -> bool {
    let duration = status.duration;
    if !duration.is_finite() || duration <= 0. {
        return false;
    }
    let position = match *progress {
        Progress::Following
            if status.confirmed_position.is_some()
                && matches!(
                    status.phase,
                    Phase::Playing | Phase::Paused | Phase::Buffering | Phase::Ended
                ) =>
        {
            status.position
        }
        Progress::Dragging(position) | Progress::Seeking { position, .. } => position,
        Progress::Following => return false,
    };
    position.is_finite()
        && (0. ..=duration).contains(&position)
        && duration - position <= FINISHED_RECOMMENDATIONS_WARMUP_SECONDS
}

fn page_choices(
    page: NonZeroU32,
    has_more: bool,
) -> impl Iterator<Item = (&'static str, NonZeroU32)> {
    [
        ("上一页", NonZeroU32::new(page.get() - 1)),
        ("下一页", has_more.then(|| page.checked_add(1)).flatten()),
    ]
    .into_iter()
    .filter_map(|(label, page)| Some((label, page?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendation_warmup_requires_known_remaining_time() {
        let mut status = Status {
            phase: Phase::Playing,
            position: 75.,
            duration: 100.,
            ..Status::default()
        };
        assert!(!near_playback_end(&status, &Progress::Following));
        status.confirmed_position = Some(Duration::from_secs(75));
        assert!(near_playback_end(&status, &Progress::Following));
        status.position = 74.99;
        assert!(!near_playback_end(&status, &Progress::Following));
        assert!(near_playback_end(&status, &Progress::Dragging(95.)));
        assert!(near_playback_end(
            &status,
            &Progress::Seeking {
                position: 100.,
                revision: 1,
            },
        ));
        assert!(!near_playback_end(&status, &Progress::Dragging(101.)));
        assert!(!near_playback_end(&status, &Progress::Dragging(f64::NAN)));
        status.duration = f64::INFINITY;
        assert!(!near_playback_end(&status, &Progress::Dragging(95.)));
    }

    #[test]
    fn coin_cards_distinguish_quota_from_fractional_balance() {
        let picker = CoinPicker {
            also_like: true,
            balance: Load::Ready(CoinBalance::new(1.9)),
        };
        assert_eq!(picker.choice(None, CoinAmount::One), CoinChoice::Waiting);
        assert_eq!(
            picker.choice(Some(0), CoinAmount::One),
            CoinChoice::Available
        );
        assert_eq!(
            picker.choice(Some(0), CoinAmount::Two),
            CoinChoice::Insufficient
        );
        assert_eq!(
            picker.choice(Some(1), CoinAmount::Two),
            CoinChoice::Limit { remaining: 1 }
        );
        assert_eq!(
            picker.choice(Some(2), CoinAmount::One),
            CoinChoice::Limit { remaining: 0 }
        );
    }

    #[test]
    fn an_unavailable_balance_does_not_override_the_video_quota() {
        let picker = CoinPicker {
            also_like: false,
            balance: Load::Ready(None),
        };
        assert_eq!(
            picker.choice(Some(0), CoinAmount::Two),
            CoinChoice::Available
        );
        assert_eq!(
            picker.choice(Some(1), CoinAmount::Two),
            CoinChoice::Limit { remaining: 1 }
        );
    }
}
