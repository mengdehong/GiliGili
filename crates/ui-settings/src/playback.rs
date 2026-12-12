use ui_core::services::DataWork;

use app_core::{
    accounts::{Identity, Purpose},
    history::PlaybackSettings,
    system_media::MediaTrackButtons,
};
use gpui_kit::{
    AnyElement, Context, Div,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rems, rgb,
};
use media_core::playback::{
    DEFAULT_RATES, HoldRate, PlayerOptions, ProgressStyle, SubtitleOptions, SubtitlePolicy,
};

use media_core::playlist::EndBehavior;

use crate::{
    LocalHistory, SettingsView,
    preferences::media::{PlaybackLayout, PlaybackLayouts, SystemMedia},
    ui::{
        self, Palette,
        player::{rate_label, subtitles::caption as subtitle_caption},
    },
};

use crate::ui::settings::{CONTROL_HEIGHT, CONTROL_RADIUS, control_border, hint, settings_switch};

use super::{
    Card,
    controls::{choice, numeric_input, segmented, segmented_control, step_control},
};

type Row = (Card, &'static str, &'static str, AnyElement);

const LAYOUT_TITLE: &str = "默认播放布局";
const LAYOUT_CHOICES: [(PlaybackLayout, &str); 2] =
    [(PlaybackLayout::Standard, "标准"), (PlaybackLayout::Theater, "影院")];
type LayoutField = fn(&mut PlaybackLayouts) -> &mut PlaybackLayout;
const LAYOUT_FIELDS: [(&str, &str, LayoutField); 3] = [
    ("video-layout", "视频", |layouts| &mut layouts.video),
    ("bangumi-layout", "番剧与影视", |layouts| &mut layouts.bangumi),
    ("live-layout", "直播", |layouts| &mut layouts.live),
];

pub(super) fn matches_layout(title: &str, query: &str) -> bool {
    title == LAYOUT_TITLE
        && (LAYOUT_FIELDS.iter().any(|(_, label, _)| label.contains(query))
            || LAYOUT_CHOICES.iter().any(|(_, label)| label.contains(query))
            || ["默认播放模式", "影院模式", "标准模式"]
                .iter()
                .any(|label| label.contains(query)))
}

#[derive(Default)]
pub(super) struct PlayerRows {
    pub(super) rows: Vec<Row>,
    pub(super) custom_rates: Option<(AnyElement, AnyElement)>,
}

