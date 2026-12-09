use app_core::{
    links::SpaceLink,
    messages::{ShareCard, ShareSource},
};
use gpui_kit::{
    Anchor, App, ClickEvent, Context, Div, KeyUpEvent, MouseButton, ObjectFit, Render, ScrollEvent,
    Stateful, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use media_core::playback::PictureFit;

use crate::{
    OpenSpace, ShareMessage,
    background_playback::{MiniPlayerContent, PlaybackSurface},
    detail::FITS,
    playback::{FrameOutput, render_frame},
    preferences::media::{CdnKind, LiveDisplay, SuperChatDisplay},
    shortcuts::{Shortcut, ShortcutBindings},
    shutdown,
    ui::{
        self, Load, Palette,
        cdn::CdnLines,
        feedback::{copy_button, copy_text_item},
        player::{
            self,
            input::{
                FullscreenMode, FullscreenTab, HIDDEN_CONTROLS, PressedKeys, focus_after_pointer,
                focus_revealed_controls,
            },
            menu::{self, HoverScope, HoverTarget, MenuActivation, MenuEvent},
            pip::{PipAction, PipContent, PipKeyResult, PipPlayback, PipSource, PlayerWindow},
            volume::{MENU_WIDTH, VolumeAction, VolumeMenu},
        },
        split::{HandleEdge, horizontal_split_handle},
        theme::player as color,
    },
};

use super::{
    AvailableStreams, CdnChoice, LiveView, Panel, Phase, State, ToolPage, anchor::Following,
};

const STACKED_CHROME_SPACE: f32 = 144.;
const STACKED_CHAT_MIN_HEIGHT: f32 = 220.;

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fullscreen = self.is_player_fullscreen(window);
        let palette = if fullscreen {
            self.palette.player()
        } else {
            self.palette
        };
        let root = div()
            .id("live-room")
            .when(
                fullscreen
                    && !self.controls_visible
                    && !self.controls_locked
                    && !self.fullscreen_chat,
                |root| {
                    root.key_context(HIDDEN_CONTROLS).on_action(cx.listener(
                        |view, action: &FullscreenTab, window, cx| {
                            view.show_controls(window, cx);
                            focus_revealed_controls(action.0, window, cx);
                        },
                    ))
                },
            )
            .capture_key_down(
                cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if view.pressed_keys.capture_playback_space_down(
                        event,
                        view.player_window.in_pip(),
                        window,
                        cx,
                    ) {
                        view.playback_key(Shortcut::PlayPause, window, cx);
                    }
                }),
            )
            .capture_key_up(cx.listener(|view, event: &KeyUpEvent, window, cx| {
                view.pressed_keys.capture_playback_space_up(
                    event,
                    view.player_window.in_pip(),
                    window,
                    cx,
                );
            }))
            .on_key_down(
                cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if !view.focus.is_focused(window)
                        || view.player_window.in_pip()
                        || crate::ui::player::input::editing_input(window)
                    {
                        return;
                    }
                    let Some(shortcut) = ShortcutBindings::resolve(&event.keystroke, cx) else {
                        return;
                    };
                    if !view.pressed_keys.accept(event, shortcut, cx)
                        || view.playback_key(shortcut, window, cx)
                    {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_key_up(cx.listener(|view, event, _, cx| {
                if view.pressed_keys.release(event) {
                    cx.stop_propagation();
                }
            }))
            .flex_1()
            .min_h_0();
        if fullscreen {
            let viewport = window.viewport_size();
            let available = [f32::from(viewport.width), f32::from(viewport.height)];
            let show =
                !self.controls_locked && (self.controls_visible || self.keep_controls(window, cx));
            let keyboard = window.last_input_was_keyboard()
                && window.focused(cx).is_some_and(|focus| focus != self.focus);
            let fade = player::fullscreen_presence("live-controls", show, keyboard, window, cx);
            let transitioning = window.is_fullscreen_transitioning();
            let content = root
                .relative()
                .overflow_hidden()
                .bg(rgb(color::CANVAS))
                .on_mouse_move(cx.listener(|view, _, window, cx| {
                    if !window.is_fullscreen_transitioning() {
                        view.show_controls(window, cx);
                    }
                }))
                .child(self.interactive_stage(available, true, window, cx))
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .when(fade.should_render(), |overlay| {
                            overlay.child(
                                div()
                                    .id("live-fullscreen-controls")
                                    .opacity(fade.progress)
                                    .block_mouse_except_scroll()
                                    .on_hover(cx.listener(|view, hovered, window, cx| {
                                        if !window.is_fullscreen_transitioning() {
                                            view.controls_hovered = *hovered;
                                            view.show_controls(window, cx);
                                        }
                                    }))
                                    .child(self.controls(available, true, palette, cx)),
                            )
                        })
                        .when(self.controls_locked && !transitioning, |overlay| {
                            overlay.child(
                                div().flex().justify_end().p_2().child(
                                    player::text_button("live-unlock-controls", "解锁控件", cx)
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.toggle_control_lock(window, cx)
                                        })),
                                ),
                            )
                        }),
                )
                .when(self.fullscreen_chat && !transitioning, |stage| {
                    stage.child(
                        div()
                            .absolute()
                            .right_3()
                            .bottom_20()
                            .w(px(340.).min((viewport.width - px(24.)).max(px(1.))))
                            .h(px(440.).min((viewport.height - px(104.)).max(px(1.))))
                            .bg(rgb(palette.surface))
                            .rounded_md()
                            .occlude()
                            .child(self.keyboard_chat_region(cx)),
                    )
                })
                .into_any_element();
            return ui::theme::PlayerTheme::scope(content, cx);
        }

        let scale = cx.global::<crate::CurrentSettings>().0.scale();
        let inset = crate::navigation::chrome::INSET * scale;
        let layout = player::MediaLayout::Live;
        let (player_width, sidebar) = layout.columns(self.width, scale, self.chat_width);
        let viewport_height = (self.height - 2. * inset).max(1.);
        let stacked_height = viewport_height - STACKED_CHROME_SPACE - player::LIVE_STRIP;
        let stage_height = if self.audio_only && !self.has_notice() {
            player::AUDIO_HEIGHT
        } else {
            let limit = if sidebar.is_some() {
                self.height * 0.75
            } else {
                let minimum = if self.has_notice() { 220. } else { 120. };
                (stacked_height - STACKED_CHAT_MIN_HEIGHT).max(minimum)
            };
            (player_width / player::ASPECT_RATIO).min(limit).max(1.)
        };
        let available = [player_width, stage_height];
        let pip = self.player_window.shows_placeholder();
        let main = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.room_header())
            .child(ui::theme::PlayerTheme::scope(
                player::frame(palette.player())
                    .when(pip, |content| {
                        content.child(self.player_window.placeholder(cx))
                    })
                    .when(!pip, |content| {
                        content
                            .child(self.interactive_stage(available, false, window, cx))
                            .child(self.controls(
                                [player_width, self.height],
                                false,
                                palette.player(),
                                cx,
                            ))
                    })
                    .children(self.player_window.notice(palette.player())),
                cx,
            ))
            .child(self.room_actions(cx))
            .children(self.anchor_intro());
        let chat = self.keyboard_chat_region(cx);
        let super_chat = self.super_chat_list(cx);
        let root = root.px(px(inset)).py(px(inset));
        if let Some(width) = sidebar {
            return root
                .flex()
                .gap(px(inset))
                .child(
                    div()
                        .w(px(player_width))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(ui::scroll_area_without_scrollbar(
                            &self.scroll,
                            div()
                                .id("live-player-scroll")
                                .child(main.children(super_chat)),
                        )),
                )
                .child(
                    player::sidebar(width)
                        .min_h_0()
                        .child(chat)
                        .child(horizontal_split_handle(
                            "live-chat-split",
                            px(width),
                            HandleEdge::Leading,
                            palette,
                            window,
                            cx,
                            move |view: &mut Self, width, _, cx| {
                                if layout.resize_sidebar(
                                    view.width,
                                    scale,
                                    *width,
                                    &mut view.chat_width,
                                ) {
                                    cx.notify();
                                }
                            },
                        )),
                )
                .into_any_element();
        }

        let chat_height = (stacked_height - stage_height).max(STACKED_CHAT_MIN_HEIGHT);
        root.child(
            ui::scroll_area_without_scrollbar(
                &self.scroll,
                div().id("live-room-scroll").child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(main)
                        .child(
                            div()
                                .h(px(chat_height))
                                .flex_none()
                                .border_t_1()
                                .border_color(rgb(palette.border))
                                .on_scroll(ui::stop_vertical_scroll_propagation)
                                .child(chat),
                        )
                        .children(super_chat),
                ),
            )
            .h(px(viewport_height)),
        )
        .into_any_element()
    }
}

