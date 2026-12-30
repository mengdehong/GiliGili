pub mod discovery;
pub use app_core::live_browse::LiveSort;
use media_core::time::Instant;
use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use app_core::{
    Application, RequestError,
    accounts::{Identity, PlaybackAccount, Purpose},
    live_browse::LiveRoomPage,
    live_interaction::{
        FanMedal, LiveInteraction, MedalDisplay, MedalDisplayOption, MedalPage, TraceSession,
    },
    snapshots::{self, SnapshotLoad},
    streams::{
        Codec, LiveArea as StreamArea, LiveContainer, LiveQuality, LiveRoomInfo, LiveStream,
        quality_distance,
    },
};
use url::Url;

pub use app_core::live_browse::{LiveArea, LiveRoomCard, LiveSubarea};
pub use app_core::live_interaction::{
    MedalDisplayOption as MedalDisplaySetting, ReportReason, ShieldEdit, ShieldUser, Shields,
};

static AUTO_WEAR_MEDAL: AtomicBool = AtomicBool::new(false);

pub fn auto_wear_enabled() -> bool {
    AUTO_WEAR_MEDAL.load(Ordering::Acquire)
}

pub fn set_auto_wear_enabled(enabled: bool) {
    AUTO_WEAR_MEDAL.store(enabled, Ordering::Release);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    All,
    Following,
    Hot,
    Ranking,
    History,
    Channel {
        area: ui_model::navigation::AreaSelection,
        sort: LiveSort,
        detail: bool,
    },
    Area {
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
    },
}

impl Browse {
    pub fn tab(self) -> ui_model::navigation::LiveTab {
        use ui_model::navigation::LiveTab;
        match self {
            Self::All | Self::Area { .. } | Self::Channel { .. } => LiveTab::Area,
            Self::Hot | Self::Ranking => LiveTab::Hot,
            Self::Following | Self::History => LiveTab::Following,
        }
    }
}

pub fn room_input(input: &str) -> Option<NonZeroU64> {
    let input = input.trim();
    if input.bytes().all(|c| c.is_ascii_digit()) {
        input.parse().ok()
    } else {
        direct(input)
    }
}

pub struct Page {
    pub rooms: Vec<LiveRoomCard>,
    pub next: Option<NonZeroU32>,
}

fn live_reader(app: &Application) -> Option<NonZeroU64> {
    match app
        .accounts()
        .ok()?
        .selected(Purpose::Recommendations)
        .ok()?
    {
        Identity::Saved(uid) => Some(uid),
        Identity::Guest => None,
    }
}

pub fn areas(app: &Application) -> Result<Vec<LiveArea>, RequestError> {
    areas_with_mode(app, SnapshotLoad::Open).map(|(areas, _)| areas)
}

pub fn areas_with_mode(
    app: &Application,
    mode: SnapshotLoad,
) -> Result<(Vec<LiveArea>, bool), RequestError> {
    let uid = live_reader(app);
    let snapshot = snapshots::LIVE_AREAS.for_reader(uid);
    let revision = app.snapshots().revision();
    let (cached, refresh) = mode.plan(|| snapshot.read(app.snapshots()));
    if let Some(areas) = cached {
        return Ok((areas, refresh));
    }
    let areas = app
        .live_directory()
        .live_areas(app.search_cookie(false)?.as_ref())?;
    if live_reader(app) == uid {
        snapshot.write_at(app.snapshots(), revision, &areas);
    }
    Ok((areas, false))
}

fn first_rooms(
    app: &Application,
    key: snapshots::Snapshot<LiveRoomPage>,
    mode: SnapshotLoad,
    fetch: impl FnOnce() -> Result<LiveRoomPage, RequestError>,
) -> Result<LiveRoomPage, RequestError> {
    let store = app.snapshots();
    let revision = store.revision();
    if let (Some(page), false) = mode.plan(|| key.read(store)) {
        return Ok(page);
    }
    let page = fetch()?;
    if page.rooms.len() <= 100 && !app_core::network::ReadContext::current().cancelled() {
        let mut rooms = page.rooms.clone();
        for room in &mut rooms {
            for url in [&mut room.cover, &mut room.first_frame] {
                *url = url.as_deref().and_then(|raw| {
                    if let Some(path) = crate::catalog::safe_relative_image_path(raw) {
                        return Some(path.to_owned());
                    }
                    app_core::image_url(raw)
                        .filter(app_core::bili_image_host)
                        .map(|mut image| {
                            image.set_query(None);
                            image.into()
                        })
                });
            }
        }
        key.write_at(
            store,
            revision,
            &LiveRoomPage {
                rooms,
                has_next: page.has_next,
            },
        );
    }
    Ok(page)
}

pub(crate) fn followed_page(
    app: &Application,
    account: &PlaybackAccount,
    number: NonZeroU32,
    mode: SnapshotLoad,
) -> Result<LiveRoomPage, RequestError> {
    let (Some(uid), Some(cookie)) = (account.uid, account.cookie.as_ref()) else {
        return Err(RequestError::SignIn(
            "登录主账号后可查看关注的直播。".into(),
        ));
    };
    let fetch = || app.live_directory().live_following(number, cookie);
    let page = if number == NonZeroU32::MIN {
        first_rooms(app, snapshots::live_following(uid), mode, fetch)?
    } else {
        fetch()?
    };
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(page)
}

pub fn page(app: &Application, browse: Browse, number: NonZeroU32) -> Result<Page, RequestError> {
    page_with_mode(app, browse, number, SnapshotLoad::Refresh)
}

pub fn page_with_mode(
    app: &Application,
    browse: Browse,
    number: NonZeroU32,
    mode: SnapshotLoad,
) -> Result<Page, RequestError> {
    let page = match browse {
        Browse::All => {
            let areas = areas(app)?;
            let Some(first) = areas.first() else {
                return Ok(Page {
                    rooms: Vec::new(),
                    next: None,
                });
            };
            app.live_directory().live_area_rooms(
                first.id,
                None,
                number,
                app.search_cookie(false)?.as_ref(),
            )?
        }
        Browse::Following => {
            let account = app.playback_account_for(Purpose::Main)?;
            followed_page(app, &account, number, mode)?
        }
        Browse::Hot => {
            let (session, buvid) = app.selected_session(Purpose::Recommendations)?;
            app.live_directory()
                .live_hot(number, session.as_ref(), buvid.as_ref())?
        }
        Browse::Ranking | Browse::History => {
            return Err(RequestError::Unavailable(
                "此页面需要独立的直播列表来源".into(),
            ));
        }
        Browse::Channel { area, sort, .. } => app.live_directory().live_area_sorted(
            area.parent,
            area.child,
            sort,
            number,
            app.search_cookie(false)?.as_ref(),
        )?,
        Browse::Area { parent, child } => {
            let reader = app.playback_account_for(Purpose::Recommendations)?;
            let fetch = || {
                app.live_directory()
                    .live_area_rooms(parent, child, number, reader.cookie.as_ref())
            };
            let page = if number == NonZeroU32::MIN {
                first_rooms(
                    app,
                    snapshots::live_area(reader.uid, parent, child),
                    mode,
                    fetch,
                )?
            } else {
                fetch()?
            };
            app.verify_reader(
                Purpose::Recommendations,
                reader.uid.map_or(Identity::Guest, Identity::Saved),
            )?;
            page
        }
    };
    let next = if page.has_next && !page.rooms.is_empty() {
        Some(
            number
                .checked_add(1)
                .ok_or_else(|| RequestError::InvalidResponse("直播列表页码超出范围。".into()))?,
        )
    } else {
        None
    };
    Ok(Page {
        rooms: page.rooms,
        next,
    })
}