type Flag = (Card, &'static str, bool, PlayerFlag);
type PlayerFlag = fn(&mut PlayerOptions) -> &mut bool;
type SubtitleNumber = (
    &'static str,
    u16,
    (u16, u16),
    u16,
    &'static str,
    fn(&mut SubtitleOptions) -> &mut u16,
);

impl SettingsView {
    fn playback_layout_row(&self, cx: &Context<Self>) -> Row {
        let mut layouts = self.settings.media.layouts;
        let controls = LAYOUT_FIELDS.map(|(id, label, field)| {
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(div().text_sm().child(label))
                .child(segmented(
                    id,
                    LAYOUT_CHOICES,
                    *field(&mut layouts),
                    move |view, layout, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            *field(&mut settings.media.layouts) = layout
                        })
                    },
                    cx,
                ))
        });
        (
            Card::PlaybackBehavior,
            LAYOUT_TITLE,
            "下次打开播放页时生效。播放时切换布局仅影响当前页面。",
            div().flex().flex_col().gap_1().children(controls).into_any_element(),
        )
    }

    pub(super) fn playback_rows(&self, palette: Palette, cx: &Context<Self>) -> PlayerRows {
        const MINI_PLAYER: &str = "返回首页时在小窗继续播放";
        const WATCH_SYNC: &str = "同步观看记录到 B 站";
        const SCROLL_MINI_PLAYER: &str = "滚动播放页时显示迷你播放器";
        let mini_player_row = (
            Card::PlaybackBehavior,
            MINI_PLAYER,
            "从视频或直播直接返回首页时，在应用内右下角继续播放。关闭此设置会停止当前小窗播放。",
            self.settings_toggle(
                "home-mini-player",
                MINI_PLAYER,
                self.settings.media.home_mini_player,
                |settings| &mut settings.media.home_mini_player,
                cx,
            )
            .into_any_element(),
        );
        let scroll_mini_player_row = (
            Card::PlaybackBehavior,
            SCROLL_MINI_PLAYER,
            "视频向上滚出一半时显示小窗，回到视频时自动收起。",
            self.settings_toggle(
                "scroll-mini-player",
                SCROLL_MINI_PLAYER,
                self.settings.media.scroll_mini_player,
                |settings| &mut settings.media.scroll_mini_player,
                cx,
            )
            .into_any_element(),
        );
        let target = self.account_view.read(cx).snapshot().ok().and_then(|accounts| {
            let identity = accounts.selected(Purpose::History);
            matches!(identity, Identity::Saved(_)).then(|| accounts.label(identity))
        });
        let watch_sync_enabled = self.settings.watch_sync_enabled();
        let target =
            target.map_or_else(|| "未选择观看记录账号".to_owned(), |name| format!("同步至 {name}"));
        let watch_sync_row = (
            Card::PlaybackBehavior,
            WATCH_SYNC,
            "将后续播放进度同步至 B 站，关闭后仍保留本机续播",
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .child(
                    settings_switch("watch-sync-enabled", WATCH_SYNC, watch_sync_enabled, cx).on_change(
                        cx.listener(|view, &enabled, _, cx| {
                            view.settings_error = crate::watch_sync::set_enabled(enabled, cx).err();
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    hint(target, cx)
                        .max_w(rems(14.))
                        .text_right()
                        .when(!watch_sync_enabled, |label| label.invisible()),
                )
                .into_any_element(),
        );
        let store = cx.global::<LocalHistory>().store();
        let options = store
            .as_ref()
            .map_err(|error| (*error).clone())
            .and_then(|store| store.player_options().map_err(|error| error.to_string()));
        let playback_settings =
            store.and_then(|store| store.playback_settings().map_err(|error| error.to_string()));
        let seek_row = match playback_settings {
            Ok(settings) => self.seek_row(settings, cx),
            Err(error) => (
                Card::PlaybackBehavior,
                "单次快进 / 快退",
                "",
                ui::notice(palette, "无法读取快进 / 快退设置", Some(&error)).into_any_element(),
            ),
        };
        let options = match options {
            Ok(options) => options,
            Err(error) => {
                let mut rows = vec![
                    watch_sync_row,
                    self.playback_layout_row(cx),
                    mini_player_row,
                    scroll_mini_player_row,
                    seek_row,
                ];
                rows.extend([Card::PlaybackBehavior, Card::Subtitles].map(|card| {
                    (
                        card,
                        "播放器偏好",
                        "",
                        ui::notice(palette, "无法读取播放器偏好", Some(&error)).into_any_element(),
                    )
                }));
                return PlayerRows { rows, ..PlayerRows::default() };
            }
        };
        let flags: [Flag; 5] = [
            (Card::PlaybackBehavior, "进入详情页自动播放", options.autoplay, |o| {
                &mut o.autoplay
            }),
            (
                Card::PlaybackBehavior,
                "最小化时暂停，恢复窗口后继续播放",
                options.pause_hidden,
                |o| &mut o.pause_hidden,
            ),
            (
                Card::PlaybackBehavior,
                "倒序播放从倒序首集开始",
                options.reverse_from_first,
                |o| &mut o.reverse_from_first,
            ),
            (
                Card::PlaybackFullscreen,
                "开始播放时进入全屏",
                options.enter_fullscreen,
                |o| &mut o.enter_fullscreen,
            ),
            (
                Card::PlaybackFullscreen,
                "播放结束时退出全屏",
                options.exit_fullscreen,
                |o| &mut o.exit_fullscreen,
            ),
        ];
        let mut rows = Vec::from(flags.map(|(card, label, value, field)| {
            (
                card,
                label,
                "",
                settings_switch(label, label, value, cx)
                    .on_change(cx.listener(move |view, &checked, _, cx| {
                        view.edit_player_options(cx, |options| *field(options) = checked);
                    }))
                    .into_any_element(),
            )
        }));
        rows.insert(0, self.playback_layout_row(cx));
        rows.insert(0, watch_sync_row);
        rows.extend([mini_player_row, scroll_mini_player_row]);
        let end_behaviors = [
            (None, "按播放入口"),
            (Some(EndBehavior::Stop), "暂停"),
            (Some(EndBehavior::Advance), "顺序播放"),
            (Some(EndBehavior::RepeatCurrent), "单集循环"),
            (Some(EndBehavior::RepeatList), "列表循环"),
            (Some(EndBehavior::Related), "连播推荐"),
        ];
        if let Some(current) = end_behaviors
            .iter()
            .copied()
            .find(|(value, _)| *value == options.end_behavior)
        {
            rows.push((
                Card::PlaybackBehavior,
                "播完后",
                "",
                choice(
                    "playback-end-behavior",
                    "播完后",
                    end_behaviors,
                    current,
                    |view, value, _, cx| {
                        view.edit_player_options(cx, |options| options.end_behavior = value);
                    },
                    cx,
                )
                .into_any_element(),
            ));
        }
        rows.push(seek_row);
        rows.push(self.hold_speed_row(&options, cx));
        rows.extend(self.control_rows(&options, palette, cx));
        rows.push(self.default_speed_row(&options, cx));
        rows.extend(self.subtitle_rows(options.subtitles, palette, cx));
        PlayerRows {
            rows,
            custom_rates: Some(self.custom_rates(&options, cx)),
        }
    }

    pub(super) fn system_media_rows(&self, options: SystemMedia, cx: &Context<Self>) -> [Row; 4] {
        const ENABLED: &str = "接入系统媒体控制";
        const PRIVATE: &str = "隐藏封面与标题";
        const DISCONNECT: &str = "音频设备断开时自动暂停";
        let card = Card::SystemMedia;
        let choices = [MediaTrackButtons::Episodes, MediaTrackButtons::Seek];
        [
            (
                card,
                ENABLED,
                "在控制中心与锁屏显示播放状态，支持键盘媒体键及耳机按键控制",
                settings_switch("system-media-enabled", ENABLED, options.enabled, cx)
                    .on_change(cx.listener(|view, &value, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.system_media.enabled = value
                        });
                    }))
                    .into_any_element(),
            ),
            (
                card,
                PRIVATE,
                "在系统媒体卡片中隐藏封面与视频标题，避免锁屏或共享屏幕时暴露观看内容",
                settings_switch("system-media-privacy", PRIVATE, options.hide_metadata, cx)
                    .disabled(!options.enabled)
                    .on_change(cx.listener(|view, &value, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.system_media.hide_metadata = value
                        });
                    }))
                    .into_any_element(),
            ),
            (
                card,
                "媒体键「上一曲 / 下一曲」",
                "切换分P或播放列表；无队列时自动转为快进/快退",
                segmented_control(
                    "system-media-track-buttons",
                    ["切换选集", "快进快退"],
                    choices.iter().position(|choice| *choice == options.track_buttons),
                    !options.enabled,
                    cx.listener(move |view, &index, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.system_media.track_buttons = choices[index]
                        });
                    }),
                    cx,
                )
                .into_any_element(),
            ),
            (
                card,
                DISCONNECT,
                if cfg!(target_os = "linux") {
                    "当前仅在 macOS 和 Windows 上支持断开检测"
                } else {
                    "拔出耳机或蓝牙音频断连时自动暂停，防止声音意外外放"
                },
                settings_switch("audio-disconnect-pause", DISCONNECT, options.pause_on_disconnect, cx)
                    .disabled(cfg!(target_os = "linux"))
                    .on_change(cx.listener(|view, &value, window, cx| {
                        view.edit_settings(window, cx, |settings| {
                            settings.media.system_media.pause_on_disconnect = value
                        });
                    }))
                    .into_any_element(),
            ),
        ]
    }

    fn seek_row(&self, settings: PlaybackSettings, cx: &Context<Self>) -> Row {
        (
            Card::PlaybackBehavior,
            "单次快进 / 快退",
            "双击左侧快退，中间切换全屏，右侧快进。两侧双击与快进 / 快退快捷键共用此时长。",
            segmented(
                "seek-seconds",
                [(5, "5 秒"), (10, "10 秒"), (15, "15 秒")],
                settings.seek_seconds,
                |view, seek_seconds, _, cx| view.save_seek_seconds(seek_seconds, cx),
                cx,
            )
            .into_any_element(),
        )
    }

    fn control_rows(&self, options: &PlayerOptions, palette: Palette, cx: &Context<Self>) -> [Row; 3] {
        let buttons: [(_, _, _, _, PlayerFlag); 2] = [
            (
                "fullscreen-interactions",
                "互动",
                "全屏显示互动按钮",
                options.show_interactions,
                |o| &mut o.show_interactions,
            ),
            (
                "fullscreen-screenshot",
                "截图",
                "全屏显示截图按钮",
                options.show_screenshot,
                |o| &mut o.show_screenshot,
            ),
        ];
        [
            (
                Card::PlaybackFullscreen,
                "全屏附加按钮",
                "",
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .children(buttons.map(|(id, label, name, selected, field)| {
                        ui::chip(id, label, selected, palette)
                            .secondary()
                            .outline()
                            .h(CONTROL_HEIGHT)
                            .w(rems(5.))
                            .accessibility_label(name)
                            .toggled(selected)
                            .when(selected, |button| button.icon(IconName::Check))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_player_options(cx, |options| {
                                    let enabled = field(options);
                                    *enabled = !*enabled;
                                });
                            }))
                    }))
                    .into_any_element(),
            ),
            (
                Card::PlaybackBehavior,
                "控件自动隐藏延迟",
                "",
                segmented(
                    "player-controls-delay",
                    [(false, "默认"), (true, "30 秒")],
                    options.long_controls,
                    |view, value, _, cx| {
                        view.edit_player_options(cx, |o| o.long_controls = value);
                    },
                    cx,
                )
                .into_any_element(),
            ),
            (
                Card::PlaybackBehavior,
                "控件收起时的进度条",
                "",
                segmented(
                    "player-progress-style",
                    [
                        (ProgressStyle::Standard, "标准"),
                        (ProgressStyle::Thin, "细线"),
                        (ProgressStyle::Hidden, "隐藏"),
                    ],
                    options.progress_style,
                    |view, style, _, cx| {
                        view.edit_player_options(cx, |o| o.progress_style = style);
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]
    }

    fn default_speed_row(&self, options: &PlayerOptions, cx: &Context<Self>) -> Row {
        const LABEL: &str = "默认倍速";
        (
            Card::PlaybackSpeed,
            LABEL,
            "",
            choice(
                "default-player-rate",
                LABEL,
                options.rates.iter().map(|&rate| (rate, rate_label(rate))),
                (options.video.rate, rate_label(options.video.rate)),
                |view, rate, _, cx| {
                    view.edit_player_options(cx, |o| o.video.rate = rate);
                },
                cx,
            )
            .into_any_element(),
        )
    }

    fn hold_speed_row(&self, options: &PlayerOptions, cx: &Context<Self>) -> Row {
        const LABEL: &str = "长按倍速";
        let hold_label = |hold| match hold {
            HoldRate::Double => "当前倍速翻倍".into(),
            HoldRate::Fixed(rate) => rate_label(rate),
        };
        (
            Card::PlaybackBehavior,
            LABEL,
            "长按画面或快进键时临时加速，松开恢复原倍速。",
            choice(
                "player-hold-rate",
                LABEL,
                std::iter::once(HoldRate::Double)
                    .chain(options.rates.iter().copied().map(HoldRate::Fixed))
                    .map(|value| (value, hold_label(value))),
                (options.hold_rate, hold_label(options.hold_rate)),
                |view, value, _, cx| {
                    view.edit_player_options(cx, |o| o.hold_rate = value);
                },
                cx,
            )
            .into_any_element(),
        )
    }

    pub(super) fn reset_speed_list(cx: &Context<Self>) -> AnyElement {
        Button::new("reset-speeds")
            .secondary()
            .outline()
            .small()
            .h(rems(26. / 14.))
            .icon(IconName::RotateCcw)
            .label("恢复默认")
            .accessibility_label("恢复默认倍速列表")
            .on_click(cx.listener(|view, _, _, cx| {
                view.edit_player_options(cx, |o| o.rates = DEFAULT_RATES.to_vec());
            }))
            .into_any_element()
    }

    fn custom_rates(&self, options: &PlayerOptions, cx: &Context<Self>) -> (AnyElement, AnyElement) {
        let add = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                numeric_input(&self.player_rate_input, "×", cx)
                    .w(rems(7.))
                    .accessibility_id("custom-player-rate"),
            )
            .child(
                Button::new("add-speed")
                    .secondary()
                    .outline()
                    .small()
                    .h(CONTROL_HEIGHT)
                    .label("添加")
                    .on_click(cx.listener(|view, _, window, cx| {
                        let value = view.player_rate_input.read(cx).value();
                        let Some(rate) = value
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|rate| (0.25..=4.).contains(rate))
                        else {
                            view.settings_error = Some("请输入 0.25 至 4 之间的倍速。".into());
                            cx.notify();
                            return;
                        };
                        if view.edit_player_options(cx, |o| o.rates.push((rate * 100.).round() as u16)) {
                            view.player_rate_input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                    })),
            )
            .into_any_element();
        let rates = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(hint("当前列表", cx))
            .children(options.rates.iter().copied().map(|rate| {
                let label = rate_label(rate);
                if DEFAULT_RATES.contains(&rate) {
                    div()
                        .flex()
                        .items_center()
                        .h(CONTROL_HEIGHT)
                        .px_2()
                        .rounded(CONTROL_RADIUS)
                        .border_1()
                        .border_color(control_border(cx))
                        .bg(cx.theme().background)
                        .text_sm()
                        .child(label)
                        .into_any_element()
                } else {
                    Button::new(("remove-speed", usize::from(rate)))
                        .secondary()
                        .outline()
                        .small()
                        .h(CONTROL_HEIGHT)
                        .accessibility_label(format!("移除 {label}"))
                        .label(label)
                        .child(Icon::new(IconName::X).size(rems(12. / 14.)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_player_options(cx, |o| o.rates.retain(|&choice| choice != rate));
                        }))
                        .into_any_element()
                }
            }))
            .into_any_element();
        (add, rates)
    }

    fn subtitle_rows(&self, options: SubtitleOptions, palette: Palette, cx: &Context<Self>) -> Vec<Row> {
        let card = Card::Subtitles;
        let policy = segmented(
            "default-subtitle-policy",
            SubtitlePolicy::ALL,
            options.policy,
            |view, policy, _, cx| {
                view.edit_player_options(cx, |player| player.subtitles.policy = policy);
            },
            cx,
        );
        let draggable = settings_switch("drag-subtitles", "允许拖拽字幕", options.draggable, cx)
            .on_change(cx.listener(|view, &value, _, cx| {
                view.edit_player_options(cx, |player| player.subtitles.draggable = value);
            }));
        let mut rows = vec![
            (card, "默认字幕", "", policy.into_any_element()),
            (card, "允许拖拽字幕", "", draggable.into_any_element()),
            (
                card,
                "字幕预览",
                "",
                self.subtitle_preview(options, palette, cx).into_any_element(),
            ),
        ];
        let numbers: [SubtitleNumber; 7] = [
            (
                "窗口字号",
                options.window_size,
                SubtitleOptions::WINDOW_SIZE_RANGE,
                2,
                " px",
                |s| &mut s.window_size,
            ),
            (
                "全屏字号",
                options.fullscreen_size,
                SubtitleOptions::FULLSCREEN_SIZE_RANGE,
                2,
                " px",
                |s| &mut s.fullscreen_size,
            ),
            ("字重", options.weight, SubtitleOptions::WEIGHT_RANGE, 100, "", |s| {
                &mut s.weight
            }),
            ("描边", options.outline, (0, SubtitleOptions::MAX_OUTLINE), 1, " px", |s| {
                &mut s.outline
            }),
            (
                "背景不透明度",
                options.opacity,
                (0, SubtitleOptions::MAX_OPACITY),
                5,
                "%",
                |s| &mut s.opacity,
            ),
            (
                "左右边距",
                options.side_margin,
                (0, SubtitleOptions::MAX_MARGIN),
                5,
                " px",
                |s| &mut s.side_margin,
            ),
            (
                "底部边距",
                options.bottom_margin,
                (0, SubtitleOptions::MAX_MARGIN),
                5,
                " px",
                |s| &mut s.bottom_margin,
            ),
        ];
        rows.extend(numbers.map(|(label, value, (min, max), step, unit, field)| {
            let control = step_control(
                label,
                label,
                value,
                (min, max, step),
                format!("{value}{unit}"),
                move |view, next, _, cx| {
                    view.edit_player_options(cx, |o| *field(&mut o.subtitles) = next);
                },
                cx,
            );
            (card, label, "", control.into_any_element())
        }));
        rows
    }

    fn subtitle_preview(&self, options: SubtitleOptions, palette: Palette, cx: &Context<Self>) -> Div {
        let fullscreen = self.subtitle_fullscreen_preview;
        let scale = 0.55;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(segmented(
                "subtitle-preview-mode",
                [(false, "窗口"), (true, "全屏")],
                fullscreen,
                |view, fullscreen, _, cx| {
                    view.subtitle_fullscreen_preview = fullscreen;
                    cx.notify();
                },
                cx,
            ))
            .child(
                div()
                    .min_h(px(176.))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(0x384653))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .mx(px(f32::from(options.side_margin) * scale))
                            .mb(px(f32::from(options.bottom_margin) * scale))
                            .child(subtitle_caption(
                                "这是一条字幕预览".into(),
                                options,
                                fullscreen,
                                scale,
                            )),
                    ),
            )
    }

    fn edit_player_options(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PlayerOptions),
    ) -> bool {
        if DataWork::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return false;
        }
        let result = cx.global::<LocalHistory>().update_player_options(edit);
        self.settings_error = result.err().map(|error| format!("无法保存播放设置。{error}"));
        cx.notify();
        self.settings_error.is_none()
    }

    fn save_seek_seconds(&mut self, seek_seconds: i32, cx: &mut Context<Self>) {
        if DataWork::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            store
                .set_playback_settings(PlaybackSettings { seek_seconds })
                .map_err(|error| error.to_string())
        });
        self.settings_error = result.err().map(|error| format!("无法保存快进 / 快退设置。{error}"));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_search_matches_content_and_mode_names_only_for_the_layout_row() {
        for query in ["默认播放模式", "影院模式", "标准", "视频", "番剧", "影视", "直播"]
        {
            assert!(matches_layout(LAYOUT_TITLE, query));
            assert!(!matches_layout("播完后", query));
        }
    }
}
