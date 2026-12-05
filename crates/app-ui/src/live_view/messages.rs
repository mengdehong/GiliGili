use app_core::accounts::PlaybackAccount;
use std::{
    collections::VecDeque,
    num::NonZeroU64,
    sync::Arc,
    time::{Instant, SystemTime},
};

use app_core::{
    danmaku::Mode,
    live_events::{LiveDanmaku, LiveEvent, SuperChat},
    live_interaction::Shields,
};
use gpui_kit::{
    Context, Div, FontWeight, IntoElement, Task, Window, component::WindowExt, div, prelude::*, px,
    rgb,
};

use crate::{
    detail::danmaku::overlay::{Cue, Overlay, Style, Timeline},
    preferences::media::{LiveDisplay, MediaChange, SuperChatDisplay},
    ui::{self, export},
};

use super::LiveView;

const CHAT_ROWS: usize = 300;

struct ChatRow {
    id: usize,
    message: LiveDanmaku,
    position: Option<f64>,
}

pub(super) struct Messages {
    room: Option<NonZeroU64>,
    origin: Instant,
    cues: Arc<Vec<Cue>>,
    rows: VecDeque<ChatRow>,
    next_id: usize,
    overlay: Overlay,
    super_chats: Vec<SuperChat>,
    error: Option<String>,
    listener: Option<Task<()>>,
    expiry: Option<Task<()>>,
    export: Option<Task<()>>,
}

impl Default for Messages {
    fn default() -> Self {
        Self {
            room: None,
            origin: Instant::now(),
            cues: Arc::default(),
            rows: VecDeque::new(),
            next_id: 0,
            overlay: Overlay::default(),
            super_chats: Vec::new(),
            error: None,
            listener: None,
            expiry: None,
            export: None,
        }
    }
}

impl LiveView {
    pub(super) fn clear_chat(&mut self) {
        self.messages.rows.clear();
    }

    pub(super) fn start_messages(
        &mut self,
        room: NonZeroU64,
        account: PlaybackAccount,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.messages.room != Some(room) {
            self.messages = Messages {
                room: Some(room),
                ..Messages::default()
            };
        }
        if self.messages.listener.is_some() {
            return;
        }
        self.messages.error = None;
        let events =
            crate::application(cx)
                .live_events()
                .live_events(room, account.uid, account.cookie);
        self.messages.listener = Some(cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                let result = view.update_in(cx, |view, _, cx| {
                    match event {
                        Ok(LiveEvent::Danmaku(message)) => {
                            view.messages.error = None;
                            view.chat.follow_tail();
                            view.messages.push_chat(
                                message,
                                view.prefs.live_display.danmaku,
                                view.chat.shields(),
                            );
                        }
                        Ok(LiveEvent::SuperChat(chat)) => {
                            if let Some(current) = view
                                .messages
                                .super_chats
                                .iter_mut()
                                .find(|current| current.id == chat.id)
                            {
                                *current = chat;
                            } else {
                                if view.messages.super_chats.len() == 60 {
                                    view.messages.super_chats.remove(0);
                                }
                                view.messages.super_chats.push(chat);
                            }
                            view.schedule_chat_expiry(cx);
                        }
                        Err(error) => view.messages.error = Some(error.to_string()),
                    }
                    cx.notify();
                });
                if result.is_err() {
                    return;
                }
            }
            let _ = view.update(cx, |view, cx| {
                view.messages.listener.take();
                cx.notify();
            });
        }));
    }

    fn schedule_chat_expiry(&mut self, cx: &mut Context<Self>) {
        let now = SystemTime::now();
        self.messages.expiry = self
            .messages
            .super_chats
            .iter()
            .filter_map(|chat| chat.expires_at.duration_since(now).ok())
            .filter(|delay| !delay.is_zero())
            .min()
            .map(|delay| {
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = view.update(cx, |view, cx| {
                        view.schedule_chat_expiry(cx);
                        cx.notify();
                    });
                })
            });
    }

    pub(super) fn toggle_danmaku(&mut self, cx: &mut Context<Self>) {
        self.edit_display(|prefs| prefs.danmaku = !prefs.danmaku, cx);
    }

    pub(super) fn edit_display(
        &mut self,
        edit: impl FnOnce(&mut LiveDisplay),
        cx: &mut Context<Self>,
    ) {
        self.chat.follow_tail();
        let prefs = &mut self.prefs.live_display;
        edit(prefs);
        if !prefs.danmaku {
            self.messages.cues = Arc::default();
            for row in &mut self.messages.rows {
                row.position = None;
            }
        }
        cx.emit(MediaChange::LiveDisplay(*prefs));
        cx.notify();
    }

    pub(super) fn danmaku_overlay(&self) -> Option<impl IntoElement + use<>> {
        let prefs = self.prefs.live_display;
        (prefs.danmaku && !self.messages.cues.is_empty()).then(|| {
            self.messages.overlay.element(
                self.messages.cues.clone(),
                Style {
                    font_size: f32::from(prefs.danmaku_size),
                    font_weight: 600,
                    outline: 1.5,
                    line_height: 1.5,
                    opacity: f32::from(prefs.danmaku_opacity) / 100.,
                    area: f32::from(prefs.danmaku_area) / 100.,
                    scroll_duration: f32::from(prefs.danmaku_duration),
                    fixed_duration: 4.,
                    massive: false,
                    fixed_to_scroll: false,
                    fixed_speed: false,
                },
                Timeline::Live(self.messages.origin),
            )
        })
    }

    pub(super) fn super_chat_list(&self, cx: &Context<Self>) -> Option<Div> {
        let chats = self.visible_chats().rev().collect::<Vec<_>>();
        (!chats.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child("SuperChat"))
                .children(chats.into_iter().map(|chat| {
                    let save = chat.clone();
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .child(self.super_chat_card(chat).flex_1())
                        .child(
                            ui::button(
                                ("save-superchat", chat.id.get() as usize),
                                "保存图片",
                                false,
                            )
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.export_chat(save.clone(), window, cx)
                                },
                            )),
                        )
                }))
        })
    }

    pub(super) fn fullscreen_super_chat(&self, width: f32) -> Option<Div> {
        if !self.prefs.live_display.super_chat_fullscreen {
            return None;
        }
        let prefs = self.prefs.live_display;
        self.visible_chats().next_back().map(|chat| {
            div()
                .absolute()
                .right_3()
                .top_3()
                .w(px(
                    f32::from(prefs.super_chat_width).min((width - 24.).max(1.))
                ))
                .opacity(f32::from(prefs.super_chat_opacity) / 100.)
                .child(self.super_chat_card(chat))
        })
    }

    fn visible_chats(&self) -> impl DoubleEndedIterator<Item = &SuperChat> {
        let now = SystemTime::now();
        self.messages.super_chats.iter().filter(move |chat| {
            match self.prefs.live_display.super_chat {
                SuperChatDisplay::Keep => true,
                SuperChatDisplay::Active => chat.expires_at > now,
                SuperChatDisplay::Hidden => false,
            }
        })
    }

    fn super_chat_card(&self, chat: &SuperChat) -> Div {
        let scale = f32::from(self.prefs.live_display.super_chat_scale) / 100.;
        div()
            .rounded_md()
            .bg(rgb(self.palette.warning.tint))
            .text_color(rgb(self.palette.warning.ink))
            .px_3()
            .py_2()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(14. * scale))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(1)
                    .child(format!("{}  ¥{}", chat.author, chat.price)),
            )
            .child(div().line_clamp(3).child(chat.message.clone()))
    }

    pub(super) fn message_error(&self) -> Option<&str> {
        self.messages.error.as_deref()
    }

    fn export_chat(&mut self, chat: SuperChat, window: &Window, cx: &mut Context<Self>) {
        if self.messages.export.is_some() {
            return;
        }
        let name = format!("SuperChat-{}.png", chat.id);
        let directory = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let title = self.title();
        let url = self.url();
        self.messages.export = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if !path
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                            {
                                return Err("文件名需以 .png 结尾。".into());
                            }
                            let row = export::ExportRow {
                                author: chat.author,
                                message: chat.message,
                                timestamp: format!("¥{}", chat.price),
                                depth: 0,
                                images: Vec::new(),
                            };
                            export::save_png(
                                &path,
                                &format!("{title} · SuperChat"),
                                &[row],
                                Some(&url),
                            )?;
                            Ok::<_, String>(path)
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err("无法打开保存对话框。".into())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.messages.export.take();
                match result {
                    Some(Ok(path)) => {
                        window.push_notification(
                            format!("SuperChat 已保存到 {}", path.display()),
                            cx,
                        );
                    }
                    Some(Err(error)) => window.push_notification(error, cx),
                    None => {}
                }
                cx.notify();
            });
        }));
    }
}