pub fn direct(input: &str) -> Option<NonZeroU64> {
    let input = input.trim();
    if input
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("live:"))
    {
        return app_core::links::number(input[5..].trim());
    }
    let url = if input.starts_with("live.bilibili.com/") {
        Url::parse(&format!("https://{input}")).ok()?
    } else {
        Url::parse(input).ok()?
    };
    ui_model::content_links::can_open(&url)
        .then(|| ui_model::content_links::room_from_url(&url))
        .flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Hls,
    Flv,
}

impl Transport {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Hls => "application/vnd.apple.mpegurl",
            Self::Flv => "video/x-flv",
        }
    }
}

pub struct Room {
    pub info: LiveRoomInfo,
    pub playback: Option<Playback>,
    pub policy: Quality,
}

pub fn room(
    app: &Application,
    id: NonZeroU64,
    policy: Quality,
    codecs: &[Codec],
    flv: bool,
) -> Result<Room, RequestError> {
    room_with_mode(app, id, policy, codecs, flv, false)
}

pub fn room_info(app: &Application, id: NonZeroU64) -> Result<LiveRoomInfo, RequestError> {
    let account = app.playback_account()?;
    app.streams().live_room_info(id, account.cookie.as_ref())
}

pub fn preview(
    app: &Application,
    id: NonZeroU64,
    codecs: &[Codec],
    flv: bool,
) -> Result<Option<Source>, RequestError> {
    let quality = Quality::fixed(LiveQuality::Fluent.code());
    let room = room_with_mode(app, id, quality, codecs, flv, false)?;
    Ok(room.playback.and_then(|playback| playback.preview(flv)))
}

