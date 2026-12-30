use std::time::Duration;

use app_core::subtitles::{SubtitleFormat, language_order};
use gpui_kit::{
    Anchor, Context, Div, MouseButton, Window,
    assets::IconName,
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};
use media_core::playback::{Direction, SubtitleDelay, SubtitlePolicy};
use ui_kit::ui::{self, Palette, player};

use crate::chrome::ControlPanel;
use super::{CatalogState, DetailView, Selection, SubtitleSlot, Subtitles, Track, TrackSource};

const MENU_WIDTH: f32 = 252.;

impl Track {
    pub(super) fn caption(&self, palette: Palette) -> Div {
        let (language, source) = self.display();
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .child(div().min_w_0().truncate().child(language.to_owned()))
            .children(source.map(|source| {
                ui::badge(palette, source, self.automatic().then_some(palette.info), false)
            }))
    }
}

impl Subtitles {
    fn menu_tracks(&self) -> Vec<&Track> {
        let mut tracks: Vec<_> = self.tracks.iter().collect();
        tracks.sort_by_cached_key(|track| (track.automatic(), language_order(track.display().0)));
        tracks
    }
}

impl DetailView {
    pub(crate) fn subtitle_menu(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let trigger = self.control_icon(
            "subtitles",
            "closed-captions-tag",
            "字幕 (CC)",
            self.captions_available()
                .then_some(ui_core::shortcuts::Shortcut::Captions),
            cx,
        );
        let (maximum, content) = self.subtitle_panel(window, cx);
        self.control_popover(
            "player-subtitle-popover",
            ControlPanel::Subtitles,
            trigger,
            width.min(maximum),
            content,
            cx,
        )
    }

    pub(crate) fn subtitle_panel(&self, window: &Window, cx: &Context<Self>) -> (f32, Option<Div>) {
        let scale = ui::scale(window);
        match self.control_menu.active() {
            Some(ControlPanel::Subtitles) => {
                (MENU_WIDTH * scale, Some(self.subtitle_options(window, cx)))
            }
            Some(ControlPanel::SubtitleList) => {
                (400. * scale, Some(self.subtitle_popover_list(scale, cx)))
            }
            _ => (MENU_WIDTH * scale, None),
        }
    }

