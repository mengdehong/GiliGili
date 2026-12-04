use gpui_kit::{
    Context, Div,
    component::{
        Disableable, Sizable,
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use app_core::subtitles::SubtitleFormat;

use crate::ui;

use super::super::{chrome::ControlPanel, options::row};
use super::{DetailView, Playback, Selection, TrackSource};

impl DetailView {
    pub(in crate::detail) fn subtitle_menu(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let trigger = ui::player::text_button("subtitles", "CC", cx)
            .w(px(34.))
            .px_0()
            .accessibility_label("字幕 (CC)")
            .when(self.control_panel.is_none(), |button| {
                button.tooltip("字幕")
            });
        self.control_popover(
            "player-subtitle-popover",
            ControlPanel::Subtitles,
            false,
            trigger,
            width.min(298.),
            (self.control_panel == Some(ControlPanel::Subtitles))
                .then(|| self.subtitle_options(cx)),
            cx,
        )
    }

    fn subtitle_options(&self, cx: &Context<Self>) -> Div {
        let status = match &self.playback {
            Playback::Active { status, .. } => self.subtitles.status(status),
            _ => None,
        };
        let active = self
            .subtitles
            .active
            .filter(|_| status.is_none_or(|status| status.subtitle_error.is_none()));
        let default = if self.subtitles.selection == Selection::Default
            && let Some(track) = active.and_then(|index| self.subtitles.tracks.get(index))
        {
            format!("使用默认偏好 · {}", track.label)
        } else {
            "使用默认偏好".to_owned()
        };
        let panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .when(!self.subtitles.tracks.is_empty(), |panel| {
                panel
                    .child(self.subtitle_choice(
                        "subtitle-default",
                        &default,
                        Selection::Default,
                        self.subtitles.selection == Selection::Default,
                        cx,
                    ))
                    .child(self.subtitle_choice(
                        "subtitle-off",
                        "关闭字幕",
                        Selection::Off,
                        self.subtitles.selection == Selection::Off,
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
                                    self.subtitles.selection == Selection::Track(index),
                                    cx,
                                )
                            }),
                    )
            })
            .child(
                ui::chip("load-subtitle", "载入本地字幕", false, self.palette)
                    .w_full()
                    .child(div().flex_1())
                    .disabled(!self.local_subtitle_available() || self.subtitles.dialog.is_some())
                    .on_click(cx.listener(|view, _, _, cx| view.choose_local_subtitle(cx))),
            )
            .children(self.subtitle_export_row(cx));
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
            .child(crate::settings_view::more_settings(
                crate::settings_view::Section::Subtitles,
                self.palette,
            ))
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
                            ui::button(label, label, false).on_click(cx.listener(
                                move |view, _, window, cx| view.export_subtitle(format, window, cx),
                            ))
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
    ) -> Button {
        ui::chip(id, label, active, self.palette)
            .w_full()
            .child(div().flex_1())
            .on_click(cx.listener(move |view, _, _, cx| view.select_subtitle(selection, cx)))
    }
}
