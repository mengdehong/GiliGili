use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Window,
    component::{
        Disableable, Icon, Selectable,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use media_core::{
    playback::{Mode, SEEK_SECONDS, Status},
    playlist::EndBehavior,
};

use ui_core::{actions::OpenSettings, navigation::SettingsSection as Section};

use ui_core::preferences::media::{AnimeScope, MediaChange};
use ui_core::services::CurrentSettings;
use ui_core::shortcuts::Shortcut;
use ui_kit::ui::{self, player::statistics};

use super::super::{FullscreenMode, Load, Playback, seek};
use super::{ControlLayout, ControlPanel, DetailView};

impl DetailView {
    pub(crate) fn stage_menu(
        &self,
        content: AnyElement,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let stage = div().id("player-stage-context").child(content);
        if self.controls_locked(window) {
            return stage.into_any_element();
        }
        let active = matches!(self.playback, Playback::Active { .. });
        let video = !self.media.audio_only;
        let can_capture = video && self.frame.read(cx).current.is_some();
        let can_copy = self.share_position().is_some();
        let repeat = self.end_behavior() == Some(EndBehavior::RepeatCurrent);
        let detach = self.can_detach(cx);
        let can_in_app = video && !self.is_player_fullscreen(window);
        let view = cx.weak_entity();
        stage.context_menu(move |menu, window, cx| {
            let _ = view.update(cx, |view, cx| {
                view.close_control_panel();
                view.show_controls(window, cx);
                cx.notify();
            });
            let row = |label, icon, enabled: bool, action: fn(&mut DetailView, &mut Window, &mut Context<DetailView>)| {
                let view = view.clone();
                PopupMenuItem::new(label)
                    .disabled(!enabled)
                    .icon(Icon::empty().path(format!("iconoir/{icon}.svg")))
                    .on_click(move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| action(view, window, cx));
                    })
            };
            let menu = menu.item(ui_kit::ui::feedback::copy_menu_item(row(
                "复制当前时间点链接", "copy", can_copy, |view, _, cx| {
                    if let Some(link) = view.time_link() {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(link.to_url().to_string()));
                    }
                },
            )))
            .item(row("截取当前帧", "camera", can_capture, DetailView::take_screenshot))
            .separator()
            .item(row("顺时针旋转 90°", "rotate-cw", video, |view, _, cx| view.rotate_clockwise(cx)))
            .item(row("单集循环", "repeat", active, |view, _, cx| view.toggle_repeat(cx)).checked(repeat))
            .item(row(statistics::title(!video), "chart-pie", active, |view, window, cx| {
                view.open_control_panel(ControlPanel::Info, window, cx);
            }));
            let menu = if video {
                menu.separator().item(row("独立窗口播放", "external-link", detach, DetailView::detach_player))
            } else { menu };
            if can_in_app {
                menu.item(row(
                    "应用内全屏", "expand", true, |view, window, cx| {
                        view.change_fullscreen(FullscreenMode::InApp, window, cx)
                    },
                ))
            } else { menu }
        }).into_any_element()
    }

    fn detach_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_control_panel();
        window.focus(&self.focus, cx);
        window.dispatch_action(Box::new(ui_core::actions::DetachPlayer), cx);
    }

    pub(super) fn tools_menu(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        width: f32,
        layout: ControlLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (super::Control, impl IntoElement) {
        let theater_available = self.theater_available(window);
        let compact = layout == ControlLayout::Compact;
        let scale = cx.global::<CurrentSettings>().0.scale().max(1.);
        let tools_width = 260. * scale;
        let active = self.control_menu.active();
        let tools = |width, content| (ControlPanel::Tools, width, content);
        let (trigger, panel_width, content) = match active {
            Some(ControlPanel::Tools) => tools(
                tools_width,
                Some(self.session_tools(status, fullscreen, theater_available, layout, window, cx)),
            ),
            Some(ControlPanel::Picture) => tools(tools_width, Some(self.picture_options(cx))),
            Some(ControlPanel::OtherTools | ControlPanel::Seek) => {
                tools(tools_width, Some(self.other_tools(status, fullscreen, theater_available, cx)))
            }
            Some(ControlPanel::Timer) => tools(300., Some(div().child(self.timer.clone()))),
            Some(ControlPanel::Queue) => tools(tools_width, Some(self.queue_options(cx))),
            Some(ControlPanel::Translation) => tools(295., Some(self.translation_options(cx))),
            Some(ControlPanel::Info) => tools(
                statistics::WIDTH * scale,
                Some(self.statistics(
                    cx.listener(|view, _, window, cx| {
                        view.open_control_panel(ControlPanel::Tools, window, cx)
                    }),
                    cx,
                )),
            ),
            Some(ControlPanel::Segments) => {
                tools(self.segment_panel_width() * scale, self.segment_panel(cx))
            }
            Some(ControlPanel::DanmakuOptions) => {
                tools(316., Some(self.render_danmaku_settings(fullscreen, window, cx)))
            }
            Some(ControlPanel::DanmakuList) => tools(420., self.danmaku_list(None, cx)),
            Some(ControlPanel::Quality | ControlPanel::Cdn) if compact => {
                (ControlPanel::Quality, tools_width, self.stream_options(cx))
            }
            Some(ControlPanel::Speed) if compact => {
                (ControlPanel::Speed, super::speed::WIDTH * scale, Some(self.speed_options(cx)))
            }
            Some(ControlPanel::Subtitles | ControlPanel::SubtitleList) if layout.compact() => {
                let (width, content) = self.subtitle_panel(window, cx);
                (ControlPanel::Subtitles, width, content)
            }
            _ => tools(tools_width, None),
        };
        let content = content.map(|body| {
            if self.keyboard_picker.is_some()
                || matches!(
                    active,
                    Some(
                        ControlPanel::Tools
                            | ControlPanel::Info
                            | ControlPanel::Cdn
                            | ControlPanel::SubtitleList
                    )
                )
            {
                return body;
            }
            let title = match active {
                Some(ControlPanel::Picture) => "画面调整",
                Some(ControlPanel::Queue) => "播放顺序与循环",
                Some(ControlPanel::Segments) if self.editing_segments() => "提交片段",
                Some(ControlPanel::Segments) => "空降片段",
                _ => "返回播放工具",
            };
            let back = self.menu_row(
                Button::new("tools-back")
                    .label(title)
                    .accessibility_label("返回播放工具")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_control_panel(ControlPanel::Tools, window, cx);
                    })),
                "chevron-left",
                None,
                cx,
            );
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().flex().items_center().child(back.flex_1().min_w_0()).when(
                    active == Some(ControlPanel::Segments),
                    |row| {
                        row.child(
                            ui::player::menu_action(Button::new("close-segment-panel"))
                                .ghost()
                                .w(ui::player::MENU_ROW_HEIGHT)
                                .icon(Icon::empty().path("iconoir/xmark.svg"))
                                .accessibility_label("关闭空降片段")
                                .tooltip("关闭空降片段")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.dismiss_control_menu(window, cx)
                                })),
                        )
                    },
                ))
                .child(body)
        });
        let (face, gear) = self.hud_target(
            "playback-settings",
            ui_nsh_widgets::icons::SETTINGS,
            "本场播放工具",
            None,
            cx,
        );
        let gear = gear.when_some(self.danmaku_compose_trigger().filter(|_| compact), |gear, focus| {
            gear.track_focus(focus)
        });
        (
            face,
            self.control_popover(
                "player-controls-menu",
                trigger,
                gear,
                width.min(panel_width),
                content,
                cx,
            ),
        )
    }

    pub fn statistics(
        &self,
        back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        statistics::Panel {
            status: match &self.playback {
                Playback::Active { status, .. } => Some(status),
                _ => None,
            },
            media_id: self.statistics_media_id(),
            mode: Mode::vod(self.media.audio_only),
            rates: if self.media.audio_only {
                Default::default()
            } else {
                self.frame.read(cx).rates(self.danmaku.fps(cx))
            },
        }
        .render(
            self.palette.player(),
            back,
            cx.listener(|view, _, window, cx| {
                if view.media.audio_only
                    && let Some(start) = view.selection_start()
                {
                    view.restart_at(start, None, window, cx);
                } else {
                    view.reload_video(window, cx);
                }
            }),
            cx,
        )
    }

    fn statistics_media_id(&self) -> Option<String> {
        if self.playback_kind().is_local_file() {
            return None;
        }
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let cid = self
            .interaction
            .active_cid()
            .or_else(|| video.start.as_ref().ok().map(|start| start.cid))?;
        Some(format!("{} · CID {cid}", video.detail.bvid))
    }

    fn tool_submenu(
        &self,
        button: Button,
        icon: &'static str,
        shortcut: Option<Shortcut>,
        panel: ControlPanel,
        summary: Option<String>,
        cx: &Context<Self>,
    ) -> Button {
        self.menu_row(
            button.on_click(cx.listener(move |view, _, window, cx| {
                view.open_control_panel(panel, window, cx);
            })),
            icon,
            shortcut,
            cx,
        )
        .when_some(summary, |row, text| {
            row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(self.palette.player().muted))
                    .child(text),
            )
        })
        .child(Icon::empty().path("iconoir/chevron-right.svg").size(ui::rem(14.)))
    }

    fn session_tools(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        theater_available: bool,
        layout: ControlLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        use ui_nsh_widgets::{
            icons,
            player::{ToolEntry, RETURN},
        };
        let video = !self.media.audio_only;
        let mut tools = SessionTools::default();
        let copy_id = "fullscreen-copy-link";
        let copy = if fullscreen && video {
            self.external_video_link().map(|link| {
                let link = self.share_link(self.selected_part(), None).unwrap_or_else(|| {
                    let mut link = link.clone();
                    link.start = None;
                    link
                });
                (
                    link.to_url().to_string(),
                    ui::feedback::Feedback::for_control(copy_id, window, cx),
                )
            })
        } else {
            None
        };
        let action = |entry: ToolEntry, shortcut: Option<Shortcut>| {
            let key = shortcut.and_then(|key| self.shortcut_label(key, cx));
            let target = ui::player::menu_button(Button::new(entry.id))
                .accessibility_label(entry.label.clone())
                .disabled(!entry.enabled);
            (entry, key, target)
        };
        let submenu = |tools: &mut SessionTools, entry: ToolEntry, key, panel| {
            let (entry, key, target) = action(entry, key);
            tools.push(
                entry,
                key,
                target.on_click(cx.listener(move |view, _, window, cx| {
                    view.open_control_panel(panel, window, cx);
                })),
            );
        };
        if video {
            let (entry, key, target) = action(
                ToolEntry::action("detach-player", RETURN, "独立窗口播放")
                    .disabled(!self.can_detach(cx)),
                None,
            );
            tools.push(
                entry,
                key,
                target.on_click(cx.listener(|view, _, window, cx| view.detach_player(window, cx))),
            );
            if let Some(button) = self.audio_mode_button(cx) {
                tools.native(self.menu_row(button, "sound-high", Some(Shortcut::AudioOnly), cx));
            }
            tools.divider();
        }
        let repeat = self.end_behavior() == Some(EndBehavior::RepeatCurrent);
        let (entry, key, target) = action(
            ToolEntry::toggle("repeat-current", icons::REPEAT, "单集循环", repeat),
            Some(Shortcut::Repeat),
        );
        tools.push(
            entry,
            key,
            target
                .selected(repeat)
                .toggled(repeat)
                .on_click(cx.listener(|view, _, _, cx| view.toggle_repeat(cx))),
        );
        if self.episode_step_available() || self.media.audio_only {
            submenu(
                &mut tools,
                ToolEntry::submenu(
                    "queue-options",
                    icons::LIST,
                    "播放顺序与循环",
                    Some(self.queue_summary()),
                ),
                None,
                ControlPanel::Queue,
            );
        }
        let timer = self.timer.read(cx).remaining_label().unwrap_or_else(|| "未开启".into());
        submenu(
            &mut tools,
            ToolEntry::submenu("sleep-timer", icons::CLOCK, "定时关闭", Some(timer)),
            None,
            ControlPanel::Timer,
        );
        tools.divider();
        if video {
            submenu(
                &mut tools,
                ToolEntry::submenu(
                    "picture-options",
                    icons::FRAME,
                    "画面调整",
                    Some(self.picture.summary()),
                ),
                None,
                ControlPanel::Picture,
            );
        }
        if let Some(notice) = self.segment_notice(cx)
            && let Some(button) = self.segments_button(cx)
        {
            tools.native(self.menu_row(button.tooltip(notice.message()), "list-video", None, cx));
        }
        if video && (!fullscreen || self.options.show_screenshot) {
            tools.native(
                self.menu_row(
                    self.screenshot_button(cx)
                        .label("截取当前帧")
                        .disabled(status.is_none()),
                    "camera",
                    Some(Shortcut::Screenshot),
                    cx,
                ),
            );
        }
        submenu(
            &mut tools,
            ToolEntry::submenu("playback-information", icons::STATS, "播放统计", None)
                .disabled(status.is_none()),
            Some(Shortcut::Stats),
            ControlPanel::Info,
        );
        if let Some((url, feedback)) = copy {
            let (entry, key, target) = action(
                ToolEntry::action(copy_id, icons::COPY, feedback.read(cx).copied_label("复制视频链接")),
                None,
            );
            tools.push(
                entry,
                key,
                target.on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.clone()));
                    feedback.update(cx, |feedback, cx| feedback.show(cx));
                }),
            );
        }
        submenu(
            &mut tools,
            ToolEntry::submenu("other-player-actions", icons::MORE_HORIZ, "更多操作", None),
            None,
            ControlPanel::OtherTools,
        );
        tools.divider();
        let (entry, key, target) = action(
            ToolEntry::action("open-player-preferences", icons::SETTINGS, "播放器设置…"),
            None,
        );
        tools.push(
            entry,
            key,
            target.on_click(cx.listener(|view, _, window, cx| {
                view.close_control_panel();
                window.dispatch_action(Box::new(OpenSettings::Section(Section::Playback)), cx);
                cx.notify();
            })),
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(layout.compact(), |panel| {
                panel.child(self.overflow_tools(
                    status.is_some(),
                    fullscreen,
                    theater_available,
                    layout == ControlLayout::CompactMedia,
                    cx,
                ))
            })
            .child(ui::nsh_host::Surface {
                id: "session-tools".into(),
                model: tools.menu,
                palette: self.palette.player(),
                slots: tools.slots,
            })
    }

    fn overflow_tools(
        &self,
        playing: bool,
        fullscreen: bool,
        theater_available: bool,
        compact_navigation: bool,
        cx: &Context<Self>,
    ) -> Div {
        let submenu = |id, label, icon, shortcut, panel| {
            self.tool_submenu(ui::button(id, label, false), icon, shortcut, panel, None, cx)
        };
        let video = !self.media.audio_only;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_1()
            .border_b_1()
            .border_color(rgb(self.palette.player().border))
            .when(!compact_navigation, |menu| {
                menu.children(self.stream_kind().map(|label| {
                    submenu(
                        "overflow-quality",
                        label,
                        "image",
                        Some(Shortcut::Quality),
                        ControlPanel::Quality,
                    )
                }))
                .child(submenu(
                    "overflow-speed",
                    "播放倍速",
                    "flash",
                    None,
                    ControlPanel::Speed,
                ))
            })
            .when(video, |menu| {
                menu.child(submenu(
                    "overflow-subtitles",
                    "字幕 (CC)",
                    "closed-captions-tag",
                    self.captions_available().then_some(Shortcut::Captions),
                    ControlPanel::Subtitles,
                ))
            })
            .when(compact_navigation && self.danmaku_compose_trigger().is_some(), |menu| {
                menu.child(
                    self.menu_row(
                        ui::button("overflow-danmaku-toggle", self.danmaku_toggle_label(), false)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_danmaku(cx))),
                        "chat-lines",
                        Some(Shortcut::Danmaku),
                        cx,
                    ),
                )
                .child(submenu(
                    "overflow-danmaku-settings",
                    "弹幕设置",
                    "sliders-horizontal",
                    None,
                    ControlPanel::DanmakuOptions,
                ))
            })
            .when(!compact_navigation && self.has_danmaku_toolbar(), |menu| {
                menu.child(
                    self.menu_row(
                        ui::button("overflow-compose-danmaku", "输入弹幕", false)
                            .disabled(self.danmaku_compose_trigger().is_none())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.focus_danmaku_input(window, cx);
                            })),
                        "pencil",
                        Some(Shortcut::ComposeDanmaku),
                        cx,
                    ),
                )
            })
            .when(video && !fullscreen, |menu| {
                menu.child(
                    self.menu_row(
                        ui::button("overflow-pip", "小窗", false).disabled(!playing).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.close_control_panel();
                                view.enter_pip(window, cx);
                                cx.notify();
                            }),
                        ),
                        "window-restore",
                        Some(Shortcut::Pip),
                        cx,
                    ),
                )
            })
            .when(theater_available, |menu| {
                let label = if self.layout.is_theater() {
                    "退出影院模式"
                } else {
                    "影院模式"
                };
                menu.child(
                    self.menu_row(
                        ui::button("overflow-theater", label, false)
                            .selected(self.layout.is_theater())
                            .toggled(self.layout.is_theater())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_theater(window, cx);
                            })),
                        "media-video",
                        Some(Shortcut::Theater),
                        cx,
                    ),
                )
            })
    }

    fn anime_repair_button(&self, status: Option<&Status>, cx: &Context<Self>) -> Option<Button> {
        use media_core::playback::{DynamicRange, SuperResolution};
        let scope = self.anime_scope(cx)?;
        let enabled = self.media_prefs.anime_repair.contains(&scope);
        let target = match scope {
            AnimeScope::Season(_) => "本季",
            AnimeScope::Collection(_) => "本合集",
        };
        let hdr = status
            .and_then(|s| s.info.as_ref()?.video.as_ref()?.color.dynamic_range)
            .is_some_and(|range| range != DynamicRange::Sdr);
        let note = if hdr {
            "HDR 跳过"
        } else if enabled && !matches!(self.super_resolution(cx), SuperResolution::ClassicAnime(_)) {
            "本次停用"
        } else {
            target
        };
        let button = ui::button("classic-anime", "老番修复", false)
            .selected(enabled)
            .toggled(enabled)
            .tooltip("高于 720p 时先降采样至 720p，再修复线条并按需超分。")
            .on_click(cx.listener(move |view, _, _, cx| {
                if view.anime_scope(cx) == Some(scope) {
                    cx.emit(MediaChange::AnimeRepair(scope, !enabled));
                }
            }));
        Some(
            self.menu_row(button, "clapperboard", None, cx)
                .child(div().text_xs().text_color(rgb(self.palette.player().muted)).child(note))
                .when(enabled, |button| {
                    button.child(Icon::empty().path("iconoir/check.svg").size(ui::rem(14.)))
                }),
        )
    }

    fn other_tools(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        theater_available: bool,
        cx: &Context<Self>,
    ) -> Div {
        let row = |button, icon, shortcut| self.menu_row(button, icon, shortcut, cx);
        let button = |id, label| ui_kit::ui::button(id, label, false);
        let group = || div().flex().flex_col().gap(px(1.));
        let has_video = !self.media.audio_only;
        let can_list = has_video && self.playback_kind().supports_online_danmaku();
        div()
            .flex()
            .flex_col()
            .child(
                group()
                    .when(status.is_some(), |group| {
                        let buttons = [
                            ("rewind", "快退", "skip-prev", Shortcut::SeekBackward, -SEEK_SECONDS),
                            ("forward", "快进", "skip-next", Shortcut::SeekForward, SEEK_SECONDS),
                        ]
                        .map(|(id, direction, icon, shortcut, delta)| {
                            let label = format!("{direction} {} 秒", delta.abs());
                            let button = ui::button(id, &label, false).on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.close_control_panel();
                                    view.seek(delta, cx);
                                    view.show_controls(window, cx);
                                    cx.notify();
                                },
                            ));
                            row(button, icon, Some(shortcut))
                        });
                        group.children(buttons)
                    })
                    .when(status.is_some_and(seek::can_seek), |group| group.child(self.seek_row(cx)))
                    .children(status.and_then(|status| self.chapter_button(status, cx)))
                    .children(
                        self.segment_notice(cx)
                            .is_none()
                            .then(|| self.segments_button(cx))
                            .flatten()
                            .map(|button| row(button, "list-video", None)),
                    )
                    .children(self.manual_segment_button(cx).map(|button| {
                        row(
                            button,
                            "skip-next",
                            self.manual_skip_available().then_some(Shortcut::SkipSegment),
                        )
                    }))
                    .when(
                        can_list && (fullscreen || (theater_available && self.layout.is_theater())),
                        |group| group.child(row(self.danmaku_list_button(cx), "chat-lines", None)),
                    )
                    .children(
                        self.translation_button(cx)
                            .map(|button| row(button, "sound-high", Some(Shortcut::AudioOnly))),
                    ),
            )
            .child(
                group()
                    .mt_1()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(self.palette.player().border))
                    .when(has_video, |group| group.children(self.anime_repair_button(status, cx)))
                    .when(fullscreen, |group| {
                        group.child(row(
                            button("lock-controls", "锁定控件").on_click(
                                cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                            ),
                            "shield",
                            Some(Shortcut::Lock),
                        ))
                    })
                    .when(!fullscreen && has_video, |group| {
                        group.children(self.player_pin_button(cx)).child(row(
                            button("in-app-fullscreen", "应用内全屏").on_click(cx.listener(
                                |view, _, window, cx| {
                                    view.change_fullscreen(FullscreenMode::InApp, window, cx)
                                },
                            )),
                            "expand",
                            None,
                        ))
                    }),
            )
            .when(fullscreen && has_video && self.options.show_interactions, |menu| {
                let dislike = self.fullscreen_dislike_button(cx);
                let subscription = self.collection_subscription(cx);
                menu.children((dislike.is_some() || subscription.is_some()).then(|| {
                    group()
                        .mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(self.palette.player().border))
                        .children(dislike.map(|button| row(button, "thumbs-down", None)))
                        .children(subscription.map(|button| row(button, "bookmark", None)))
                }))
            })
            .when(has_video && self.playback_kind().supports_cast(), |menu| {
                menu.child(
                    group()
                        .mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(self.palette.player().border))
                        .children(self.cast_buttons(cx).map(|button| row(button, "media-video", None))),
                )
            })
    }
}

