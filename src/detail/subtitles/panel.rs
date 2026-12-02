use giligili::{
    bilibili::subtitles::SubtitleFormat,
    history::{SubtitleOptions, SubtitlePolicy},
};
use gpui_kit::{
    Context, Div, SharedString, Stateful,
    component::{
        Sizable,
        button::Button,
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::ui;

use super::super::options::row;
use super::{DetailView, OptionsPage, Playback, Selection, TrackSource};

impl DetailView {
    pub(in crate::detail) fn subtitle_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.settings_open && self.options_page == OptionsPage::Subtitles;
        ui::button(self.palette, "subtitles", "字幕", open)
            .aria_expanded(open)
            .on_click(cx.listener(|view, _, window, cx| {
                view.settings_open =
                    !view.settings_open || view.options_page != OptionsPage::Subtitles;
                view.options_page = OptionsPage::Subtitles;
                if view.is_player_fullscreen(window) {
                    view.show_controls(window, cx);
                }
                cx.notify();
            }))
    }

    pub(in crate::detail) fn subtitle_options(&self, cx: &Context<Self>) -> Div {
        let options = self.options.subtitles;
        let status = match &self.playback {
            Playback::Active { status, .. } => self.subtitles.status(status),
            _ => None,
        };
        let active = self
            .subtitles
            .active
            .filter(|_| status.is_none_or(|status| status.subtitle_error.is_none()));
        let mut panel = div().flex().flex_col().gap_2();
        if self.subtitles.video.is_some() && !self.media.audio_only {
            panel = panel.child(
                row("字幕轨道")
                    .child(self.subtitle_choice(
                        "subtitle-default",
                        "使用默认偏好",
                        Selection::Default,
                        self.subtitles.selection == Selection::Default,
                        cx,
                    ))
                    .child(self.subtitle_choice(
                        "subtitle-off",
                        "关闭字幕",
                        Selection::Off,
                        active.is_none() && self.subtitles.pending.is_none(),
                        cx,
                    ))
                    .children(
                        self.subtitles
                            .tracks
                            .iter()
                            .enumerate()
                            .map(|(index, track)| {
                                self.subtitle_choice(
                                    ("subtitle-track", index),
                                    &track.label,
                                    Selection::Track(index),
                                    active == Some(index),
                                    cx,
                                )
                            }),
                    )
                    .child(
                        ui::button(self.palette, "load-subtitle", "载入本地字幕", false)
                            .on_click(cx.listener(|view, _, _, cx| view.choose_local_subtitle(cx))),
                    ),
            );
            panel = panel.children(self.subtitle_export_row(cx));
        }
        let message = self
            .subtitles
            .notice
            .clone()
            .or_else(|| {
                status
                    .and_then(|status| status.subtitle_error.as_ref())
                    .map(|error| format!("字幕加载失败。{error}"))
            })
            .or_else(|| {
                self.subtitles
                    .catalog_error
                    .as_ref()
                    .map(|error| format!("无法读取在线字幕。{error}"))
            })
            .or_else(|| {
                (self.subtitles.catalog.is_some()
                    || self.subtitles.pending.is_some()
                    || self.subtitles.dialog.is_some())
                .then(|| "正在处理字幕…".into())
            });
        panel
            .children(message.map(|message| {
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(message)
            }))
            .child(
                row("默认字幕").children(SubtitlePolicy::ALL.map(|(policy, label)| {
                    ui::button(self.palette, label, label, options.policy == policy).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.edit_options(cx, |options| options.subtitles.policy = policy);
                        }),
                    )
                })),
            )
            .child(self.subtitle_stepper(
                "窗口字号",
                options.window_size,
                2,
                "px",
                |style| &mut style.window_size,
                cx,
            ))
            .child(self.subtitle_stepper(
                "全屏字号",
                options.fullscreen_size,
                2,
                "px",
                |style| &mut style.fullscreen_size,
                cx,
            ))
            .child(self.subtitle_stepper(
                "字重",
                options.weight,
                100,
                "",
                |style| &mut style.weight,
                cx,
            ))
            .child(self.subtitle_stepper(
                "描边",
                options.outline,
                1,
                "px",
                |style| &mut style.outline,
                cx,
            ))
            .child(self.subtitle_stepper(
                "背景不透明度",
                options.opacity,
                5,
                "%",
                |style| &mut style.opacity,
                cx,
            ))
            .child(self.subtitle_stepper(
                "左右边距",
                options.side_margin,
                5,
                "px",
                |style| &mut style.side_margin,
                cx,
            ))
            .child(self.subtitle_stepper(
                "底部边距",
                options.bottom_margin,
                5,
                "px",
                |style| &mut style.bottom_margin,
                cx,
            ))
            .child(
                Checkbox::new("drag-subtitles")
                    .label("允许拖拽字幕")
                    .checked(options.draggable)
                    .on_change(cx.listener(|view, checked: &bool, _, cx| {
                        view.edit_options(cx, |options| options.subtitles.draggable = *checked);
                    })),
            )
    }

    fn subtitle_export_row(&self, cx: &Context<Self>) -> Option<Div> {
        let tracks: Vec<_> = self
            .subtitles
            .tracks
            .iter()
            .enumerate()
            .filter_map(|(index, track)| {
                matches!(&track.source, TrackSource::Online(_))
                    .then(|| (index, track.label.clone()))
            })
            .collect();
        if tracks.is_empty() {
            return None;
        }
        let label = self.subtitles.export.map_or("选择语言", |index| {
            self.subtitles.tracks[index].label.as_str()
        });
        let video = self.subtitles.video.clone();
        let view = cx.weak_entity();
        let dropdown = Button::new("export-subtitle-language")
            .small()
            .outline()
            .label(label.to_owned())
            .dropdown_menu(move |mut menu, _, _| {
                for (index, label) in &tracks {
                    let (index, view, video) = (*index, view.clone(), video.clone());
                    menu =
                        menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if view.subtitles.video == video {
                                    view.subtitles.export = Some(index);
                                    view.subtitles.notice = None;
                                    cx.notify();
                                }
                            });
                        }));
                }
                menu.max_h(px(280.)).scrollable(true)
            });
        Some(
            row("导出在线字幕")
                .child(dropdown)
                .when(self.subtitles.export.is_some(), |row| {
                    row.children(
                        [
                            ("VTT", SubtitleFormat::WebVtt),
                            ("SRT", SubtitleFormat::Srt),
                            ("JSON", SubtitleFormat::Json),
                        ]
                        .map(|(label, format)| {
                            ui::button(self.palette, label, label, false).on_click(
                                cx.listener(move |view, _, _, cx| view.export_subtitle(format, cx)),
                            )
                        }),
                    )
                }),
        )
    }

    fn subtitle_choice(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        label: &str,
        selection: Selection,
        active: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        ui::button(self.palette, id, label, active)
            .on_click(cx.listener(move |view, _, _, cx| view.select_subtitle(selection, cx)))
    }

    fn subtitle_stepper(
        &self,
        label: &'static str,
        value: u16,
        step: i16,
        unit: &str,
        field: fn(&mut SubtitleOptions) -> &mut u16,
        cx: &Context<Self>,
    ) -> Div {
        let button = |sign: &'static str, delta| {
            ui::button(
                self.palette,
                SharedString::from(format!("{label}{sign}")),
                sign,
                false,
            )
            .aria_label(format!("{label}{sign}"))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit_options(cx, |options| {
                    let field = field(&mut options.subtitles);
                    *field = field.saturating_add_signed(delta);
                });
            }))
        };
        row(label)
            .child(button("−", -step))
            .child(
                div()
                    .min_w(px(58.))
                    .text_center()
                    .text_sm()
                    .child(format!("{value}{unit}")),
            )
            .child(button("+", step))
    }
}
