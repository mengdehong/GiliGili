use super::*;
use crate::kit::controls::switch_row;
use crate::kit::sheet::{SheetConfig, adaptive_sheet, styled_row};

impl Player {
    pub(super) fn parent_title(self, menu: Menu) -> Option<&'static str> {
        match menu {
            Menu::Audio => Some("画质与音频"),
            Menu::Order => Some("播完后"),
            Menu::Caption(c) if c != captions::Panel::Tracks => Some("字幕"),
            Menu::Comments(Some(_)) => Some("弹幕"),
            _ => self.menu_parent_untracked().map(|_| "返回播放工具"),
        }
    }
    pub(super) fn popup_sheet(self, menu: Menu, tool: Option<Tool>) -> View {
        let ctx = self.shell.ui_ctx;
        let options = self.menu_labels;
        let selected = self.checked.get();
        let title = match menu {
            Menu::Video if self.audio_only() => "音质与画面",
            Menu::Video if self.can_listen() => "画质与音频",
            Menu::Sound if self.levels.light.get_untracked().is_some() && !self.audio_only() => {
                "声音与亮度"
            }
            _ => menu.title(),
        };
        let is_sub = self.menu_parent_untracked().is_some()
            || matches!(menu, Menu::Audio | Menu::Order | Menu::Comments(Some(_)));
        let mut config = SheetConfig::new("player-options", title).translucent();
        if is_sub {
            config = config.with_back();
        }
        let dismiss = move || {
            self.menu_back(menu);
        };
        let compact = !self.shell.tv;
        let body = match menu {
            Menu::Comments(None) if compact => self.inline_comments(),
            Menu::Sound if compact => self.inline_sound(),
            _ => {
                let body = list(options.with(|o| o.len()), move |at| {
                    dynamic(move || {
                        let index = at.index();
                        let focused = move || self.item.get() == index;
                        let press = move || {
                            self.shell.note_touch_input();
                            self.choose(menu, index);
                        };
                        let title =
                            options.with(|rows| rows.get(index).cloned().unwrap_or_default());
                        let audio_menu = menu == Menu::Video
                            && self
                                .stream_actions
                                .with(|a| a.get(index) == Some(&audio::Item::AudioMenu));
                        let (caption_group, caption_link) =
                            if menu == Menu::Caption(captions::Panel::Tracks) {
                                self.captions.entry(index)
                            } else {
                                (false, false)
                            };
                        let divider = compact
                            && (audio_menu
                                || caption_group
                                || (menu == Menu::Video
                                    && index == 1
                                    && self.can_listen()
                                    && !self.audio_only()));
                        let control = if menu == Menu::Comments(None) {
                            Control::ALL.get(index).copied()
                        } else {
                            None
                        };
                        let row = if let Some(c) = control.filter(|c| c.toggle()) {
                            let status =
                                if c == Control::Subjects && self.danmaku.get().avoid_subjects() {
                                    self.layers.subjects.status().map(SharedString::from)
                                } else {
                                    None
                                };
                            switch_row(
                                ctx,
                                None,
                                title,
                                status,
                                focused,
                                move || c.selected(&self.danmaku.get()) == 1,
                                || true,
                                press,
                            )
                        } else if menu == Menu::Fit && index == picture::MIRROR {
                            switch_row(
                                ctx,
                                None,
                                title,
                                None,
                                focused,
                                move || self.picture.get().mirrored(),
                                || true,
                                press,
                            )
                        } else if menu == Menu::Sound && index == 0 {
                            switch_row(
                                ctx,
                                None,
                                title,
                                None,
                                focused,
                                move || self.silent(),
                                || true,
                                press,
                            )
                        } else {
                            let (title, codec) = if menu == Menu::Video && !self.shell.tv {
                                match title.rsplit_once(' ') {
                                    Some((quality, codec @ ("AVC" | "HEVC" | "AV1" | "Dolby"))) => {
                                        (
                                            quality.trim_end().replace("  ·  ", " · "),
                                            Some(SharedString::from(codec.to_owned())),
                                        )
                                    }
                                    _ => (title, None),
                                }
                            } else {
                                (title, None)
                            };
                            let detail = control
                                .map(|c| SharedString::from(c.value(&self.danmaku.get())))
                                .or(codec);
                            let checked = move || {
                                if menu == Menu::Speed && compact {
                                    self.rates.with(|rates| {
                                        rates.get(index).is_some_and(|&r| {
                                            f64::from(r) / 100. == self.speed.get()
                                        })
                                    })
                                } else {
                                    !matches!(
                                        menu,
                                        Menu::Comments(None) | Menu::Time | Menu::Markers
                                    ) && index == selected
                                }
                            };
                            styled_row(
                                ctx,
                                None,
                                title,
                                detail.unwrap_or_default(),
                                focused,
                                checked,
                                control.is_some() || (compact && (audio_menu || caption_link)),
                                || true,
                                press,
                                compact,
                                compact && menu == Menu::Speed,
                            )
                            .bg(move || {
                                if crate::kit::focus::shows_focus(ctx.get(), focused()) {
                                    tokens::FOCUS_SURFACE.rgba()
                                } else if checked() {
                                    tokens::INK.rgba().opacity(0.07)
                                } else {
                                    tokens::transparent()
                                }
                            })
                        };
                        row.when(compact, |v| {
                            v.min_h(|| px(36.)).h(px(36.)).px(px(6.)).gap(px(6.)).when(
                                divider,
                                |v| {
                                    v.border_t(move || px(1. / pixel_ratio().max(1.)))
                                        .border_color(tokens::hairline)
                                },
                            )
                        })
                        .test_id(&format!("player-choice-{index}"))
                    })
                })
                .flex_1()
                .element_ref(&self.menu_list)
                .initial_scroll_index(self.item.get_untracked())
                .content_padding(px(if compact { 0. } else { tokens::space::SM }))
                .row_gap(px(if compact { 0. } else { tokens::space::XS }))
                .estimated_item_size(px(if compact {
                    36.
                } else {
                    ctx.get_untracked().sheet_row_height()
                }));

                view().flex_1().min_h_0().child(body)
            }
        };
        if let Some(tool) = tool {
            self.option_popover(menu, title, tool, body)
        } else if compact {
            let rows = self.option_rows(menu);
            config.content_height =
                Some(36. * (rows + usize::from(self.parent_title(menu).is_some())) as f32 + 42.);
            adaptive_sheet(
                ctx,
                config.without_header(),
                dismiss,
                view()
                    .flex_1()
                    .min_h_0()
                    .p(px(8.))
                    .children(
                        self.parent_title(menu)
                            .map(|label| kit::sheet::back_row(label.into(), dismiss)),
                    )
                    .child(body),
            )
        } else {
            adaptive_sheet(ctx, config, dismiss, body)
        }
    }
}
