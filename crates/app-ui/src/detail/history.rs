use std::path::PathBuf;

use app_core::{
    links::{CommentAnchor, VideoId, VideoLink},
    offline::Key,
    pgc::SeasonLink,
};
use gpui_kit::{App, Context, Entity, Window};
use media_core::{
    playback::{Phase, Start},
    playlist::{Order, Playlist},
};

use crate::{Incognito, shutdown, ui::Load};

use super::{
    DetailSource, DetailView, Playback, RestartPlayback, ReturnPlayback,
    episodes::{EpisodeQueue, EpisodeQueueVisit},
};

#[derive(Clone, Copy)]
pub(super) struct SeasonVisit {
    pub(super) episode: SeasonLink,
    pub(super) order: Order,
}

enum VisitSource {
    Online {
        link: VideoLink,
        season: Option<SeasonVisit>,
        comments: Option<(VideoId, CommentAnchor)>,
        queue: EpisodeQueueVisit,
    },
    Offline(Playlist<Key>),
    File(PathBuf),
}

pub(crate) struct DetailVisit {
    source: VisitSource,
    restart: Option<RestartPlayback>,
    audio_only: bool,
}

impl DetailView {
    pub(crate) fn visit(&self, cx: &App) -> DetailVisit {
        let source = match (&self.source, &self.cached) {
            (_, Some(cached)) => VisitSource::Offline(cached.playlist.clone()),
            (DetailSource::File(path), _) => VisitSource::File(path.clone()),
            (DetailSource::Video(link), _) => VisitSource::Online {
                link: link.clone(),
                season: self.season.as_ref().map_or(self.season_visit, |season| {
                    let episode = season.episode().id;
                    Some(SeasonVisit {
                        episode: if season.is_course() {
                            SeasonLink::Lesson(episode)
                        } else {
                            SeasonLink::Episode(episode)
                        },
                        order: season.queue.order(),
                    })
                }),
                comments: self.comment_link.clone(),
                queue: self.episode_queue.visit(),
            },
        };
        DetailVisit {
            source,
            restart: self.restart_playback(cx),
            audio_only: self.media.audio_only,
        }
    }

    pub(crate) fn restore(
        visit: &DetailVisit,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = match &visit.source {
            VisitSource::Online {
                link,
                season,
                comments,
                queue,
            } => {
                let mut view = Self::build(
                    DetailSource::Video(link.clone()),
                    None,
                    None,
                    None,
                    false,
                    timer,
                    window,
                    cx,
                );
                view.season_visit = *season;
                view.comment_link = comments.clone();
                view.episode_queue = EpisodeQueue::restore(queue);
                view.fetch_detail(window, cx);
                view
            }
            VisitSource::Offline(playlist) => {
                Self::build_offline(playlist.clone(), timer, window, cx)
            }
            VisitSource::File(path) => Self::build(
                DetailSource::File(path.clone()),
                None,
                None,
                None,
                false,
                timer,
                window,
                cx,
            ),
        };
        view.media.audio_only = visit.audio_only;
        view.return_playback = visit.restart.map(ReturnPlayback::Restart);
        view
    }

    pub(super) fn restart_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ReturnPlayback::Restart(resume)) = self.return_playback else {
            return false;
        };
        if self.source.video_link().is_some() && !matches!(self.detail, Load::Ready(_)) {
            return false;
        }
        self.return_playback = None;
        let mut start = resume.start;
        if let Some(selection) = resume.selection
            && let Load::Ready(video) = &mut self.detail
        {
            if video
                .detail
                .part(Some(selection.part))
                .is_ok_and(|part| part.cid == selection.cid)
            {
                video.start = Ok(selection);
                self.update_lists();
            } else {
                start.position = None;
            }
        }
        self.play_from(start, window, cx);
        self.private_playback |= resume.private;
        true
    }

    pub(super) fn restart_is_private(&self) -> bool {
        matches!(self.return_playback, Some(ReturnPlayback::Restart(restart)) if restart.private)
    }

    pub(super) fn restart_playback(&self, cx: &App) -> Option<RestartPlayback> {
        if let Some(ReturnPlayback::Buffered(restart) | ReturnPlayback::Restart(restart)) =
            self.return_playback
        {
            return Some(restart);
        }
        let selection = match &self.detail {
            Load::Ready(video) => video.start.as_ref().ok().copied(),
            _ => None,
        };
        if self.interaction.active_cid().is_some() {
            return None;
        }
        let mut start = match &self.playback {
            Playback::Active { status, .. } if status.phase != Phase::Ended => {
                self.selection_start()?
            }
            Playback::Resolving(start) => *start,
            Playback::Idle if self.play_on_load => Start::default(),
            _ => return None,
        };
        start.paused &= !self.paused_while_hidden;
        Some(RestartPlayback {
            start,
            selection,
            private: self.private_playback || cx.global::<Incognito>().is_enabled(),
        })
    }
}
