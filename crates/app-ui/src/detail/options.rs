use gpui_kit::{
    AnyElement, App, Context, Div, Window,
    base::{Checkbox, CheckboxState},
    component::{Icon, input::Input},
    div,
    prelude::*,
    px, rgb,
};
use media_core::playlist::EndBehavior;

use media_core::playback::{
    DEFAULT_RATES, HoldRate, PictureFit, PlayerOptions, ProgressStyle, VideoOptions,
};

use crate::{LocalHistory, ui};
use media_core::playback::Command;

use super::{DetailView, Playback};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum OptionsPage {
    #[default]
    Playback,
    Speed,
    Picture,
    Fullscreen,
    Subtitles,
    Translation,
    Media,
    Audio,
    Timer,
}

const PAGES: [(OptionsPage, &str); 8] = [
    (OptionsPage::Playback, "播放"),
    (OptionsPage::Speed, "倍速"),
    (OptionsPage::Picture, "画面"),
    (OptionsPage::Fullscreen, "全屏"),
    (OptionsPage::Subtitles, "字幕"),
    (OptionsPage::Media, "画质与音质"),
    (OptionsPage::Audio, "音频播放列表"),
    (OptionsPage::Timer, "定时关闭"),
];

pub(crate) const FITS: [(PictureFit, &str); 9] = [
    (PictureFit::Auto, "自动"),
    (PictureFit::Stretch, "拉伸"),
    (PictureFit::Crop, "裁剪"),
    (PictureFit::Width, "等宽"),
    (PictureFit::Height, "等高"),
    (PictureFit::Original, "原始"),
    (PictureFit::ScaleDown, "限制"),
    (PictureFit::FourThree, "4:3"),
    (PictureFit::SixteenNine, "16:9"),
];

impl DetailView {
    pub(super) fn video_options(&self) -> VideoOptions {
        self.video_override.unwrap_or(self.options.video)
    }

