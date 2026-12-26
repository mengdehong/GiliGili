pub mod channels;
mod clip;
pub mod engagement;
pub use clip::Clip;
mod feed;
mod local_history;
pub(crate) use feed::home_page;
pub use local_history::{HistoryChanges, history, history_changes};
mod sequence;
pub use channels::Channel;
pub use sequence::Destination;

use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::Arc,
    time::Duration,
};

use crate::{creator, history as records, library, live, search, series, social};
use app_core::{
    Application, RequestError, VideoDetail,
    accounts::{Identity, Purpose},
    comments,
    feed::{
        CardTarget, Listing, PageRequest, RankCategory, Reader,
        preferences::{FeedPrefs, Filters},
    },
    history::ResumePoint,
    links::{CommentAnchor, LinkTarget, VideoId, VideoLink},
    list::{HistoryKey, Progress},
    pgc::{Season, SeasonLink},
    pgc_browse::BrowseKind,
    streams::{
        AudioQualityPreference, CatalogRequest, Codec, Selection, StreamCatalog,
        VideoQualityPreference,
    },
};
use serde::{Deserialize, Serialize};
use ui_model::navigation::HomeTab;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Home {
    #[default]
    Recommended,
    Popular,
    Ranking,
    Weekly,
    Classics,
    Anime,
    Film,
}

impl Home {
    pub const ALL: [Self; 7] = [
        Self::Recommended,
        Self::Popular,
        Self::Ranking,
        Self::Weekly,
        Self::Classics,
        Self::Anime,
        Self::Film,
    ];

