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
    favorites::Folder,
    links::{VideoId, VideoLink},
    messages::{ShareCard, ShareSource},
    video::{AiSummary, CoinAmount, NotePage},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, FocusHandle, FontWeight, ObjectFit, Pixels, RenderImage,
    Stateful, Window,
    assets::IconName,
    canvas,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
    },
    div, img,
    prelude::*,
    px, rgb,
};
use qrcode::QrCode;

use crate::{
    LocalHistory, ShareMessage,
    article_view::OpenArticleLink,
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, Load},
};

use super::{
    ActionSite, Change, DetailView, OpenRelated, Playback, VideoIdentity, button_row, fade_in,
};
use crate::detail::timestamp;

pub(super) enum Panel {
    Details,
    Report,
    Coins,
    Folders(Load<FolderSelection>),
    Share(Share),
    Notes(Notes),
    Summary(Load<AiSummary>),
}

pub(super) struct Share {
    link: VideoLink,
    code: Option<Arc<RenderImage>>,
    reveal_below: Rc<Cell<bool>>,
}

const SHARE_MENU_GAP: Pixels = px(6.);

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

pub(super) struct FolderSelection {
    mid: NonZeroU64,
    folders: Vec<Folder>,
    selected: BTreeSet<NonZeroU64>,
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
        self.tools.panel = Some(panel);
        self.tools.panel_origin = Some(origin);
        self.tools.notice = None;
        let focus = self.tools.panel_close.get_or_init(|| cx.focus_handle());
        window.focus(focus, cx);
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
            .child(
                buttons
                    .relative()
                    .children(self.reaction_confirmation(site, cx)),
            )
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
            Panel::Details => ("视频详情", self.video_details(video, cx)),
            Panel::Report => ("举报视频", self.video_report(video, cx)),
            Panel::Coins => ("投币", self.coin_options(cx)),
            Panel::Folders(data) => (
                "选择收藏夹",
                self.panel_load(data, "正在加载收藏夹…", |selection| {
                    self.folder_options(selection, cx)
                }),
            ),
            Panel::Share(_) => return None,
            Panel::Notes(notes) => ("视频笔记", self.video_notes(notes, cx)),
            Panel::Summary(summary) if self.video_prefs.ai_summary => (
                "AI 总结",
                self.panel_load(summary, "正在获取 AI 总结…", |summary| {
                    self.video_summary(summary, cx)
                }),
            ),
            Panel::Summary(_) => return None,
        };
        let panel = self
            .panel_box()
            .child(
                button_row()
                    .child(div().font_weight(FontWeight::BOLD).child(title))
                    .child(
                        self.video_button("close-video-panel", "关闭", false)
                            .ml_auto()
                            .track_focus(self.tools.panel_close.get_or_init(|| cx.focus_handle()))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dismiss_video_panel(window, cx);
                            })),
                    ),
            )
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
                            |view, _, cx| view.save_video_cover(cx),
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
                        if result.is_ok() {
                            view.dismiss_video_panel(window, cx);
                        }
                        view.tools.notice = Some(result.map(|()| "已在本地屏蔽该 UP 主。".into()));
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
                cx.notify();
            });
        }));
    }

    pub(in crate::detail) fn related_videos(&self, cx: &Context<Self>) -> Option<Div> {
        let data = self.tools.related.as_ref()?;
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
                .child(match data {
                    Load::Loading => self.video_caption("加载中"),
                    Load::Ready(cards) => self.related_video_cards(cards, cx),
                    Load::Failed(error) => {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                self.video_caption(&error.to_string())
                                    .text_color(rgb(self.palette.danger.ink)),
                            )
                            .child(ui::button("retry-related", "重试", false).on_click(
                                cx.listener(|view, _, _, cx| view.load_related_videos(cx)),
                            ))
                    }
                }),
        )
    }

    pub(in crate::detail) fn playback_finished(&self, size: [f32; 2], cx: &Context<Self>) -> Div {
        let [width, height] = size;
        let count = ((width - 40.) / 180.).floor().clamp(1., 3.) as usize;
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
                                            .child(ui::cover(
                                                card.cover.as_ref(),
                                                ObjectFit::Cover,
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
            cx.notify();
        }
    }

    fn related_video_cards(&self, cards: &[VideoCard], cx: &Context<Self>) -> Div {
        if cards.is_empty() {
            return self.video_caption("暂无相关推荐");
        }
        let hover = self.palette.hover;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(cards.iter().map(|card| {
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
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .hover(move |row| row.bg(rgb(hover)))
                    .child(
                        div()
                            .w(px(96.))
                            .h(px(54.))
                            .flex_none()
                            .rounded_md()
                            .overflow_hidden()
                            .child(ui::cover(card.cover.as_ref(), ObjectFit::Cover)),
                    )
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

    fn coin_options(&self, cx: &Context<Self>) -> Div {
        let submitted = self.relation().map_or(0, |relation| relation.coins);
        button_row()
            .child(self.video_caption(&format!("已投 {submitted} 枚")))
            .children(
                [(CoinAmount::One, "投 1 枚"), (CoinAmount::Two, "投 2 枚")]
                    .into_iter()
                    .take(usize::from(2_u8.saturating_sub(submitted)))
                    .map(|(amount, label)| {
                        self.video_button(label, label, true).on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.run_video_change(Change::Coin(amount), window, cx)
                            },
                        ))
                    }),
            )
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
        self.show_video_panel(Panel::Folders(Load::Loading), Some(origin), window, cx);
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
            |panel, data| *panel = Panel::Folders(data),
        );
    }

    fn folder_options(&self, selection: &FolderSelection, cx: &Context<Self>) -> Div {
        if selection.folders.is_empty() {
            return self.video_caption("暂无收藏夹");
        }
        let options = selection.folders.iter().enumerate().map(|(index, folder)| {
            let id = folder.id;
            let selected = selection.selected.contains(&id);
            let full = folder.is_full();
            let locked = full && !folder.contains_video;
            let label = format!(
                "{}{} · {}/{}{}",
                if selected { "✓ " } else { "" },
                folder.title,
                folder.media_count,
                folder.capacity(),
                if full { "（已满）" } else { "" },
            );
            let button = self.video_button(("video-folder", index), &label, selected);
            if locked {
                return button.opacity(0.45).tab_stop(false).cursor_default();
            }
            button.on_click(cx.listener(move |view, _, _, cx| {
                if !view.video_busy()
                    && let Some(Panel::Folders(Load::Ready(selection))) = &mut view.tools.panel
                {
                    if !selection.selected.remove(&id) {
                        selection.selected.insert(id);
                    }
                    cx.notify();
                }
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(ui::nested_vertical_scroll(
                div()
                    .id("video-folder-list")
                    .max_h(px(180.))
                    .child(button_row().children(options)),
            ))
            .child(
                button_row().child(
                    self.video_button("apply-video-folders", "保存收藏", true)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.apply_video_folders(window, cx)),
                        ),
                ),
            )
    }

    fn apply_video_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Panel::Folders(Load::Ready(selection))) = &self.tools.panel else {
            return;
        };
        let mut add = Vec::new();
        let mut remove = Vec::new();
        for folder in &selection.folders {
            match (
                folder.contains_video,
                selection.selected.contains(&folder.id),
            ) {
                (false, true) if !folder.is_full() => add.push(folder.id),
                (true, false) => remove.push(folder.id),
                _ => (),
            }
        }
        if add.is_empty() && remove.is_empty() {
            self.dismiss_video_panel(window, cx);
            return;
        }
        self.run_video_change(
            Change::Folders {
                mid: selection.mid,
                add,
                remove,
                favorited: !selection.selected.is_empty(),
            },
            window,
            cx,
        );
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
                    let part = view
                        .video()
                        .and_then(|video| view.selected_part().filter(|_| video.parts().len() > 1));
                    if let Some(link) = view.share_link(part, None) {
                        view.tools.close_panel();
                        let origin = PanelOrigin::new(site, &view.action_buttons(site, cx).share);
                        view.tools.panel = Some(Panel::Share(Share::new(link)));
                        view.tools.panel_origin = Some(origin);
                        cx.notify();
                    }
                } else if matches!(view.video_panel_at(site), Some(Panel::Share(_))) {
                    view.dismiss_video_panel(window, cx);
                }
            }))
            .children(share.map(|share| self.video_share(share, video, cx)))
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
            .children(video.aid().map(|aid| {
                row("share-message", "分享至站内私信", IconName::Send).on_click(cx.listener(
                    move |view, _, window, cx| {
                        if let Some(video) = view.video() {
                            let card = ShareCard {
                                title: video.title.clone(),
                                description: video.description.clone(),
                                cover: video.cover.clone(),
                                url: address.clone(),
                                source: ShareSource::Video(aid),
                            };
                            view.dismiss_video_panel(window, cx);
                            window.dispatch_action(Box::new(ShareMessage(card)), cx);
                        }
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
                        window.dispatch_action(Box::new(OpenArticleLink(url)), cx);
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
                if matches!(&view.playback, Playback::Active { status, .. } if status.duration > 0.)
                {
                    view.seek_to(seconds as f64);
                } else if let Some(link) =
                    view.share_link(view.selected_part(), Some(Duration::from_secs(seconds)))
                {
                    view.open_episode(link, window, cx);
                }
                view.scroll.set_offset(Default::default());
                cx.notify();
            }))
    }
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
