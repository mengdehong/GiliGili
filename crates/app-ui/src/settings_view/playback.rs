use app_core::history::PlaybackSettings;
use gpui_kit::{
    AnyElement, Context, Div,
    component::{
        Sizable,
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
    LocalHistory, MainView,
    detail::{rate_label, subtitle_caption},
    ui::{self, Palette},
};

use crate::ui::settings::settings_switch;

use super::{
    Card,
    controls::{choice, numeric_input, segmented, step_control},
};

type Row = (Card, &'static str, &'static str, AnyElement);
type Flag = (
    Card,
    &'static str,
    bool,
    fn(&mut PlayerOptions) -> &mut bool,
);
type SubtitleNumber = (
    &'static str,
    u16,
    (u16, u16),
    u16,
    &'static str,
    fn(&mut SubtitleOptions) -> &mut u16,
);

impl MainView {
    pub(super) fn playback_rows(&self, palette: Palette, cx: &Context<Self>) -> Vec<Row> {
        let store = cx.global::<LocalHistory>().store();
        let options = store
            .as_ref()
            .map_err(|error| (*error).clone())
            .and_then(|store| store.player_options().map_err(|error| error.to_string()));
        let gestures =
            store.and_then(|store| store.playback_settings().map_err(|error| error.to_string()));
        let mut rows = match gestures {
            Ok(gestures) => self.gesture_rows(gestures, cx),
            Err(error) => vec![(
                Card::PlaybackBehavior,
                "双击跳转",
                "",
                ui::notice(palette, "无法读取双击设置", Some(&error)).into_any_element(),
            )],
        };
        let options = match options {
            Ok(options) => options,
            Err(error) => {
                rows.extend([Card::PlaybackBehavior, Card::Subtitles].map(|card| {
                    (
                        card,
                        "播放器偏好",
                        "",
                        ui::notice(palette, "无法读取播放器偏好", Some(&error)).into_any_element(),
                    )
                }));
                return rows;
            }
        };
        let flags: [Flag; 8] = [
            (
                Card::PlaybackBehavior,
                "进入详情页自动播放",
                options.autoplay,
                |o| &mut o.autoplay,
            ),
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
            (
                Card::PlaybackFullscreen,
                "全屏显示互动按钮",
                options.show_interactions,
                |o| &mut o.show_interactions,
            ),
            (
                Card::PlaybackFullscreen,
                "全屏显示截图按钮",
                options.show_screenshot,
                |o| &mut o.show_screenshot,
            ),
            (
                Card::PlaybackFullscreen,
                "全屏控件显示时间延长至 30 秒",
                options.long_controls,
                |o| &mut o.long_controls,
            ),
        ];
        rows.extend(flags.map(|(card, label, value, field)| {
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
        rows.push((
            Card::PlaybackFullscreen,
            "全屏控件收起时的进度条",
            "",
            segmented(
                "fullscreen-progress-style",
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
        ));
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
        rows.extend(self.speed_rows(&options, cx));
        rows.extend(self.subtitle_rows(options.subtitles, palette, cx));
        rows
    }

    fn gesture_rows(&self, settings: PlaybackSettings, cx: &Context<Self>) -> Vec<Row> {
        let label = "左侧双击快退，右侧双击快进";
        vec![
            (
                Card::PlaybackBehavior,
                label,
                "",
                settings_switch("double-click-seek", label, settings.double_click_seek, cx)
                    .on_change(cx.listener(|view, &enabled, _, cx| {
                        view.edit_playback_gestures(cx, |settings| {
                            settings.double_click_seek = enabled
                        });
                    }))
                    .into_any_element(),
            ),
            (
                Card::PlaybackBehavior,
                "双击跳转时长",
                "",
                segmented(
                    "double-click-seconds",
                    [(5, "5 秒"), (10, "10 秒"), (15, "15 秒")],
                    settings.seek_seconds,
                    |view, value, _, cx| {
                        view.edit_playback_gestures(cx, |settings| settings.seek_seconds = value)
                    },
                    cx,
                )
                .into_any_element(),
            ),
        ]
    }

    fn speed_rows(&self, options: &PlayerOptions, cx: &Context<Self>) -> [Row; 3] {
        let hold_label = |hold| match hold {
            HoldRate::Double => "当前倍速翻倍".into(),
            HoldRate::Fixed(rate) => rate_label(rate),
        };
        let default = choice(
            "default-player-rate",
            "默认倍速",
            options.rates.iter().map(|&rate| (rate, rate_label(rate))),
            (options.video.rate, rate_label(options.video.rate)),
            |view, rate, _, cx| {
                view.edit_player_options(cx, |o| o.video.rate = rate);
            },
            cx,
        );
        let hold = choice(
            "player-hold-rate",
            "长按画面倍速",
            std::iter::once(HoldRate::Double)
                .chain(options.rates.iter().copied().map(HoldRate::Fixed))
                .map(|value| (value, hold_label(value))),
            (options.hold_rate, hold_label(options.hold_rate)),
            |view, value, _, cx| {
                view.edit_player_options(cx, |o| o.hold_rate = value);
            },
            cx,
        );
        let custom = div()
            .flex()
            .flex_wrap()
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
                        if view
                            .edit_player_options(cx, |o| o.rates.push((rate * 100.).round() as u16))
                        {
                            view.player_rate_input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                    })),
            )
            .child(
                Button::new("reset-speeds")
                    .danger()
                    .outline()
                    .small()
                    .label("恢复默认列表")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_player_options(cx, |o| o.rates = DEFAULT_RATES.to_vec());
                    })),
            )
            .children(
                options
                    .rates
                    .iter()
                    .copied()
                    .filter(|rate| !DEFAULT_RATES.contains(rate))
                    .map(|rate| {
                        Button::new(("remove-speed", usize::from(rate)))
                            .danger()
                            .outline()
                            .small()
                            .label(format!("删除 {}", rate_label(rate)))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_player_options(cx, |o| {
                                    o.rates.retain(|&choice| choice != rate)
                                });
                            }))
                    }),
            );
        [
            (
                Card::PlaybackSpeed,
                "默认倍速",
                "",
                default.into_any_element(),
            ),
            (
                Card::PlaybackSpeed,
                "长按画面倍速",
                "",
                hold.into_any_element(),
            ),
            (
                Card::PlaybackSpeed,
                "自定义倍速",
                "",
                custom.into_any_element(),
            ),
        ]
    }

    fn subtitle_rows(
        &self,
        options: SubtitleOptions,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Vec<Row> {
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
                self.subtitle_preview(options, palette, cx)
                    .into_any_element(),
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
            (
                "字重",
                options.weight,
                SubtitleOptions::WEIGHT_RANGE,
                100,
                "",
                |s| &mut s.weight,
            ),
            (
                "描边",
                options.outline,
                (0, SubtitleOptions::MAX_OUTLINE),
                1,
                " px",
                |s| &mut s.outline,
            ),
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
        rows.extend(
            numbers.map(|(label, value, (min, max), step, unit, field)| {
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
            }),
        );
        rows
    }

    fn subtitle_preview(
        &self,
        options: SubtitleOptions,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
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
        if super::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return false;
        }
        let result = cx.global::<LocalHistory>().update_player_options(edit);
        self.settings_error = result
            .err()
            .map(|error| format!("无法保存播放设置。{error}"));
        cx.notify();
        self.settings_error.is_none()
    }

    fn edit_playback_gestures(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PlaybackSettings),
    ) {
        if super::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            let mut settings = store
                .playback_settings()
                .map_err(|error| error.to_string())?;
            edit(&mut settings);
            store
                .set_playback_settings(settings)
                .map_err(|error| error.to_string())
        });
        self.settings_error = result
            .err()
            .map(|error| format!("无法保存双击设置。{error}"));
        cx.notify();
    }
}
