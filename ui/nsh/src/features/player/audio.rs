use nsh_core::{ResizeMode, element::ImageSrc};

use super::*;
use nsh_client::playback::Choice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Track(Choice),
    AudioMenu,
    VideoRoutesMenu,
    AudioRoutesMenu,
    TranslationMenu,
}

impl Player {
    pub(in crate::features) fn can_browse_audio(self) -> bool {
        !self.shell.tv
            && (self.offline == Some(Kind::Audio)
                || self.shell.caps.online_audio && self.choices().is_some_and(Choices::audio_only))
    }

    pub(in crate::features) fn audio_key(self, key: &str) {
        if matches!(key, "play" | "toggle")
            && self.session.with_untracked(SessionState::error) == Some(PlaybackError::NeedsVideo)
        {
            return;
        }
        self.key(key);
    }

    pub(in crate::features) fn audio_controls(self) -> impl IntoElement {
        let state = computed(move || {
            self.session.with(|state| match state.error() {
                Some(PlaybackError::NeedsVideo) => None,
                Some(_) => Some((REFRESH, "重试音频", "play")),
                None if matches!(
                    state,
                    SessionState::CheckingResume { .. } | SessionState::Idle
                ) =>
                {
                    None
                }
                None if state.is_playing() || state.is_requested() => {
                    Some((PAUSE, "暂停", "pause"))
                }
                None => Some((PLAY, "继续播放", "play")),
            })
        });
        dynamic(move || {
            let (icon, label, key) = state.get()?;
            Some(
                kit::controls::icon_button(
                    self.shell.ui_ctx,
                    icon,
                    label,
                    || false,
                    || false,
                    move || self.audio_key(key),
                )
                .test_id("audio-strip-toggle"),
            )
        })
    }

    pub(in crate::features) fn audio_time(self) -> String {
        self.session.with(|state| match state.error() {
            Some(PlaybackError::NeedsVideo) => "本集没有独立音轨".into(),
            Some(_) => "音频加载失败".into(),
            None if state.duration_ms() == 0 => "正在加载音频…".into(),
            None => format!(
                "{} / {}",
                clock(state.position_ms() / 1000),
                clock(state.duration_ms() / 1000)
            ),
        })
    }

    pub(in crate::features) fn audio_poster(self, width: u16) -> Option<ImageSrc> {
        let detail = self.detail.get();
        if let Some(download) = detail.local() {
            download
                .cover
                .as_ref()
                .map(|cover| ImageSrc::from(cover.uri().to_owned()))
        } else {
            nsh_client::catalog::thumbnail(detail.video.cover.as_deref(), width).map(ImageSrc::from)
        }
    }

    pub(super) fn can_listen(self) -> bool {
        self.shell.caps.online_audio && self.with_catalog(|c| c.is_some_and(Playback::can_listen))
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
            if self.shell.family == UiFamily::Phone && menu == Menu::Video && !playback.audio_only()
            {
                let qualities = playback.qualities();
                if qualities.len() < 2 {
                    return Vec::new();
                }
                return qualities
                    .into_iter()
                    .map(|(quality, label)| (label.to_owned(), Item::Track(Choice::Video(quality))))
                    .collect();
            }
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
                if (self.shell.family != UiFamily::Phone || playback.audio_only())
                    && playback.audio_routes().len() > 1
                {
                    items.push(("切换音频线路".into(), Item::AudioRoutesMenu));
                }
            } else {
                if self.shell.caps.online_audio && playback.can_listen() {
                    items.push(("听视频".into(), Item::Track(Choice::AudioOnly(true))));
                }
                let automatic = if playback.video_choice().is_none() {
                    format!("自动 · {}", self.quality.get_untracked())
                } else {
                    "自动".into()
                };
                items.push((automatic, Item::Track(Choice::Automatic)));
                items.extend(playback.qualities().into_iter().map(|(quality, label)| {
                    (label.to_owned(), Item::Track(Choice::Video(quality)))
                }));
                if playback.multiple_audio_tracks() {
                    items.push(("选择音轨".into(), Item::AudioMenu));
                }
                if playback.video_routes().len() > 1 {
                    items.push(("切换视频线路".into(), Item::VideoRoutesMenu));
                }
                if playback.audio_routes().len() > 1 {
                    items.push(("切换音频线路".into(), Item::AudioRoutesMenu));
                }
                if !self.shell.tv && playback.has_translations() {
                    items.push(("原声翻译".into(), Item::TranslationMenu));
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
            } else if self.shell.family == UiFamily::Phone {
                playback.current_video_quality().map(Choice::Video)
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
            Some(Item::VideoRoutesMenu) => self.show_menu(Menu::VideoRoutes),
            Some(Item::AudioRoutesMenu) => self.show_menu(Menu::AudioRoutes),
            Some(Item::TranslationMenu) => self.show_menu(Menu::Translation),
            None => self.message("播放轨道已经失效"),
        }
    }

    pub(super) fn audio_artwork(self, height: Signal<f32>) -> View {
        let tv = self.shell.tv;
        let detail = self.detail.get();
        let local = detail.local();
        let poster = self.audio_poster(640);
        let title = if local.is_some() {
            "离线音频"
        } else {
            "听视频"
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
