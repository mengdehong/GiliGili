use super::*;
use crate::kit::controls::switch_row;
use crate::kit::sheet::{SheetConfig, adaptive_sheet, styled_row};
use app_core::streams::AudioTranslation;
use media_core::playback::SuperResolution;
use nsh_client::preferences::SuperResolutionMode;

impl Player {
    pub(super) fn active_super_resolution_mode(self) -> SuperResolutionMode {
        if self.shell.policy_untracked().is_tv() {
            return SuperResolutionMode::Off;
        }
        self.sr_override.get_untracked().unwrap_or_else(|| {
            self.shell
                .preferences
                .with_untracked(|p| p.super_resolution)
        })
    }

    pub(super) fn active_super_resolution(self) -> SuperResolution {
        let anime = self.detail.get().is_anime();
        self.active_super_resolution_mode().resolve(anime)
    }

    pub(super) fn super_resolution_labels(self) -> Vec<String> {
        let kind = if self.detail.get().is_anime() {
            "Anime4K"
        } else {
            "通用增强"
        };
        vec![
            "关闭（原画）".to_owned(),
            format!("性能 · {kind}"),
            format!("质量 · {kind}"),
        ]
    }

    pub(super) fn super_resolution_index(self) -> usize {
        let active = self.active_super_resolution_mode();
        SuperResolutionMode::ALL
            .iter()
            .position(|&mode| mode == active)
            .unwrap_or(0)
    }

    pub(super) fn choose_super_resolution(self, index: usize) {
        let Some(&mode) = SuperResolutionMode::ALL.get(index) else {
            return;
        };
        if self.active_super_resolution_mode() == mode {
            return;
        }
        let previous = self.sr_override.get_untracked();
        self.sr_override.set(Some(mode));
        if self.phone_quality(Menu::Video)
            && let Some(result) =
                self.with_catalog_mut(|p| Some(p?.source(Duration::from_millis(self.position()))))
        {
            match result {
                Ok(source) => {
                    let playing = self
                        .session
                        .with_untracked(|s| s.is_requested() || s.is_playing());
                    self.present(source, playing);
                }
                Err(error) => {
                    self.sr_override.set(previous);
                    self.message(describe(&error));
                }
            }
            return;
        }
        self.message(if mode == SuperResolutionMode::Off {
            "超分辨率已关闭".to_owned()
        } else {
            format!("超分辨率：{}", mode.label())
        });
        self.reload_video();
    }

    pub(super) fn video_route_labels(self) -> Vec<String> {
        self.with_catalog(|c| {
            let Some(playback) = c else {
                return vec![];
            };
            let mut rows = vec!["自动选择".to_owned()];
            rows.extend(playback.video_routes().into_iter().map(|host| {
                if app_core::streams::is_pcdn_host(&host) {
                    format!("{host}  ·  PCDN")
                } else {
                    host
                }
            }));
            rows
        })
    }

    pub(super) fn audio_route_labels(self) -> Vec<String> {
        self.with_catalog(|c| {
            let Some(playback) = c else {
                return vec![];
            };
            let mut rows = vec!["自动选择".to_owned()];
            rows.extend(playback.audio_routes().into_iter().map(|host| {
                if app_core::streams::is_pcdn_host(&host) {
                    format!("{host}  ·  PCDN")
                } else {
                    host
                }
            }));
            rows
        })
    }

    pub(super) fn video_route_index(self) -> usize {
        self.with_catalog(|c| {
            let Some(playback) = c else { return 0 };
            let Some(current) = playback.video_route() else {
                return 0;
            };
            playback
                .video_routes()
                .iter()
                .position(|host| host == current)
                .map_or(0, |i| i + 1)
        })
    }

    pub(super) fn audio_route_index(self) -> usize {
        self.with_catalog(|c| {
            let Some(playback) = c else { return 0 };
            let Some(current) = playback.audio_route() else {
                return 0;
            };
            playback
                .audio_routes()
                .iter()
                .position(|host| host == current)
                .map_or(0, |i| i + 1)
        })
    }

    pub(super) fn choose_video_route(self, index: usize) {
        let host = if index == 0 {
            None
        } else {
            let Some(host) = self.with_catalog(|c| c?.video_routes().into_iter().nth(index - 1))
            else {
                self.message("视频线路已失效");
                return;
            };
            Some(host)
        };
        let position = Duration::from_millis(self.position());
        let playing = self
            .session
            .with_untracked(|state| state.is_requested() || state.is_playing());
        let label = host.clone().unwrap_or_else(|| "自动".to_owned());
        let result = self.with_catalog_mut(|c| {
            let Some(playback) = c else {
                return Err(RequestError::Unavailable("播放轨道已经失效。".into()));
            };
            playback.set_video_route(host, position)
        });
        match result {
            Ok(Some(source)) => {
                self.message(format!("视频线路：{label}"));
                self.present(source, playing);
            }
            Ok(None) => {}
            Err(error) => self.message(describe(&error)),
        }
    }

    pub(super) fn choose_audio_route(self, index: usize) {
        let host = if index == 0 {
            None
        } else {
            let Some(host) = self.with_catalog(|c| c?.audio_routes().into_iter().nth(index - 1))
            else {
                self.message("音频线路已失效");
                return;
            };
            Some(host)
        };
        let position = Duration::from_millis(self.position());
        let playing = self
            .session
            .with_untracked(|state| state.is_requested() || state.is_playing());
        let label = host.clone().unwrap_or_else(|| "自动".to_owned());
        let result = self.with_catalog_mut(|c| {
            let Some(playback) = c else {
                return Err(RequestError::Unavailable("播放轨道已经失效。".into()));
            };
            playback.set_audio_route(host, position)
        });
        match result {
            Ok(Some(source)) => {
                self.message(format!("音频线路：{label}"));
                self.present(source, playing);
            }
            Ok(None) => {}
            Err(error) => self.message(describe(&error)),
        }
    }

