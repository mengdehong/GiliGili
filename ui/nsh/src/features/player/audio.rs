use nsh_core::{ResizeMode, element::ImageSrc};

use super::*;
use mobile_client::playback::Choice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Track(Choice),
    AudioMenu,
}

impl Player {
    pub(super) fn can_listen(self) -> bool {
        self.shell.online_audio && self.with_catalog(|c| c.is_some_and(Playback::can_listen))
    }

    pub(super) fn toggle_audio(self) {
        if self.can_listen() {
            self.change_stream(Choice::AudioOnly(!self.audio_only()));
            self.reveal();
        } else {
            self.message("本集没有可单独播放的音轨");
        }
    }

    fn stream_items(self, menu: Menu) -> Vec<(String, Item)> {
        self.with_catalog(|c| {
            let Some(playback) = c else {
                return vec![];
            };
            let mut items = vec![];
            if menu == Menu::Audio || playback.audio_only() {
                if menu == Menu::Video {
                    items.push(("恢复画面".into(), Item::Track(Choice::AudioOnly(false))));
                }
                items.extend(
                    playback
                        .audio_tracks()
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| (label, Item::Track(Choice::Audio(index)))),
                );
            } else {
                if self.shell.online_audio && playback.can_listen() {
                    items.push(("仅播放音频".into(), Item::Track(Choice::AudioOnly(true))));
                }
                let automatic = if playback.video_choice().is_none() {
                    format!("自动  ·  {}", playback.current_label())
                } else {
                    "自动".into()
                };
                items.push((automatic, Item::Track(Choice::Automatic)));
                items.extend(
                    playback
                        .qualities()
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| (label, Item::Track(Choice::Video(index)))),
                );
                if playback.multiple_audio_tracks() {
                    items.push(("选择音轨".into(), Item::AudioMenu));
                }
            }
            items
        })
    }

    pub(super) fn stream_labels(self, menu: Menu) -> Vec<String> {
        let (labels, actions) = self.stream_items(menu).into_iter().unzip();
        self.stream_actions.replace(actions);
        labels
    }

    pub(super) fn stream_index(self, menu: Menu) -> usize {
        let active = self.with_catalog(|c| {
            let playback = c?;
            if menu == Menu::Audio || playback.audio_only() {
                playback.audio_choice().map(Choice::Audio)
            } else {
                Some(
                    playback
                        .video_choice()
                        .map_or(Choice::Automatic, Choice::Video),
                )
            }
        });
        self.stream_actions.with(|items| {
            active
                .and_then(|choice| items.iter().position(|item| *item == Item::Track(choice)))
                .unwrap_or_default()
        })
    }

    pub(super) fn choose_stream(self, index: usize) {
        match self.stream_actions.with(|items| items.get(index).copied()) {
            Some(Item::Track(choice)) => self.change_stream(choice),
            Some(Item::AudioMenu) => self.show_menu(Menu::Audio),
            None => self.message("播放轨道已经失效"),
        }
    }

    pub(super) fn toggle_background(self) {
        if !self.shell.background_audio || !self.audio_only() {
            return;
        }
        if let Some(id) = self.session_id()
            && self.with_native_untracked(|s| {
                s.is_some_and(|s| s.background_audio || (s.audio_ready && s.playing))
            })
        {
            self.video.command("backgroundAudio", json!(id));
        } else {
            self.message("开始播放音频后可开启后台播放");
        }
        self.reveal();
    }

    pub(super) fn background_button(self) -> View {
        let ctx = self.shell.ui_ctx;
        let active = computed(move || self.with_native(|s| s.is_some_and(|s| s.background_audio)));
        let focused = move || self.tool.get() == Some(Tool::Background);
        kit::player_chrome::hud_chip(
            ctx,
            move || {
                if active.get() {
                    "后台已开"
                } else {
                    "后台播放"
                }
            },
            focused,
            move || active.get(),
            move || {
                self.shell.note_touch_input();
                self.tool.set(None);
                self.toggle_background();
            },
        )
        .test_id("background-audio")
        .label(move || {
            if active.get() {
                "关闭后台播放"
            } else {
                "本集后台播放"
            }
        })
    }

    pub(super) fn audio_artwork(self, height: Signal<f32>) -> View {
        let tv = self.shell.tv;
        let detail = self.detail.get();
        let local = detail.local();
        let poster = if let Some(download) = local {
            download
                .cover
                .as_ref()
                .map(|cover| ImageSrc::from(cover.uri().to_owned()))
        } else {
            mobile_client::catalog::thumbnail(detail.video.cover.as_deref(), 640)
                .map(ImageSrc::from)
        };
        let title = if local.is_some() {
            "离线音频"
        } else {
            "仅播放音频"
        };
        let header = move || if self.is_fullscreen() { 64. } else { 54. };
        let space = move || (height.get() - header() - self.controls_height.get()).max(0.);
        let compact = computed(move || !tv && space() < 156.);
        let cover_width = move || {
            if compact.get() {
                return ((space() - 12.) * 16. / 9.)
                    .clamp(0., 144.)
                    .min((self.width.get() - 148.).max(0.));
            }
            let max = if tv { 540. } else { 430. };
            ((space() - 72.) * 16. / 9.)
                .clamp(0., max)
                .min(self.width.get() * 0.78)
        };
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None)
            .test_id("player-audio")
            .bg(rgb(0x151920))
            .pt(move || px(header()))
            .pb(move || px(self.controls_height.get()))
            .overflow_hidden()
            .items_center()
            .justify_center()
            .child(dynamic(move || {
                let poster = poster.clone();
                let row = if compact.get() {
                    view().flex_row()
                } else {
                    view()
                };
                row.items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(when(
                        move || cover_width() >= 88.,
                        move || {
                            view()
                                .test_id("audio-cover")
                                .w(move || px(cover_width()))
                                .aspect_ratio(16. / 9.)
                                .rounded(px(10.))
                                .overflow_hidden()
                                .bg(ACTIVE)
                                .items_center()
                                .justify_center()
                                .child(icon(SOUND, if tv { 56. } else { 36. }, || ACCENT.rgba()))
                                .child(poster.clone().map(|src| {
                                    image(src)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ResizeMode::Cover)
                                }))
                        },
                    ))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.))
                            .items_center()
                            .child(icon(SOUND, if tv { 22. } else { 17. }, || ACCENT.rgba()))
                            .child(label(title, if tv { 20. } else { 15. }, PRIMARY)),
                    )
            }))
    }
}