pub fn room_with_mode(
    app: &Application,
    id: NonZeroU64,
    mut policy: Quality,
    codecs: &[Codec],
    flv: bool,
    audio_only: bool,
) -> Result<Room, RequestError> {
    let account = app.playback_account()?;
    loop {
        let requested = (!audio_only).then(|| policy.requested()).flatten();
        let room =
            app.streams()
                .live_room_play(id, requested, audio_only, account.cookie.as_ref())?;
        let playback = room
            .stream
            .map(|stream| Playback::from_stream(stream, codecs));
        if !audio_only
            && let Some(media) = &playback
            && media.preferred(flv).is_none()
            && let Some(lower) = policy.lower(media)
        {
            policy = lower;
            continue;
        }
        return Ok(Room {
            info: room.info,
            playback,
            policy,
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LikeDelivery {
    #[default]
    Idle,
    Debouncing {
        pending: u32,
    },
    Sending {
        sending: u32,
        queued: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LikeOutcome {
    pub confirmed: Option<u32>,
    pub restart_debounce: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LikeBatcher {
    delivery: LikeDelivery,
    confirmed_total: u32,
}

impl LikeBatcher {
    pub fn tap(&mut self) -> bool {
        match self.delivery {
            LikeDelivery::Idle => {
                self.delivery = LikeDelivery::Debouncing { pending: 1 };
                true
            }
            LikeDelivery::Debouncing { pending } => {
                self.delivery = LikeDelivery::Debouncing {
                    pending: pending.saturating_add(1),
                };
                true
            }
            LikeDelivery::Sending { sending, queued } => {
                self.delivery = LikeDelivery::Sending {
                    sending,
                    queued: queued.saturating_add(1),
                };
                false
            }
        }
    }

    pub fn take_ready(&mut self) -> Option<u32> {
        match self.delivery {
            LikeDelivery::Debouncing { pending } if pending > 0 => {
                self.delivery = LikeDelivery::Sending {
                    sending: pending,
                    queued: 0,
                };
                Some(pending)
            }
            _ => None,
        }
    }

    pub fn finish(&mut self, succeeded: bool) -> LikeOutcome {
        match self.delivery {
            LikeDelivery::Sending { sending, queued } => {
                let confirmed = if succeeded {
                    self.confirmed_total = self.confirmed_total.saturating_add(sending);
                    Some(sending)
                } else {
                    None
                };
                let restart_debounce = queued > 0;
                self.delivery = if restart_debounce {
                    LikeDelivery::Debouncing { pending: queued }
                } else {
                    LikeDelivery::Idle
                };
                LikeOutcome {
                    confirmed,
                    restart_debounce,
                }
            }
            _ => LikeOutcome {
                confirmed: None,
                restart_debounce: false,
            },
        }
    }

    pub fn pending(&self) -> u32 {
        match self.delivery {
            LikeDelivery::Idle => 0,
            LikeDelivery::Debouncing { pending } => pending,
            LikeDelivery::Sending { sending, queued } => sending.saturating_add(queued),
        }
    }

    pub fn total(&self) -> u32 {
        self.confirmed_total.saturating_add(self.pending())
    }

    pub fn is_sending(&self) -> bool {
        matches!(self.delivery, LikeDelivery::Sending { .. })
    }

    pub fn reset(&mut self) {
        self.delivery = LikeDelivery::Idle;
        self.confirmed_total = 0;
    }
}

pub fn like(
    app: &Application,
    room: NonZeroU64,
    anchor: Option<NonZeroU64>,
    actor: NonZeroU64,
    count: u32,
) -> Result<(), RequestError> {
    let live = app.live_client(Purpose::Main)?;
    like_with(live.as_ref(), room, anchor, actor, count)
}

fn like_with(
    live: &dyn LiveInteraction,
    room: NonZeroU64,
    anchor: Option<NonZeroU64>,
    actor: NonZeroU64,
    count: u32,
) -> Result<(), RequestError> {
    if count == 0 {
        return Ok(());
    }
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    let send = live.prepare_like(room, anchor, count)?;
    send()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MedalItem {
    pub id: NonZeroU64,
    pub anchor: Option<NonZeroU64>,
    pub anchor_name: String,
    pub name: String,
    pub level: u32,
    pub wearing: bool,
}

impl From<FanMedal> for MedalItem {
    fn from(value: FanMedal) -> Self {
        Self {
            id: value.id,
            anchor: value.anchor,
            anchor_name: value.anchor_name,
            name: value.name,
            level: value.level,
            wearing: value.wearing,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MedalDisplayState {
    pub hide_profile: Option<bool>,
    pub only_wearing: Option<bool>,
}

impl From<MedalDisplay> for MedalDisplayState {
    fn from(value: MedalDisplay) -> Self {
        Self {
            hide_profile: value.hide_profile,
            only_wearing: value.only_wearing,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MedalPageResult {
    pub items: Vec<MedalItem>,
    pub has_more: bool,
}

impl From<MedalPage> for MedalPageResult {
    fn from(value: MedalPage) -> Self {
        Self {
            items: value.items.into_iter().map(Into::into).collect(),
            has_more: value.has_more,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MedalListState {
    pub items: Vec<MedalItem>,
    pub next_page: Option<u32>,
    pub display: Option<MedalDisplayState>,
}

impl MedalListState {
    pub fn apply_page(&mut self, page: u32, data: MedalPageResult) {
        if page <= 1 {
            self.items = data.items;
        } else {
            for medal in data.items {
                if self.items.iter().all(|existing| existing.id != medal.id) {
                    self.items.push(medal);
                }
            }
        }
        self.next_page = data.has_more.then_some(page.saturating_add(1));
    }

    pub fn set_wearing(&mut self, id: Option<NonZeroU64>, candidate: Option<MedalItem>) {
        if let Some(mut candidate) = candidate
            && self.items.iter().all(|item| item.id != candidate.id)
        {
            candidate.wearing = Some(candidate.id) == id;
            self.items.insert(0, candidate);
        }
        for item in &mut self.items {
            item.wearing = Some(item.id) == id;
        }
    }

    pub fn wearing(&self) -> Option<&MedalItem> {
        self.items.iter().find(|item| item.wearing)
    }

    pub fn apply_display(&mut self, option: MedalDisplayOption, value: bool) {
        let display = self.display.get_or_insert_with(MedalDisplayState::default);
        match option {
            MedalDisplayOption::HideProfile => display.hide_profile = Some(value),
            MedalDisplayOption::OnlyWearing => display.only_wearing = Some(value),
        }
    }
}

pub fn medals(
    app: &Application,
    room: NonZeroU64,
    anchor: Option<NonZeroU64>,
    page: u32,
) -> Result<MedalPageResult, RequestError> {
    let live = app.live_client(Purpose::Main)?;
    if live.uid().is_none() {
        return Err(RequestError::SignIn("登录主账号后可管理粉丝勋章。".into()));
    }
    live.medals(room, anchor, page).map(Into::into)
}

pub fn wear_medal(
    app: &Application,
    room: NonZeroU64,
    actor: NonZeroU64,
    medal: Option<NonZeroU64>,
) -> Result<(), RequestError> {
    let live = app.live_client(Purpose::Main)?;
    wear_medal_with(live.as_ref(), room, actor, medal)
}

fn wear_medal_with(
    live: &dyn LiveInteraction,
    room: NonZeroU64,
    actor: NonZeroU64,
    medal: Option<NonZeroU64>,
) -> Result<(), RequestError> {
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    live.wear(room, medal)
}

pub fn auto_wear_medal(
    app: &Application,
    room: NonZeroU64,
    anchor: NonZeroU64,
    actor: NonZeroU64,
) -> Result<Option<MedalItem>, RequestError> {
    let live = app.live_client(Purpose::Main)?;
    auto_wear_medal_with(live.as_ref(), room, anchor, actor)
}

fn auto_wear_medal_with(
    live: &dyn LiveInteraction,
    room: NonZeroU64,
    anchor: NonZeroU64,
    actor: NonZeroU64,
) -> Result<Option<MedalItem>, RequestError> {
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    let mut page = 1u32;
    const MAX_AUTO_WEAR_PAGES: u32 = 20;
    while page <= MAX_AUTO_WEAR_PAGES {
        let list = live.medals(room, Some(anchor), page)?;
        if let Some(medal) = list
            .items
            .into_iter()
            .find(|item| item.anchor == Some(anchor))
        {
            if medal.wearing {
                return Ok(None);
            }
            live.wear(room, Some(medal.id))?;
            let mut worn: MedalItem = medal.into();
            worn.wearing = true;
            return Ok(Some(worn));
        }
        if !list.has_more {
            break;
        }
        page = page.saturating_add(1);
    }
    Ok(None)
}

pub fn medal_display(
    app: &Application,
    room: NonZeroU64,
) -> Result<MedalDisplayState, RequestError> {
    let live = app.live_client(Purpose::Main)?;
    if live.uid().is_none() {
        return Err(RequestError::SignIn("登录主账号后可管理粉丝勋章。".into()));
    }
    live.medal_display(room).map(Into::into)
}

pub fn set_medal_display(
    app: &Application,
    room: NonZeroU64,
    actor: NonZeroU64,
    option: MedalDisplayOption,
    value: bool,
) -> Result<(), RequestError> {
    let live = app.live_client(Purpose::Main)?;
    if live.uid() != Some(actor) {
        return Err(RequestError::SignIn("账号已变更".into()));
    }
    live.set_medal_display(room, option, value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceTarget {
    pub room: NonZeroU64,
    pub anchor: NonZeroU64,
    pub parent_area: NonZeroU64,
    pub area_id: NonZeroU64,
}

impl TraceTarget {
    pub fn from_info(info: &LiveRoomInfo) -> Option<Self> {
        let area = info.area?;
        Some(Self {
            room: info.id,
            anchor: info.anchor?,
            parent_area: area.parent_id,
            area_id: area.id,
        })
    }

    pub fn area(self) -> StreamArea {
        StreamArea {
            parent_id: self.parent_area,
            id: self.area_id,
        }
    }
}

pub fn should_trace(
    is_tv: bool,
    playing: bool,
    remember: bool,
    foreground_or_continuing: bool,
    target: Option<TraceTarget>,
) -> Option<TraceTarget> {
    if is_tv || !playing || !remember || !foreground_or_continuing {
        return None;
    }
    target
}

pub struct WatchTrace {
    session: Box<dyn TraceSession>,
    recording: crate::history::Recording,
    uid: NonZeroU64,
}

impl WatchTrace {
    pub fn step(self, app: &Application) -> Result<Option<(Self, Duration)>, RequestError> {
        if !self.recording.is_current() {
            return Ok(None);
        }
        let current_uid = app.live_client(Purpose::History)?.uid();
        self.step_with(current_uid)
    }

    fn step_with(
        self,
        current_uid: Option<NonZeroU64>,
    ) -> Result<Option<(Self, Duration)>, RequestError> {
        if !self.recording.is_current() || current_uid != Some(self.uid) {
            return Ok(None);
        }
        let pending = self.session.prepare()?;
        if !self.recording.is_current() {
            return Ok(None);
        }
        let (next, interval) = pending()?;
        if !self.recording.is_current() {
            return Ok(None);
        }
        Ok(Some((
            Self {
                session: next,
                recording: self.recording,
                uid: self.uid,
            },
            interval,
        )))
    }
}

pub fn begin_trace(
    app: &Application,
    target: TraceTarget,
    remember: bool,
) -> Result<Option<WatchTrace>, RequestError> {
    let Some(recording) = crate::history::recording(remember) else {
        return Ok(None);
    };
    let live = app.live_client(Purpose::History)?;
    begin_trace_with(live.as_ref(), target, recording)
}

fn begin_trace_with(
    live: &dyn LiveInteraction,
    target: TraceTarget,
    recording: crate::history::Recording,
) -> Result<Option<WatchTrace>, RequestError> {
    if !recording.is_current() {
        return Ok(None);
    }
    let Some(uid) = live.uid() else {
        return Ok(None);
    };
    let session = live.begin_trace(target.room, target.anchor, target.area())?;
    if !recording.is_current() {
        return Ok(None);
    }
    Ok(Some(WatchTrace {
        session,
        recording,
        uid,
    }))
}

pub struct Playback {
    quality: u32,
    qualities: Vec<(u32, String)>,
    hls: Vec<String>,
    flv: Vec<String>,
    referer: String,
}

/// State for one room. Re-resolve only qualities advertised by the service.
/// A manual quality or transport selection takes precedence over adaptation.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    requested: Option<u32>,
    fixed: bool,
    reductions: u8,
    stalls: crate::playback::Stalls,
}

impl Quality {
    pub fn fixed(requested: u32) -> Self {
        Self {
            requested: Some(requested),
            fixed: true,
            ..Self::default()
        }
    }

    pub fn requested(self) -> Option<u32> {
        self.requested
    }

    pub fn automatic(self) -> bool {
        !self.fixed
    }

    /// Ignore short transitions on start. Once actual playback has stalled twice
    /// in a short interval, shorten the grace period for the second stall.
    pub fn grace(&mut self, now: Instant) -> Option<Duration> {
        if self.fixed || self.reductions >= 2 {
            return None;
        }
        Some(self.stalls.grace(now))
    }

    pub fn lower(self, stream: &Playback) -> Option<Self> {
        if self.fixed || self.reductions >= 2 {
            return None;
        }
        let preferred = if self.reductions == 0 {
            LiveQuality::UltraHd
        } else {
            LiveQuality::Fluent
        };
        let current = self
            .requested
            .map_or(stream.quality, |q| q.min(stream.quality));
        let next = stream
            .qualities
            .iter()
            .map(|pair| pair.0)
            .filter(|q| *q > 0 && *q < current)
            .min_by_key(|q| quality_distance(*q, preferred.code()))?;
        Some(Self {
            requested: Some(next),
            reductions: self.reductions + 1,
            ..Self::default()
        })
    }
}

#[derive(Clone)]
pub struct Source {
    pub urls: Vec<String>,
    pub referer: String,
    pub mime: &'static str,
    pub transport: Transport,
    pub quality: u32,
}

impl Source {
    pub fn lines(&self) -> Vec<usize> {
        let mut hosts = HashSet::new();
        self.urls
            .iter()
            .enumerate()
            .filter_map(|(index, url)| {
                let host = if let Some(parsed) = app_core::https_url(url) {
                    parsed.host_str()?.to_owned()
                } else if crate::catalog::safe_relative_media_url(url).is_some() {
                    "same-origin".to_owned()
                } else {
                    return None;
                };
                hosts.insert(host).then_some(index)
            })
            .collect()
    }

    pub fn prefer_line(mut self, index: usize) -> Option<Self> {
        self.urls.get_mut(..=index)?.rotate_right(1);
        Some(self)
    }
}

fn transport(url: &Url) -> Option<Transport> {
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        Some(Transport::Hls)
    } else if path.ends_with(".flv") {
        Some(Transport::Flv)
    } else {
        None
    }
}

fn explicit_avc(url: &Url) -> bool {
    let avc = |value: &str| {
        let value = value.to_ascii_lowercase();
        matches!(value.as_str(), "avc" | "h264" | "avc1") || value.starts_with("avc1.")
    };
    url.query_pairs().any(|(key, value)| {
        matches!(key.as_ref(), "codec" | "codec_name" | "vcodec") && avc(&value)
    }) || url.path().split(['/', '_', '-', '.']).any(avc)
}

struct Candidate {
    url: String,
    host: String,
    rank: u8,
}

fn select(mut sources: Vec<Candidate>, diverse: bool) -> Vec<String> {
    sources.sort_by_key(|source| source.rank);
    if !diverse {
        return sources
            .into_iter()
            .take(4)
            .map(|source| source.url)
            .collect();
    }
    let mut hosts = HashSet::new();
    let mut selected = Vec::new();
    let mut same_host = Vec::new();
    for source in sources {
        if selected.len() < 4 && hosts.insert(source.host) {
            selected.push((source.rank, source.url));
        } else {
            same_host.push((source.rank, source.url));
        }
    }
    let remaining = 4 - selected.len();
    selected.extend(same_host.into_iter().take(remaining));
    selected.sort_by_key(|(rank, _)| *rank);
    selected.into_iter().map(|(_, url)| url).collect()
}

impl Playback {
    pub fn from_stream(stream: LiveStream, codecs: &[Codec]) -> Self {
        let quality = stream.quality;
        let qualities = stream.qualities.clone();
        let (media, metadata) = stream.into_parts();
        let described = metadata
            .iter()
            .any(|source| source.container.is_some() || source.codec.is_some());
        let mut hls = Vec::new();
        let mut flv = Vec::new();
        for (index, candidate) in media.candidates.into_iter().take(128).enumerate() {
            if candidate.audio.is_some() {
                continue;
            }
            if hls
                .iter()
                .chain(&flv)
                .any(|source: &Candidate| source.url == candidate.url)
            {
                continue;
            }
            let info = metadata.get(index).copied().unwrap_or_default();
            if info.codec.is_some_and(|codec| !codecs.contains(&codec)) {
                continue;
            }
            let (host, format, avc) = if let Some(url) = app_core::https_url(&candidate.url) {
                let format = match info.container {
                    Some(LiveContainer::Ts | LiveContainer::Fmp4) => Some(Transport::Hls),
                    Some(LiveContainer::Flv) => Some(Transport::Flv),
                    None => transport(&url),
                };
                let avc = match info.codec {
                    Some(Codec::Avc) => true,
                    Some(_) => false,
                    None => explicit_avc(&url),
                };
                (url.host_str().unwrap_or_default().to_owned(), format, avc)
            } else if let Some(rel) = crate::catalog::safe_relative_media_url(&candidate.url) {
                let path = rel.split('?').next().unwrap_or(rel).to_ascii_lowercase();
                let format = match info.container {
                    Some(LiveContainer::Ts | LiveContainer::Fmp4) => Some(Transport::Hls),
                    Some(LiveContainer::Flv) => Some(Transport::Flv),
                    None if path.ends_with(".flv") => Some(Transport::Flv),
                    None if path.ends_with(".m3u8") || path.ends_with(".mp4") => {
                        Some(Transport::Hls)
                    }
                    None => None,
                };
                let avc = match info.codec {
                    Some(Codec::Avc) => true,
                    Some(_) => false,
                    None => path.ends_with(".mp4"),
                };
                ("same-origin".to_owned(), format, avc)
            } else {
                continue;
            };
            let rank = match format {
                Some(Transport::Hls) if described => match (info.container, avc) {
                    (Some(LiveContainer::Fmp4), true) => 0,
                    (Some(LiveContainer::Fmp4), false) => 1,
                    (_, true) => 2,
                    (_, false) => 3,
                },
                Some(Transport::Hls) => u8::from(!avc),
                Some(Transport::Flv) if described => u8::from(!avc),
                _ => 0,
            };
            let source = Candidate {
                url: candidate.url,
                host,
                rank,
            };
            match format {
                Some(Transport::Hls) => hls.push(source),
                Some(Transport::Flv) => flv.push(source),
                None => {}
            }
        }
        Self {
            quality,
            qualities,
            hls: select(hls, described),
            flv: select(flv, described),
            referer: media.referer,
        }
    }

    pub fn quality(&self) -> u32 {
        self.quality
    }

    pub fn label(&self) -> String {
        self.qualities
            .iter()
            .find(|pair| pair.0 == self.quality)
            .map(|pair| pair.1.clone())
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| "当前画质".into())
    }
    pub fn qualities(&self) -> &[(u32, String)] {
        &self.qualities
    }
    pub fn transports(&self) -> Vec<Transport> {
        let mut formats = Vec::new();
        if !self.hls.is_empty() {
            formats.push(Transport::Hls);
        }
        if !self.flv.is_empty() {
            formats.push(Transport::Flv);
        }
        formats
    }

    pub fn preferred(&self, flv: bool) -> Option<Transport> {
        if flv && !self.flv.is_empty() {
            return Some(Transport::Flv);
        }
        (!self.hls.is_empty()).then_some(Transport::Hls)
    }

    fn preview(self, flv: bool) -> Option<Source> {
        if self.quality >= LiveQuality::Original.code() {
            return None;
        }
        let transport = self.preferred(flv)?;
        let mut source = self.source(transport).ok()?;
        source.urls.truncate(1);
        Some(source)
    }

    pub fn source(&self, transport: Transport) -> Result<Source, RequestError> {
        let urls = match transport {
            Transport::Hls => &self.hls,
            Transport::Flv => &self.flv,
        };
        if urls.is_empty() {
            return Err(RequestError::Unavailable(
                "当前画质暂无可用直播线路，可尝试其他画质。".into(),
            ));
        }
        Ok(Source {
            urls: urls.clone(),
            referer: self.referer.clone(),
            mime: transport.mime(),
            transport,
            quality: self.quality,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_core::source::{Media, MediaCandidate};

    fn playback(urls: &[&str]) -> Playback {
        Playback::from_stream(
            LiveStream::new(
                10000,
                vec![(10000, "原画".into()), (80, "流畅".into())],
                Media {
                    audio_key: None,
                    volume: None,
                    candidates: urls
                        .iter()
                        .map(|url| MediaCandidate {
                            url: (*url).into(),
                            audio: None,
                        })
                        .collect(),
                    referer: "https://live.bilibili.com/42".into(),
                },
            ),
            &[Codec::Avc, Codec::Hevc, Codec::Av1],
        )
    }

    #[test]
    fn preview_skips_original_and_uses_one_compatible_line() {
        let urls = ["https://a.example/live.m3u8", "https://b.example/live.m3u8"];
        assert!(playback(&urls).preview(false).is_none());
        let mut stream = playback(&urls);
        stream.quality = LiveQuality::Fluent.code();
        let source = stream.preview(true).unwrap();
        assert_eq!(source.transport, Transport::Hls);
        assert_eq!(source.urls, [urls[0]]);
    }

    fn described(sources: &[(&str, Option<LiveContainer>, Option<Codec>)]) -> Playback {
        device_stream(sources, &[Codec::Avc, Codec::Hevc, Codec::Av1])
    }

    fn device_stream(
        sources: &[(&str, Option<LiveContainer>, Option<Codec>)],
        codecs: &[Codec],
    ) -> Playback {
        use app_core::streams::LiveSourceMetadata;
        let media = Media {
            audio_key: None,
            volume: None,
            candidates: sources
                .iter()
                .map(|(url, _, _)| MediaCandidate {
                    url: (*url).into(),
                    audio: None,
                })
                .collect(),
            referer: "https://live.bilibili.com/42".into(),
        };
        let metadata = sources
            .iter()
            .map(|(_, container, codec)| LiveSourceMetadata {
                container: *container,
                codec: *codec,
            })
            .collect();
        Playback::from_stream(
            LiveStream::new(400, vec![(400, "蓝光".into())], media).with_metadata(metadata),
            codecs,
        )
    }

    #[test]
    fn unsupported_codecs_do_not_consume_attempts_and_unknown_ones_remain_playable() {
        let catalog = device_stream(
            &[
                (
                    "https://a.invalid/enhanced",
                    Some(LiveContainer::Fmp4),
                    Some(Codec::Av1),
                ),
                (
                    "https://a.invalid/base",
                    Some(LiveContainer::Ts),
                    Some(Codec::Avc),
                ),
                ("https://a.invalid/backup.m3u8", None, None),
            ],
            &[Codec::Avc],
        );
        assert_eq!(
            catalog.source(Transport::Hls).unwrap().urls,
            ["https://a.invalid/base", "https://a.invalid/backup.m3u8"]
        );
        let catalog = device_stream(
            &[
                (
                    "https://a.invalid/enhanced",
                    Some(LiveContainer::Fmp4),
                    Some(Codec::Av1),
                ),
                (
                    "https://a.invalid/base",
                    Some(LiveContainer::Flv),
                    Some(Codec::Avc),
                ),
            ],
            &[Codec::Avc, Codec::Hevc],
        );
        assert_eq!(catalog.preferred(false), None);
        assert_eq!(catalog.preferred(true), Some(Transport::Flv));
    }

    #[test]
    fn automatic_never_repeats_rejected_levels_or_overrides_manual_quality() {
        let mut catalog = playback(&["https://a.invalid/main.m3u8"]);
        catalog
            .qualities
            .extend([(250, "超清".into()), (400, "蓝光".into())]);
        let mut quality = Quality::default();
        let t = Instant::now();
        assert_eq!(quality.grace(t), Some(Duration::from_secs(6)));
        assert_eq!(
            quality.grace(t + Duration::from_secs(7)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            quality.grace(t + Duration::from_secs(38)),
            Some(Duration::from_secs(6))
        );
        let next = quality.lower(&catalog).unwrap();
        assert_eq!(next.requested(), Some(250));
        let mut final_level = next.lower(&catalog).unwrap();
        assert_eq!(final_level.requested(), Some(80));
        assert!(final_level.lower(&catalog).is_none());
        assert!(final_level.grace(t).is_none());
        assert!(Quality::fixed(400).lower(&catalog).is_none());
        catalog.quality = 80;
        assert!(Quality::default().lower(&catalog).is_none());
    }

    #[test]
    fn declared_codecs_and_containers_rank_without_mime_guessing() {
        let playback = described(&[
            (
                "https://a.invalid/ts_avc.m3u8?sign=one",
                Some(LiveContainer::Ts),
                Some(Codec::Hevc),
            ),
            ("https://b.invalid/unknown.m3u8?codec=avc", None, None),
            (
                "https://c.invalid/fragmented?sign=two",
                Some(LiveContainer::Fmp4),
                Some(Codec::Hevc),
            ),
            (
                "https://d.invalid/fragmented?sign=three%2Ffour",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Hls).unwrap().urls,
            [
                "https://d.invalid/fragmented?sign=three%2Ffour",
                "https://c.invalid/fragmented?sign=two",
                "https://b.invalid/unknown.m3u8?codec=avc",
                "https://a.invalid/ts_avc.m3u8?sign=one",
            ]
        );
        assert_eq!(playback.quality(), 400);
        assert!(playback.source(Transport::Flv).is_err());
    }

    #[test]
    fn bounded_candidates_cover_other_hosts_before_repeated_lines() {
        let playback = described(&[
            (
                "https://a.invalid/one",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://a.invalid/two",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://a.invalid/three",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://b.invalid/ts",
                Some(LiveContainer::Ts),
                Some(Codec::Avc),
            ),
            (
                "https://c.invalid/ts",
                Some(LiveContainer::Ts),
                Some(Codec::Hevc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Hls).unwrap().urls,
            [
                "https://a.invalid/one",
                "https://a.invalid/two",
                "https://b.invalid/ts",
                "https://c.invalid/ts",
            ]
        );
    }

    #[test]
    fn flv_prefers_declared_avc_and_still_refuses_cleartext() {
        let playback = described(&[
            (
                "https://a.invalid/live_avc.flv",
                Some(LiveContainer::Flv),
                Some(Codec::Hevc),
            ),
            (
                "https://b.invalid/live",
                Some(LiveContainer::Flv),
                Some(Codec::Avc),
            ),
            (
                "http://c.invalid/live",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Flv).unwrap().urls,
            ["https://b.invalid/live", "https://a.invalid/live_avc.flv",]
        );
        assert!(playback.source(Transport::Hls).is_err());
    }

    #[test]
    fn line_selection_deduplicates_hosts_and_retains_fallbacks() {
        let urls = [
            "https://a.invalid/a.m3u8",
            "https://a.invalid/b.m3u8",
            "https://b.invalid/c.m3u8",
        ];
        let source = playback(&urls).source(Transport::Hls).unwrap();
        assert_eq!(source.lines(), [0, 2]);
        assert!(source.clone().prefer_line(3).is_none());
        assert_eq!(
            source.prefer_line(2).unwrap().urls,
            [urls[2], urls[0], urls[1]]
        );
    }

    #[test]
    fn absent_metadata_preserves_legacy_candidate_order_and_limit() {
        let sources = [
            "https://a.invalid/one.m3u8",
            "https://a.invalid/two.m3u8",
            "https://a.invalid/three.m3u8",
            "https://a.invalid/four.m3u8",
            "https://b.invalid/five.m3u8",
        ];
        let unknown: Vec<_> = sources.iter().map(|url| (*url, None, None)).collect();
        assert_eq!(
            described(&unknown).source(Transport::Hls).unwrap().urls,
            playback(&sources).source(Transport::Hls).unwrap().urls
        );
        assert_eq!(
            described(&unknown)
                .source(Transport::Hls)
                .unwrap()
                .urls
                .len(),
            4
        );
    }

    #[test]
    fn explicit_live_links_do_not_capture_numeric_searches_or_video_links() {
        assert_eq!(room_input(" 234 "), NonZeroU64::new(234));
        assert_eq!(
            room_input("https://live.bilibili.com/blanc/234?from=app"),
            NonZeroU64::new(234)
        );
        for invalid in [
            "",
            "0",
            "-1",
            "18446744073709551616",
            "https://www.bilibili.com/video/234",
        ] {
            assert_eq!(room_input(invalid), None);
        }
        assert_eq!(direct("live:42").unwrap().get(), 42);
        assert_eq!(
            direct(" https://live.bilibili.com/blanc/42?from=share ")
                .unwrap()
                .get(),
            42
        );
        assert_eq!(direct("live.bilibili.com/42/").unwrap().get(), 42);
        assert_eq!(direct("http://live.bilibili.com/42").unwrap().get(), 42);
        for input in [
            "42",
            "0",
            "live:0",
            "live:+42",
            "live:BV1B7411m7LV",
            "https://www.bilibili.com/video/av42",
            "https://live.bilibili.com.invalid/42",
            "https://user@live.bilibili.com/42",
            "https://live.bilibili.com/42/43",
        ] {
            assert!(direct(input).is_none(), "{input}");
        }
    }

    #[test]
    fn hls_and_flv_are_not_interchangeable_and_signed_addresses_are_preserved() {
        let both = playback(&[
            "https://cdn.invalid/live.flv?sign=a%2Fb",
            "https://cdn.invalid/live.m3u8?sign=x%2By",
            "https://cdn.invalid/live.m3u8?sign=x%2By",
        ]);
        assert_eq!(both.transports(), [Transport::Hls, Transport::Flv]);
        assert_eq!(both.preferred(true), Some(Transport::Flv));
        assert_eq!(both.preferred(false), Some(Transport::Hls));
        assert_eq!(both.quality(), 10000);
        assert_eq!(both.qualities().len(), 2);
        let hls = both.source(Transport::Hls).unwrap();
        assert_eq!(hls.urls, ["https://cdn.invalid/live.m3u8?sign=x%2By"]);
        assert_eq!(hls.mime, "application/vnd.apple.mpegurl");
        assert_eq!(hls.referer, "https://live.bilibili.com/42");
        assert_eq!(
            both.source(Transport::Flv).unwrap().urls,
            ["https://cdn.invalid/live.flv?sign=a%2Fb"]
        );
        let flv = playback(&["https://cdn.invalid/live.flv"]);
        assert!(flv.source(Transport::Hls).is_err());
        assert_eq!(flv.preferred(false), None);
        assert_eq!(flv.preferred(true), Some(Transport::Flv));
        let unsupported = playback(&[
            "http://cdn.invalid/live.m3u8",
            "https://cdn.invalid/play?format=hls",
            "https://user:password@cdn.invalid/live.m3u8",
        ]);
        assert!(unsupported.transports().is_empty());
        assert!(unsupported.source(Transport::Hls).is_err());
        assert!(unsupported.source(Transport::Flv).is_err());
    }

    #[test]
    fn known_avc_hls_precedes_unknown_sources_without_guessing_other_codecs() {
        let playback = playback(&[
            "https://cdn.invalid/first.m3u8?codec=hevc",
            "https://cdn.invalid/second.m3u8",
            "https://cdn.invalid/third_avc.m3u8?sign=keep",
            "https://cdn.invalid/fourth.m3u8?codec=avc1.640028",
        ]);
        let urls = playback.source(Transport::Hls).unwrap().urls;
        assert_eq!(urls[0], "https://cdn.invalid/third_avc.m3u8?sign=keep");
        assert_eq!(urls[1], "https://cdn.invalid/fourth.m3u8?codec=avc1.640028");
        assert_eq!(urls[2], "https://cdn.invalid/first.m3u8?codec=hevc");
        assert_eq!(urls[3], "https://cdn.invalid/second.m3u8");
    }

    struct MockLive {
        uid: Option<NonZeroU64>,
        likes: std::sync::Mutex<Vec<(NonZeroU64, Option<NonZeroU64>, u32)>>,
        worn: std::sync::Mutex<Vec<Option<NonZeroU64>>>,
        medals: std::sync::Mutex<Vec<MedalPage>>,
        trace_steps: std::sync::Arc<std::sync::atomic::AtomicU32>,
    }

    impl MockLive {
        fn new(uid: Option<u64>) -> Self {
            Self {
                uid: uid.and_then(NonZeroU64::new),
                likes: Default::default(),
                worn: Default::default(),
                medals: Default::default(),
                trace_steps: Default::default(),
            }
        }
    }

    struct MockTrace {
        steps: std::sync::Arc<std::sync::atomic::AtomicU32>,
    }

    impl TraceSession for MockTrace {
        fn prepare(
            self: Box<Self>,
        ) -> Result<app_core::live_interaction::PendingTrace, RequestError> {
            let steps = self.steps.clone();
            Ok(Box::new(move || {
                steps.fetch_add(1, Ordering::AcqRel);
                Ok((self, Duration::from_secs(60)))
            }))
        }
    }

    impl LiveInteraction for MockLive {
        fn uid(&self) -> Option<NonZeroU64> {
            self.uid
        }
        fn emotes(
            &self,
            _: NonZeroU64,
        ) -> Result<Vec<app_core::live_interaction::LiveEmote>, RequestError> {
            Ok(Vec::new())
        }
        fn send(
            &self,
            _: NonZeroU64,
            _: app_core::live_interaction::OutgoingDanmaku<'_>,
        ) -> Result<(), RequestError> {
            Ok(())
        }
        fn shields(&self, _: NonZeroU64) -> Result<Shields, RequestError> {
            Ok(Shields {
                keywords: Vec::new(),
                users: Vec::new(),
            })
        }
        fn edit_shield(
            &self,
            _: NonZeroU64,
            _: &ShieldEdit,
        ) -> Result<Option<ShieldUser>, RequestError> {
            Ok(None)
        }
        fn report(
            &self,
            _: NonZeroU64,
            _: &app_core::live_events::LiveDanmaku,
            _: ReportReason,
        ) -> Result<(), RequestError> {
            Ok(())
        }
        fn medals(
            &self,
            _: NonZeroU64,
            _: Option<NonZeroU64>,
            page: u32,
        ) -> Result<MedalPage, RequestError> {
            let pages = self.medals.lock().unwrap();
            let index = page.saturating_sub(1) as usize;
            if let Some(p) = pages.get(index) {
                Ok(MedalPage {
                    items: p
                        .items
                        .iter()
                        .map(|m| FanMedal {
                            id: m.id,
                            anchor: m.anchor,
                            anchor_name: m.anchor_name.clone(),
                            name: m.name.clone(),
                            level: m.level,
                            wearing: m.wearing,
                        })
                        .collect(),
                    has_more: p.has_more,
                })
            } else {
                Ok(MedalPage {
                    items: Vec::new(),
                    has_more: false,
                })
            }
        }
        fn wear(&self, _: NonZeroU64, medal: Option<NonZeroU64>) -> Result<(), RequestError> {
            self.worn.lock().unwrap().push(medal);
            Ok(())
        }
        fn medal_display(&self, _: NonZeroU64) -> Result<MedalDisplay, RequestError> {
            Ok(MedalDisplay {
                hide_profile: Some(false),
                only_wearing: Some(true),
            })
        }
        fn set_medal_display(
            &self,
            _: NonZeroU64,
            _: MedalDisplayOption,
            _: bool,
        ) -> Result<(), RequestError> {
            Ok(())
        }
        fn ranking(
            &self,
            _: NonZeroU64,
            _: NonZeroU64,
            _: app_core::live_interaction::RankPeriod,
        ) -> Result<Vec<app_core::live_interaction::RankEntry>, RequestError> {
            Ok(Vec::new())
        }
        fn prepare_like(
            &self,
            room: NonZeroU64,
            anchor: Option<NonZeroU64>,
            count: u32,
        ) -> Result<app_core::live_interaction::LiveLike, RequestError> {
            self.likes.lock().unwrap().push((room, anchor, count));
            Ok(Box::new(|| Ok(())))
        }
        fn begin_trace(
            &self,
            _: NonZeroU64,
            _: NonZeroU64,
            _: StreamArea,
        ) -> Result<Box<dyn TraceSession>, RequestError> {
            Ok(Box::new(MockTrace {
                steps: self.trace_steps.clone(),
            }))
        }
    }

    #[test]
    fn like_batcher_coalesces_taps_and_queues_during_inflight_send() {
        let mut batcher = LikeBatcher::default();
        assert_eq!(batcher.total(), 0);
        assert!(batcher.tap());
        assert!(batcher.tap());
        assert!(batcher.tap());
        assert_eq!(batcher.pending(), 3);
        assert_eq!(batcher.total(), 3);

        assert_eq!(batcher.take_ready(), Some(3));
        assert!(batcher.is_sending());
        assert!(!batcher.tap());
        assert!(!batcher.tap());
        assert_eq!(batcher.pending(), 5);
        assert_eq!(batcher.total(), 5);

        let outcome = batcher.finish(true);
        assert_eq!(
            outcome,
            LikeOutcome {
                confirmed: Some(3),
                restart_debounce: true,
            }
        );
        assert_eq!(batcher.pending(), 2);
        assert_eq!(batcher.total(), 5);

        assert_eq!(batcher.take_ready(), Some(2));
        let failed = batcher.finish(false);
        assert_eq!(
            failed,
            LikeOutcome {
                confirmed: None,
                restart_debounce: false,
            }
        );
        assert_eq!(batcher.total(), 3);
        batcher.reset();
        assert_eq!(batcher.total(), 0);
    }

    #[test]
    fn like_with_enforces_actor_and_sends_batched_count() {
        let mock = MockLive::new(Some(7));
        let room = NonZeroU64::new(100).unwrap();
        let anchor = NonZeroU64::new(200);
        assert!(like_with(&mock, room, anchor, NonZeroU64::new(8).unwrap(), 5).is_err());
        like_with(&mock, room, anchor, NonZeroU64::new(7).unwrap(), 5).unwrap();
        assert_eq!(*mock.likes.lock().unwrap(), vec![(room, anchor, 5)]);
    }

    #[test]
    fn medal_list_state_and_auto_wear_handle_pagination_and_takeoff() {
        let mock = MockLive::new(Some(9));
        let room = NonZeroU64::new(100).unwrap();
        let anchor = NonZeroU64::new(500).unwrap();
        let actor = NonZeroU64::new(9).unwrap();
        *mock.medals.lock().unwrap() = vec![
            MedalPage {
                items: vec![FanMedal {
                    id: NonZeroU64::new(1).unwrap(),
                    anchor: NonZeroU64::new(400),
                    anchor_name: "甲".into(),
                    name: "星".into(),
                    level: 5,
                    wearing: true,
                }],
                has_more: true,
            },
            MedalPage {
                items: vec![FanMedal {
                    id: NonZeroU64::new(2).unwrap(),
                    anchor: Some(anchor),
                    anchor_name: "乙".into(),
                    name: "月".into(),
                    level: 12,
                    wearing: false,
                }],
                has_more: false,
            },
        ];
        let worn = auto_wear_medal_with(&mock, room, anchor, actor)
            .unwrap()
            .unwrap();
        assert_eq!(worn.id.get(), 2);
        assert!(worn.wearing);
        assert_eq!(*mock.worn.lock().unwrap(), vec![NonZeroU64::new(2)]);

        let mut state = MedalListState::default();
        state.apply_page(
            1,
            MedalPageResult {
                items: vec![MedalItem {
                    id: NonZeroU64::new(1).unwrap(),
                    anchor: NonZeroU64::new(400),
                    anchor_name: "甲".into(),
                    name: "星".into(),
                    level: 5,
                    wearing: true,
                }],
                has_more: true,
            },
        );
        assert_eq!(state.next_page, Some(2));
        state.set_wearing(Some(worn.id), Some(worn.clone()));
        assert_eq!(state.wearing().map(|m| m.id), Some(worn.id));
        state.set_wearing(None, None);
        assert!(state.wearing().is_none());
        state.apply_display(MedalDisplayOption::HideProfile, true);
        state.apply_display(MedalDisplayOption::OnlyWearing, false);
        assert_eq!(
            state.display,
            Some(MedalDisplayState {
                hide_profile: Some(true),
                only_wearing: Some(false),
            })
        );
    }

    #[test]
    fn watch_trace_respects_incognito_pause_and_privacy_revocation() {
        let _guard = crate::lock_transient_state_for_test();
        let target = TraceTarget {
            room: NonZeroU64::new(42).unwrap(),
            anchor: NonZeroU64::new(88).unwrap(),
            parent_area: NonZeroU64::new(1).unwrap(),
            area_id: NonZeroU64::new(2).unwrap(),
        };
        assert_eq!(should_trace(true, true, true, true, Some(target)), None);
        assert_eq!(should_trace(false, false, true, true, Some(target)), None);
        assert_eq!(should_trace(false, true, false, true, Some(target)), None);
        assert_eq!(should_trace(false, true, true, false, Some(target)), None);
        assert_eq!(
            should_trace(false, true, true, true, Some(target)),
            Some(target)
        );

        crate::history::set_remember(false);
        assert!(crate::history::recording(true).is_none());

        crate::history::set_remember(true);
        assert!(crate::history::recording(false).is_none());
        let recording = crate::history::recording(true).unwrap();

        let guest = MockLive::new(None);
        assert!(
            begin_trace_with(&guest, target, recording)
                .unwrap()
                .is_none()
        );

        let signed = MockLive::new(Some(11));
        let trace = begin_trace_with(&signed, target, recording)
            .unwrap()
            .unwrap();
        let (trace, interval) = trace.step_with(NonZeroU64::new(11)).unwrap().unwrap();
        assert_eq!(interval, Duration::from_secs(60));
        assert_eq!(signed.trace_steps.load(Ordering::Acquire), 1);

        crate::history::set_remember(false);
        assert!(trace.step_with(NonZeroU64::new(11)).unwrap().is_none());
        assert_eq!(signed.trace_steps.load(Ordering::Acquire), 1);

        crate::history::set_remember(true);
        let fresh = crate::history::recording(true).unwrap();
        let trace2 = begin_trace_with(&signed, target, fresh).unwrap().unwrap();
        assert!(trace2.step_with(NonZeroU64::new(99)).unwrap().is_none());
        assert_eq!(signed.trace_steps.load(Ordering::Acquire), 1);
        crate::reset_transient_state_for_test();
    }
}