    pub(super) fn translation_labels(self) -> Vec<String> {
        self.with_catalog(|c| {
            let Some(playback) = c else {
                return vec![];
            };
            std::iter::once("关闭翻译".to_owned())
                .chain(playback.translations().iter().map(|lang| {
                    if lang.automatic {
                        format!("{}（AI）", lang.label)
                    } else {
                        lang.label.clone()
                    }
                }))
                .collect()
        })
    }

    pub(super) fn translation_index(self) -> usize {
        self.with_catalog(|c| {
            let Some(playback) = c else { return 0 };
            match playback.translation() {
                AudioTranslation::Off => 0,
                AudioTranslation::Language(code) => playback
                    .translations()
                    .iter()
                    .position(|lang| lang.code == *code)
                    .map_or(0, |i| i + 1),
            }
        })
    }

    pub(super) fn choose_translation(self, index: usize) {
        let next = if index == 0 {
            AudioTranslation::Off
        } else {
            let Some(code) = self.with_catalog(|c| {
                c?.translations()
                    .get(index - 1)
                    .map(|lang| lang.code.clone())
            }) else {
                return;
            };
            AudioTranslation::Language(code)
        };
        let unchanged = self.with_catalog(|c| c.is_some_and(|p| *p.translation() == next));
        if unchanged {
            return;
        }
        let detail = self.detail.get();
        let clip = self.active_clip();
        let playing = self
            .session
            .with_untracked(|state| state.is_requested() || state.is_playing());
        let target_label = if index == 0 {
            "原声".to_owned()
        } else {
            self.with_catalog(|c| {
                c.and_then(|p| p.translations().get(index - 1).map(|l| l.label.clone()))
                    .unwrap_or_else(|| "翻译".to_owned())
            })
        };
        self.message("正在切换原声翻译…");
        self.shell.load(
            self.translation_task,
            Priority::Playback,
            move |app| Playback::fetch_translation(app, &detail, &clip, next),
            move |result| match result {
                Ok(catalog) => {
                    let position = Duration::from_millis(self.position());
                    let applied = self.with_catalog_mut(|c| {
                        let Some(playback) = c else {
                            return Err(RequestError::Unavailable("播放轨道已经失效。".into()));
                        };
                        playback.apply_translation(catalog, position)
                    });
                    match applied {
                        Ok(source) => {
                            self.message(format!("原声翻译：{target_label}"));
                            self.present(source, playing);
                        }
                        Err(error) => self.message(describe(&error)),
                    }
                }
                Err(error) => self.message(format!("无法切换原声翻译：{}", describe(&error))),
            },
        );
    }

    pub(super) fn parent_title(self, menu: Menu) -> Option<&'static str> {
        match menu {
            Menu::Audio | Menu::VideoRoutes | Menu::AudioRoutes | Menu::Translation => {
                Some("画质与音频")
            }
            Menu::Order => Some("播完后"),
            Menu::Caption(c) if let Some(parent) = c.parent(self.shell.tv) => Some(parent.title()),
            Menu::Comments(Some(_)) => Some("弹幕"),
            _ => self.menu_parent_untracked().map(|_| "返回播放工具"),
        }
    }
    pub(super) fn popup_sheet(self, menu: Menu, tool: Option<Tool>) -> View {
        if self.phone_grid(menu) {
            return self.phone_options(menu, tool);
        }
        let ctx = self.shell.ui_ctx;
        let options = self.menu_labels;
        let selected = self.checked.get();
        let title = match menu {
            Menu::Video if self.audio_only() => "音质与画面",
            Menu::Video if self.can_listen() => "画质与音频",
            Menu::Sound => self.sound_title(),
            _ => menu.title(),
        };
        let is_sub = self.menu_parent_untracked().is_some()
            || matches!(
                menu,
                Menu::Audio
                    | Menu::VideoRoutes
                    | Menu::AudioRoutes
                    | Menu::Translation
                    | Menu::Order
                    | Menu::Comments(Some(_))
            );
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
            Menu::AudioDelay => self.audio_delay_controls(),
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
                        let audio_menu = matches!(menu, Menu::Video | Menu::Audio)
                            && self.stream_actions.with(|a| {
                                matches!(
                                    a.get(index),
                                    Some(
                                        audio::Item::AudioMenu
                                            | audio::Item::VideoRoutesMenu
                                            | audio::Item::AudioRoutesMenu
                                            | audio::Item::TranslationMenu
                                    )
                                )
                            });
                        let (caption_group, caption_link) = if matches!(menu, Menu::Caption(_)) {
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
                            let detail =
                                control.map(|c| SharedString::from(c.value(&self.danmaku.get())));
                            let checked = move || selected == Some(index);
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
                                false,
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
            let row_height = if menu == Menu::AudioDelay {
                ctx.get_untracked().sheet_row_height()
            } else {
                36.
            };
            config.content_height = Some(
                row_height * (rows + usize::from(self.parent_title(menu).is_some())) as f32 + 46.,
            );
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
                            .map(|name| {
                                if self.shell.family == UiFamily::Phone {
                                    menu.title()
                                } else {
                                    name
                                }
                            })
                            .map(|label| kit::sheet::back_row(label.into(), dismiss)),
                    )
                    .child(body),
            )
        } else {
            adaptive_sheet(ctx, config, dismiss, body)
        }
    }
}
