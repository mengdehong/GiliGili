use std::{sync::Arc, time::Duration};

use giligili::bilibili::danmaku::{Action, ActionResult, Danmaku, Mode, segment_index};
use gpui_kit::{
    ClipboardItem, Context, Div, Entity,
    base::input::InputState,
    component::{Disableable, Selectable, Sizable, button::Button, input::Input},
    div,
    prelude::*,
    px, rgb, uniform_list,
};

use super::{Fetch, Id, SEGMENT_SECONDS, overlay::advanced_text, settings::RuleEditor, user_hash};
use crate::{
    detail::{DetailView, Playback, Progress, timestamp},
    ui::Load,
};

const REPORT_REASONS: [(i32, &str); 13] = [
    (1, "违法违禁"),
    (2, "色情低俗"),
    (3, "赌博诈骗"),
    (4, "人身攻击"),
    (5, "侵犯隐私"),
    (6, "垃圾广告"),
    (7, "引战"),
    (8, "剧透"),
    (9, "恶意刷屏"),
    (10, "视频无关"),
    (12, "青少年不良信息"),
    (13, "违法信息外链"),
    (11, "其他"),
];

pub(super) enum Panel {
    Hidden,
    List(List),
    Compose,
    Settings(Option<RuleEditor>),
}

pub(super) struct List {
    page: u64,
    selected: Option<Id>,
    intent: Option<Intent>,
}

enum Intent {
    Report {
        reason: Option<i32>,
        detail: Entity<InputState>,
    },
    Recall,
}

pub(super) fn panel_button(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<gpui_kit::SharedString>,
) -> Button {
    Button::new(id).label(label).small().outline()
}

impl DetailView {
    pub(in crate::detail) fn danmaku_panel_open(&self) -> bool {
        !matches!(self.danmaku.panel, Panel::Hidden)
    }

    pub(in crate::detail) fn close_danmaku_panel(&mut self) {
        self.danmaku.panel = Panel::Hidden;
    }

