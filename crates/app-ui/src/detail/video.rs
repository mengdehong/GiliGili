use gpui_kit::component::button::Button;
mod actions;
mod panels;

use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::{
    VideoDetail,
    links::{SpaceLink, VideoId, VideoLink},
    video::{Tag, VideoTarget},
};
use chrono::{DateTime, Local};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, Entity, FontWeight, Task, div, prelude::*, px, rgb,
};

use crate::{
    OpenSpace,
    comments::CommentsView,
    ui::{self, Load},
};

use super::{DetailView, OpenRelated, Playback, SearchText};
pub(crate) use actions::VideoIdentity;
use actions::{ActionState, Change};
use panels::Panel;

#[derive(Default)]
pub(super) struct VideoTools {
    expanded: bool,
    tags: Option<Load<Vec<Tag>>>,
    tags_request: Option<Task<()>>,
    panel: Option<Panel>,
    panel_request: Option<Task<()>>,
    panel_revision: u64,
    cover_request: Option<Task<()>>,
    notice: Option<Result<String, String>>,
    related: Option<Load<Vec<crate::VideoCard>>>,
    related_request: Option<Task<()>>,
    actions: ActionState,
}

impl VideoTools {
    pub(super) fn panel_open(&self) -> bool {
        self.panel.is_some()
    }

    pub(super) fn close_panel(&mut self) {
        self.panel_revision = self.panel_revision.wrapping_add(1);
        self.panel_request = None;
        self.panel = None;
    }
}

impl DetailView {
    fn video(&self) -> Option<&VideoDetail> {
        match &self.detail {
            Load::Ready(video) if self.cached.is_none() => Some(&video.detail),
            _ => None,
        }
    }

    fn video_target(&self) -> Option<VideoTarget> {
        if self
            .season
            .as_ref()
            .is_some_and(|season| season.is_course())
        {
            return None;
        }
        self.video()?.target()
    }

