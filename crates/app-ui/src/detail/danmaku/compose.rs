use std::{num::NonZeroU32, sync::Arc};

use app_core::danmaku::{
    Danmaku, Draft, Mode, SendColor, SendMode, SendSize, UserHash, segment_index,
};
use gpui_kit::{
    Context, Div, Entity, IntoElement, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        color_picker::{ColorPickerState, ColorSelect},
        input::Input,
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    detail::DetailView,
    ui::{Load, player, theme::player as color},
};

use super::{
    Account, Id,
    panel::{Panel, panel_button},
};

const COLORS: [u32; 8] = [
    0xffffff, 0xfe5a61, 0xffa136, 0xffda56, 0x6add83, 0x63dddb, 0x5bb5ff, 0xcc93ff,
];

pub(super) struct Composer {
    input: Entity<InputState>,
    color: Entity<ColorPickerState>,
    vip_color: bool,
    mode: SendMode,
    size: SendSize,
    _events: [Subscription; 2],
}

impl Composer {
    fn new(window: &mut Window, cx: &mut Context<DetailView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("输入弹幕"));
        let color = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(COLORS[0])));
        let submit = cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.send_danmaku(window, cx);
            }
        });
        let color_changed = cx.subscribe(&color, |view, _, _, cx| {
            if let Some(composer) = &mut view.danmaku.composer {
                composer.clear_vip_color();
            }
            cx.notify();
        });
        Self {
            input,
            color,
            vip_color: false,
            mode: SendMode::Scroll,
            size: SendSize::Standard,
            _events: [submit, color_changed],
        }
    }

    pub(super) fn clear_vip_color(&mut self) {
        self.vip_color = false;
    }

    fn color(&self, cx: &Context<DetailView>) -> SendColor {
        if self.vip_color {
            return SendColor::Vip;
        }
        let color = self.color.read(cx).value().map_or(COLORS[0], |value| {
            let rgb = value.to_rgb();
            [rgb.r, rgb.g, rgb.b].into_iter().fold(0, |color, channel| {
                (color << 8) | (channel * 255.).round() as u32
            })
        });
        SendColor::Rgb(color)
    }
}

impl DetailView {
    pub(in crate::detail) fn prepare_inline_danmaku(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cached.is_none() && self.danmaku.composer.is_none() && self.bind_danmaku(cx).is_some()
        {
            self.danmaku.refresh_account(&self.api);
            self.danmaku.composer = Some(Composer::new(window, cx));
        }
    }