    pub(super) fn refresh_options(&mut self, cx: &Context<Self>) {
        match cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| store.player_options().map_err(|error| error.to_string()))
        {
            Ok(options) => self.options = options,
            Err(error) => self.settings_error = Some(format!("无法读取播放设置。{error}")),
        }
    }

    pub(super) fn edit_options(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PlayerOptions),
    ) {
        if crate::settings_view::DataSettings::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        let before = self.video_options();
        match cx.global::<LocalHistory>().store().and_then(|store| {
            let mut options = store.player_options().map_err(|error| error.to_string())?;
            edit(&mut options);
            options.normalize();
            store
                .set_player_options(&options)
                .map_err(|error| error.to_string())?;
            Ok(options)
        }) {
            Ok(options) => {
                let subtitle_policy_changed =
                    self.options.subtitles.policy != options.subtitles.policy;
                self.options = options;
                if let Some(video) = &mut self.video_override
                    && !self.options.rates.contains(&video.rate)
                {
                    video.rate = self.options.video.rate;
                }
                self.settings_error = None;
                self.apply_video_options(before);
                if subtitle_policy_changed {
                    self.sync_subtitles(cx);
                }
            }
            Err(error) => self.settings_error = Some(format!("无法保存播放设置。{error}")),
        }
        cx.notify();
    }

    fn edit_video(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut VideoOptions)) {
        let before = self.video_options();
        if let Some(options) = &mut self.video_override {
            edit(options);
            self.apply_video_options(before);
            cx.notify();
        } else {
            self.edit_options(cx, |options| edit(&mut options.video));
        }
    }

    pub(super) fn step_rate(&mut self, direction: super::input::Direction, cx: &mut Context<Self>) {
        use super::input::Direction;

        let current = self.video_options().rate;
        let next = match direction {
            Direction::Backward => self
                .options
                .rates
                .iter()
                .rev()
                .find(|&&rate| rate < current),
            Direction::Forward => self.options.rates.iter().find(|&&rate| rate > current),
        };
        if let Some(&rate) = next {
            self.set_shortcut_rate(rate, cx);
        }
    }

    pub(super) fn set_shortcut_rate(&mut self, rate: u16, cx: &mut Context<Self>) {
        if self.speed_hold.applied() || !matches!(self.playback, Playback::Active { .. }) {
            return;
        }
        if self.video_override.is_some() || self.options.rates.contains(&rate) {
            self.edit_video(cx, |video| video.rate = rate);
        } else {
            self.edit_options(cx, |options| {
                options.rates.push(rate);
                options.video.rate = rate;
            });
        }
    }

    fn apply_video_options(&self, before: VideoOptions) {
        let after = self.video_options();
        if let Playback::Active { player, .. } = &self.playback {
            if before.rate != after.rate {
                player.send(Command::SetSpeed(f64::from(after.rate) / 100.));
            }
            if before.rotation != after.rotation {
                player.send(Command::Rotate(after.rotation));
            }
        }
    }

    pub(super) fn option_tabs(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(2.))
            .pb_2()
            .border_b_1()
            .border_color(rgb(self.palette.border))
            .children(
                PAGES
                    .into_iter()
                    .chain(
                        self.has_translation()
                            .then_some((OptionsPage::Translation, "原声翻译")),
                    )
                    .filter(|(page, _)| *page != OptionsPage::Audio || self.media.audio_only)
                    .map(|(page, label)| {
                        ui::chip(label, label, self.options_page == page, self.palette).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if page == OptionsPage::Timer {
                                    view.timer.update(cx, |timer, cx| {
                                        timer.set_layout(view.palette, false, cx)
                                    });
                                }
                                view.options_page = page;
                                cx.notify();
                            }),
                        )
                    }),
            )
    }

    pub(super) fn option_content(&self, cx: &Context<Self>) -> AnyElement {
        match self.options_page {
            OptionsPage::Playback => self.playback_options(cx).into_any_element(),
            OptionsPage::Speed => self.speed_options(cx).into_any_element(),
            OptionsPage::Picture => self.picture_options(cx).into_any_element(),
            OptionsPage::Fullscreen => self.fullscreen_options(cx).into_any_element(),
            OptionsPage::Subtitles => self.subtitle_options(cx).into_any_element(),
            OptionsPage::Translation => self.translation_options(cx).into_any_element(),
            OptionsPage::Media => self.media_options(cx).into_any_element(),
            OptionsPage::Audio => self.audio_options(cx).into_any_element(),
            OptionsPage::Timer => self.timer.clone().into_any_element(),
        }
    }

    fn playback_options(&self, cx: &Context<Self>) -> Div {
        let policy = [
            (None, "按播放入口"),
            (Some(EndBehavior::Stop), "暂停"),
            (Some(EndBehavior::Advance), "顺序播放"),
            (Some(EndBehavior::RepeatCurrent), "单集循环"),
            (Some(EndBehavior::RepeatList), "列表循环"),
            (Some(EndBehavior::Related), "连播推荐"),
        ];
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                row("播完后").children(policy.into_iter().map(|(behavior, label)| {
                    ui::chip(
                        label,
                        label,
                        self.options.end_behavior == behavior,
                        self.palette,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_options(cx, |options| options.end_behavior = behavior);
                    }))
                })),
            )
            .child(self.option_toggle(
                "reverse-start",
                "倒序播放从倒序首集开始",
                self.options.reverse_from_first,
                |options, value| options.reverse_from_first = value,
                cx,
            ))
            .child(self.option_toggle(
                "detail-autoplay",
                "进入详情页自动播放",
                self.options.autoplay,
                |options, value| options.autoplay = value,
                cx,
            ))
            .child(self.option_toggle(
                "pause-hidden",
                "最小化时暂停，恢复窗口后继续播放",
                self.options.pause_hidden,
                |options, value| options.pause_hidden = value,
                cx,
            ))
    }

    fn speed_options(&self, cx: &Context<Self>) -> Div {
        let video = self.video_options();
        let current_only = self.video_override.is_some();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.video_scope(cx))
            .child(
                row(if current_only {
                    "当前视频倍速"
                } else {
                    "默认倍速"
                })
                .children(self.options.rates.iter().copied().map(|rate| {
                    ui::chip(
                        ("speed", usize::from(rate)),
                        rate_label(rate),
                        video.rate == rate,
                        self.palette,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_video(cx, |video| video.rate = rate);
                    }))
                })),
            )
            .child(
                row("长按画面")
                    .child(
                        ui::chip(
                            "hold-double",
                            "当前倍速翻倍",
                            self.options.hold_rate == HoldRate::Double,
                            self.palette,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_options(cx, |options| options.hold_rate = HoldRate::Double);
                        })),
                    )
                    .children(self.options.rates.iter().copied().map(|rate| {
                        ui::chip(
                            ("hold-rate", usize::from(rate)),
                            rate_label(rate),
                            self.options.hold_rate == HoldRate::Fixed(rate),
                            self.palette,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_options(cx, |options| {
                                options.hold_rate = HoldRate::Fixed(rate)
                            });
                        }))
                    })),
            )
            .child(
                row("自定义倍速")
                    .child(Input::new(&self.rate_input).w(px(95.)))
                    .child(ui::chip("add-speed", "添加", false, self.palette).on_click(
                        cx.listener(|view, _, window, cx| {
                            let input = view.rate_input.read(cx).value();
                            let rate = input.trim().parse::<f64>().ok();
                            if let Some(rate) = rate.filter(|rate| (0.25..=4.).contains(rate)) {
                                let rate = (rate * 100.).round() as u16;
                                view.edit_options(cx, |options| options.rates.push(rate));
                                view.rate_input
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                            } else {
                                view.settings_error = Some("请输入 0.25 至 4 之间的倍速。".into());
                                cx.notify();
                            }
                        }),
                    ))
                    .child(
                        ui::chip("reset-speeds", "恢复默认列表", false, self.palette).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.edit_options(cx, |options| {
                                    options.rates = DEFAULT_RATES.to_vec()
                                });
                            }),
                        ),
                    )
                    .children(
                        self.options
                            .rates
                            .iter()
                            .copied()
                            .filter(|rate| !DEFAULT_RATES.contains(rate))
                            .map(|rate| {
                                ui::chip(
                                    ("remove-speed", usize::from(rate)),
                                    format!("删除 {}", rate_label(rate)),
                                    false,
                                    self.palette,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.edit_options(cx, |options| {
                                            options.rates.retain(|choice| *choice != rate)
                                        });
                                    },
                                ))
                            }),
                    ),
            )
    }

    fn picture_options(&self, cx: &Context<Self>) -> Div {
        let video = self.video_options();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.video_scope(cx))
            .child(
                row("画面适配").children(FITS.into_iter().map(|(fit, label)| {
                    ui::chip(label, label, video.fit == fit, self.palette).on_click(cx.listener(
                        move |view, _, _, cx| view.edit_video(cx, |options| options.fit = fit),
                    ))
                })),
            )
            .child(row("旋转画面").children([0, 90, 180, 270].map(|rotation| {
                ui::chip(
                    ("rotate", usize::from(rotation)),
                    format!("{rotation}°"),
                    video.rotation == rotation,
                    self.palette,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_video(cx, |options| options.rotation = rotation);
                }))
            })))
    }

    fn fullscreen_options(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.option_toggle(
                "start-fullscreen",
                "开始播放时进入全屏",
                self.options.enter_fullscreen,
                |options, value| options.enter_fullscreen = value,
                cx,
            ))
            .child(self.option_toggle(
                "end-fullscreen",
                "播放结束时退出全屏",
                self.options.exit_fullscreen,
                |options, value| options.exit_fullscreen = value,
                cx,
            ))
            .child(self.option_toggle(
                "show-interaction",
                "全屏显示互动按钮",
                self.options.show_interactions,
                |options, value| options.show_interactions = value,
                cx,
            ))
            .child(self.option_toggle(
                "show-screenshot",
                "全屏显示截图按钮",
                self.options.show_screenshot,
                |options, value| options.show_screenshot = value,
                cx,
            ))
            .child(self.option_toggle(
                "keep-controls",
                "全屏控件显示时间延长至 30 秒",
                self.options.long_controls,
                |options, value| options.long_controls = value,
                cx,
            ))
            .child(
                row("全屏控件收起时的进度条").children(
                    [
                        (ProgressStyle::Standard, "标准"),
                        (ProgressStyle::Thin, "细线"),
                        (ProgressStyle::Hidden, "隐藏"),
                    ]
                    .map(|(style, label)| {
                        ui::chip(
                            label,
                            label,
                            self.options.progress_style == style,
                            self.palette,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_options(cx, |options| options.progress_style = style);
                        }))
                    }),
                ),
            )
    }

    fn video_scope(&self, cx: &Context<Self>) -> Checkbox {
        self.playback_checkbox(
            "current-video-settings",
            "仅对当前视频调整倍速和画面",
            self.video_override.is_some(),
            cx.listener(|view, checked: &bool, _, cx| {
                let before = view.video_options();
                view.video_override = checked.then_some(before);
                view.apply_video_options(before);
                cx.notify();
            }),
        )
    }

    fn option_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        value: bool,
        update: fn(&mut PlayerOptions, bool),
        cx: &Context<Self>,
    ) -> Checkbox {
        self.playback_checkbox(
            id,
            label,
            value,
            cx.listener(move |view, checked: &bool, _, cx| {
                view.edit_options(cx, |options| update(options, *checked));
            }),
        )
    }

    pub(in crate::detail) fn playback_checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Checkbox {
        let palette = self.palette;
        Checkbox::new(id)
            .checked(checked)
            .accessibility_label(label)
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .cursor_pointer()
            .rounded_sm()
            .focus_visible(move |style| style.bg(rgb(palette.hover)))
            .child(
                div()
                    .size(px(15.))
                    .flex_none()
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |mark| {
                        mark.bg(rgb(palette.accent).opacity(0.15))
                            .text_color(rgb(palette.accent))
                            .child(Icon::empty().path("iconoir/check.svg").size(px(12.)))
                    })
                    .when(!checked, |mark| {
                        mark.border_1().border_color(rgb(palette.input))
                    }),
            )
            .child(label)
            .on_change(move |state, _, window, cx| {
                change(&(state == CheckboxState::Checked), window, cx);
            })
    }
}

pub(super) fn row(label: &str) -> Div {
    div().flex().flex_wrap().items_center().gap_2().child(
        div()
            .text_sm()
            .text_color(rgb(0x738197))
            .child(label.to_owned()),
    )
}

pub(super) fn rate_label(rate: u16) -> String {
    let rate = format!("{:.2}", f64::from(rate) / 100.);
    format!("{}×", rate.trim_end_matches('0').trim_end_matches('.'))
}
