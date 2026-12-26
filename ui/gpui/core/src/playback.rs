use app_core::{Episode, VideoCard, links::CommentAnchor};
use gpui_kit::{AsyncWindowContext, Context, WeakEntity, Window};
use media_core::playlist::Playlist;
pub use media_core::playback::AutoFullscreen;

pub use app_core::list::ListAction;

use crate::{navigation::Page, services::LocalHistory};

mod preview;
mod suspended;

pub use preview::{PreviewStart, start_muted_preview};
pub use suspended::{ResumeScope, SuspendedPlayback, SuspendedVisit};

pub fn update_in_owner_window<T: 'static, R>(
    view: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
    update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
) -> gpui_kit::Result<R> {
    cx.update(|window, cx| view.update(cx, |view, cx| update(view, window, cx)))?
}

pub struct PlaybackWindow {
    #[cfg(target_os = "linux")]
    owner: Option<platform::desktop::WaylandOwner>,
}

impl PlaybackWindow {
    pub fn new(_window: &Window, _cx: &gpui_kit::App) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            owner: platform::desktop::WaylandOwner::for_window(_window, _cx),
        }
    }

    pub fn is_detached(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(owner) = &self.owner {
            return owner.is_detached();
        }
        false
    }

    pub async fn reattach(&mut self, _cx: &mut AsyncWindowContext) {
        #[cfg(target_os = "linux")]
        if let Some(owner) = &mut self.owner {
            owner.reattach(_cx).await;
        }
    }

    pub(crate) fn reveal(&self, _cx: &gpui_kit::AsyncApp) {
        #[cfg(target_os = "linux")]
        if let Some(owner) = &self.owner {
            owner.reveal(_cx);
        }
    }
}

pub use app_core::streams::CdnSample;

pub use media_core::playback::FITS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Departure {
    Other,
    HomeMiniPlayer,
    Playback,
    FullscreenPlayback,
    Closing,
    SameView,
}

impl Departure {
    pub fn to_page(page: Page, enabled: bool) -> Self {
        if enabled && matches!(page, Page::Home(_)) {
            Self::HomeMiniPlayer
        } else {
            Self::Other
        }
    }

    pub fn presentation(self, external: bool, can_embed: bool) -> Option<Presentation> {
        if matches!(self, Self::Playback | Self::FullscreenPlayback | Self::Closing) {
            None
        } else if external {
            Some(Presentation::External)
        } else if self == Self::HomeMiniPlayer && can_embed {
            Some(Presentation::Embedded)
        } else {
            None
        }
    }

    pub fn allows_suspend(self) -> bool {
        matches!(self, Self::Other | Self::HomeMiniPlayer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    External,
    Embedded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaybackSurface {
    Page,
    Embedded,
    Hidden,
}

impl PlaybackSurface {
    pub fn on_departure(presentation: Option<Presentation>) -> Self {
        match presentation {
            Some(Presentation::Embedded) => Self::Embedded,
            _ => Self::Hidden,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaybackTitlePlacement {
    TitleBar,
    Page,
}

#[derive(Clone, Copy)]
pub enum FrameOutput<'a> {
    Window(&'a Window),
    Preserve(&'a Window),
}

#[derive(Clone, Default)]
pub struct VideoOpen {
    pub card: Option<VideoCard>,
    pub playlist: Option<Playlist<Episode>>,
    pub anchor: Option<CommentAnchor>,
    pub play_now: bool,
    pub audio_only: bool,
}

#[derive(Clone)]
pub struct ListPlayback {
    pub audio_only: bool,
    playlist: Playlist<Episode>,
    from_beginning: bool,
    continuation: Option<app_core::list::Continuation>,
}

impl ListPlayback {
    pub fn playlist(&self) -> &Playlist<Episode> {
        &self.playlist
    }

    pub fn link(&self) -> app_core::links::VideoLink {
        let entry = self.playlist.current();
        self.continuation
            .map_or_else(|| entry.playback_link(self.from_beginning), |target| target.link(entry))
    }

    pub fn continuing(entries: Vec<Episode>, target: app_core::list::Continuation) -> Option<Self> {
        Some(Self {
            audio_only: false,
            playlist: Playlist::new(entries, target.index(), media_core::playlist::Order::Forward)?,
            from_beginning: false,
            continuation: Some(target),
        })
    }

    pub fn new(entries: Vec<Episode>, action: ListAction, cx: &gpui_kit::App) -> Option<Self> {
        let start = action.start(&entries, LocalHistory::recent_playback(cx))?;
        Some(Self {
            audio_only: action == ListAction::Audio,
            playlist: Playlist::new(entries, start.index, start.order)?,
            from_beginning: start.from_beginning,
            continuation: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Departure, Presentation};
    use crate::navigation::{Destination, HomeTab, Page};

    #[test]
    fn only_an_enabled_departure_to_home_opens_the_mini_player() {
        let home = Page::Home(HomeTab::Recommend);
        let other = Page::Section(Destination::Search);
        assert_eq!(
            Departure::to_page(home, true).presentation(false, true),
            Some(Presentation::Embedded)
        );
        assert_eq!(Departure::to_page(home, false).presentation(false, true), None);
        assert_eq!(Departure::to_page(other, true).presentation(false, true), None);
        assert_eq!(Departure::to_page(home, true).presentation(false, false), None);
    }

    #[test]
    fn opening_another_player_does_not_keep_the_previous_presentation() {
        for departure in [Departure::Playback, Departure::FullscreenPlayback] {
            assert_eq!(departure.presentation(true, true), None);
        }
    }

    #[test]
    fn external_playback_continues_without_opening_the_mini_player() {
        for departure in [Departure::HomeMiniPlayer, Departure::Other] {
            assert_eq!(departure.presentation(true, true), Some(Presentation::External));
            assert_eq!(departure.presentation(true, false), Some(Presentation::External));
        }
    }
}
