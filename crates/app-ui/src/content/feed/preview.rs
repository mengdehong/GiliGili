use std::time::Duration;

use app_core::{
    Application, RequestError,
    feed::Card,
    links::VideoId,
    streams::{AudioQualityPreference, Codec, StreamOptions, VideoQuality, VideoQualityPreference},
};
use gpui_kit::{AppContext, Context, Entity, Task, Window};
use media_core::{
    playback::{Mode, Options, Phase, Player, Start, SuperResolution, VideoOptions},
    source::Source,
};

use crate::{MainView, application, playback::VideoFrame, playback_backend};

pub(super) struct Preview {
    pub(super) id: VideoId,
    pub(super) frame: Entity<VideoFrame>,
    _request: Option<Task<()>>,
    player: Option<Box<dyn Player>>,
    updates: Option<Task<()>>,
}

impl MainView {
    pub(super) fn hover_feed_cover(
        &mut self,
        card: &Card,
        hovered: bool,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_core::feed::CardTarget::Video(id) = &card.target else {
            return;
        };
        let matches = self
            .home_feeds
            .preview
            .as_ref()
            .is_some_and(|preview| preview.id == *id);
        if !hovered {
            if matches {
                self.stop_feed_preview(window, cx);
            }
            return;
        }
        if matches
            || !window.is_window_active()
            || self
                .buffered_detail
                .as_ref()
                .and_then(|buffered| buffered.view.upgrade())
                .is_some_and(|detail| detail.read(cx).has_buffered_player())
            || self.background_playback.is_some()
        {
            return;
        }
        self.stop_feed_preview(window, cx);
        let api = application(cx);
        let frame = cx.new(|_| VideoFrame::default());
        let request = (!cx.reduce_motion()).then(|| {
            let card = card.clone();
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let hovered = view
                    .update_in(cx, |_, window, _| window.is_window_hovered())
                    .unwrap_or(false);
                if !hovered {
                    return;
                }
                let source = cx
                    .background_executor()
                    .spawn(async move {
                        let source = preview_source(&api, &card)?;
                        Ok::<_, RequestError>((source, card.title))
                    })
                    .await;
                let Ok((source, title)) = source else { return };
                let _ = view.update_in(cx, |view, window, cx| {
                    if !window.is_window_active() || !window.is_window_hovered() {
                        return;
                    }
                    let mut output = view.settings.media.output(false, SuperResolution::Off);
                    output.volume.level = 0;
                    let options = Options {
                        start: Start::default(),
                        mode: Mode::Video,
                        video: VideoOptions::default(),
                        output,
                        target: window.video_target(),
                        startup_trace: None,
                    };
                    let Ok((player, mut updates)) = playback_backend(cx).start(
                        source,
                        title,
                        options,
                        application(cx).catalog().user_agent(),
                    ) else {
                        return;
                    };
                    player.audio_gate().set_muted(true);
                    player.resize(width, width * 9. / 16., window.scale_factor());
                    let Some(preview) = view.home_feeds.preview.as_mut() else {
                        return;
                    };
                    preview.player = Some(player);
                    preview.updates = Some(cx.spawn_in(window, async move |view, cx| {
                        while let Some(update) = updates.next().await {
                            let finished = update.status.as_ref().is_some_and(|status| {
                                matches!(status.phase, Phase::Ended | Phase::Failed(_))
                            });
                            let result = view.update_in(cx, |view, window, cx| {
                                let Some(preview) = view.home_feeds.preview.as_mut() else {
                                    return;
                                };
                                if finished {
                                    preview.player.take();
                                    preview
                                        .frame
                                        .update(cx, |frame, cx| frame.replace(None, window, cx));
                                } else if let Some(frame) = update.frame {
                                    preview.frame.update(cx, |view, cx| {
                                        view.replace(Some(frame), window, cx);
                                    });
                                }
                            });
                            if finished || result.is_err() {
                                break;
                            }
                        }
                    }));
                });
            })
        });
        self.home_feeds.preview = Some(Preview {
            id: id.clone(),
            frame,
            _request: request,
            player: None,
            updates: None,
        });
        cx.notify();
    }

    pub(crate) fn stop_feed_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(preview) = self.home_feeds.preview.take() {
            preview
                .frame
                .update(cx, |frame, cx| frame.replace(None, window, cx));
            cx.notify();
        }
    }
}

fn preview_source(api: &Application, card: &Card) -> Result<Source, RequestError> {
    let bvid = card
        .bvid()
        .ok_or_else(|| RequestError::Unavailable("该视频没有可用的预览。".into()))?;
    let cid = match card.cid {
        Some(cid) => cid,
        None => api
            .catalog()
            .detail(&VideoId::Bv(bvid.clone()))?
            .parts()
            .first()
            .map(|part| part.cid)
            .ok_or_else(|| RequestError::Unavailable("该视频没有可用的分 P。".into()))?,
    };
    let account = api.playback_account()?;
    let catalog = api.streams().stream_catalog(
        &bvid,
        cid,
        None,
        StreamOptions {
            guest_1080: false,
            authenticated: account.authenticated,
            cookie: account.cookie.as_ref(),
            translation: None,
        },
    )?;
    let mut selection = catalog.default_selection(
        VideoQualityPreference::Fixed(VideoQuality::P360),
        AudioQualityPreference::default(),
        &[Codec::Avc],
    );
    selection.audio = None;
    Ok(Source::Online(
        api.vod_media(&catalog, selection, None, false),
    ))
}
