use app_core::subtitles::{SubtitleFormat, language_order};
use gpui_kit::{
    Anchor, Context, Div, Window,
    assets::IconName,
    component::{
        Disableable, Icon,
        button::Button,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px,
};
use media_core::playback::SubtitlePolicy;
use ui_kit::ui::{self, Palette, player};

use crate::chrome::ControlPanel;
use super::{DetailView, Playback, Selection, Subtitles, Track, TrackSource};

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
    fn menu_tracks(&self) -> Vec<(usize, &Track)> {
        let mut tracks: Vec<_> = self.tracks.iter().enumerate().collect();
        tracks.sort_by_cached_key(|(_, track)| (track.automatic(), language_order(track.display().0)));
        tracks
    }
}

impl DetailView {
    pub(crate) fn subtitle_menu(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> (ui_nsh_widgets::player::Control, impl IntoElement) {
        let (face, trigger) = self.hud_target(
            "subtitles",
            ui_nsh_widgets::icons::SUBTITLE,
            "字幕 (CC)",
            self.captions_available()
                .then_some(ui_core::shortcuts::Shortcut::Captions),
            cx,
        );
        let (maximum, content) = self.subtitle_panel(window, cx);
        (
            face,
            self.control_popover(
                "player-subtitle-popover",
                ControlPanel::Subtitles,
                trigger,
                width.min(maximum),
                content,
                cx,
            ),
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
        let status = match &self.playback {
            Playback::Active { status, .. } => self.subtitles.status(status),
            _ => None,
        };
        let message = self
            .subtitles
            .notice
            .clone()
            .or_else(|| {
                status
                    .and_then(|status| status.subtitle_error.as_ref())
                    .map(|error| format!("字幕加载失败。{error}"))
            })
            .or_else(|| self.subtitles.catalog_error.is_some().then(|| "在线字幕不可用".into()))
            .or_else(|| {
                (self.subtitles.catalog.is_some()
                    || self.subtitles.pending.is_some()
                    || self.subtitles.dialog.is_some())
                .then(|| "正在处理字幕…".into())
            })
            .or_else(|| {
                (self.subtitles.video.is_some() && self.subtitles.tracks.is_empty())
                    .then(|| "暂无可用字幕".into())
            });
        let show_list =
            self.playback_kind().is_local_file() && self.expanded_player_mode(window).is_none();
        let import = Button::new("load-subtitle")
            .label("载入本地字幕")
            .disabled(!self.local_subtitle_available() || self.subtitles.dialog.is_some())
            .on_click(cx.listener(|view, _, _, cx| view.choose_local_subtitle(cx)));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(self.captions_available(), |panel| {
                panel
                    .child(self.subtitle_choices(cx))
                    .child(div().h(px(1.)).bg(palette.panel_border()))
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

    fn subtitle_choices(&self, cx: &Context<Self>) -> Div {
        let palette = self.palette.player();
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
        let target = self.subtitle_target();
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
        let mut languages = player::popover_scroll("subtitle-languages", MENU_WIDTH, 168.)
            .w_full()
            .flex()
            .flex_col()
            .gap_1();
        let mut previous = None;
        for (index, track) in self.subtitles.menu_tracks() {
            let ai = track.automatic();
            if previous == Some(false) && ai {
                languages = languages.child(div().flex_none().h(px(1.)).bg(palette.panel_border()));
            }
            previous = Some(ai);
            let selected = selection == Selection::Track(index);
            let title = div()
                .flex()
                .items_center()
                .gap_1()
                .child(track.caption(palette).flex_1().justify_between())
                .when(!selected && target == Some(index), |row| {
                    row.child(ui::caption(palette).text_xs().child("使用中"))
                });
            languages = languages.child(
                player::menu_choice(("subtitle-track", index), selected, palette, title)
                    .accessibility_label(track.title())
                    .when(matches!(track.source, TrackSource::Local), |row| row.tooltip(track.title()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.select_subtitle(Selection::Track(index), cx)
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(close)
            .children(automatic)
            .child(languages)
    }

    fn subtitle_export_menu(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let tracks: Vec<_> = self
            .subtitles
            .menu_tracks()
            .into_iter()
            .filter(|(_, track)| matches!(track.source, TrackSource::Online(_)))
            .map(|(index, track)| (index, track.title()))
            .collect();
        let &(first, _) = tracks.first()?;
        let video = self.subtitles.video.clone();
        let owner = cx.weak_entity();
        let formats = move |menu: PopupMenu, index| {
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
                            view.export_subtitle(index, format, window, cx);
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
                    for (index, label) in &tracks {
                        let index = *index;
                        let formats = formats.clone();
                        menu = menu
                            .submenu(label.clone(), window, cx, move |menu, _, _| formats(menu, index));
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
        let labels: Vec<_> = subtitles.tracks.iter().map(|track| track.label.clone()).collect();
        let items = subtitles.menu_tracks();
        assert_eq!(
            items.iter().map(|(_, track)| track.title()).collect::<Vec<_>>(),
            ["中文（简体）", "英语（美国）", "中文 · AI 翻译", "英语 · AI 生成"]
        );
        for (index, track) in items {
            assert_eq!(track.label, labels[index]);
        }
    }
}