    pub fn compact_label(self) -> &'static str {
        match self {
            Self::Ranking => "排行",
            Self::Weekly => "每周",
            Self::Classics => "必刷",
            _ => self.label(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Popular => HomeTab::Popular.label(),
            Self::Recommended => HomeTab::Recommend.label(),
            Self::Ranking => HomeTab::Ranking.label(),
            Self::Weekly => HomeTab::Weekly.label(),
            Self::Classics => HomeTab::Classics.label(),
            Self::Anime => "番剧",
            Self::Film => "影视",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Browse {
    Mine,
    Home(Home),
    Channel(Channel),
    Search(search::Query),
    Creator(creator::Query),
    Social(social::Query),
    History(String),
    Library(library::Query, String),
    Live(live::Browse, String),
}

impl Default for Browse {
    fn default() -> Self {
        Self::Home(Home::default())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cursor {
    Page(NonZeroU32),
    Recommendation(u32),
    History(NonZeroU64),
    Library(library::Cursor),
    Uploads(creator::Position),
    Social(Box<social::Position>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Course(NonZeroU64),
    Note(NonZeroU64),
    Online(VideoLink),
    Comment(VideoLink, CommentAnchor),
    Reading(crate::article::Source),
    Offline(app_core::offline::Key),
    Series(SeasonLink),
    TimedSeries(SeasonLink, Duration),
    Live(NonZeroU64),
    Creator(creator::Location),
    Social(social::Link),
}

impl Target {
    pub fn grid(&self) -> Option<Browse> {
        match self {
            Self::Creator(place) => Some(Browse::Creator((*place).into())),
            Self::Social(link) => Some(Browse::Social(link.query(String::new()))),
            _ => None,
        }
    }

    /// Convert an already resolved internal link. External URLs and short
    /// links cannot be opened implicitly by article or library content.
    pub fn from_link(link: LinkTarget) -> Option<Self> {
        match link {
            LinkTarget::Video(link) => Some(Self::Online(link)),
            LinkTarget::VideoComment(link, anchor) => Some(Self::Comment(link, anchor)),
            LinkTarget::Page(url) => Self::page(&url),
            LinkTarget::Short(_) => None,
        }
    }

    pub(crate) fn series_at(link: SeasonLink, url: &url::Url) -> Option<Self> {
        match VideoLink::playback_offset(url) {
            Some(time) if time.as_micros() > i64::MAX as u128 => None,
            Some(time) => Some(Self::TimedSeries(link, time)),
            None => Some(Self::Series(link)),
        }
    }

    pub(crate) fn page(url: &url::Url) -> Option<Self> {
        crate::article::Source::from_url(url)
            .map(Self::Reading)
            .or_else(|| series::direct(url.as_str()).and_then(|link| Self::series_at(link, url)))
            .or_else(|| live::direct(url.as_str()).map(Self::Live))
            .or_else(|| creator::direct(url.as_str()).map(Self::Creator))
            .or_else(|| social::Link::from_url(url).map(Self::Social))
    }

    pub fn key(&self) -> String {
        match self {
            Self::Online(link) => {
                let id = match &link.id {
                    VideoId::Bv(id) => id.to_string(),
                    VideoId::Av(id) => format!("av{id}"),
                };
                format!("{id}/{}", link.part.unwrap_or(NonZeroU32::MIN))
            }
            Self::Comment(link, anchor) => {
                format!("{}/comment/{}", Self::Online(link.clone()).key(), anchor.id)
            }
            Self::Offline(key) => format!("local/{}/{}", key.bvid, key.storage_id()),
            Self::Series(link) => link.address(),
            Self::TimedSeries(link, at) => {
                format!("{}?start_progress={}", link.address(), at.as_millis())
            }
            Self::Reading(source) => source.key(),
            Self::Live(room) => format!("live/{room}"),
            Self::Course(id) => format!("course/{id}"),
            Self::Note(id) => format!("note/{id}"),
            Self::Social(at) => at.key(),
            Self::Creator(at) => format!("creator/{}/{:?}", at.uid, at.shelf),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Card {
    pub target: Target,
    pub title: String,
    pub owner: String,
    #[serde(default)]
    pub published: Option<i64>,
    pub owner_id: Option<NonZeroU64>,
    pub danmaku: Option<u64>,
    pub cover: Option<String>,
    pub duration: Option<Duration>,
    pub views: Option<u64>,
    /// In-memory preview for a dynamic feed. Never persist reader data in snapshots.
    #[serde(skip)]
    pub document: Option<Arc<crate::article::Document>>,
    #[serde(skip)]
    pub post: Option<Arc<social::PostPreview>>,
    pub history_key: Option<HistoryKey>,
    pub progress: Option<Progress>,
    pub badge: Option<String>,
}

impl Card {
    pub fn published_label(&self) -> Option<String> {
        let date = chrono::DateTime::from_timestamp(self.published.filter(|v| *v > 0)?, 0)?;
        Some(ui_model::format::published_label(
            date.with_timezone(&chrono::Local),
            chrono::Local::now(),
        ))
    }

    pub fn display_title(&self) -> std::borrow::Cow<'_, str> {
        if self.history_key.is_some()
            && let Target::Online(link) = &self.target
        {
            ui_model::playlist::history_title(&self.title, link.part)
        } else {
            std::borrow::Cow::Borrowed(&self.title)
        }
    }

    pub fn preview(&self) -> Option<app_core::VideoCard> {
        let Target::Online(link) = &self.target else {
            return None;
        };
        Some(app_core::VideoCard {
            bvid: link.id.bvid()?.into_owned(),
            title: self.title.clone(),
            owner: self.owner.clone(),
            owner_id: self.owner_id,
            cover: self.cover.clone(),
            duration: self.duration,
            views: self.views,
        })
    }

    fn feed(card: app_core::feed::Card) -> Option<Self> {
        let target = match card.target {
            CardTarget::Video(id) => Target::Online(VideoLink {
                id,
                part: None,
                start: None,
            }),
            CardTarget::Season(url) => Target::series_at(
                SeasonLink::from_url(&url).filter(|link| !link.is_course())?,
                &url,
            )?,
            CardTarget::Dynamic(url) => {
                Target::Reading(crate::article::Source::from_url(&url)?.as_post())
            }
        };
        Some(Self {
            target,
            title: card.title,
            owner: card.owner,
            cover: card.cover,
            duration: card.duration.map(Duration::from_secs),
            views: card.views,
            document: None,
            post: None,
            published: card.published,
            owner_id: card.owner_id,
            danmaku: card.danmaku,
            history_key: None,
            progress: None,
            badge: card.badge,
        })
    }

    fn live(room: live::LiveRoomCard) -> Self {
        Self {
            target: Target::Live(room.room),
            title: room.title,
            owner: [room.streamer, room.area]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            cover: room.cover.or(room.first_frame),
            duration: None,
            views: room.online,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            history_key: None,
            progress: None,
            badge: Some(if room.live { "直播中" } else { "未开播" }.into()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub items: Vec<Card>,
    pub next: Option<Cursor>,
}

impl Page {
    /// Keep independent of title thresholds and account exemptions. Apply
    /// this at read time so offline snapshots can also reveal an unblocked uid.
    pub(crate) fn hide_blocked(&mut self, app: &Application) -> Result<(), RequestError> {
        if self.items.iter().any(|item| item.owner_id.is_some()) {
            let local = creator::blocked(app)?;
            self.items
                .retain(|item| item.owner_id.is_none_or(|uid| !local.contains_key(&uid)));
        }
        Ok(())
    }
}

impl Browse {
    pub fn filters_creators(&self) -> bool {
        matches!(self, Self::Search(_))
            || matches!(
                self.tab(),
                Some(
                    Home::Recommended
                        | Home::Popular
                        | Home::Ranking
                        | Home::Weekly
                        | Home::Classics
                )
            )
    }
}

pub struct Loaded {
    pub bios: search::Bios,
    pub favorite_ids: library::ResourceIds,
    pub issue: Option<app_core::feed::WeeklyIssue>,
    pub weekly_issues: Vec<app_core::feed::WeeklyIssue>,
    pub page: Page,
    pub identity: Option<Identity>,
    pub order: Option<social::Order>,
}

impl From<Page> for Loaded {
    fn from(page: Page) -> Self {
        Self {
            bios: Default::default(),
            favorite_ids: Default::default(),
            page,
            identity: None,
            issue: None,
            weekly_issues: Vec::new(),
            order: None,
        }
    }
}

impl Loaded {
    fn owned(page: Page, identity: Identity) -> Self {
        Self {
            identity: Some(identity),
            ..page.into()
        }
    }
}

fn local_error(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法访问本地记录。".into())
}

fn page_number(cursor: Option<&Cursor>) -> Result<NonZeroU32, RequestError> {
    match cursor {
        None => Ok(NonZeroU32::MIN),
        Some(Cursor::Page(page)) => Ok(*page),
        _ => Err(RequestError::Unavailable(
            "分页位置与当前页面不匹配。".into(),
        )),
    }
}

pub fn browse(
    app: &Application,
    route: &Browse,
    cursor: Option<&Cursor>,
) -> Result<Loaded, RequestError> {
    browse_with_feed(app, route, cursor, &FeedPrefs::default())
}

/// History reads must follow the checkpoint queued on player departure.
/// Never put network requests on the writer.
pub async fn load(
    client: &crate::Client,
    route: Browse,
    cursor: Option<Cursor>,
    prefs: FeedPrefs,
) -> Result<Loaded, RequestError> {
    if let Browse::History(keyword) = route {
        return client
            .write(move |app| {
                history(app, &keyword, cursor.as_ref())
                    .map(|(owner, page)| Loaded::owned(page, owner))
            })
            .await;
    }
    let filters = client
        .preferences
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .dynamics
        .clone();
    client
        .read(app_core::network::Priority::Interactive, move |app| {
            browse_content(app, &route, cursor.as_ref(), &prefs, &filters)
        })
        .await
}

pub fn browse_with_feed(
    app: &Application,
    route: &Browse,
    cursor: Option<&Cursor>,
    prefs: &FeedPrefs,
) -> Result<Loaded, RequestError> {
    browse_content(app, route, cursor, prefs, &Default::default())
}

fn browse_content(
    app: &Application,
    route: &Browse,
    cursor: Option<&Cursor>,
    prefs: &FeedPrefs,
    filters: &app_core::dynamics::Filters,
) -> Result<Loaded, RequestError> {
    let mut bios = search::Bios::default();
    let mut issue = None;
    let mut identity = None;
    let mut page = match route {
        Browse::Home(home) => {
            let loaded = home_page(app, *home, cursor, prefs, None)?;
            issue = loaded.issue;
            loaded.page
        }
        Browse::Channel(channel) => {
            let loaded = channel.page(app, cursor, &prefs.filters)?;
            identity = loaded.identity;
            loaded.page
        }
        Browse::Search(query) => {
            search::results_with_bios(app, query, page_number(cursor)?, &mut bios)?
        }
        Browse::Creator(query) => {
            let cursor = match cursor {
                None => None,
                Some(Cursor::Uploads(cursor)) => Some(cursor),
                _ => return Err(RequestError::Unavailable("投稿分页位置无效。".into())),
            };
            creator::filtered_page(app, query, cursor, filters)?
        }
        Browse::Social(query) => {
            let position = match cursor {
                Some(Cursor::Social(position)) => Some(position.as_ref()),
                None => None,
                _ => return Err(RequestError::Unavailable("动态分页位置无效。".into())),
            };
            return social::load(app, query, position, filters);
        }
        Browse::Mine => return Err(RequestError::Unavailable("个人页没有视频列表。".into())),
        Browse::Live(section, _) => {
            let page = live::page(app, *section, page_number(cursor)?)?;
            Page {
                items: page.rooms.into_iter().map(Card::live).collect(),
                next: page.next.map(Cursor::Page),
            }
        }
        Browse::History(keyword) => {
            let (identity, page) = history(app, keyword, cursor)?;
            return Ok(Loaded::owned(page, identity));
        }
        Browse::Library(query, _) => {
            let cursor = match cursor {
                None => None,
                Some(Cursor::Library(token)) => Some(token),
                _ => return Err(RequestError::Unavailable("内容库分页位置无效。".into())),
            };
            let page = library::page(app, query, cursor)?;
            return Ok(Loaded {
                favorite_ids: page.resources,
                ..Loaded::owned(
                    Page {
                        items: page.items,
                        next: page.next.map(Cursor::Library),
                    },
                    Identity::Saved(page.account),
                )
            });
        }
    };
    if route.filters_creators() {
        page.hide_blocked(app)?;
    }
    Ok(Loaded {
        bios,
        issue,
        identity,
        ..page.into()
    })
}

pub fn direct(input: &str) -> Option<VideoLink> {
    VideoLink::parse(input.trim())
}

pub struct Local {
    pub cover: Option<crate::downloads::Poster>,
    pub key: app_core::offline::Key,
    pub metadata: Arc<app_core::offline::Metadata>,
    pub source: crate::playback::Source,
}

impl Local {
    pub fn missing_subtitles_message(&self) -> &'static str {
        let label = app_core::offline::UpdateKind::PlayInfo.label();
        if self.metadata.warnings.iter().any(|w| w.starts_with(label)) {
            "下载时未能保存字幕，请联网更新字幕和分段信息"
        } else {
            "此视频未保存离线字幕"
        }
    }
}

pub struct Series {
    pub info: Season,
    pub selected: NonZeroU64,
    order: Vec<(usize, usize)>,
}

impl Series {
    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn episode(&self, index: usize) -> Option<&app_core::pgc::SeasonEpisode> {
        let &(section, at) = self.order.get(index)?;
        self.info.sections.get(section)?.episodes.get(at)
    }

    pub fn active_index(&self) -> usize {
        (0..self.len())
            .position(|i| self.episode(i).is_some_and(|ep| ep.id == self.selected))
            .unwrap_or_default()
    }
}

enum Content {
    Upload,
    Series(Box<Series>),
    Offline(Box<Local>),
}

pub struct Detail {
    content: Content,
    pub video: VideoDetail,
    pub description: crate::rich::Prose,
    pub requested: VideoLink,
    pub resume: Option<ResumePoint>,
    pub collection_history: app_core::list::EpisodeHistory,
    pub part_history: app_core::list::EpisodeHistory,
    pub history: Option<records::Session>,
    pub recording: Option<records::Recording>,
}

impl Detail {
    pub fn reviewing(&self, part: NonZeroU32) -> bool {
        if let Some(series) = self.series() {
            let viewing = &series.info.viewing;
            return viewing.earlier_season || viewing.history.reviewing(series.active_index());
        }
        self.part_history.reviewing(part.get() as usize - 1)
            || self.resume.is_some_and(|point| point.part > part)
            || self
                .collection_index(part)
                .is_some_and(|index| self.collection_history.reviewing(index))
    }

    pub fn records_progress(&self) -> bool {
        self.recording
            .is_some_and(|recording| recording.is_current())
    }

    pub fn is_upload(&self) -> bool {
        matches!(self.content, Content::Upload)
    }

    pub fn local(&self) -> Option<&Local> {
        if let Content::Offline(local) = &self.content {
            Some(local)
        } else {
            None
        }
    }

    pub fn series(&self) -> Option<&Series> {
        if let Content::Series(series) = &self.content {
            Some(series)
        } else {
            None
        }
    }

    pub(crate) fn stream_catalog(
        &self,
        app: &Application,
        clip: &Clip,
    ) -> Result<StreamCatalog, RequestError> {
        let cid = clip.cid(self)?;
        match &self.content {
            Content::Upload => streams(app, &self.video, cid),
            Content::Series(data) => series::streams(app, &data.info, data.selected),
            Content::Offline(_) => Err(RequestError::Unavailable(
                "离线分集不请求网络播放地址。".into(),
            )),
        }
    }

    fn online(
        app: &Application,
        content: Content,
        video: VideoDetail,
        requested: VideoLink,
        remember: bool,
        sync: bool,
    ) -> Result<Self, RequestError> {
        let (history, resume) = records::prepare(app, &video, remember)?;
        let part_history = history
            .filter(|_| video.parts.len() > 1)
            .and_then(|session| {
                app.playback_reader().ok().and_then(|store| {
                    app_core::list::EpisodeHistory::parts(&video, session.identity, store.as_ref())
                        .ok()
                })
            })
            .unwrap_or_default();
        let resume = part_history.part_resume(&video, requested.part).or(resume);
        let collection_history =
            if let (Some(session), Some(collection)) = (history, &video.collection) {
                let rows = app
                    .episode_history(&collection.episodes, session.identity, sync)
                    .unwrap_or_default();
                session.recording.check()?;
                rows
            } else {
                Default::default()
            };
        Ok(Self {
            description: crate::rich::Prose::description(
                &video,
                matches!(content, Content::Upload),
            ),
            content,
            video,
            requested,
            resume,
            collection_history,
            part_history,
            recording: history.map(|session| session.recording),
            history,
        })
    }
}

pub fn detail(app: &Application, link: VideoLink, remember: bool) -> Result<Detail, RequestError> {
    detail_with_sync(app, link, remember, false)
}

pub fn detail_with_sync(
    app: &Application,
    link: VideoLink,
    remember: bool,
    sync: bool,
) -> Result<Detail, RequestError> {
    let account = app.playback_account()?;
    let video = app.catalog().detail_for_playback(
        &link.id,
        account.cookie.as_ref(),
        account.authenticated,
    )?;
    if let Some(episode) = video.redirected_episode {
        return open_season(
            app,
            SeasonLink::Episode(episode),
            link.start,
            remember,
            sync,
            None,
        );
    }
    Detail::online(app, Content::Upload, video, link, remember, sync)
}

pub fn season(
    app: &Application,
    target: SeasonLink,
    start: Option<Duration>,
    remember: bool,
) -> Result<Detail, RequestError> {
    open_season(app, target, start, remember, false, None)
}

pub fn open_season(
    app: &Application,
    target: SeasonLink,
    start: Option<Duration>,
    remember: bool,
    sync: bool,
    follow: Option<app_core::pgc_browse::FollowResume>,
) -> Result<Detail, RequestError> {
    if let Some(resume) = follow {
        app.verify_reader(Purpose::Main, Identity::Saved(resume.account))?;
    }
    let guard = records::recording(remember);
    let info = app.viewing_season(target, guard.is_some(), sync, follow, start.is_none())?;
    if let Some(guard) = guard {
        guard.check()?;
    }
    let start = start.or(info.viewing.start);
    season_detail(app, info, target, start, remember)
}

fn season_detail(
    app: &Application,
    info: Season,
    target: SeasonLink,
    start: Option<Duration>,
    remember: bool,
) -> Result<Detail, RequestError> {
    let episode = match target {
        SeasonLink::Episode(id) => series::episode(&info, id)?,
        _ => series::selected(&info)
            .ok_or_else(|| RequestError::Unavailable("作品暂无可选分集。".into()))?,
    };
    let selected = episode.id;
    let mut requested = episode
        .video_link()
        .ok_or_else(|| RequestError::Unavailable("缺少分集播放标识。".into()))?;
    requested.start = start;
    let mut video = series::episode_detail(&info, selected)?;
    video.title = ui_model::playlist::title_with_suffix(&info.title, Some(&video.title));
    let order = info
        .sections
        .iter()
        .enumerate()
        .flat_map(|(s, section)| (0..section.episodes.len()).map(move |i| (s, i)))
        .collect();
    let content = Content::Series(Box::new(Series {
        info,
        selected,
        order,
    }));
    Detail::online(app, content, video, requested, remember, false)
}

pub fn related(
    app: &Application,
    video: &VideoDetail,
    filters: &Filters,
) -> Result<Page, RequestError> {
    let local = creator::blocked(app)?;
    Ok(Page {
        items: Reader::selected(app, Purpose::Recommendations)?
            .related(app, &video.bvid, filters, &local)?
            .into_iter()
            .filter_map(Card::feed)
            .collect(),
        next: None,
    })
}

fn streams(
    app: &Application,
    video: &VideoDetail,
    cid: NonZeroU64,
) -> Result<StreamCatalog, RequestError> {
    if video.redirected_episode.is_some() {
        return Err(RequestError::Unavailable("此投稿需要番剧播放入口。".into()));
    }
    CatalogRequest {
        bvid: video.bvid.clone(),
        cid,
        episode: None,
        episode_restriction: None,
        account: app.playback_account()?,
        translation: None,
    }
    .fetch(app.streams())
}

pub fn selection(
    catalog: &StreamCatalog,
    video: VideoQualityPreference,
    audio: AudioQualityPreference,
    codecs: &[Codec],
) -> Result<Selection, RequestError> {
    if catalog.video.is_empty() {
        return Err(RequestError::Unavailable("没有可播放的视频轨道。".into()));
    }
    Ok(catalog.default_selection(video, audio, codecs))
}

pub fn switch_video(
    catalog: &StreamCatalog,
    current: Selection,
    quality: u32,
    codec: Option<Codec>,
    codecs: &[Codec],
) -> Result<Selection, RequestError> {
    let video = catalog
        .video_for_quality(quality, codec, codecs)
        .ok_or_else(|| RequestError::Unavailable("所选清晰度没有可播放的轨道。".into()))?;
    let selected = Selection {
        video,
        audio: current.audio,
    };
    validate_selection(catalog, selected)?;
    Ok(selected)
}

pub fn switch_audio(
    catalog: &StreamCatalog,
    current: Selection,
    audio: Option<usize>,
) -> Result<Selection, RequestError> {
    if audio.is_some_and(|index| index >= catalog.audio.len()) {
        return Err(RequestError::Unavailable("所选音轨不可用。".into()));
    }
    let selected = Selection {
        video: current.video,
        audio,
    };
    validate_selection(catalog, selected)?;
    Ok(selected)
}

pub(crate) fn validate_selection(
    catalog: &StreamCatalog,
    selected: Selection,
) -> Result<(), RequestError> {
    if selected.video >= catalog.video.len()
        || selected
            .audio
            .is_some_and(|index| index >= catalog.audio.len())
    {
        return Err(RequestError::Unavailable("播放轨道已经失效。".into()));
    }
    Ok(())
}

pub fn comments(
    app: &Application,
    video: &VideoDetail,
    sort: comments::Sort,
    offset: Option<&str>,
) -> Result<comments::Page, RequestError> {
    let topic = crate::replies::Topic::video(video)
        .ok_or_else(|| RequestError::Unavailable("此视频没有评论标识。".into()))?;
    topic.page(app, sort, offset)
}

pub fn search_history(app: &Application) -> Result<Vec<String>, RequestError> {
    app.history()
        .map_err(local_error)?
        .search_history(30)
        .map_err(local_error)
}
pub fn record_search(app: &Application, term: &str) -> Result<(), RequestError> {
    if records::recording(true).is_none() {
        return Ok(());
    }
    app.history()
        .map_err(local_error)?
        .record_search(term.trim())
        .map_err(local_error)
}
pub fn remove_search(app: &Application, term: &str) -> Result<(), RequestError> {
    app.history()
        .map_err(local_error)?
        .remove_search(term)
        .map_err(local_error)
}
pub fn clear_search_history(app: &Application) -> Result<(), RequestError> {
    app.history()
        .map_err(local_error)?
        .clear_search_history()
        .map_err(local_error)
}

pub fn thumbnail(url: Option<&str>, width: u16) -> Option<String> {
    cover_url(url, width, false)
}

pub fn image_source(raw: &str) -> Option<String> {
    if raw.len() > 4096 {
        return None;
    }
    let url = app_core::image_url(raw)?;
    (app_core::bili_image_host(&url) && url.port().is_none() && url.query().is_none())
        .then(|| url.into())
}

pub fn cover_url(url: Option<&str>, width: u16, portrait: bool) -> Option<String> {
    let height = if portrait {
        width.saturating_mul(4) / 3
    } else {
        width.saturating_mul(9) / 16
    };
    let url = adapter::sized_cover_url(
        url?,
        app_core::CoverSize {
            width: width.try_into().ok()?,
            height: height.try_into().ok()?,
        },
    )?;
    app_core::bili_image_host(&url).then(|| url.into())
}

impl Detail {
    pub fn offline(
        queue: &crate::downloads::Downloads,
        key: app_core::offline::Key,
        remember: bool,
    ) -> Result<Self, RequestError> {
        let recording = records::recording(remember);
        let offline = queue.local(&key, recording.is_some())?;
        let position = Duration::from_millis(offline.position_ms);
        let source = crate::playback::Source::local(offline.media, position)?;
        let part = offline
            .detail
            .parts
            .first()
            .ok_or_else(|| RequestError::Unavailable("找不到离线分集".into()))?;
        let requested = VideoLink {
            id: app_core::links::VideoId::Bv(key.bvid.clone()),
            part: Some(part.number),
            start: Some(position),
        };
        Ok(Self {
            description: crate::rich::Prose::description(&offline.detail, false),
            video: offline.detail,
            requested,
            resume: None,
            collection_history: Default::default(),
            part_history: Default::default(),
            history: None,
            recording,
            content: Content::Offline(Box::new(Local {
                cover: offline.cover,
                key,
                metadata: Arc::new(offline.metadata),
                source,
            })),
        })
    }

    /// A page address never contains a local filename, credentials or a
    /// signed media URL. A branch or course cannot be resumed by time.
    pub fn share_address(&self, part: NonZeroU32, at: Option<Duration>) -> Option<String> {
        if self.local().is_some() || (at.is_some() && self.video.interactive) {
            return None;
        }
        if let Some(series) = self.series()
            && matches!(series.info.kind, app_core::pgc::SeasonKind::Course)
        {
            return at
                .is_none()
                .then(|| SeasonLink::Lesson(series.selected).address());
        }
        self.video.part(Some(part)).ok()?;
        let selected = (self.video.parts.len() > 1 || at.is_some()).then_some(part);
        Some(self.video.share_link(selected, at).to_url().into())
    }

    pub fn start(&self) -> Result<(NonZeroU32, Duration), RequestError> {
        if !self.video.interactive
            && self.requested.start.is_none()
            && let Some(saved) = self.resume
            && self
                .requested
                .part
                .is_none_or(|number| number == saved.part)
            && let Ok(part) = self.video.part(Some(saved.part))
            && part.cid == saved.cid
        {
            return Ok((part.number, saved.position));
        }
        let part = self
            .video
            .part(self.requested.part)
            .map_err(RequestError::Unavailable)?;
        Ok((part.number, self.requested.start.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_links_keep_requested_part_and_start() {
        let link = direct(" https://www.bilibili.com/video/BV1B7411m7LV?p=2&t=12 ").unwrap();
        assert_eq!(link.part.map(NonZeroU32::get), Some(2));
        assert_eq!(link.start, Some(Duration::from_secs(12)));
        assert!(direct("搜索文字").is_none());
        assert!(direct("av64831882").is_some());
    }

    #[test]
    fn pagination_cannot_be_applied_to_another_kind_of_page() {
        assert!(page_number(Some(&Cursor::Recommendation(1))).is_err());
        assert_eq!(page_number(None).unwrap(), NonZeroU32::MIN);
    }
    fn fixture_detail() -> Detail {
        let episode = app_core::download::Episode {
            bvid: app_core::links::Bvid::parse("BV1B7411m7LV").unwrap(),
            aid: None,
            cid: NonZeroU64::MIN,
            part: NonZeroU32::MIN,
            episode_id: None,
            video_title: "Video".into(),
            title: "Part".into(),
            cover: None,
            duration_ms: 120000,
            group: None,
        };
        let mut video = episode.local_detail();
        video.parts.push(app_core::VideoPart {
            number: NonZeroU32::new(2).unwrap(),
            cid: NonZeroU64::new(2).unwrap(),
            title: "Second".into(),
            duration: Some(Duration::from_secs(120)),
        });
        Detail {
            description: crate::rich::Prose::default(),
            requested: VideoLink {
                id: VideoId::Bv(video.bvid.clone()),
                part: None,
                start: None,
            },
            video,
            content: Content::Upload,
            collection_history: Default::default(),
            part_history: Default::default(),
            history: None,
            recording: None,
            resume: Some(ResumePoint {
                part: NonZeroU32::MIN,
                cid: NonZeroU64::MIN,
                position: Duration::from_secs(30),
            }),
        }
    }

    #[test]
    fn caption_links_preserve_zero_fractional_time_and_the_selected_part() {
        let mut detail = fixture_detail();
        let part = NonZeroU32::new(2).unwrap();
        for (ms, expected) in [(0, "0"), (12375, "12.375")] {
            assert_eq!(
                detail.share_address(part, Some(Duration::from_millis(ms))),
                Some(format!(
                    "https://www.bilibili.com/video/BV1B7411m7LV?p=2&t={expected}"
                ))
            );
        }
        assert!(
            detail
                .share_address(NonZeroU32::new(3).unwrap(), Some(Duration::ZERO))
                .is_none()
        );
        detail.video.interactive = true;
        assert!(detail.share_address(part, Some(Duration::ZERO)).is_none());
    }

    #[test]
    fn collection_navigation_advances_and_wraps_only_when_requested() {
        use crate::playlist::{Finish, Trail};
        use media_core::playlist::EndBehavior;
        let mut detail = fixture_detail();
        let part = NonZeroU32::MIN;
        let current = app_core::Episode {
            link: detail.requested.clone(),
            cid: Some(NonZeroU64::MIN),
            title: "First".into(),
            cover: None,
            duration: None,
        };
        let second = app_core::Episode {
            link: direct("https://www.bilibili.com/video/BV1et411b73Z").unwrap(),
            cid: NonZeroU64::new(3),
            title: "Next".into(),
            cover: None,
            duration: None,
        };
        detail.video.collection = Some(app_core::Collection {
            id: None,
            owner: None,
            title: "Group".into(),
            episodes: vec![current, second.clone()],
        });
        assert!(detail.collection_neighbor(part, true, false).is_none());
        detail.video.parts.truncate(1);
        let mut trail = Trail::default();
        assert!(matches!(
            trail.finish(None, &detail, part, None, &[]),
            Finish::Stop
        ));
        assert!(
            matches!(trail.finish(Some(EndBehavior::Advance),&detail,part,None,&[]),Finish::Queue(Target::Online(link)) if link==second.playback_link(true))
        );
        detail.video.collection.as_mut().unwrap().episodes.reverse();
        assert!(detail.collection_neighbor(part, true, false).is_none());
        assert_eq!(
            detail.collection_neighbor(part, false, false).unwrap().cid,
            second.cid
        );
        assert!(
            matches!(trail.finish(Some(EndBehavior::RepeatList),&detail,part,None,&[]),Finish::Queue(Target::Online(link)) if link==second.playback_link(true))
        );
    }

    #[test]
    fn explicit_history_time_survives_disabled_auto_resume_and_missing_parts_return_errors() {
        let mut detail = fixture_detail();
        assert_eq!(
            detail.start().unwrap(),
            (NonZeroU32::MIN, Duration::from_secs(30))
        );
        detail.requested.part = NonZeroU32::new(2);
        assert_eq!(detail.start().unwrap().1, Duration::ZERO);
        detail.resume = None;
        detail.requested.start = Some(Duration::from_secs(12));
        assert_eq!(
            detail.start().unwrap(),
            (NonZeroU32::new(2).unwrap(), Duration::from_secs(12))
        );
        detail.requested.part = NonZeroU32::new(u32::MAX);
        assert!(detail.start().is_err());
    }

    #[test]
    fn explicit_time_and_interactive_videos_do_not_select_a_saved_different_part() {
        let mut detail = fixture_detail();
        detail.resume = Some(ResumePoint {
            part: NonZeroU32::new(2).unwrap(),
            cid: NonZeroU64::new(2).unwrap(),
            position: Duration::from_secs(40),
        });
        assert_eq!(detail.start().unwrap().0.get(), 2);
        detail.requested.start = Some(Duration::from_secs(12));
        assert_eq!(
            detail.start().unwrap(),
            (NonZeroU32::MIN, Duration::from_secs(12))
        );
        detail.requested.start = None;
        detail.video.interactive = true;
        assert_eq!(detail.start().unwrap(), (NonZeroU32::MIN, Duration::ZERO));
    }

    #[test]
    fn track_changes_reject_stale_indices_before_accessing_media() {
        use app_core::streams::{AudioTrack, AudioTranslation, PlaybackAccess, VideoSource};
        let mut catalog = StreamCatalog {
            volume: None,
            video: Vec::new(),
            audio: Vec::new(),
            translations: Vec::new(),
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: Vec::new(),
            account_uid: None,
            pgc_segments: Vec::new(),
            resume_position: None,
            referer: String::new(),
        };
        assert!(
            selection(
                &catalog,
                VideoQualityPreference::Automatic,
                AudioQualityPreference::Automatic,
                &[Codec::Avc]
            )
            .is_err()
        );
        catalog.add_video(
            64,
            "720P".into(),
            Some(Codec::Avc),
            VideoSource {
                manifest: Default::default(),
                segments: vec![vec!["https://example.invalid/video".into()]],
                separate_audio: false,
            },
        );
        catalog.audio.push(AudioTrack {
            key: None,
            quality: 30280,
            label: "Audio".into(),
            bitrate_bps: None,
            urls: vec!["https://example.invalid/audio".into()],
        });
        let valid = Selection {
            video: 0,
            audio: Some(0),
        };
        assert!(validate_selection(&catalog, valid).is_ok());
        let stale_video = Selection {
            video: usize::MAX,
            audio: None,
        };
        let stale_audio = Selection {
            video: 0,
            audio: Some(usize::MAX),
        };
        assert!(validate_selection(&catalog, stale_video).is_err());
        assert!(validate_selection(&catalog, stale_audio).is_err());
        assert!(switch_audio(&catalog, stale_video, Some(0)).is_err());
        assert!(switch_audio(&catalog, valid, Some(usize::MAX)).is_err());
        assert!(switch_video(&catalog, stale_audio, 64, Some(Codec::Avc), &[Codec::Avc]).is_err());
    }
}
