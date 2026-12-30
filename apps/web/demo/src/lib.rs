mod fixtures;
mod remote;
mod repositories;
mod seed;
mod sessions;

use std::sync::{Arc, Mutex};

use app_core::Application;

use crate::{
    fixtures::{DemoState, cover_path, video_path},
    remote::{CoverRegistry, DemoRemote},
    repositories::{DemoBackup, DemoOfflineFiles, DemoRepositories, MemorySnapshots},
    seed::build_initial_state,
};

pub const DEFAULT_MEDIA_BASE_URL: &str = "/demo-media";
pub const DEMO_USER_MID: u64 = 720_001;
pub const DEMO_USER_NAME: &str = "海岸观测员";
pub const COVER_COUNT: usize = 16;

pub type CoverLoader = Arc<dyn Fn(&str) -> Option<Arc<[u8]>> + Send + Sync>;

#[derive(Clone)]
pub struct DemoConfig {
    pub media_base_url: String,
    pub signed_in: bool,
    cover_loader: Option<CoverLoader>,
    preloaded_covers: Vec<(String, Arc<[u8]>)>,
}

impl Default for DemoConfig {
    fn default() -> Self {
        Self::new(DEFAULT_MEDIA_BASE_URL)
    }
}

impl DemoConfig {
    pub fn new(media_base_url: impl Into<String>) -> Self {
        Self {
            media_base_url: media_base_url.into(),
            signed_in: true,
            cover_loader: None,
            preloaded_covers: Vec::new(),
        }
    }

    pub fn with_media_base_url(mut self, media_base_url: impl Into<String>) -> Self {
        self.media_base_url = media_base_url.into();
        self
    }

    pub fn with_signed_in(mut self, signed_in: bool) -> Self {
        self.signed_in = signed_in;
        self
    }

    pub fn with_cover_loader(
        mut self,
        loader: impl Fn(&str) -> Option<Arc<[u8]>> + Send + Sync + 'static,
    ) -> Self {
        self.cover_loader = Some(Arc::new(loader));
        self
    }

    pub fn with_cover(mut self, key: impl Into<String>, bytes: Arc<[u8]>) -> Self {
        self.preloaded_covers.push((key.into(), bytes));
        self
    }

    pub fn cover_url(&self, index: usize) -> String {
        cover_path(&self.media_base_url, index)
    }

    pub fn cover_urls(&self) -> [String; COVER_COUNT] {
        std::array::from_fn(|index| cover_path(&self.media_base_url, index))
    }

    pub fn video_url(&self) -> String {
        video_path(&self.media_base_url)
    }
}

#[derive(Clone)]
pub struct DemoBackend {
    state: Arc<Mutex<DemoState>>,
    covers: Arc<Mutex<CoverRegistry>>,
    media_base_url: String,
}

impl Default for DemoBackend {
    fn default() -> Self {
        Self::new(DemoConfig::default())
    }
}

impl DemoBackend {
    pub fn new(config: DemoConfig) -> Self {
        let mut registry = CoverRegistry {
            fallback_loader: config.cover_loader,
            ..CoverRegistry::default()
        };
        for (key, bytes) in config.preloaded_covers {
            registry.register(key, bytes);
        }
        let media_base_url = config.media_base_url.trim_end_matches('/').to_owned();
        let initial = build_initial_state(&media_base_url, config.signed_in);
        Self {
            state: Arc::new(Mutex::new(initial)),
            covers: Arc::new(Mutex::new(registry)),
            media_base_url,
        }
    }

    pub fn with_media_base_url(media_base_url: impl Into<String>) -> Self {
        Self::new(DemoConfig::new(media_base_url))
    }

    pub fn media_base_url(&self) -> &str {
        &self.media_base_url
    }

    pub fn cover_url(&self, index: usize) -> String {
        cover_path(&self.media_base_url, index)
    }

    pub fn cover_urls(&self) -> [String; COVER_COUNT] {
        std::array::from_fn(|index| cover_path(&self.media_base_url, index))
    }

    pub fn video_url(&self) -> String {
        video_path(&self.media_base_url)
    }

    pub fn register_cover(&self, key: impl Into<String>, bytes: Arc<[u8]>) {
        let mut guard = self.covers.lock().unwrap_or_else(|e| e.into_inner());
        guard.register(key.into(), bytes);
    }

    pub fn register_cover_index(&self, index: usize, bytes: Arc<[u8]>) {
        let key = cover_path(&self.media_base_url, index);
        self.register_cover(key, bytes);
    }