impl LiveView {
    fn keyboard_chat_region(&self, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("live-chat-region")
            .track_focus(self.chat_region())
            .key_context("LiveChat")
            .focus_visible(|region| region.border_1().border_color(rgb(self.palette.accent)))
            .size_full()
            .min_h_0()
            .child(self.chat_panel(cx))
    }

    fn room_header(&self) -> Div {
        let palette = self.palette;
        let status = match &self.state {
            State::Offline => Some(("未开播", None)),
            State::Active(_) => Some(("● 直播中", Some(palette.danger))),
            State::Loading { .. } => Some(("连接中", None)),
            _ => None,
        };
        let info = self.info.as_ref();
        let room = info.map_or(self.room, |info| info.id);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(player::title(self.title()).line_clamp(2))
                    .children(status.map(|(label, tone)| ui::badge(palette, label, tone, false))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_3()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(format!("房间 {room}"))
                    .children(info.and_then(|info| info.area_name.clone()))
                    .children(
                        info.and_then(|info| info.popularity)
                            .filter(|&count| count > 0)
                            .map(|count| format!("{} 人气", ui::abbreviated_count(count))),
                    ),
            )
    }

    fn room_actions(&self, cx: &Context<Self>) -> Stateful<Div> {
        let palette = self.palette;
        let view = cx.weak_entity();
        let address = self.url();
        div()
            .id("live-interaction-region")
            .key_context("PlayerInteraction")
            .track_focus(&self.interaction_focus)
            .focus_visible(|region| region.border_1().border_color(rgb(palette.accent)))
            .flex()
            .items_center()
            .gap_1()
            .min_h_8()
            .child(self.anchor_byline(cx))
            .child(self.room_like_button(cx))
            .child(self.room_share_button(cx))
            .child(
                ui::page::more_button("live-room-more")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let address = address.clone();
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new("重新连接").on_click(move |_, window, cx| {
                                let _ = view.update(cx, |view, cx| view.load(window, cx));
                            }),
                        )
                        .item(
                            PopupMenuItem::new("在浏览器中打开").on_click(move |_, _, cx| {
                                cx.open_url(&address);
                            }),
                        )
                    })
                    .on_open_change(cx.listener(Self::room_menu_changed)),
            )
    }

    fn anchor_byline(&self, cx: &Context<Self>) -> Div {
        let row = div().flex().items_center().gap_1().flex_1().min_w_0();
        let Some(anchor) = &self.anchor else {
            return row;
        };
        let uid = anchor.uid;
        let profile = anchor.profile.as_ref();
        let name = profile
            .map(|profile| profile.name.as_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("主播主页");
        let follow = match &anchor.following {
            Load::Ready(Following::Unavailable) | Load::Loading => None,
            Load::Ready(Following::Guest) => Some(
                ui::chip("live-anchor-follow", "关注", false, self.palette).on_click(
                    |_, window, cx| {
                        crate::account_view::open_guest_login(
                            app_core::accounts::Purpose::Main,
                            window,
                            cx,
                        );
                    },
                ),
            ),
            Load::Ready(Following::Signed { follows, .. }) => Some(
                ui::chip(
                    "live-anchor-follow",
                    if *follows { "已关注" } else { "关注" },
                    *follows,
                    self.palette,
                )
                .disabled(anchor.follow_request.is_some())
                .toggled(*follows)
                .on_click(cx.listener(|view, event, window, cx| {
                    focus_after_pointer(event, &view.focus, window, cx);
                    view.toggle_anchor_follow(window, cx);
                })),
            ),
            Load::Failed(error) => Some(
                ui::page::icon_button("live-anchor-follow", IconName::RefreshCw, "重试关注状态")
                    .tooltip(error.to_string())
                    .on_click(cx.listener(|view, event, window, cx| {
                        focus_after_pointer(event, &view.focus, window, cx);
                        view.refresh_anchor_follow(cx);
                    })),
            ),
        };
        row.child(
            Button::new("live-anchor")
                .ghost()
                .small()
                .px_0()
                .min_h_8()
                .min_w_0()
                .accessibility_label(name.to_owned())
                .child(
                    div()
                        .size(px(28.))
                        .flex_none()
                        .rounded_full()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(self.palette.hover))
                        .child(
                            if let Some(url) = profile.and_then(|profile| profile.avatar.as_ref()) {
                                ui::avatar(Some(url)).into_any_element()
                            } else {
                                Icon::new(IconName::CircleUser)
                                    .size(px(18.))
                                    .into_any_element()
                            },
                        ),
                )
                .child(div().min_w_0().truncate().child(name.to_owned()))
                .on_click(cx.listener(move |view, event, window, cx| {
                    focus_after_pointer(event, &view.focus, window, cx);
                    window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(uid))), cx);
                })),
        )
        .children(follow.map(|button| button.flex_none()))
    }

    fn anchor_intro(&self) -> Option<Div> {
        let description = self
            .anchor
            .as_ref()
            .and_then(|anchor| anchor.profile.as_ref())
            .map(|profile| profile.description.trim())
            .filter(|description| !description.is_empty())?;
        Some(
            div()
                .border_t_1()
                .border_color(rgb(self.palette.border))
                .pt_2()
                .text_sm()
                .text_color(rgb(self.palette.muted))
                .flex()
                .flex_col()
                .gap_1()
                .child("主播简介")
                .child(
                    div()
                        .text_color(rgb(self.palette.ink))
                        .child(description.to_owned()),
                ),
        )
    }

    fn room_share_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let card = self.room_share_card();
        let address = card.url.clone();
        let text = format!("{}\n{}", card.title, card.url);
        Button::new("live-share")
            .small()
            .ghost()
            .tooltip("分享")
            .accessibility_label("分享")
            .icon(Icon::empty().path("iconoir/share-ios.svg").size(px(16.)))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let address = address.clone();
                let text = text.clone();
                let card = card.clone();
                menu.item(copy_text_item("复制直播间链接", address))
                    .item(copy_text_item("复制分享文案", text))
                    .item(
                        PopupMenuItem::new("分享至站内私信").on_click(move |_, window, cx| {
                            window.dispatch_action(Box::new(ShareMessage(card.clone())), cx);
                        }),
                    )
            })
            .on_open_change(cx.listener(Self::room_menu_changed))
    }

    fn room_menu_changed(&mut self, open: &bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open
            && self.surface == PlaybackSurface::Page
            && !self.player_window.in_pip()
            && !window.has_active_dialog(cx)
        {
            window.focus(&self.focus, cx);
        }
    }

    fn room_share_card(&self) -> ShareCard {
        ShareCard {
            title: self.title(),
            description: String::new(),
            cover: self.info.as_ref().and_then(|info| info.cover.clone()),
            url: self.url(),
            source: ShareSource::Live,
        }
    }

    fn interactive_stage(
        &self,
        available: [f32; 2],
        fullscreen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let recovery = self.has_notice().then(|| self.room_recovery(cx));
        let output = FrameOutput::Window(window);
        self.stage(available, fullscreen, recovery, output, self.fit, cx)
            .children(self.hint.render(window, cx))
            .children(shutdown::Timer::badge(&self.timer, cx).map(|badge| {
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .child(badge.bg(gpui_kit::rgba(color::OVERLAY)))
            }))
            .id("live-stage")
            .key_context("Player LivePlayer")
            .track_focus(&self.focus)
            .focus_visible(|stage| stage.border_1().border_color(rgb(self.palette.accent)))
            .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                if !view.audio_only
                    && !(view.controls_locked && view.is_player_fullscreen(window))
                    && event.standard_click()
                    && matches!(event, ClickEvent::Mouse(mouse) if mouse.up.click_count == 2)
                {
                    view.toggle_fullscreen(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    window.focus(&view.focus, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|view, _, window, cx| {
                    if !view.audio_only {
                        view.change_fullscreen(FullscreenMode::InApp, window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|view, _, window, cx| {
                    if !view.audio_only {
                        view.toggle_fullscreen(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .when(fullscreen, |stage| {
                stage.on_scroll(cx.listener(move |view, event: &ScrollEvent, window, cx| {
                    if view.player_scroll(event, available, window, cx) {
                        if event.source.is_trackpad() {
                            window.prevent_default();
                        }
                        cx.stop_propagation();
                    }
                }))
            })
    }

    fn stage(
        &self,
        available: [f32; 2],
        fullscreen: bool,
        recovery: Option<Div>,
        output: FrameOutput<'_>,
        fit: PictureFit,
        cx: &App,
    ) -> Div {
        let active = self.active();
        let cover = self.info.as_ref().and_then(|info| info.cover.as_ref());
        let stage = player::stage(available[1], !fullscreen);
        if self.audio_only
            && let Some(active) = active
        {
            let label = match active.status.phase {
                Phase::Loading => "正在加载直播音频…",
                Phase::Buffering => "正在缓冲直播音频…",
                _ if active.paused => "直播音频已暂停",
                _ => "正在播放直播音频",
            };
            return stage.child(player::audio_card(
                self.palette.player(),
                ui::cover(cover, ObjectFit::Cover),
                label,
                Some(self.title()),
            ));
        }
        let waiting = match &self.state {
            State::Idle | State::Loading { retry: 0, .. } => Some("正在获取直播地址…"),
            State::Loading { .. } => Some("正在重新连接…"),
            State::Active(active) => match active.status.phase {
                Phase::Loading => Some("正在加载直播…"),
                Phase::Buffering => Some("正在缓冲…"),
                _ => None,
            },
            _ => None,
        };
        let status = match &self.state {
            State::Offline => Some(ui::status(
                Palette::DARK,
                ui::Notice::Empty,
                "直播间未开播",
                Some("主播开播后可在这里观看。"),
            )),
            State::Failed(error) => Some(ui::status(
                Palette::DARK,
                ui::Notice::Error,
                "无法播放直播",
                Some(&error.to_string()),
            )),
            _ => None,
        };
        stage
            .children(
                cover
                    .filter(|_| !self.audio_only && self.frame.read(cx).current.is_none())
                    .map(|cover| player::poster(ui::cover(Some(cover), ObjectFit::Cover))),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(active.filter(|_| !self.audio_only).map(|active| {
                        render_frame(
                            active.player.as_ref(),
                            fit,
                            active.status.display_size,
                            &self.frame,
                            available,
                            output,
                        )
                        .0
                    })),
            )
            .child(player::Waiting::from_label(waiting))
            .children(status.map(|status| {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::rgba(color::OVERLAY))
                    .child(status.size_full().children(recovery))
            }))
            .children(
                (active.is_some() && !self.audio_only)
                    .then(|| div().absolute().inset_0().children(self.danmaku_overlay())),
            )
            .children(
                fullscreen
                    .then(|| self.fullscreen_super_chat(available[0]))
                    .flatten(),
            )
    }

    fn room_recovery(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                ui::button("live-retry", "刷新直播", true).on_click(cx.listener(
                    |view, event, window, cx| {
                        focus_after_pointer(event, &view.focus, window, cx);
                        view.load(window, cx);
                    },
                )),
            )
            .child(
                ui::button("dismiss-live-notice", "关闭提示", false).on_click(cx.listener(
                    |view, event, window, cx| {
                        focus_after_pointer(event, &view.focus, window, cx);
                        view.dismiss_notice(cx);
                    },
                )),
            )
    }

    fn controls(
        &self,
        available: [f32; 2],
        fullscreen: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let active = self.active();
        let playing = active.is_some_and(|active| !active.paused);
        let danmaku = self.prefs.live_display.danmaku;
        let leading = player::control_group()
            .child(
                player::icon_button(
                    "live-play-toggle",
                    if playing { "pause" } else { "play" },
                    if playing { "暂停" } else { "播放" },
                    cx,
                )
                .disabled(active.is_none())
                .on_click(cx.listener(|view, event, window, cx| {
                    focus_after_pointer(event, &view.focus, window, cx);
                    view.toggle_pause(cx);
                    view.show_controls(window, cx);
                })),
            )
            .child(
                player::icon_button("refresh-live", "refresh", "刷新直播", cx).on_click(
                    cx.listener(|view, event, window, cx| {
                        focus_after_pointer(event, &view.focus, window, cx);
                        view.load(window, cx);
                    }),
                ),
            )
            .child(
                player::icon_button(
                    "live-toggle-danmaku",
                    "chat-lines",
                    if danmaku {
                        "关闭弹幕"
                    } else {
                        "开启弹幕"
                    },
                    cx,
                )
                .selected(danmaku)
                .when(danmaku, |button| button.text_color(rgb(palette.accent)))
                .on_click(cx.listener(|view, event, window, cx| {
                    focus_after_pointer(event, &view.focus, window, cx);
                    view.toggle_danmaku(cx);
                })),
            );
        let trailing = player::control_group()
            .children(self.stream_popover(available, palette, cx))
            .child(self.volume_popover(available, palette, cx))
            .child(self.tools_popover(available, fullscreen, palette, cx))
            .when(!fullscreen && !self.audio_only, |group| {
                group.child(
                    player::icon_button("live-pip", "window-restore", "小窗", cx)
                        .disabled(active.is_none())
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.close_control_panel();
                            view.player_window.enter(window, cx);
                        })),
                )
            })
            .when(!self.audio_only, |group| {
                group.child(
                    player::icon_button(
                        "live-fullscreen",
                        if fullscreen { "collapse" } else { "expand" },
                        if fullscreen { "退出全屏" } else { "全屏" },
                        cx,
                    )
                    .when(fullscreen, |button| {
                        button.tooltip(player::EXIT_FULLSCREEN_TOOLTIP)
                    })
                    .track_focus(&self.fullscreen_button_focus)
                    .on_click(cx.listener(|view, event, window, cx| {
                        view.toggle_fullscreen(window, cx);
                        focus_after_pointer(event, &view.focus, window, cx);
                    })),
                )
            });
        player::strip(player::LIVE_STRIP, fullscreen)
            .px_3()
            .child(player::control_row().child(leading).child(trailing))
    }

    fn playback_popover(
        &self,
        panel: Panel,
        trigger: Button,
        content: Option<Stateful<Div>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = match panel {
            Panel::Stream | Panel::Lines => "live-stream-menu",
            Panel::Volume => "player-volume",
            Panel::Tools(_) => "live-tools-menu",
        };
        let popover = self
            .control_menu
            .popover(id, panel, trigger)
            .on_open_change(cx.listener(move |view, opening: &bool, window, cx| {
                if *opening {
                    view.open_control_panel(panel, window, cx);
                } else if view.control_menu.is_open_for(panel) {
                    view.dismiss_control_menu(window, cx);
                }
            }));
        let activation = if panel == Panel::Volume {
            MenuActivation::Click
        } else {
            MenuActivation::Hover(
                move |view: &mut Self,
                      event: &MenuEvent,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
                    view.hover_control_menu(panel, *event, window, cx);
                },
            )
        };
        menu::render_popover(id, popover, content, activation, cx)
    }

    fn open_control_panel(&mut self, panel: Panel, window: &Window, cx: &mut Context<Self>) {
        self.control_menu.open(panel);
        if panel == Panel::Lines {
            self.start_cdn_probe(cx);
        }
        self.show_controls(window, cx);
        cx.notify();
    }

    pub(super) fn dismiss_control_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.close_control_panel() {
            return false;
        }
        window.focus(&self.focus, cx);
        self.show_controls(window, cx);
        cx.notify();
        true
    }

    fn hover_control_menu(
        &mut self,
        panel: Panel,
        event: MenuEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_player_fullscreen(window) {
            return;
        }
        let target = HoverTarget {
            panel,
            scope: HoverScope::Trigger,
            locked: self.controls_locked,
        };
        if self
            .control_menu
            .hover(target, event, window, cx, |view, window, cx| {
                view.dismiss_control_menu(window, cx);
            })
            .is_some()
        {
            self.show_controls(window, cx);
            cx.notify();
        }
    }

    fn player_menu_scroll(id: &'static str, width: f32, available: [f32; 2]) -> Stateful<Div> {
        player::popover_scroll(
            id,
            width.min((available[0] - 40.).max(1.)),
            available[1] * 0.55,
        )
    }

    fn tools_popover(
        &self,
        available: [f32; 2],
        fullscreen: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let content = match self.control_menu.active() {
            Some(Panel::Tools(page)) => {
                let (width, body) = match page {
                    ToolPage::Menu => (224., self.live_tools(fullscreen, palette, cx)),
                    ToolPage::Picture => (224., self.picture_panel(palette, cx)),
                    ToolPage::Display => (420., self.display_panel(palette, cx)),
                    ToolPage::Timer => (300., div().child(self.timer.clone())),
                    ToolPage::Info => (player::statistics::WIDTH, self.info_panel(palette)),
                    ToolPage::Share => (330., self.share_panel(palette, cx)),
                };
                Some(
                    Self::player_menu_scroll("live-tool-options", width, available).child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(page != ToolPage::Menu, |panel| {
                                panel.child(
                                    player::menu_row(
                                        Button::new("live-tools-back").label("返回播放设置"),
                                        "arrow-left",
                                    )
                                    .on_click(cx.listener(
                                        |view, _, window, cx| {
                                            view.open_control_panel(
                                                Panel::Tools(ToolPage::Menu),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                            })
                            .child(body),
                    ),
                )
            }
            _ => None,
        };
        self.playback_popover(
            Panel::Tools(ToolPage::Menu),
            player::icon_control("live-more-trigger", "settings", "播放设置", cx)
                .when(self.control_menu.active().is_none(), |trigger| {
                    trigger.tooltip("播放设置")
                }),
            content,
            cx,
        )
    }

    fn live_tools(&self, fullscreen: bool, palette: Palette, cx: &Context<Self>) -> Div {
        let active = self.active().is_some();
        let tools =
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children((active || self.audio_only).then(|| {
                    player::menu_row(
                        Button::new("live-audio")
                            .label("仅播放音频")
                            .selected(self.audio_only),
                        "sound-high",
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.audio_only = !view.audio_only;
                        if view.audio_only && view.is_player_fullscreen(window) {
                            view.toggle_fullscreen(window, cx);
                        }
                        view.dismiss_control_menu(window, cx);
                        view.load(window, cx);
                    }))
                }))
                .children(active.then(|| {
                    self.tool_page(ToolPage::Picture, "resize-corner", "画面比例", palette, cx)
                }))
                .child(self.tool_page(
                    ToolPage::Display,
                    "sliders-horizontal",
                    "显示设置",
                    palette,
                    cx,
                ))
                .child(self.tool_page(
                    ToolPage::Timer,
                    "clock",
                    &self.timer.read(cx).label(),
                    palette,
                    cx,
                ))
                .children(active.then(|| {
                    self.tool_page(ToolPage::Info, "info-circle", "播放信息", palette, cx)
                }))
                .children(
                    fullscreen
                        .then(|| self.tool_page(ToolPage::Share, "share-ios", "分享", palette, cx)),
                )
                .children(fullscreen.then(|| {
                    player::menu_row(Button::new("live-lock-controls").label("锁定控件"), "lock")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                        )
                }));
        #[cfg(target_os = "linux")]
        let tools = tools.children((active || self.media_notification.is_some()).then(|| {
            player::menu_row(
                Button::new("live-notification")
                    .label("媒体通知")
                    .selected(self.media_notification.is_some()),
                "bell",
            )
            .on_click(cx.listener(|view, _, window, cx| view.toggle_media_notification(window, cx)))
        }));
        tools
    }

    fn tool_page(
        &self,
        page: ToolPage,
        icon: &'static str,
        label: &str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Button {
        player::menu_row(
            Button::new(("live-tool", page as usize)).label(label.to_owned()),
            icon,
        )
        .on_click(cx.listener(move |view, _, window, cx| {
            if page == ToolPage::Timer {
                view.timer
                    .update(cx, |timer, cx| timer.set_layout(palette, true, cx));
            }
            view.open_control_panel(Panel::Tools(page), window, cx);
        }))
    }

    fn stream_popover(
        &self,
        available: [f32; 2],
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let streams = self.streams.as_ref()?;
        let label = streams
            .qualities
            .iter()
            .find(|(code, _)| *code == streams.quality)
            .map_or("清晰度", |(_, label)| label.as_str());
        let trigger = player::text_button("live-stream", label.to_owned(), cx)
            .px_2()
            .max_w(px(92.))
            .accessibility_label("线路与清晰度")
            .when(self.control_menu.active().is_none(), |trigger| {
                trigger.tooltip("线路与清晰度")
            });
        let scale = cx.global::<crate::CurrentSettings>().0.scale().max(1.);
        let content = match self.control_menu.active() {
            Some(Panel::Stream) => Some(
                Self::player_menu_scroll("live-stream-options", 232. * scale, available)
                    .child(self.quality_panel(streams, palette, cx)),
            ),
            Some(Panel::Lines) => Some(
                Self::player_menu_scroll("live-line-options", 320. * scale, available)
                    .child(self.line_panel(streams, palette, cx)),
            ),
            _ => None,
        };
        Some(self.playback_popover(Panel::Stream, trigger, content, cx))
    }

    fn volume_popover(
        &self,
        available: [f32; 2],
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (trigger, content) = self.volume.menu(
            self.prefs.volume,
            VolumeMenu {
                open: self.control_menu.active() == Some(Panel::Volume),
                wheel_volume: self.prefs.wheel_volume,
                palette,
            },
            |id, icon, label| {
                player::icon_control(id, icon, label.clone(), cx)
                    .when(self.control_menu.active().is_none(), |trigger| {
                        trigger.tooltip(label)
                    })
            },
            Self::on_volume_action,
            cx,
        );
        let content = content.map(|content| {
            Self::player_menu_scroll("live-volume-options", MENU_WIDTH, available).child(content)
        });
        self.playback_popover(Panel::Volume, trigger, content, cx)
    }

    pub(crate) fn keyboard_quality_choices(&self) -> Vec<(Option<u32>, String)> {
        self.streams.as_ref().map_or_else(Vec::new, |streams| {
            streams
                .qualities
                .iter()
                .map(|(code, label)| (Some(*code), label.clone()))
                .collect()
        })
    }

    pub(crate) fn select_keyboard_quality(
        &mut self,
        quality: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = quality else {
            return;
        };
        let reload = self.active().is_none()
            || self
                .streams
                .as_ref()
                .is_none_or(|current| current.quality != code);
        self.quality = Some(code);
        self.dismiss_control_menu(window, cx);
        if reload {
            self.load(window, cx);
        }
    }

    fn quality_panel(
        &self,
        streams: &AvailableStreams,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let muted = rgb(palette.muted);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().text_color(muted).child("清晰度"))
            .children(streams.qualities.iter().map(|(code, label)| {
                let code = *code;
                player::menu_choice(
                    ("live-quality", code as usize),
                    streams.quality == code,
                    palette,
                    div().truncate().child(label.clone()),
                )
                .accessibility_label(label.clone())
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.select_keyboard_quality(Some(code), window, cx);
                }))
            }))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .pt_1()
                    .child(
                        player::menu_row(
                            Button::new("live-line-menu").label("播放线路"),
                            "network",
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(14.))
                                .text_color(muted),
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_control_panel(Panel::Lines, window, cx);
                        })),
                    ),
            )
    }

    fn line_panel(&self, streams: &AvailableStreams, palette: Palette, cx: &Context<Self>) -> Div {
        let preferred = self.preferred_cdn(cx);
        let current = self.current_cdn();
        let selected = self.cdn.host(preferred).filter(|host| {
            streams
                .endpoints
                .iter()
                .any(|endpoint| endpoint.host == *host)
        });
        let lines = CdnLines::new(
            streams
                .endpoints
                .iter()
                .map(|endpoint| endpoint.host.as_str()),
            &streams.probe,
        );
        let choose = |button: Button, choice: CdnChoice| {
            button.on_click(cx.listener(
                move |view, _, window, cx| {
                    let preferred = view.preferred_cdn(cx);
                    let reload = view.active().is_none()
                        || view.cdn.host(preferred) != choice.host(preferred)
                        || matches!(&choice, CdnChoice::Host(host) if view.current_cdn().is_some_and(|current| current != host));
                    view.cdn = choice.clone();
                    view.dismiss_control_menu(window, cx);
                    if reload {
                        view.load(window, cx);
                    }
                },
            ))
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                player::menu_row(
                    Button::new("live-lines-back").label("返回清晰度"),
                    "arrow-left",
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.open_control_panel(Panel::Stream, window, cx);
                })),
            )
            .child(choose(
                player::menu_choice(
                    "live-cdn-auto",
                    selected.is_none(),
                    palette,
                    div().child("自动选择线路"),
                )
                .accessibility_label("自动选择线路"),
                CdnChoice::Automatic,
            ))
            .children(
                lines
                    .choices(selected, preferred, palette)
                    .map(|(host, button)| choose(button, CdnChoice::Host(host.to_owned()))),
            )
            .child(lines.current_line(current, preferred, CdnKind::Live, palette, cx))
    }

    fn picture_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(FITS.map(|(fit, label)| {
                player::menu_choice(
                    ("live-fit", fit as usize),
                    fit == self.fit,
                    palette,
                    div().child(label),
                )
                .accessibility_label(label)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.fit = fit;
                    cx.notify();
                }))
            }))
    }

    fn display_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let prefs = self.prefs.live_display;
        let values = |id: &'static str,
                      label: &'static str,
                      suffix: &'static str,
                      current: u16,
                      choices: [u16; 4],
                      set: fn(&mut LiveDisplay, u16)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(label)
                .children(choices.map(|value| {
                    ui::button(
                        (id, value as usize),
                        &format!("{value}{suffix}"),
                        value == current,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_display(|prefs| set(prefs, value), cx)
                    }))
                }))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.message_error().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(error.to_owned())
            }))
            .child(values(
                "live-dm-opacity",
                "弹幕不透明度",
                "%",
                prefs.danmaku_opacity,
                [25, 50, 80, 100],
                |prefs, value| prefs.danmaku_opacity = value,
            ))
            .child(values(
                "live-dm-size",
                "弹幕字号",
                "",
                prefs.danmaku_size,
                [16, 22, 28, 34],
                |prefs, value| prefs.danmaku_size = value,
            ))
            .child(values(
                "live-dm-area",
                "弹幕显示区域",
                "%",
                prefs.danmaku_area,
                [25, 50, 75, 100],
                |prefs, value| prefs.danmaku_area = value,
            ))
            .child(values(
                "live-dm-duration",
                "弹幕滚动时长",
                " 秒",
                prefs.danmaku_duration,
                [4, 7, 10, 14],
                |prefs, value| prefs.danmaku_duration = value,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child("SuperChat")
                    .children(SuperChatDisplay::ALL.map(|(mode, label)| {
                        ui::button(
                            ("superchat-mode", mode as usize),
                            label,
                            prefs.super_chat == mode,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_display(|prefs| prefs.super_chat = mode, cx)
                        }))
                    }))
                    .child(
                        ui::button(
                            "superchat-fullscreen",
                            "全屏显示",
                            prefs.super_chat_fullscreen,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_display(
                                |prefs| {
                                    prefs.super_chat_fullscreen = !prefs.super_chat_fullscreen;
                                },
                                cx,
                            )
                        })),
                    ),
            )
            .child(values(
                "superchat-width",
                "SuperChat 全屏宽度",
                "",
                prefs.super_chat_width,
                [200, 280, 360, 420],
                |prefs, value| prefs.super_chat_width = value,
            ))
            .child(values(
                "superchat-opacity",
                "SuperChat 全屏不透明度",
                "%",
                prefs.super_chat_opacity,
                [30, 60, 90, 100],
                |prefs, value| prefs.super_chat_opacity = value,
            ))
            .child(values(
                "superchat-scale",
                "SuperChat 缩放",
                "%",
                prefs.super_chat_scale,
                [75, 100, 125, 150],
                |prefs, value| prefs.super_chat_scale = value,
            ))
    }

    fn info_panel(&self, palette: Palette) -> Div {
        player::statistics::body(self.active().map(|active| &active.status), None, palette)
    }

    fn share_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(self.url()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(copy_button(
                        "copy-live-link",
                        "复制直播间链接",
                        self.url(),
                        |button| {
                            button
                                .primary()
                                .text_size(px(13.))
                                .min_w(px(120.))
                                .min_h_8()
                        },
                    ))
                    .child(
                        ui::button("open-live-browser", "在浏览器中打开", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.dismiss_control_menu(window, cx);
                                cx.open_url(&view.url());
                            }),
                        ),
                    )
                    .child(copy_button(
                        "share-live-text",
                        "复制分享文案",
                        format!("{}\n{}", self.title(), self.url()),
                        |button| button.text_size(px(13.)).min_w(px(108.)).min_h_8(),
                    ))
                    .child(
                        ui::button("share-live-message", "分享至站内私信", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.dismiss_control_menu(window, cx);
                                window.dispatch_action(
                                    Box::new(ShareMessage(view.room_share_card())),
                                    cx,
                                );
                            }),
                        ),
                    ),
            )
    }
}