    pub(super) fn video_header(&self, cx: &Context<Self>) -> Div {
        let title = match (
            &self.detail,
            &self.card,
            self.source.video_link().map(|link| &link.id),
        ) {
            (Load::Ready(video), _, _) => video.detail.title.clone(),
            (_, Some(card), _) => card.title.clone(),
            (_, None, Some(VideoId::Bv(bvid))) => bvid.to_string(),
            (_, None, Some(VideoId::Av(aid))) => format!("av{aid}"),
            (_, None, None) => return div(),
        };
        let header = div().flex().flex_col().gap_2().child(
            div()
                .text_size(px(20.))
                .line_height(px(30.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        );
        let Some(video) = self.video() else {
            return header.children(
                self.card
                    .as_ref()
                    .map(|card| self.video_caption(&card.owner)),
            );
        };

        header.child(self.video_byline(video, cx))
    }

    pub(super) fn video_actions(
        &self,
        comments: Option<&Entity<CommentsView>>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let video = self.video()?;
        let tools = button_row()
            .children(self.reaction_buttons(cx))
            .children(self.download_button(cx))
            .child(
                self.video_button(
                    "share-video",
                    "分享",
                    matches!(self.tools.panel, Some(Panel::Share(_))),
                )
                .on_click(cx.listener(|view, _, _, cx| view.toggle_share(cx))),
            )
            .children(comments.cloned().map(|comments| {
                let label =
                    count_label("评论", video.stats.as_ref().and_then(|stats| stats.replies));
                self.video_button("jump-to-comments", &label, false)
                    .on_click(move |_, window, cx| {
                        comments.update(cx, |comments, cx| comments.scroll_to_top(window, cx));
                    })
            }))
            .child(
                self.video_button(
                    "video-more",
                    "更多",
                    matches!(self.tools.panel, Some(Panel::More)),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if matches!(view.tools.panel, Some(Panel::More)) {
                        view.tools.close_panel();
                    } else {
                        view.show_video_panel(Panel::More, cx);
                    }
                    cx.notify();
                })),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .children(video.warning.as_ref().map(|warning| {
                    self.video_caption(warning)
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(self.palette.accent))
                }))
                .child(tools)
                .children(self.video_feedback())
                .children(self.video_panel(cx))
                .when(self.tools.expanded, |header| {
                    header.child(self.expanded_video(video, cx))
                }),
        )
    }

    pub(super) fn video_feedback(&self) -> impl Iterator<Item = AnyElement> {
        self.reaction_animation()
            .into_iter()
            .chain(self.tools.notice.as_ref().map(|notice| {
                match notice {
                    Ok(notice) => self.video_caption(notice),
                    Err(error) => self
                        .video_caption(error)
                        .text_color(rgb(self.palette.accent)),
                }
                .into_any_element()
            }))
    }

    fn video_byline(&self, video: &VideoDetail, cx: &Context<Self>) -> Div {
        let published = video
            .published_at
            .and_then(|unix| i64::try_from(unix).ok())
            .and_then(|unix| DateTime::from_timestamp(unix, 0))
            .map(|date| {
                date.with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            });
        let part = self
            .interaction
            .active_title()
            .map(str::to_owned)
            .or_else(|| {
                self.selected_part()
                    .filter(|_| video.parts().len() > 1)
                    .map(|part| format!("第 {part} P"))
            });
        let owner = (!video.owner.is_empty()).then(|| {
            self.person(
                "up-owner",
                &format!("UP 主 · {}", video.owner),
                video.owner_id,
            )
        });
        let stats = video.stats.as_ref();
        button_row()
            .children(owner)
            .children(published.map(|date| self.video_caption(&date)))
            .children(
                stats
                    .and_then(|stats| stats.views)
                    .map(|n| self.video_caption(&format!("{n} 播放"))),
            )
            .children(
                stats
                    .and_then(|stats| stats.danmaku)
                    .map(|n| self.video_caption(&format!("{n} 弹幕"))),
            )
            .children(part.map(|part| self.video_caption(&part)))
            .child(
                self.video_button(
                    "expand-video",
                    if self.tools.expanded {
                        "收起详情"
                    } else {
                        "展开详情"
                    },
                    self.tools.expanded,
                )
                .ml_auto()
                .aria_expanded(self.tools.expanded)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.tools.expanded = !view.tools.expanded;
                    if view.tools.expanded && view.tools.tags.is_none() {
                        view.load_video_tags(cx);
                    }
                    cx.notify();
                })),
            )
    }

    fn expanded_video(&self, video: &VideoDetail, cx: &Context<Self>) -> Div {
        let mut ids = button_row();
        if let Some(aid) = video.aid() {
            ids = ids.child(self.copy_video_button("copy-av", &format!("av{aid}"), cx));
        }
        ids = ids.child(self.copy_video_button("copy-bv", video.bvid.as_str(), cx));
        let stats = video.stats.as_ref();
        let labels = [
            ("点赞", stats.and_then(|s| s.likes)),
            ("投币", stats.and_then(|s| s.coins)),
            ("收藏", stats.and_then(|s| s.favorites)),
            ("评论", stats.and_then(|s| s.replies)),
            ("分享", stats.and_then(|s| s.shares)),
        ];
        self.panel_box()
            .child(ids)
            .child(
                button_row().children(labels.into_iter().filter_map(|(label, value)| {
                    Some(self.video_caption(&format!("{label} {}", value?)))
                })),
            )
            .when(!video.staff.is_empty(), |panel| {
                panel
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("联合投稿与制作人员"),
                    )
                    .child(button_row().children(video.staff.iter().enumerate().map(
                        |(index, staff)| {
                            let label = if staff.role.is_empty() {
                                staff.name.clone()
                            } else {
                                format!("{} · {}", staff.role, staff.name)
                            };
                            self.person(("staff", index), &label, staff.mid)
                        },
                    )))
            })
            .child(div().font_weight(FontWeight::SEMIBOLD).child("视频简介"))
            .child(self.description(video.description.trim(), cx))
            .children(self.tools.tags.as_ref().map(|tags| {
                match tags {
                    Load::Loading => self.video_caption("正在读取标签…"),
                    Load::Failed(error) => button_row()
                        .child(self.video_caption(&error.to_string()))
                        .child(
                            self.video_button("retry-tags", "重试标签", false)
                                .on_click(cx.listener(|view, _, _, cx| view.load_video_tags(cx))),
                        ),
                    Load::Ready(tags) => button_row().children(tags.iter().map(|tag| {
                        let name = tag.name.clone();
                        self.video_button(("video-tag", tag.id.get() as usize), &name, false)
                            .on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(SearchText(name.clone()))),
                            )
                    })),
                }
            }))
    }

    fn load_video_tags(&mut self, cx: &mut Context<Self>) {
        let Some(bvid) = self.video().map(|video| video.bvid.clone()) else {
            return;
        };
        self.tools.tags = Some(Load::Loading);
        let api = self.api.clone();
        self.tools.tags_request = Some(cx.spawn(async move |view, cx| {
            let tags = cx
                .background_executor()
                .spawn(async move { api.video_actions().video_tags(&bvid) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.tags = Some(tags.into());
                view.tools.tags_request = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn person(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: &str,
        mid: Option<NonZeroU64>,
    ) -> Button {
        let person = self.video_button(id, label, false);
        match mid {
            Some(mid) => person.on_click(move |_, window, cx| {
                window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(mid))), cx);
            }),
            None => person.tab_stop(false).cursor_default(),
        }
    }

    fn copy_video_button(&self, id: &'static str, value: &str, cx: &Context<Self>) -> Button {
        let value = value.to_owned();
        self.video_button(id, &format!("复制 {value}"), false)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.copy_video_text(value.clone(), cx);
            }))
    }

    fn copy_video_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.tools.notice = Some(Ok("已复制".into()));
        cx.notify();
    }

    fn save_video_cover(&mut self, cx: &mut Context<Self>) {
        if self.tools.cover_request.is_some() {
            return;
        }
        let Some(video) = self.video() else { return };
        let Some(cover) = video.cover.clone() else {
            return;
        };
        let name = format!("{}-封面.png", video.bvid);
        let directory = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let api = self.api.clone();
        self.tools.cover_request = Some(cx.spawn(async move |view, cx| {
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
                            let image = image::load_from_memory(&bytes)
                                .map_err(|error| error.to_string())?;
                            let directory = path.parent().ok_or("找不到保存目录。")?;
                            let mut file = tempfile::NamedTempFile::new_in(directory)
                                .map_err(|error| error.to_string())?;
                            image
                                .write_to(file.as_file_mut(), image::ImageFormat::Png)
                                .map_err(|error| error.to_string())?;
                            file.persist(&path).map_err(|error| error.to_string())?;
                            Ok::<_, String>(format!("封面已保存到 {}", path.display()))
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err("无法打开保存封面对话框。".into())),
            };
            let _ = view.update(cx, |view, cx| {
                view.tools.cover_request = None;
                view.tools.notice =
                    result.map(|result| result.map_err(|error| format!("保存封面失败。{error}")));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn share_link(&self, part: Option<NonZeroU32>, start: Option<Duration>) -> Option<VideoLink> {
        Some(VideoLink {
            id: VideoId::Bv(self.video()?.bvid.clone()),
            part,
            start,
        })
    }

    fn share_position(&self) -> Option<Duration> {
        match &self.playback {
            Playback::Active { status, .. } if !self.video()?.interactive => {
                status.confirmed_position
            }
            _ => None,
        }
    }

    fn video_button(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: &str,
        selected: bool,
    ) -> Button {
        ui::button(id, label, selected)
    }

    fn video_caption(&self, text: &str) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.to_owned())
    }

    fn panel_box(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
    }
}

fn button_row() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn count_label(label: &str, count: Option<u64>) -> String {
    count.map_or_else(|| label.to_owned(), |count| format!("{label} {count}"))
}