    fn subtitle_options(&self, window: &Window, cx: &Context<Self>) -> Div {
        let palette = self.palette.player();
        let message = self
            .subtitles
            .notice
            .clone()
            .or_else(|| self.subtitle_error().map(|error| format!("字幕加载失败。{error}")))
            .or_else(|| {
                matches!(self.subtitles.catalog, CatalogState::Failed(_))
                    .then(|| "在线字幕不可用".into())
            })
            .or_else(|| {
                (matches!(self.subtitles.catalog, CatalogState::Loading { .. })
                    || self.subtitles.has_loading_track()
                    || self.subtitles.dialog.is_some())
                .then(|| "正在处理字幕…".into())
            })
            .or_else(|| {
                (self.subtitles.video.is_some() && self.subtitles.tracks.is_empty())
                    .then(|| "暂无可用字幕".into())
            });
        let show_list =
            self.playback_kind().is_local_file() && self.expanded_player_mode(window).is_none();
        let primary_active = self.subtitle_target().is_some();
        let import_secondary = self.subtitles.slot == SubtitleSlot::Secondary && primary_active;
        let import = Button::new("load-subtitle")
            .label(if import_secondary {
                "载入本地副字幕"
            } else {
                "载入本地字幕"
            })
            .disabled(!self.local_subtitle_available() || self.subtitles.dialog.is_some())
            .on_click(
                cx.listener(move |view, _, _, cx| view.choose_local_subtitle(import_secondary, cx)),
            );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(self.captions_available(), |panel| {
                panel
                    .child(self.subtitle_choices(cx))
                    .child(div().h(px(1.)).bg(palette.panel_border()))
                    .when_some(self.subtitle_delay(), |panel, delay| {
                        panel.child(self.delay_controls(delay, palette, cx))
                    })
                    .when(show_list, |panel| {
                        panel.child(
                            player::menu_row(
                                Button::new("open-subtitle-list").label("字幕列表"),
                                "file-text",
                            )
                            .child(Icon::new(IconName::ChevronRight).size(ui::rem(14.)))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.control_menu.replace_content(ControlPanel::SubtitleList);
                                view.prepare_subtitle_list(window, cx);
                                cx.notify();
                            })),
                        )
                    })
            })
            .child(player::menu_row(import, "folder-open"))
            .children(self.subtitle_export_menu(cx))
            .children(message.map(|message| ui::caption(palette).px_1().text_xs().child(message)))
            .child(ui::settings::more_settings(
                ui_core::navigation::SettingsSection::Subtitles,
                palette,
            ))
    }

    fn subtitle_delay(&self) -> Option<SubtitleDelay> {
        let id = self.subtitles.active?;
        if self.subtitle_target() != Some(id) || self.subtitle_error().is_some() {
            return None;
        }
        Some(self.subtitles.track(id)?.delay)
    }

    fn step_subtitle_delay(&mut self, direction: Direction, cx: &mut Context<Self>) -> bool {
        let Some(delay) = self.subtitle_delay() else {
            return false;
        };
        let next = delay.step(direction);
        if next == delay {
            return false;
        }
        self.set_subtitle_delay(next, cx);
        true
    }

    fn hold_subtitle_delay(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if !self.step_subtitle_delay(direction, cx) {
            return;
        }
        self.subtitles.delay_repeat = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            while view
                .update(cx, |view, cx| {
                    view.control_menu.active() == Some(ControlPanel::Subtitles)
                        && view.step_subtitle_delay(direction, cx)
                })
                .unwrap_or(false)
            {
                cx.background_executor().timer(Duration::from_millis(80)).await;
            }
        }));
    }

    fn delay_controls(&self, delay: SubtitleDelay, palette: Palette, cx: &Context<Self>) -> Div {
        let step = |id, icon, action: &'static str, direction| {
            let label = format!("字幕{action} {:.1} 秒", SubtitleDelay::STEP.seconds());
            player::sidebar_tool_control(id, Icon::new(icon).size(ui::rem(16.)), label)
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(rgb(palette.ink).into())
                        .hover_foreground(rgb(palette.accent).into()),
                )
                .disabled(delay.step(direction) == delay)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, _, cx| {
                        view.hold_subtitle_delay(direction, cx);
                    }),
                )
                .on_click(cx.listener(move |view, event, _, cx| {
                    if !matches!(event, gpui::ClickEvent::Mouse(_)) {
                        view.step_subtitle_delay(direction, cx);
                    }
                }))
        };
        let track = self.subtitles.active;
        let adjusted = delay != SubtitleDelay::default();
        let value = if adjusted {
            format!("{:+.1} 秒", delay.seconds())
        } else {
            "0.0 秒".into()
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .pl_2()
            .text_sm()
            .text_color(rgb(palette.ink))
            .capture_any_mouse_up(cx.listener(|view, event: &gpui::MouseUpEvent, _, _| {
                if event.button == MouseButton::Left {
                    view.subtitles.cancel_delay_repeat();
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| {
                    view.subtitles.cancel_delay_repeat();
                }),
            )
            .child(div().flex_1().child("时间校正"))
            .when(adjusted, |row| {
                row.child(ui::numeric::reset("subtitle-delay-reset", "重置时间校正").on_click(
                    cx.listener(|view, _, _, cx| {
                        view.set_subtitle_delay(SubtitleDelay::default(), cx);
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(palette.control_fill())
                    .child(step("subtitle-earlier", IconName::Minus, "提前", Direction::Backward))
                    .child(
                        ui::numeric::centered_readout(
                            "subtitle-delay",
                            "字幕时间校正（秒）",
                            value,
                            palette,
                            cx.processor(move |view, seconds, _, cx| {
                                if view.subtitles.active == track && view.subtitle_delay().is_some() {
                                    view.set_subtitle_delay(SubtitleDelay::from_seconds(seconds), cx);
                                }
                            }),
                        )
                        .w(ui::rem(64.)),
                    )
                    .child(step("subtitle-later", IconName::Plus, "延后", Direction::Forward)),
            )
    }

    fn subtitle_choices(&self, cx: &Context<Self>) -> Div {
        let palette = self.palette.player();
        let primary_target = self.subtitle_target();
        let secondary_target = self.secondary_subtitle_target();
        let active_slot = if primary_target.is_some() {
            self.subtitles.slot
        } else {
            SubtitleSlot::Primary
        };
        let slot_bar = {
            let tab = |id, label: &'static str, selected: bool, disabled: bool, slot: SubtitleSlot| {
                let mut button = Button::new(id)
                    .ghost()
                    .small()
                    .flex_1()
                    .label(label)
                    .selected(selected)
                    .disabled(disabled)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.subtitles.slot = slot;
                        cx.notify();
                    }));
                if disabled {
                    button = button.tooltip("请先开启主字幕");
                }
                button
            };
            let secondary_label = if secondary_target.is_some() {
                "副字幕 · 开"
            } else {
                "副字幕"
            };
            div()
                .flex()
                .items_center()
                .gap_1()
                .p(px(2.))
                .rounded_md()
                .bg(palette.control_fill())
                .child(tab(
                    "subtitle-slot-primary",
                    "主字幕",
                    active_slot == SubtitleSlot::Primary,
                    false,
                    SubtitleSlot::Primary,
                ))
                .child(tab(
                    "subtitle-slot-secondary",
                    secondary_label,
                    active_slot == SubtitleSlot::Secondary,
                    primary_target.is_none(),
                    SubtitleSlot::Secondary,
                ))
        };

        let mut languages = player::popover_scroll("subtitle-languages", MENU_WIDTH, 168.)
            .w_full()
            .flex()
            .flex_col()
            .gap_1();
        let mut previous = None;
        if active_slot == SubtitleSlot::Secondary {
            let off = player::menu_choice(
                "subtitle-secondary-off",
                secondary_target.is_none(),
                palette,
                div().child("关闭副字幕"),
            )
            .accessibility_label("关闭副字幕")
            .on_click(cx.listener(|view, _, _, cx| view.select_secondary_subtitle(None, cx)));
            for track in self.subtitles.menu_tracks() {
                let id = track.id;
                let ai = track.automatic();
                if previous == Some(false) && ai {
                    languages = languages.child(div().flex_none().h(px(1.)).bg(palette.panel_border()));
                }
                previous = Some(ai);
                let is_primary = primary_target == Some(id);
                let selected = secondary_target == Some(id);
                let title = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(track.caption(palette).flex_1().justify_between())
                    .when(is_primary, |row| row.child(ui::caption(palette).text_xs().child("主字幕")));
                languages = languages.child(
                    player::menu_choice(
                        ("subtitle-secondary-track", id.0 as usize),
                        selected,
                        palette,
                        title,
                    )
                    .disabled(is_primary)
                    .accessibility_label(track.title())
                    .when(matches!(track.source, TrackSource::Local), |row| row.tooltip(track.title()))
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.select_secondary_subtitle(Some(id), cx)),
                    ),
                );
            }
            return div()
                .flex()
                .flex_col()
                .gap_1()
                .child(slot_bar)
                .child(off)
                .child(languages);
        }

        let policy = self.options.subtitles.policy;
        let default_off = policy == SubtitlePolicy::Off;
        let selection = self.subtitles.selection;
        let off = selection == Selection::Off || default_off && selection == Selection::Default;
        let close = player::menu_choice("subtitle-off", off, palette, div().child("关闭字幕"))
            .accessibility_label("关闭字幕")
            .on_click(cx.listener(move |view, _, _, cx| {
                view.select_subtitle(
                    if default_off {
                        Selection::Default
                    } else {
                        Selection::Off
                    },
                    cx,
                );
            }));
        let automatic = SubtitlePolicy::ALL
            .into_iter()
            .find(|(candidate, _)| !default_off && *candidate == policy)
            .map(|(_, label)| {
                let title = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("自动开启")
                    .child(ui::caption(palette).text_xs().child(label));
                player::menu_choice("subtitle-default", selection == Selection::Default, palette, title)
                    .accessibility_label(format!("自动开启 · {label}"))
                    .on_click(cx.listener(|view, _, _, cx| view.select_subtitle(Selection::Default, cx)))
            });
        for track in self.subtitles.menu_tracks() {
            let id = track.id;
            let ai = track.automatic();
            if previous == Some(false) && ai {
                languages = languages.child(div().flex_none().h(px(1.)).bg(palette.panel_border()));
            }
            previous = Some(ai);
            let selected = selection == Selection::Track(id);
            let is_secondary = secondary_target == Some(id);
            let title = div()
                .flex()
                .items_center()
                .gap_1()
                .child(track.caption(palette).flex_1().justify_between())
                .when(!selected && primary_target == Some(id), |row| {
                    row.child(ui::caption(palette).text_xs().child("使用中"))
                })
                .when(is_secondary, |row| row.child(ui::caption(palette).text_xs().child("副字幕")));
            languages = languages.child(
                player::menu_choice(("subtitle-track", id.0 as usize), selected, palette, title)
                    .accessibility_label(track.title())
                    .when(matches!(track.source, TrackSource::Local), |row| row.tooltip(track.title()))
                    .on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.select_subtitle(Selection::Track(id), cx)
                        }),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(slot_bar)
            .child(close)
            .children(automatic)
            .child(languages)
    }

    fn subtitle_export_menu(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if !ui_core::capabilities().local_filesystem {
            return None;
        }
        let tracks: Vec<_> = self
            .subtitles
            .menu_tracks()
            .into_iter()
            .filter(|track| matches!(track.source, TrackSource::Online(_)))
            .map(|track| (track.id, track.title()))
            .collect();
        let &(first, _) = tracks.first()?;
        let video = self.subtitles.video.clone();
        let owner = cx.weak_entity();
        let formats = move |menu: PopupMenu, id| {
            [
                ("WebVTT (.vtt)", SubtitleFormat::WebVtt),
                ("SubRip (.srt)", SubtitleFormat::Srt),
                ("JSON (.json)", SubtitleFormat::Json),
            ]
            .into_iter()
            .fold(menu, |menu, (label, format)| {
                let owner = owner.clone();
                let video = video.clone();
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if view.subtitles.video == video {
                            view.export_subtitle(id, format, window, cx);
                        }
                    });
                }))
            })
        };
        let export = Button::new("export-subtitle")
            .label("导出在线字幕")
            .disabled(self.subtitles.dialog.is_some());
        Some(
            player::menu_row(export, "download")
                .child(Icon::new(IconName::ChevronRight).size(ui::rem(14.)))
                .dropdown_menu_with_anchor(Anchor::TopCenter, move |mut menu, window, cx| {
                    if tracks.len() == 1 {
                        return formats(menu, first);
                    }
                    for (id, label) in &tracks {
                        let id = *id;
                        let formats = formats.clone();
                        menu =
                            menu.submenu(label.clone(), window, cx, move |menu, _, _| formats(menu, id));
                    }
                    menu.max_h(px(280.)).scrollable(true)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Subtitles;
    use app_core::download::Subtitle;

    #[test]
    fn menu_groups_sources_without_changing_playback_indices() {
        let mut subtitles = Subtitles::default();
        subtitles.replace_cached(
            &[
                "中文（简体）",
                "中文（自动翻译）",
                "English (auto-generated)",
                "English(US)",
            ]
            .map(|label| Subtitle {
                label: label.into(),
                automatic: false,
                vtt: String::new(),
            }),
        );
        let items = subtitles.menu_tracks();
        assert_eq!(
            items.iter().map(|track| track.title()).collect::<Vec<_>>(),
            ["中文（简体）", "英语（美国）", "中文 · AI 翻译", "英语 · AI 生成"]
        );
        for track in items {
            assert_eq!(
                subtitles.track(track.id).map(|t| t.label.as_str()),
                Some(track.label.as_str())
            );
        }
    }
}