impl LiveView {
    pub(crate) fn mini_player(
        &self,
        available: [f32; 2],
        window: &Window,
        cx: &App,
    ) -> MiniPlayerContent {
        let notice = match self.state {
            State::Offline => Some("直播间未开播"),
            State::Failed(_) => Some("直播连接已结束"),
            _ => None,
        };
        MiniPlayerContent {
            stage: if notice.is_some() {
                div().size_full()
            } else {
                self.stage(
                    available,
                    false,
                    None,
                    FrameOutput::Window(window),
                    self.fit,
                    cx,
                )
            },
            notice,
            playback: self.mini_player_toggle(),
        }
    }
}

impl PipSource for LiveView {
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
    }

    fn pip_changed(&mut self, window: &Window, cx: &App) {
        self.sync_idle_sleep_inhibition(window, cx);
        self.sync_pip_menu(window, cx);
    }

    fn pip_window(&self) -> &PlayerWindow<Self> {
        &self.player_window
    }

    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self> {
        &mut self.player_window
    }

    fn playback_page_visible(&self) -> bool {
        self.surface == PlaybackSurface::Page
    }

    fn pip_focus(&self) -> &gpui_kit::FocusHandle {
        &self.focus
    }

    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]> {
        let active = self.active()?;
        self.frame.read(cx).current.as_ref()?;
        active.status.display_size
    }

    fn pip_content(&self, available: [f32; 2], window: &mut Window, cx: &App) -> PipContent {
        let playback = match &self.state {
            State::Active(active) if active.paused => Some(PipPlayback::Paused),
            State::Active(_) => Some(PipPlayback::Playing),
            _ if self.has_notice() => Some(PipPlayback::Notice),
            _ => None,
        };
        PipContent {
            stage: self.stage(
                available,
                false,
                None,
                self.player_window.pip_output(window),
                PictureFit::Stretch,
                cx,
            ),
            playback,
            danmaku: Some(self.prefs.live_display.danmaku),
            volume: self.active().map(|_| self.player_volume().level),
            timeline: None,
            can_refresh: true,
        }
    }

    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PipAction::PlayPause => self.toggle_pause(cx),
            PipAction::Pause => self.set_paused(true, cx),
            PipAction::ToggleMute => self.on_volume_action(VolumeAction::ToggleMute, window, cx),
            PipAction::VolumeStep(delta) => {
                self.on_volume_action(VolumeAction::Step(delta), window, cx)
            }
            PipAction::Skip(_) | PipAction::Seek(_) => {}
            PipAction::Refresh => self.load(window, cx),
            PipAction::ToggleDanmaku => self.toggle_danmaku(cx),
            PipAction::Dismiss => self.dismiss_notice(cx),
        }
    }

    fn pip_fullscreen(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window)
    }

    fn pip_keys(&mut self) -> &mut PressedKeys {
        &mut self.pressed_keys
    }

    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        _: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult {
        match shortcut {
            Shortcut::ComposeDanmaku if self.player_window.in_pip() => PipKeyResult::RestoreParent,
            _ if self.playback_key(shortcut, window, cx) => PipKeyResult::Handled,
            _ => PipKeyResult::Ignored,
        }
    }
}