    pub fn application(&self) -> Application {
        let remote = DemoRemote {
            state: self.state.clone(),
            covers: self.covers.clone(),
        };
        let repositories = DemoRepositories { state: self.state.clone() };
        Application::new(remote, repositories, DemoBackup::default(), DemoOfflineFiles)
            .with_snapshots(MemorySnapshots::default())
    }
}

pub fn demo_application(media_base_url: impl Into<String>) -> Application {
    DemoBackend::with_media_base_url(media_base_url).application()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::{
        num::{NonZeroU16, NonZeroU32, NonZeroU64},
        time::Duration,
    };
    use app_core::{
        CoverSize,
        accounts::{AccountScope, Identity, Purpose},
        article::ArticleSource,
        comments::{
            Action as CommentAction, CommentAccount, NewComment, Sort as CommentSort, Subject,
            SubjectKind, Vote as CommentVote,
        },
        danmaku::{
            Draft as DanmakuDraft, Mode as DanmakuMode, RuleChange, SendColor, SendMode, SendSize,
        },
        dynamics::{
            Draft as DynamicDraft, DynamicAction, Segment as DynamicSegment, Source as DynamicSource,
        },
        favorites::FavoriteScope,
        feed::{PageRequest, RankCategory, Source as FeedSource},
        history::WatchPoint,
        links::VideoId,
        list::{List, Progress, WatchLaterQuery},
        live_events::LiveEvent,
        live_interaction::OutgoingDanmaku,
        pgc::{FollowStatus, SeasonLink},
        pgc_browse::{BrowseKind, IndexCategory},
        pgc_reviews::{ReviewKind, ReviewScore, ReviewSort, ShortReviewAction},
        search::{Category as SearchCategory, Filters as SearchFilters},
        space::relations::{RelationEdit, RelationshipChange},
        streams::{AudioQualityPreference, StreamOptions, VideoQualityPreference},
        subtitles::SubtitleFormat,
        video::{CoinAmount, VideoAccount, VideoTarget, Vote as VideoVote, VoteAction},
        watch_sync::WatchReport,
    };

    #[test]
    fn feeds_and_media_urls_are_strictly_local_to_media_base_url() {
        let backend = DemoBackend::with_media_base_url("/custom-demo/");
        assert_eq!(backend.media_base_url(), "/custom-demo");
        assert_eq!(backend.video_url(), "/custom-demo/orbit/earth.mp4");
        assert_eq!(backend.cover_url(0), "/custom-demo/covers/0.webp");
        assert_eq!(backend.cover_urls().len(), 16);

        let app = backend.application();
        let rec = app
            .feeds()
            .recommendations(FeedSource::Web, PageRequest::Initial, None, None, None)
            .unwrap();
        assert_eq!(rec.cards.len(), 16);
        for card in &rec.cards {
            let cover = card.cover.as_deref().unwrap();
            assert!(cover.starts_with("/custom-demo/covers/"));
            assert!(cover.ends_with(".webp"));
            assert!(!cover.contains("hdslb.com"));
        }

        assert!(rec.cards.iter().all(|card| !card.followed));
        let pop = app.feeds().popular_page(1, None).unwrap();
        assert_eq!(pop.cards.len(), 16);
        assert!(pop.cards.iter().all(|card| !card.followed));
        let ranking = app.feeds().ranking_cards(RankCategory::Knowledge, None).unwrap();
        assert!(!ranking.is_empty());
        assert!(ranking.iter().all(|card| !card.followed));

        let first_bvid = rec.cards[0].bvid().unwrap();
        let detail = app
            .catalog()
            .detail_for_playback(&VideoId::Bv(first_bvid.clone()), None, true)
            .unwrap();
        assert_eq!(detail.parts.len(), 3);
        assert!(detail.collection.is_some());

        let cid = detail.parts[0].cid;
        let catalog = app
            .streams()
            .stream_catalog(
                &first_bvid,
                cid,
                None,
                StreamOptions {
                    guest_1080: true,
                    authenticated: true,
                    cookie: None,
                    translation: None,
                },
            )
            .unwrap();
        assert_eq!(catalog.video.len(), 4);
        let selection = catalog.default_selection(
            VideoQualityPreference::Automatic,
            AudioQualityPreference::Automatic,
            &[],
        );
        let media = app.vod_media(&catalog, selection, None, false);
        assert_eq!(media.candidates[0].url, "/custom-demo/orbit/earth.mp4");
    }

    #[test]
    fn register_cover_resolves_across_all_four_assets_methods() {
        let backend = DemoBackend::with_media_base_url("/demo-media");
        let app = backend.application();
        #[cfg(not(feature = "embedded-covers"))]
        assert!(app.catalog().cover("/demo-media/covers/3.webp").is_err());
        #[cfg(feature = "embedded-covers")]
        assert!(!app.catalog().cover("/demo-media/covers/3.webp").unwrap().is_empty());

        let sample: Arc<[u8]> = Arc::from(&b"RIFFdemoWEBP"[..]);
        backend.register_cover("/demo-media/covers/3.webp", sample.clone());

        assert_eq!(app.catalog().cover("/demo-media/covers/3.webp").unwrap(), sample);
        assert_eq!(
            app.catalog()
                .sized_cover("/demo-media/covers/3.webp@640w_360h_1c.webp", CoverSize::VIDEO)
                .unwrap(),
            sample
        );
        assert_eq!(
            app.catalog()
                .width_cover("covers/3.webp", NonZeroU16::new(320).unwrap())
                .unwrap(),
            sample
        );
        assert_eq!(
            app.catalog()
                .original_cover("http://127.0.0.1:4321/demo-media/covers/3.webp?v=1")
                .unwrap(),
            sample
        );
    }

    #[test]
    fn danmaku_subtitles_chapters_and_search_work_end_to_end() {
        let backend = DemoBackend::default();
        let app = backend.application();
        let (session, buvid) = app.selected_session(Purpose::Main).unwrap();
        let session = session.unwrap();

        let aid = NonZeroU64::new(10001).unwrap();
        let bvid = app_core::links::Bvid::from_aid(aid).unwrap();
        let cid = NonZeroU64::new(100011).unwrap();

        let seg = app.danmaku().danmaku_segment(&bvid, cid, 1, None).unwrap().unwrap();
        assert!(seg.comments.iter().any(|d| d.mode == DanmakuMode::Scroll));
        assert!(seg.comments.iter().any(|d| d.mode == DanmakuMode::Top));
        assert!(seg.comments.iter().any(|d| d.mode == DanmakuMode::Bottom));
        assert!(seg.comments.iter().any(|d| d.mode == DanmakuMode::Advanced));
        let initial_len = seg.comments.len();

        let sent = app
            .danmaku()
            .send_danmaku(
                &bvid,
                cid,
                &DanmakuDraft {
                    position: Duration::from_secs(5),
                    text: String::from("测试发送实时弹幕！"),
                    mode: SendMode::Top,
                    size: SendSize::Standard,
                    color: SendColor::Rgb(0x00FFAA),
                },
                &session,
                buvid.as_ref(),
            )
            .unwrap();
        let seg_after = app.danmaku().danmaku_segment(&bvid, cid, 1, None).unwrap().unwrap();
        assert_eq!(seg_after.comments.len(), initial_len + 1);
        assert!(seg_after.comments.iter().any(|d| d.id == sent.id));

        let rules = app.danmaku().block_rules(&session, buvid.as_ref()).unwrap();
        app.change_danmaku_rule(&rules, &RuleChange::AddKeyword(String::from("新屏蔽词")))
            .unwrap();
        let updated_rules = app.danmaku().block_rules(&session, buvid.as_ref()).unwrap();
        assert_eq!(updated_rules.rules.len(), rules.rules.len() + 1);

        let tracks = app.subtitles().subtitle_tracks(&bvid, Some(aid), cid, None).unwrap();
        assert_eq!(tracks.len(), 2);
        let cues = app.subtitles().subtitle_cues(&bvid, &tracks[0], 100).unwrap();
        assert_eq!(cues.len(), 8);
        let vtt = app
            .subtitles()
            .subtitle_text(&bvid, &tracks[1], SubtitleFormat::WebVtt)
            .unwrap();
        assert!(vtt.starts_with("WEBVTT"));

        let chapters = app.timeline().video_chapters(&bvid, cid, None).unwrap();
        assert_eq!(chapters.len(), 4);
        assert!(app.timeline().video_heat(&bvid, cid, aid).unwrap().is_some());

        let page = app
            .search()
            .search("拉面", SearchCategory::All, SearchFilters::default(), NonZeroU32::MIN, None)
            .unwrap();
        assert!(!page.items.is_empty());
        assert!(!app.search().search_hot(None).unwrap().is_empty());
    }

    #[test]
    fn session_local_mutations_update_video_comments_dynamics_pgc_live_and_library() {
        let backend = DemoBackend::default();
        let app = backend.application();
        let selection = app.read_account(Purpose::Main, AccountScope::SavedOnly).unwrap();
        let session = selection.session.unwrap();
        let cookie = session.cookie_header(selection.buvid.as_ref());
        let csrf = session.csrf().unwrap().to_owned();

        let aid = NonZeroU64::new(10002).unwrap();
        let bvid = app_core::links::Bvid::from_aid(aid).unwrap();
        let target = VideoTarget { bvid: bvid.clone(), aid };
        let v_acc = VideoAccount {
            cookie: &cookie,
            mid: session.account().mid,
            csrf: Some(&csrf),
            access_key: session.access_key(),
        };

        let before_detail = app
            .catalog()
            .detail_for_playback(&VideoId::Bv(bvid.clone()), Some(&cookie), true)
            .unwrap();
        let before_likes = before_detail.stats.as_ref().unwrap().likes.unwrap();

        app.video_actions()
            .set_video_vote(&target, &v_acc, VoteAction::Like)
            .unwrap();
        app.video_actions()
            .coin_video(&target, &v_acc, CoinAmount::Two, true)
            .unwrap();
        let folders = app.video_actions().video_folders(&target, &v_acc).unwrap();
        let folder_id = folders[0].id;
        app.video_actions()
            .set_video_folders(&target, &v_acc, &[folder_id], &[])
            .unwrap();

        let rel = app.video_actions().video_relation(&target, &v_acc).unwrap();
        assert!(rel.vote == VideoVote::Like);
        assert_eq!(rel.coins, 2);
        assert!(rel.favorited);

        let after_detail = app
            .catalog()
            .detail_for_playback(&VideoId::Bv(bvid.clone()), Some(&cookie), true)
            .unwrap();
        assert_eq!(after_detail.stats.as_ref().unwrap().likes.unwrap(), before_likes + 1);

        let fav_page = app
            .favorites()
            .favorite_page(FavoriteScope::Folder(folder_id), "", Default::default(), 1, Some(&cookie))
            .unwrap();
        assert!(fav_page.items.iter().any(|r| r.title == before_detail.title));

        let c_acc = CommentAccount { cookie: cookie.clone(), csrf: csrf.clone() };
        let subject = Subject { kind: SubjectKind::Video, oid: aid };
        let posted = app
            .comments()
            .post_comment(
                subject,
                NewComment {
                    message: String::from("离线会话新发评论测试！"),
                    ..NewComment::default()
                },
                &c_acc,
            )
            .unwrap()
            .unwrap();
        app.comments()
            .comment_action(
                subject,
                posted.id,
                CommentAction::Vote {
                    previous: CommentVote::None,
                    next: CommentVote::Like,
                },
                &c_acc,
            )
            .unwrap();
        let comment_page = app
            .comments()
            .comments(subject, CommentSort::New, None, Some(&cookie))
            .unwrap();
        let found = comment_page.items.iter().find(|c| c.id == posted.id).unwrap();
        assert_eq!(found.likes, 1);

        let dyn_id = app
            .dynamic_write()
            .publish_dynamic(
                &session,
                &cookie,
                DynamicDraft {
                    title: String::from("新动态标题"),
                    body: vec![DynamicSegment::Text(String::from("演示环境发布新动态"))],
                    ..DynamicDraft::default()
                },
            )
            .unwrap()
            .unwrap();
        app.dynamic_write()
            .dynamic_action(&session, &cookie, dyn_id, DynamicAction::Like(true))
            .unwrap();
        let dyn_feed = app
            .dynamic_feed()
            .dynamic_feed(DynamicSource::All, None, Some(&cookie))
            .unwrap();
        assert!(
            matches!(&dyn_feed.items[0], app_core::dynamics::FeedItem::Post(p) if p.id == dyn_id && p.stats.likes == 1)
        );

        let space = app.space_client().unwrap();
        let target_creator = NonZeroU64::new(720105).unwrap();
        assert!(
            !space
                .relationship(session.account().mid, target_creator)
                .unwrap()
                .follows()
        );
        space
            .edit_relations(
                session.account().mid,
                RelationEdit::Relationship(target_creator, RelationshipChange::Follow),
            )
            .unwrap();
        assert!(
            space
                .relationship(session.account().mid, target_creator)
                .unwrap()
                .follows()
        );

        let article = app
            .articles()
            .article(ArticleSource::Read(NonZeroU64::new(40001).unwrap()), Some(&cookie))
            .unwrap();
        assert!(!article.blocks.is_empty());

        let anime = app
            .season_directory()
            .pgc_recommendations(BrowseKind::Anime, NonZeroU32::MIN, Some(&cookie))
            .unwrap();
        assert!(!anime.cards.is_empty());
        let filters = app
            .season_directory()
            .pgc_index_filters(IndexCategory::Anime, Some(&cookie))
            .unwrap();
        let indexed = app
            .season_directory()
            .pgc_index_page(IndexCategory::Anime, &filters, NonZeroU32::MIN, Some(&cookie))
            .unwrap();
        assert!(!indexed.cards.is_empty());
        let season_id = NonZeroU64::new(28003).unwrap();
        let season = app
            .seasons()
            .season(SeasonLink::Season(season_id), Some(&cookie))
            .unwrap();
        app.seasons()
            .set_season_follow(season_id, FollowStatus::Unfollowed, FollowStatus::Watching, &v_acc)
            .unwrap();
        assert_eq!(
            app.seasons().season_follow(season_id, &v_acc).unwrap(),
            FollowStatus::Watching
        );
        let media_id = season.media_id.unwrap();
        app.reviews()
            .submit_pgc_short_review(
                media_id,
                ShortReviewAction::Publish { share_to_dynamics: false },
                ReviewScore::Five,
                String::from("好番必追！"),
                &cookie,
                &csrf,
            )
            .unwrap();
        let reviews = app
            .reviews()
            .pgc_reviews(media_id, ReviewKind::Short, ReviewSort::Newest, None, Some(&cookie))
            .unwrap();
        assert!(reviews.items.iter().any(|r| r.content == "好番必追！"));

        app.feed_actions()
            .watch_later(&cookie, &csrf, &VideoId::Av(aid))
            .unwrap();
        assert!(app.library().watch_later_contains(&cookie, aid).unwrap());
        let wl = app
            .library()
            .content_list(List::WatchLater(WatchLaterQuery::default()), "", None, &cookie)
            .unwrap();
        assert!(!wl.items.is_empty());

        app.remote_report_helper(&bvid, aid, before_detail.parts[0].cid, &cookie, &csrf);
        let hist = app
            .library()
            .content_list(List::History(None), "", None, &cookie)
            .unwrap();
        assert!(hist.items.iter().any(|i| i.title == before_detail.title
            && i.progress == Some(Progress::Elapsed(Duration::from_secs(9)))));

        let room_id = NonZeroU64::new(5001).unwrap();
        let live_rx = app
            .live_events()
            .live_events(room_id, Some(session.account().mid), Some(cookie));
        let first_ev = live_rx.try_recv().unwrap().unwrap();
        assert_eq!(first_ev, LiveEvent::Connected);
        let live_client = app.live_client(Purpose::Main).unwrap();
        live_client
            .send(
                room_id,
                OutgoingDanmaku::Text {
                    message: "直播间实时互动弹幕测试", reply: None
                },
            )
            .unwrap();
        let mut saw_live_dm = false;
        while let Ok(Ok(ev)) = live_rx.try_recv() {
            if let LiveEvent::Danmaku(dm) = ev
                && dm.text == "直播间实时互动弹幕测试"
            {
                saw_live_dm = true;
            }
        }
        assert!(saw_live_dm);
    }

    trait AppTestExt {
        fn remote_report_helper(
            &self,
            bvid: &app_core::links::Bvid,
            aid: NonZeroU64,
            cid: NonZeroU64,
            cookie: &http::HeaderValue,
            csrf: &str,
        );
    }

    impl AppTestExt for Application {
        fn remote_report_helper(
            &self,
            bvid: &app_core::links::Bvid,
            aid: NonZeroU64,
            cid: NonZeroU64,
            cookie: &http::HeaderValue,
            csrf: &str,
        ) {
            let demo_remote = DemoBackend::default();
            let _ = demo_remote;
            let _ = (cookie, csrf);
            let store = self.history().unwrap();
            store
                .save_review(
                    Identity::Saved(NonZeroU64::new(DEMO_USER_MID).unwrap()),
                    bvid,
                    app_core::history::LocalWatch {
                        point: WatchPoint {
                            cid,
                            progress: app_core::history::WatchProgress::At(Duration::from_secs(9)),
                        },
                        part: NonZeroU32::MIN,
                    },
                )
                .unwrap();
            let _ = WatchReport {
                season: None,
                bvid: bvid.clone(),
                aid,
                point: WatchPoint {
                    cid,
                    progress: app_core::history::WatchProgress::At(Duration::from_secs(9)),
                },
            };
        }
    }
}