    pub(in crate::detail) fn danmaku_controls(&self, cx: &Context<Self>) -> Div {
        let state = &self.danmaku;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                panel_button(
                    "danmaku-toggle",
                    if state.prefs.enabled {
                        "关闭弹幕"
                    } else {
                        "开启弹幕"
                    },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.toggle_danmaku(cx);
                })),
            )
            .when(self.cached.is_none(), |row| {
                row.child(
                    panel_button("danmaku-list", "弹幕列表")
                        .selected(matches!(state.panel, Panel::List(_)))
                        .on_click(cx.listener(|view, _, _, cx| {
                            if matches!(view.danmaku.panel, Panel::List(_)) {
                                view.danmaku.panel = Panel::Hidden;
                            } else if view.bind_danmaku().is_some() {
                                view.danmaku.refresh_account();
                                let page = view.danmaku_position().map_or(1, segment_index);
                                view.open_danmaku_list(page, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    panel_button("danmaku-compose", "发弹幕")
                        .selected(matches!(state.panel, Panel::Compose))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_danmaku_composer(window, cx)
                        })),
                )
            })
            .child(
                panel_button("danmaku-settings", "弹幕设置")
                    .selected(matches!(state.panel, Panel::Settings(_)))
                    .on_click(cx.listener(|view, _, _, cx| {
                        if view.bind_danmaku().is_some() {
                            view.danmaku.panel = match view.danmaku.panel {
                                Panel::Settings(_) => Panel::Hidden,
                                _ => Panel::Settings(None),
                            };
                        }
                        cx.notify();
                    })),
            )
    }

    pub(in crate::detail) fn danmaku_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let state = &self.danmaku;
        let panel = match &state.panel {
            Panel::Hidden => None,
            Panel::List(list) => Some(self.render_danmaku_list(list, cx)),
            Panel::Compose => state
                .composer
                .as_ref()
                .map(|composer| self.render_danmaku_composer(composer, cx)),
            Panel::Settings(editor) => Some(self.render_danmaku_settings(editor.as_ref(), cx)),
        };
        if panel.is_none() && state.notice.is_none() && state.prefs_error.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(rgb(self.palette.border))
                .bg(rgb(self.palette.surface))
                .children(panel)
                .children(
                    state
                        .notice
                        .as_ref()
                        .into_iter()
                        .chain(state.prefs_error.as_ref())
                        .map(|notice| {
                            div()
                                .text_sm()
                                .text_color(rgb(self.palette.muted))
                                .child(notice.clone())
                        }),
                ),
        )
    }

    pub(super) fn danmaku_position(&self) -> Option<Duration> {
        let Playback::Active {
            status,
            progress: Progress::Following,
            ..
        } = &self.playback
        else {
            return None;
        };
        status.confirmed_position
    }

    fn danmaku_page_count(&self) -> Option<u64> {
        if let Some(Load::Ready(index)) = &self.danmaku.index {
            return Some(index.segments.max(1));
        }
        if let Playback::Active { status, .. } = &self.playback
            && let Ok(duration) = Duration::try_from_secs_f64(status.duration)
            && !duration.is_zero()
        {
            return Some(segment_index(
                duration.saturating_sub(Duration::from_millis(1)),
            ));
        }
        None
    }

    fn open_danmaku_list(&mut self, page: u64, cx: &mut Context<Self>) {
        let page = self
            .danmaku_page_count()
            .map_or(page, |last| page.min(last));
        self.danmaku.panel = Panel::List(List {
            page,
            selected: None,
            intent: None,
        });
        self.danmaku.notice = None;
        self.fetch_danmaku_index(false, cx);
        self.fetch_danmaku_segment(page, false, cx);
        cx.notify();
    }

    fn render_danmaku_list(&self, list: &List, cx: &Context<Self>) -> Div {
        let state = &self.danmaku;
        let data = state.pages.get(&list.page);
        let (caption, refresh_disabled) = match data.map(|data| &data.fetch) {
            Some(Fetch::Loading { .. }) => ("正在加载弹幕…".into(), true),
            Some(Fetch::Ready) if data.is_some_and(|page| page.closed) => {
                ("此分 P 已关闭弹幕。".into(), false)
            }
            Some(Fetch::Failed(error)) => (format!("无法加载弹幕。{error}"), false),
            Some(Fetch::Ready) => (
                format!("{} 条弹幕", data.map_or(0, |data| data.rows.len())),
                false,
            ),
            _ => (String::new(), false),
        };
        let page = list.page;
        let start = (page - 1) * SEGMENT_SECONDS;
        let total = self.danmaku_page_count();
        let range = format!(
            "{} 起 · 第 {} 段{}",
            timestamp(start as f64),
            page,
            total.map_or(String::new(), |last| format!(" / {last}"))
        );
        let rows = data.map(|data| data.rows.clone()).unwrap_or_default();
        let selected = list.selected;
        let weak = cx.weak_entity();
        let palette = self.palette;
        let rows_panel = (!rows.is_empty()).then(|| {
            let rows = rows.clone();
            let count = rows.len();
            let list = uniform_list(("danmaku-rows", page), count, move |range, _, _| {
                rows[range]
                    .iter()
                    .map(|row| {
                        let id = row.id;
                        let weak = weak.clone();
                        div()
                            .id(("danmaku-row", id.get()))
                            .w_full()
                            .h(px(32.))
                            .px_2()
                            .gap_2()
                            .flex()
                            .items_center()
                            .text_sm()
                            .cursor_pointer()
                            .when(selected == Some(id), |row| row.bg(rgb(palette.hover)))
                            .hover(move |style| style.bg(rgb(palette.hover)))
                            .child(
                                div()
                                    .w(px(70.))
                                    .flex_none()
                                    .text_color(rgb(palette.muted))
                                    .child(timestamp(row.position.as_secs_f64())),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(row_text(row)))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(palette.muted))
                                    .child(mode_label(row.mode)),
                            )
                            .focusable()
                            .tab_stop(true)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    if let Panel::List(list) = &mut view.danmaku.panel {
                                        list.selected = Some(id);
                                        list.intent = None;
                                    }
                                    view.danmaku.notice = None;
                                    cx.notify();
                                });
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .h(px(32. * count.min(7) as f32))
            .w_full();
            div()
                .id("danmaku-list-scroll")
                .w_full()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(list)
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(range))
                    .child(
                        panel_button("danmaku-prev", "上一段")
                            .disabled(page == 1 || state.write.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.open_danmaku_list(page.saturating_sub(1).max(1), cx)
                            })),
                    )
                    .child(
                        panel_button("danmaku-next", "下一段")
                            .disabled(
                                total.is_none_or(|last| page >= last) || state.write.is_some(),
                            )
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.open_danmaku_list(page + 1, cx)
                            })),
                    )
                    .child(
                        panel_button("danmaku-refresh", "刷新列表")
                            .disabled(refresh_disabled || state.write.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.danmaku.refresh_account();
                                view.danmaku.notice = None;
                                view.fetch_danmaku_index(true, cx);
                                view.fetch_danmaku_segment(page, true, cx);
                            })),
                    ),
            )
            .when(!caption.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child(caption),
                )
            })
            .children(match &state.index {
                Some(Load::Failed(error)) => Some(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child(format!("无法读取弹幕分段。{error}")),
                ),
                _ => None,
            })
            .children(rows_panel)
            .children(
                list.selected
                    .and_then(|id| rows.iter().find(|row| row.id == id))
                    .map(|row| self.render_row_actions(row, list.intent.as_ref(), cx)),
            )
    }

    fn render_row_actions(
        &self,
        row: &Danmaku,
        intent: Option<&Intent>,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.danmaku;
        let id = row.id;
        let uid = state.uid();
        let own = uid.is_some_and(|uid| {
            u32::from_str_radix(&row.user_hash, 16).ok() == Some(user_hash(uid))
        });
        let liked = uid.is_some_and(|uid| state.liked.contains(&(uid, id)));
        let busy = state.write.is_some();
        let text = row_text(row);
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                panel_button("danmaku-copy", "复制").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
            )
            .child(
                panel_button("danmaku-like", if liked { "取消点赞" } else { "点赞" })
                    .selected(liked)
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.danmaku_row_action(id, Action::Like(!liked), cx)
                    })),
            )
            .when(row.likes > 0, |actions| {
                actions.child(div().text_sm().child(format!("{} 赞", row.likes)))
            })
            .child(
                panel_button("danmaku-report", "举报")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        if view.danmaku_writer(cx).is_some()
                            && let Panel::List(list) = &mut view.danmaku.panel
                        {
                            list.intent = Some(Intent::Report {
                                reason: None,
                                detail: cx.new(|cx| {
                                    InputState::new(window, cx).placeholder("补充举报原因")
                                }),
                            });
                        }
                        cx.notify();
                    })),
            )
            .when(own, |actions| {
                actions.child(
                    panel_button("danmaku-recall", "撤回")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Panel::List(list) = &mut view.danmaku.panel {
                                list.intent = Some(Intent::Recall);
                            }
                            cx.notify();
                        })),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(actions)
            .children(match intent {
                Some(Intent::Report { reason, detail }) => {
                    Some(self.render_report(id, *reason, detail, cx))
                }
                Some(Intent::Recall) => Some(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().child("撤回这条弹幕？"))
                        .child(
                            panel_button("confirm-danmaku-recall", "确认撤回")
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.danmaku_row_action(id, Action::Recall, cx)
                                })),
                        )
                        .child(Self::cancel_row_intent(cx)),
                ),
                None => None,
            })
    }

    fn render_report(
        &self,
        id: Id,
        reason: Option<i32>,
        detail: &Entity<InputState>,
        cx: &Context<Self>,
    ) -> Div {
        let input = detail.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child("选择举报原因"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(REPORT_REASONS.map(|(code, label)| {
                        panel_button(("danmaku-reason", code as usize), label)
                            .selected(reason == Some(code))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Panel::List(List {
                                    intent: Some(Intent::Report { reason, .. }),
                                    ..
                                }) = &mut view.danmaku.panel
                                {
                                    *reason = Some(code);
                                }
                                cx.notify();
                            }))
                    })),
            )
            .when(reason == Some(11), |report| {
                report.child(Input::new(detail).accessibility_id("danmaku-report-detail"))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        panel_button("confirm-danmaku-report", "提交举报")
                            .disabled(reason.is_none() || self.danmaku.write.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(reason) = reason {
                                    let detail = input.read(cx).value().trim().to_owned();
                                    if reason == 11 && detail.is_empty() {
                                        view.danmaku.notice = Some("请补充举报原因。".into());
                                        cx.notify();
                                    } else {
                                        view.danmaku_row_action(
                                            id,
                                            Action::Report { reason, detail },
                                            cx,
                                        );
                                    }
                                }
                            })),
                    )
                    .child(Self::cancel_row_intent(cx)),
            )
    }

    fn cancel_row_intent(cx: &Context<Self>) -> Button {
        panel_button("danmaku-action-cancel", "取消").on_click(cx.listener(|view, _, _, cx| {
            if let Panel::List(list) = &mut view.danmaku.panel {
                list.intent = None;
            }
            cx.notify();
        }))
    }

    fn danmaku_row_action(&mut self, id: Id, action: Action, cx: &mut Context<Self>) {
        let Some(account) = self.danmaku_writer(cx) else {
            return;
        };
        let Some(session) = account.session else {
            return;
        };
        let Some(video) = self.danmaku.video.clone() else {
            return;
        };
        let uid = session.account().mid;
        let api = self.api.clone();
        let liked = match action {
            Action::Like(liked) => Some(liked),
            _ => None,
        };
        let recall = matches!(action, Action::Recall);
        self.danmaku.notice = None;
        self.danmaku.write = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.danmaku_action(
                        &video.bvid,
                        video.cid,
                        id,
                        action,
                        &session,
                        account.buvid.as_ref(),
                    )
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let state = &mut view.danmaku;
                state.write.take();
                let success = result.is_ok();
                state.notice = Some(match result {
                    Ok(_) if recall => {
                        state.sent.remove(&id);
                        state.recalled.insert(id);
                        for page in state
                            .pages
                            .values_mut()
                            .filter(|page| page.rows.iter().any(|row| row.id == id))
                        {
                            Arc::make_mut(&mut page.rows).retain(|row| row.id != id);
                        }
                        state.rebuild_cues();
                        "弹幕已撤回。".into()
                    }
                    Ok(outcome) if let Some(liked) = liked => {
                        if liked {
                            state.liked.insert((uid, id));
                        } else {
                            state.liked.remove(&(uid, id));
                        }
                        if outcome == ActionResult::Applied {
                            for page in state.pages.values_mut() {
                                if let Some(index) = page.rows.iter().position(|row| row.id == id) {
                                    let row = &mut Arc::make_mut(&mut page.rows)[index];
                                    row.likes = if liked {
                                        row.likes.saturating_add(1)
                                    } else {
                                        row.likes.saturating_sub(1)
                                    };
                                }
                            }
                        }
                        if liked {
                            "已点赞。".into()
                        } else {
                            "已取消点赞。".into()
                        }
                    }
                    Ok(_) => "举报已提交。".into(),
                    Err(error) => format!("操作失败。{error}"),
                });
                if success && let Panel::List(list) = &mut state.panel {
                    list.intent = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn row_text(row: &Danmaku) -> String {
    if row.mode == Mode::Advanced
        && let Some(text) = advanced_text(&row.text)
    {
        return text;
    }
    row.text.clone()
}

fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Scroll => "滚动",
        Mode::Top => "顶部",
        Mode::Bottom => "底部",
        Mode::Reverse => "逆向",
        Mode::Advanced => "高级",
        Mode::Other(_) => "其他",
    }
}
