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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ListOrigin {
    WatchLater,
    Favorites,
    Subscription,
    Uploads,
    Collection,
    Weekly,
    Dynamics,
}

impl ListOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::WatchLater => crate::navigation::Library::WatchLater.label(),
            Self::Favorites => "收藏夹",
            Self::Subscription => "订阅合集",
            Self::Uploads => "视频投稿",
            Self::Collection => "空间合集",
            Self::Weekly => "每周必看",
            Self::Dynamics => "动态视频",
        }
    }
}

pub struct EpisodePage {
    pub entries: Vec<Episode>,
    pub has_more: bool,
}

type PageReader =
    Box<dyn FnMut(&app_core::Application) -> Result<EpisodePage, app_core::RequestError> + Send>;

#[derive(Clone)]
pub struct PlaylistPages(std::sync::Arc<dyn Fn() -> PageReader + Send + Sync>);

impl PlaylistPages {
    pub fn reader(&self) -> PageReader {
        (self.0)()
    }
}

#[derive(Clone, Default)]
pub struct VideoOpen {
    pub card: Option<VideoCard>,
    pub playlist: Option<Playlist<Episode>>,
    pub list_origin: Option<ListOrigin>,
    pub pages: Option<PlaylistPages>,
    pub anchor: Option<CommentAnchor>,
    pub play_now: bool,
    pub audio_only: bool,
}

#[derive(Clone)]
pub struct ListPlayback {
    origin: ListOrigin,
    pages: Option<PlaylistPages>,
    pub audio_only: bool,
    playlist: Playlist<Episode>,
    from_beginning: bool,
    continuation: Option<app_core::list::Continuation>,
}

impl ListPlayback {
    pub fn open(&self) -> VideoOpen {
        VideoOpen {
            playlist: Some(self.playlist.clone()),
            list_origin: Some(self.origin),
            pages: self.pages.clone(),
            audio_only: self.audio_only,
            play_now: true,
            ..Default::default()
        }
    }

    pub fn with_pages(
        mut self,
        read: impl FnMut(&app_core::Application) -> Result<EpisodePage, app_core::RequestError>
        + Clone
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.pages = Some(PlaylistPages(std::sync::Arc::new(move || Box::new(read.clone()))));
        self
    }

    pub fn link(&self) -> app_core::links::VideoLink {
        let entry = self.playlist.current();
        self.continuation
            .map_or_else(|| entry.playback_link(self.from_beginning), |target| target.link(entry))
    }

    pub fn from_video(
        origin: ListOrigin,
        mut entries: Vec<Episode>,
        link: &app_core::links::VideoLink,
    ) -> Option<Self> {
        let index = entries
            .iter()
            .position(|entry| entry.link.id == link.id && entry.link.part == link.part)?;
        entries[index].link = link.clone();
        Self::selected(origin, entries, index)
    }

    fn selected(origin: ListOrigin, entries: Vec<Episode>, index: usize) -> Option<Self> {
        Some(Self {
            origin,
            pages: None,
            audio_only: false,
            playlist: Playlist::new(entries, index, media_core::playlist::Order::Forward)?,
            from_beginning: false,
            continuation: None,
        })
    }

    pub fn continuing(
        origin: ListOrigin,
        entries: Vec<Episode>,
        target: app_core::list::Continuation,
    ) -> Option<Self> {
        Some(Self {
            continuation: Some(target),
            ..Self::selected(origin, entries, target.index())?
        })
    }

    pub fn new(
        origin: ListOrigin,
        entries: Vec<Episode>,
        action: ListAction,
        cx: &gpui_kit::App,
    ) -> Option<Self> {
        let start = action.start(&entries, LocalHistory::recent_playback(cx))?;
        Some(Self {
            origin,
            pages: None,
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
    fn opening_a_list_video_keeps_the_clicked_part_and_timestamp() {
        use super::{ListOrigin, ListPlayback};
        use app_core::{Episode, links::VideoLink};
        let entries = [1, 2, 3].map(|part| Episode {
            link: VideoLink::parse(&format!("https://www.bilibili.com/video/BV1xx411c7mD?p={part}"))
                .unwrap(),
            title: part.to_string(),
            cover: None,
            cid: None,
            duration: None,
        });
        let target = VideoLink::parse("https://www.bilibili.com/video/BV1xx411c7mD?p=2&t=18").unwrap();
        let playback =
            ListPlayback::from_video(ListOrigin::Dynamics, entries.to_vec(), &target).unwrap();
        assert_eq!(playback.link(), target);
        let open = playback.open();
        assert_eq!(open.list_origin, Some(ListOrigin::Dynamics));
        assert_eq!(open.playlist.unwrap().current_index(), 1);
    }

    #[test]
    fn departure_presentation_follows_destination_and_external_playback() {
        let home = Page::Home(HomeTab::Recommend);
        let other = Page::Section(Destination::Search);
        assert_eq!(
            Departure::to_page(home, true).presentation(false, true),
            Some(Presentation::Embedded)
        );
        assert_eq!(Departure::to_page(home, false).presentation(false, true), None);
        assert_eq!(Departure::to_page(other, true).presentation(false, true), None);
        assert_eq!(Departure::to_page(home, true).presentation(false, false), None);
        for departure in [Departure::Playback, Departure::FullscreenPlayback] {
            assert_eq!(departure.presentation(true, true), None);
        }
        for departure in [Departure::HomeMiniPlayer, Departure::Other] {
            assert_eq!(departure.presentation(true, true), Some(Presentation::External));
            assert_eq!(departure.presentation(true, false), Some(Presentation::External));
        }
    }
}
