use gpui_kit::{Context, Window};

use ui_core::{actions::OpenSettings, navigation::SettingsSection as Section};

use super::{DetailView, Load};

#[derive(Clone, Copy)]
pub enum VideoCommand {
    Download,
    Quality,
    Speed,
    Share,
    CopyTimeLink,
    DanmakuStyle,
    DanmakuRules,
    OwnerProfile,
    Repeat,
    Preferences,
}

impl VideoCommand {
    const ALL: [Self; 10] = [
        Self::Download,
        Self::Quality,
        Self::Speed,
        Self::Share,
        Self::CopyTimeLink,
        Self::DanmakuStyle,
        Self::DanmakuRules,
        Self::OwnerProfile,
        Self::Repeat,
        Self::Preferences,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Download => "下载视频",
            Self::Quality => "切换清晰度",
            Self::Speed => "切换播放倍速",
            Self::Share => "分享视频",
            Self::CopyTimeLink => "复制当前时间点链接",
            Self::DanmakuStyle => "弹幕样式",
            Self::DanmakuRules => "弹幕屏蔽词设置",
            Self::OwnerProfile => "打开 UP 主主页",
            Self::Repeat => "切换单集循环",
            Self::Preferences => "打开播放器设置",
        }
    }

    fn available(self, view: &DetailView, window: &Window) -> bool {
        let fullscreen = view.is_player_fullscreen(window);
        match self {
            Self::Download => !fullscreen && view.download_source().is_some(),
            Self::Quality => view.keyboard_quality_available(window),
            Self::Speed => !view.controls_locked(window) && view.playback_available(),
            Self::Share => !fullscreen && view.share_link(None, None).is_some(),
            Self::CopyTimeLink => view.share_position().is_some(),
            Self::DanmakuStyle => !view.controls_locked(window) && view.danmaku_composer_available(),
            Self::DanmakuRules => {
                view.playback_kind().supports_danmaku_controls() && !view.media.audio_only
            }
            Self::OwnerProfile => view.owner_profile_available(),
            Self::Repeat => view.playback_available(),
            Self::Preferences => true,
        }
    }
}

impl DetailView {
    pub(super) fn playback_available(&self) -> bool {
        self.playback.is_active()
            || self.playback_kind().is_local_file()
            || matches!(&self.detail, Load::Ready(video) if video.start.is_ok())
    }

    pub fn video_commands(&self, window: &Window) -> Vec<VideoCommand> {
        VideoCommand::ALL
            .into_iter()
            .filter(|command| command.available(self, window))
            .collect()
    }

    pub fn run_video_command(
        &mut self,
        command: VideoCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !command.available(self, window) {
            return;
        }
        match command {
            VideoCommand::Download => {
                if let Some(source) = self.download_source() {
                    if self.expanded_player_mode(window).is_some() {
                        self.open_player_sidebar_intro(window, cx);
                    }
                    self.open_download_panel(source, window, cx);
                    window.focus(&self.download_focus, cx);
                    if self.expanded_player_mode(window).is_none() {
                        self.interaction_anchor.scroll_to(window, cx);
                    }
                }
            }
            VideoCommand::Quality => self.open_keyboard_quality(window, cx),
            VideoCommand::Speed => self.open_keyboard_speed(window, cx),
            VideoCommand::Share => {
                window.focus(&self.focus, cx);
                let origin = self.shortcut_panel_origin(window);
                self.open_video_share(origin, window, cx);
                if self.expanded_player_mode(window).is_none() {
                    self.interaction_anchor.scroll_to(window, cx);
                }
            }
            VideoCommand::CopyTimeLink => {
                self.copy_time_link(window, cx);
            }
            VideoCommand::DanmakuStyle => {
                self.reveal_keyboard_controls(window, cx);
                self.open_keyboard_danmaku_style(window, cx);
            }
            VideoCommand::DanmakuRules => {
                window.dispatch_action(Box::new(OpenSettings::Section(Section::Danmaku)), cx);
            }
            VideoCommand::OwnerProfile => {
                self.open_owner_profile(window, cx);
            }
            VideoCommand::Repeat => self.toggle_repeat(cx),
            VideoCommand::Preferences => {
                window.dispatch_action(Box::new(OpenSettings::Section(Section::Playback)), cx);
            }
        }
    }
}