#[derive(Default, PartialEq)]
struct ToolMenu(Vec<ui_nsh_widgets::player::MenuRow>);
impl ui::nsh_host::Widget for ToolMenu {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        ui_nsh_widgets::player::tools_list(&self.0, ui::nsh_host::desktop_scale(), |i| {
            ui::nsh_host::slot(i).absolute().inset_0().size_full()
        })
    }
}

#[derive(Default)]
struct SessionTools {
    menu: ToolMenu,
    slots: Vec<AnyElement>,
}
impl SessionTools {
    fn push(&mut self, entry: ui_nsh_widgets::player::ToolEntry, key: Option<String>, button: Button) {
        self.menu.0.push(ui_nsh_widgets::player::MenuRow::Entry(entry, key));
        self.slots.push(button.into_any_element());
    }
    fn divider(&mut self) {
        self.menu.0.push(ui_nsh_widgets::player::MenuRow::Entry(
            ui_nsh_widgets::player::ToolEntry::divider(),
            None,
        ));
    }
    fn native(&mut self, button: Button) {
        self.menu.0.push(ui_nsh_widgets::player::MenuRow::Native);
        self.slots.push(button.into_any_element());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Render, TestAppContext, TestDispatcher, point};
    use ui_nsh_widgets::{icons, player::ToolEntry};
    struct Tools {
        last: &'static str,
    }
    impl Render for Tools {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut tools = SessionTools::default();
            for (id, label) in [("timer", "定时关闭"), ("stats", "播放统计")] {
                if id == "stats" {
                    tools.divider();
                }
                let target = ui::player::menu_button(Button::new(id))
                    .accessibility_label(label)
                    .on_click(cx.listener(move |view, _, _, _| view.last = id));
                tools.push(ToolEntry::submenu(id, icons::CLOCK, label, None), None, target);
            }
            div().w(px(240.)).child(ui::nsh_host::Surface {
                id: "tools".into(),
                model: tools.menu,
                palette: ui::Palette::DARK,
                slots: tools.slots,
            })
        }
    }
    #[test]
    fn divider_does_not_consume_the_next_submenu_action() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (view, cx) = app.add_window_view(|_, _| Tools { last: "" });
        cx.run_until_parked();
        for (y, expected) in [(12., "timer"), (54., "stats")] {
            cx.simulate_click(point(px(40.), px(y)), Default::default());
            cx.update(|_, cx| assert_eq!(view.read(cx).last, expected));
        }
    }
}