impl LiveView {
    pub(super) fn refresh_live_cues(&mut self) {
        let minimum = self.messages.origin.elapsed().as_secs_f64() - 30.;
        let shields = self.chat.shields();
        let cues = self
            .messages
            .rows
            .iter()
            .filter(|row| !blocked(&row.message, shields))
            .filter_map(|row| {
                let position = row.position.filter(|position| *position >= minimum)?;
                Some(cue(row.message.text.clone(), position))
            })
            .collect();
        self.messages.cues = Arc::new(cues);
    }
}

impl Messages {
    pub(super) fn chat<'a>(
        &'a self,
        shields: Option<&'a Shields>,
    ) -> impl Iterator<Item = (usize, &'a LiveDanmaku)> + Clone + 'a {
        self.rows
            .iter()
            .filter(move |row| !blocked(&row.message, shields))
            .map(|row| (row.id, &row.message))
    }

    fn push_chat(&mut self, message: LiveDanmaku, overlay: bool, shields: Option<&Shields>) {
        let position = overlay.then(|| self.origin.elapsed().as_secs_f64());
        if let Some(position) = position.filter(|_| !blocked(&message, shields)) {
            let cues = Arc::make_mut(&mut self.cues);
            let keep = cues.partition_point(|cue| cue.position < position - 30.);
            let drop_count = keep.max(cues.len().saturating_sub(255));
            cues.drain(..drop_count);
            cues.push(cue(message.text.clone(), position));
        }
        if self.rows.len() == CHAT_ROWS {
            self.rows.pop_front();
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.rows.push_back(ChatRow {
            id,
            message,
            position,
        });
    }
}

fn blocked(message: &LiveDanmaku, shields: Option<&Shields>) -> bool {
    shields.is_some_and(|shields| {
        shields
            .keywords
            .iter()
            .any(|keyword| !keyword.is_empty() && message.text.contains(keyword))
            || message
                .sender
                .as_ref()
                .is_some_and(|sender| shields.users.iter().any(|user| user.uid == sender.uid))
    })
}

fn cue(text: String, position: f64) -> Cue {
    Cue {
        ids: Default::default(),
        position,
        mode: Mode::Scroll,
        font_size: None,
        color: 0xffffff,
        colorful: false,
        text,
        advanced: None,
        own: false,
    }
}