    pub(super) fn inline_danmaku(&self, cx: &Context<Self>) -> Option<Div> {
        let composer = self.danmaku.composer.as_ref()?;
        let open = matches!(self.danmaku.panel, Panel::Compose);
        let row = div().flex_1().min_w_0().flex().items_center().child(
            player::icon_button("danmaku-compose", "a-large-small", "弹幕样式", cx)
                .selected(open)
                .aria_expanded(open)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.open_danmaku_composer(window, cx);
                })),
        );
        if open {
            return Some(row);
        }
        let unavailable = self.danmaku_unavailable();
        let input = if let Some(message) = unavailable {
            div()
                .px_1()
                .text_size(px(12.))
                .truncate()
                .child(message.to_owned())
                .into_any_element()
        } else {
            Input::new(&composer.input)
                .accessibility_id("danmaku-input")
                .small()
                .w_full()
                .bg(rgb(color::STRIP))
                .border_color(rgb(color::STRIP))
                .text_color(rgb(color::INK))
                .disabled(self.danmaku.write.is_some())
                .into_any_element()
        };
        Some(
            row.rounded(px(5.))
                .border_1()
                .border_color(rgb(color::TRACK))
                .bg(rgb(color::STRIP))
                .pr_1()
                .gap_1()
                .child(div().flex_1().min_w_0().child(input))
                .child(self.danmaku_send_button(unavailable.is_some(), cx)),
        )
    }

    pub(in crate::detail) fn danmaku_toggle_label(&self) -> &'static str {
        if self.danmaku.prefs.enabled {
            "关闭弹幕"
        } else {
            "开启弹幕"
        }
    }

    pub(in crate::detail) fn open_danmaku_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.danmaku.panel, Panel::Compose) {
            self.danmaku.panel = Panel::Hidden;
        } else if self.bind_danmaku(cx).is_some() {
            self.danmaku.panel = Panel::Compose;
            self.danmaku.notice = None;
            self.danmaku.refresh_account(&self.api);
            let composer = self
                .danmaku
                .composer
                .get_or_insert_with(|| Composer::new(window, cx));
            composer
                .input
                .update(cx, |input, cx| input.focus(window, cx));
            self.load_danmaku_membership(cx);
        }
        cx.notify();
    }

    fn load_danmaku_membership(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.danmaku;
        if state.membership_request.is_some() || matches!(state.membership, Some(Load::Ready(_))) {
            return;
        }
        let Some(Account {
            session: Some(session),
            buvid,
        }) = state.account.as_ref().ok().cloned()
        else {
            return;
        };
        let api = self.api.clone();
        state.membership = Some(Load::Loading);
        state.membership_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.danmaku().danmaku_vip(&session, buvid.as_ref()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.danmaku.membership_request.take();
                view.danmaku.membership = Some(result.into());
                cx.notify();
            });
        }));
    }

    fn danmaku_unavailable(&self) -> Option<&str> {
        if self.danmaku.has_closed_danmaku() {
            Some("此分 P 已关闭弹幕。")
        } else if let Err(error) = &self.danmaku.account {
            Some(error.as_str())
        } else if self.danmaku.uid().is_none() {
            Some("登录后发送")
        } else if self.danmaku_position().is_none() {
            Some("播放后可发弹幕")
        } else {
            None
        }
    }

    fn danmaku_send_button(&self, unavailable: bool, cx: &Context<Self>) -> Button {
        let busy = self.danmaku.write.is_some();
        Button::new("send-danmaku")
            .label(if busy { "发送中…" } else { "发送" })
            .small()
            .primary()
            .flex_none()
            .disabled(unavailable || busy)
            .on_click(cx.listener(|view, _, window, cx| view.send_danmaku(window, cx)))
    }

    pub(super) fn render_danmaku_composer(&self, composer: &Composer, cx: &Context<Self>) -> Div {
        let state = &self.danmaku;
        let unavailable = self.danmaku_unavailable();
        let membership = match &state.membership {
            Some(Load::Ready(true)) => Some(
                panel_button("danmaku-vip-color", "会员彩色")
                    .selected(composer.vip_color)
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(composer) = &mut view.danmaku.composer {
                            composer.vip_color = !composer.vip_color;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
            Some(Load::Failed(error)) => Some(
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(format!("无法确认会员状态。{error}"))
                    .into_any_element(),
            ),
            _ => None,
        };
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
                    .children(
                        [
                            (SendMode::Scroll, "滚动"),
                            (SendMode::Top, "顶部"),
                            (SendMode::Bottom, "底部"),
                        ]
                        .map(|(mode, label)| {
                            panel_button(label, label)
                                .selected(composer.mode == mode)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if let Some(composer) = &mut view.danmaku.composer {
                                        composer.mode = mode;
                                    }
                                    cx.notify();
                                }))
                        }),
                    )
                    .children(
                        [(SendSize::Small, "小号"), (SendSize::Standard, "标准")].map(
                            |(size, label)| {
                                panel_button(label, label)
                                    .selected(composer.size == size)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if let Some(composer) = &mut view.danmaku.composer {
                                            composer.size = size;
                                        }
                                        cx.notify();
                                    }))
                            },
                        ),
                    )
                    .child(
                        ColorSelect::new(&composer.color)
                            .accessibility_label("弹幕颜色")
                            .small()
                            .w(px(125.))
                            .featured_colors(
                                COLORS.iter().map(|&color| rgb(color).into()).collect(),
                            ),
                    )
                    .children(membership),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Input::new(&composer.input)
                            .accessibility_id("danmaku-input")
                            .flex_1()
                            .min_w_0()
                            .disabled(state.write.is_some()),
                    )
                    .child(self.danmaku_send_button(unavailable.is_some(), cx)),
            )
            .children(unavailable.map(|message| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(message.to_owned())
            }))
    }

    pub(super) fn danmaku_writer(&mut self, cx: &mut Context<Self>) -> Option<Account> {
        if self.danmaku.write.is_some() {
            return None;
        }
        if self.danmaku.refresh_account(&self.api) {
            self.danmaku.notice = Some("主账号已切换，请确认后再操作。".into());
            if matches!(self.danmaku.panel, Panel::Compose) {
                self.load_danmaku_membership(cx);
            }
        } else {
            match &self.danmaku.account {
                Ok(account)
                    if account
                        .session
                        .as_ref()
                        .is_some_and(|session| session.csrf().is_some()) =>
                {
                    return Some(account.clone());
                }
                Ok(account) if account.session.is_some() => {
                    self.danmaku.notice = Some("当前账号缺少发送凭据，请重新登录。".into())
                }
                Ok(_) => self.danmaku.notice = Some("请登录主账号。".into()),
                Err(error) => self.danmaku.notice = Some(error.clone()),
            }
        }
        cx.notify();
        None
    }

    fn send_danmaku(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.danmaku.has_closed_danmaku() {
            return;
        }
        let Some(position) = self.danmaku_position() else {
            return;
        };
        let Some(account) = self.danmaku_writer(cx) else {
            return;
        };
        let Some(session) = account.session else {
            return;
        };
        let Some(video) = self.danmaku.video.clone() else {
            return;
        };
        let Some(composer) = self.danmaku.composer.as_ref() else {
            return;
        };
        let text = composer.input.read(cx).value().trim().to_owned();
        if text.is_empty() || text.chars().count() > 100 {
            self.danmaku.notice = Some("请输入 1 至 100 个字符。".into());
            cx.notify();
            return;
        }
        let draft = Draft {
            position,
            text,
            mode: composer.mode,
            size: composer.size,
            color: composer.color(cx),
        };
        let uid = session.account().mid;
        let api = self.api.clone();
        self.danmaku.notice = None;
        self.danmaku.write = Some(cx.spawn_in(window, async move |view, cx| {
            let (draft, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = api.danmaku().send_danmaku(
                        &video.bvid,
                        video.cid,
                        &draft,
                        &session,
                        account.buvid.as_ref(),
                    );
                    (draft, result)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let state = &mut view.danmaku;
                state.write.take();
                state.notice = Some(match result {
                    Ok(id) => {
                        let row = sent_row(id, uid, draft);
                        let page = state.pages.entry(segment_index(row.position)).or_default();
                        let rows = Arc::make_mut(&mut page.rows);
                        if !rows.iter().any(|existing| existing.id == id) {
                            let index =
                                rows.partition_point(|existing| existing.position <= row.position);
                            rows.insert(index, row.clone());
                        }
                        state.sent.insert(id, row);
                        state.rebuild_cues();
                        if let Some(composer) = &state.composer {
                            composer
                                .input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        "弹幕已发送。".into()
                    }
                    Err(error) => format!("发送失败。{error}"),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn sent_row(id: Id, uid: Id, draft: Draft) -> Danmaku {
    Danmaku {
        id,
        position: draft.position,
        mode: match draft.mode {
            SendMode::Scroll => Mode::Scroll,
            SendMode::Top => Mode::Top,
            SendMode::Bottom => Mode::Bottom,
        },
        font_size: NonZeroU32::new(match draft.size {
            SendSize::Small => 18,
            SendSize::Standard => 25,
        }),
        color: match draft.color {
            SendColor::Rgb(color) => color,
            SendColor::Vip => COLORS[0],
        },
        colorful: draft.color == SendColor::Vip,
        likes: 0,
        user_hash: Some(UserHash::from_uid(uid)),
        text: draft.text,
        advanced: None,
        weight: 10,
    }
}
