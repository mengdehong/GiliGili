use ui_core::network::{Priority, ReadExecutor};
use std::num::NonZeroU64;

use app_core::{
    RequestError,
    space::relations::{RelationEdit, RelationshipChange},
};
use gpui_kit::{Context, Task, Window, component::WindowExt};

use ui_core::snapshot::Load;

use std::num::NonZeroU32;

use app_core::{
    Application,
    live_browse::{LiveRoomCard, LiveRoomPage},
    streams::LiveRoomInfo,
};
use ui_nsh_widgets::live;
use http::HeaderValue;

use ui_core::accounts::VideoIdentity;
use ui_core::feed::{BrowseIdentity, Reader};
use ui_core::playback::PlaybackSurface;

use ui_kit::ui;

use super::LiveView;

pub(super) struct Anchor {
    pub(super) uid: NonZeroU64,
    pub(super) profile: Option<Profile>,
    pub(super) following: Load<Following>,
    pub(super) follow_request: Option<Task<()>>,
    profile_request: Option<Task<()>>,
}

#[derive(Clone)]
pub(super) struct Profile {
    pub(super) name: String,
    pub(super) avatar: Option<String>,
    pub(super) description: String,
}

#[derive(Clone, Copy)]
pub(super) enum Following {
    Guest,
    Unavailable,
    Signed { account: NonZeroU64, follows: bool },
}

impl Anchor {
    pub(super) fn new(uid: NonZeroU64, profile: Option<Profile>) -> Self {
        Self {
            uid,
            profile,
            profile_request: None,
            following: Load::Loading,
            follow_request: None,
        }
    }
}

impl LiveView {
    pub(super) fn sync_anchor(&mut self, cx: &mut Context<Self>) {
        let Some(uid) = self.info.as_ref().and_then(|info| info.anchor) else {
            self.anchor = None;
            return;
        };
        let changed = self.anchor.as_ref().is_none_or(|anchor| anchor.uid != uid);
        if changed {
            self.anchor = Some(Anchor::new(uid, None));
        }
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        let initial_sync = matches!(anchor.following, Load::Loading) && anchor.follow_request.is_none();
        if (initial_sync || anchor.profile.is_none()) && anchor.profile_request.is_none() {
            let api = ui_core::services::application(cx);
            anchor.profile_request = Some(cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn_read(Priority::Background, async move { api.space_client()?.profile(uid) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(anchor) = &mut view.anchor
                        && anchor.uid == uid
                    {
                        anchor.profile_request = None;
                        if let Ok(profile) = result {
                            if let super::State::Active(active) = &view.state {
                                active.media_track.update_artist(profile.name.as_str().into());
                            }
                            anchor.profile = Some(Profile {
                                name: profile.name,
                                avatar: profile.avatar,
                                description: profile.description,
                            });
                        }
                        cx.notify();
                    }
                });
            }));
        }
        if initial_sync {
            self.refresh_anchor_follow(cx);
        }
    }

    pub(super) fn refresh_anchor_follow(&mut self, cx: &mut Context<Self>) {
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        let uid = anchor.uid;
        let api = ui_core::services::application(cx);
        anchor.following = Load::Loading;
        anchor.follow_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    let client = api.space_client()?;
                    let Some(account) = client.uid() else {
                        return Ok(Following::Guest);
                    };
                    if account == uid {
                        return Ok(Following::Unavailable);
                    }
                    let relationship = client.relationship(account, uid)?;
                    Ok(if relationship.blocked() {
                        Following::Unavailable
                    } else {
                        Following::Signed { account, follows: relationship.follows() }
                    })
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(anchor) = &mut view.anchor {
                    anchor.follow_request = None;
                    anchor.following = result.into();
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn toggle_anchor_follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        let Load::Ready(Following::Signed { account, follows }) = anchor.following else {
            return;
        };
        if anchor.follow_request.is_some() {
            return;
        }
        let uid = anchor.uid;
        let api = ui_core::services::application(cx);
        let revision =
            ui_core::accounts::AccountChanges::revision(cx, app_core::accounts::Purpose::Main);
        let change = if follows {
            RelationshipChange::Unfollow
        } else {
            RelationshipChange::Follow
        };
        anchor.follow_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = api.space_client()?;
                    if client.uid() != Some(account) {
                        return Err(RequestError::Unavailable("主账号已切换，请重试。".into()));
                    }
                    client.edit_relations(account, RelationEdit::Relationship(uid, change))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if let Some(anchor) = &mut view.anchor {
                    anchor.follow_request = None;
                    match result {
                        Ok(()) => {
                            ui_core::card_follow::CardFollows::apply_user_change(
                                revision, uid, change, cx,
                            );
                            anchor.following =
                                Load::Ready(Following::Signed { account, follows: !follows })
                        }
                        Err(error) => window.push_notification(error.to_string(), cx),
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}

const MAX_COLUMNS: usize = 4;
const WIDE_ROW: f32 = 700.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Nearby,
    Following,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Area { parent: NonZeroU64, child: NonZeroU64 },
    Hot,
    Following,
}

impl Source {
    fn new(tab: Tab, info: &LiveRoomInfo) -> Self {
        match tab {
            Tab::Nearby => info
                .area
                .map_or(Self::Hot, |area| Self::Area { parent: area.parent_id, child: area.id }),
            Tab::Following => Self::Following,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Area { .. } => "同分区热门",
            Self::Hot => "热门直播",
            Self::Following => "关注在播",
        }
    }

    fn empty_label(self) -> &'static str {
        match self {
            Self::Area { .. } => "当前分区暂无其他直播",
            Self::Hot => "暂无其他热门直播",
            Self::Following => "关注的主播暂无其他直播",
        }
    }

    fn query(self, api: &Application, identity: BrowseIdentity) -> Result<Query, RequestError> {
        match self {
            Self::Area { parent, child } => {
                let to_id = |id: NonZeroU64| {
                    NonZeroU32::try_from(id)
                        .map_err(|_| RequestError::InvalidResponse("直播分区编号超出范围。".into()))
                };
                Ok(Query::Area {
                    parent: to_id(parent)?,
                    child: to_id(child)?,
                    cookie: identity.cookie(api)?,
                })
            }
            Self::Hot => Ok(Query::Hot(identity.reader(api)?)),
            Self::Following => {
                Ok(Query::Following(VideoIdentity::required(api)?.account().cookie.clone()))
            }
        }
    }
}

#[derive(Clone)]
enum Query {
    Area {
        parent: NonZeroU32,
        child: NonZeroU32,
        cookie: Option<HeaderValue>,
    },
    Hot(Reader),
    Following(HeaderValue),
}

impl Query {
    fn page(&self, api: &Application, page: NonZeroU32) -> Result<LiveRoomPage, RequestError> {
        let directory = api.live_directory();
        match self {
            Self::Area { parent, child, cookie } => {
                directory.live_area_rooms(*parent, Some(*child), page, cookie.as_ref())
            }
            Self::Hot(reader) => {
                directory.live_hot(page, reader.session.as_ref(), reader.buvid.as_ref())
            }
            Self::Following(cookie) => directory.live_following(page, cookie),
        }
    }
}

#[derive(Default)]
pub(super) struct RelatedRooms {
    tab: Tab,
    request: Option<RelatedRequest>,
}

struct RelatedRequest {
    room: NonZeroU64,
    source: Source,
    state: RelatedState,
}

enum RelatedState {
    Loading { _task: gpui_kit::Task<()> },
    Ready(Vec<LiveRoomCard>),
    Failed(RequestError),
}

impl LiveView {
    pub(super) fn refresh_nearby_rooms(&mut self, retain: bool, cx: &mut Context<Self>) {
        if self.related.tab == Tab::Nearby
            && !(retain
                && matches!(
                    &self.related.request,
                    Some(RelatedRequest { state: RelatedState::Ready(_), .. })
                ))
        {
            self.related.request = None;
            self.load_related_rooms(false, cx);
        }
    }

    pub(super) fn refresh_followed_rooms(&mut self, cx: &mut Context<Self>) {
        if self.related.tab == Tab::Following {
            self.load_related_rooms(true, cx);
        }
    }

    pub(super) fn load_related_rooms(&mut self, retry: bool, cx: &mut Context<Self>) {
        if self.surface != PlaybackSurface::Page {
            return;
        }
        let Some(info) = &self.info else {
            return;
        };
        let room = self.canonical_room();
        let source = Source::new(self.related.tab, info);
        if !retry
            && self
                .related
                .request
                .as_ref()
                .is_some_and(|request| request.room == room && request.source == source)
        {
            return;
        }

        let api = ui_core::services::application(cx);
        let identity = BrowseIdentity::recommendations(cx);
        self.related.request = Some(RelatedRequest {
            room,
            source,
            state: RelatedState::Loading {
                _task: cx.spawn(async move |view, cx| {
                    let executor = cx.background_executor();
                    let query = executor
                        .spawn_read(Priority::Background, {
                            let api = api.clone();
                            async move { source.query(&api, identity) }
                        })
                        .await;
                    let result = match query {
                        Ok(query) => {
                            let mut cards = Vec::with_capacity(MAX_COLUMNS);
                            let mut page = NonZeroU32::MIN;
                            loop {
                                let response = executor
                                    .spawn_read(Priority::Background, {
                                        let api = api.clone();
                                        let query = query.clone();
                                        async move { query.page(&api, page) }
                                    })
                                    .await;
                                let response = match response {
                                    Ok(response) => response,
                                    Err(error) => {
                                        break if cards.is_empty() || error.needs_sign_in() {
                                            Err(error)
                                        } else {
                                            log_failure(room, source, &error);
                                            Ok(cards)
                                        };
                                    }
                                };
                                append_cards(&mut cards, response.rooms, room);
                                let Some(next) = page
                                    .checked_add(1)
                                    .filter(|_| response.has_next && cards.len() < MAX_COLUMNS)
                                else {
                                    break Ok(cards);
                                };
                                page = next;
                            }
                        }
                        Err(error) => Err(error),
                    };
                    let _ = view.update(cx, |view, cx| {
                        let Some(request) = view
                            .related
                            .request
                            .as_mut()
                            .filter(|request| request.room == room && request.source == source)
                        else {
                            return;
                        };
                        request.state = match result {
                            Ok(cards) => RelatedState::Ready(cards),
                            Err(error) => {
                                if !error.needs_sign_in() {
                                    log_failure(room, source, &error);
                                }
                                RelatedState::Failed(error)
                            }
                        };
                        cx.notify();
                    });
                }),
            },
        });
        cx.notify();
    }

    pub(super) fn select_related(&mut self, following: bool, cx: &mut Context<Self>) {
        let tab = if following { Tab::Following } else { Tab::Nearby };
        let retry = self.related.tab == tab;
        self.related.tab = tab;
        self.load_related_rooms(retry, cx);
    }
    pub(super) fn related_model(&self, width: f32) -> Option<live::Related> {
        let request = self.related.request.as_ref()?;
        let mut model = live::Related {
            window_actions: true,
            nearby: Source::new(Tab::Nearby, self.info.as_ref()?).label().into(),
            following: self.related.tab == Tab::Following,
            ..Default::default()
        };
        model.status = match &request.state {
            RelatedState::Loading { .. } => Some("正在加载直播…".into()),
            RelatedState::Failed(e) if e.needs_sign_in() => Some("登录主账号后可查看关注在播".into()),
            RelatedState::Failed(e) => {
                model.retry = e.can_retry();
                Some(format!("直播推荐加载失败 · {e}"))
            }
            RelatedState::Ready(cards) if cards.is_empty() => Some(request.source.empty_label().into()),
            RelatedState::Ready(cards) => {
                let columns = if width >= WIDE_ROW {
                    MAX_COLUMNS
                } else if width < 430. {
                    2
                } else {
                    3
                };
                model.cards = cards
                    .iter()
                    .take(columns)
                    .map(|c| live::RoomCard {
                        id: c.room,
                        title: c.title.clone(),
                        streamer: c.streamer.clone().unwrap_or_else(|| "主播未署名".into()),
                        online: c.online.map(ui::abbreviated_count),
                        cover: c.first_frame.clone().or_else(|| c.cover.clone()),
                    })
                    .collect();
                None
            }
        };
        Some(model)
    }
}

fn append_cards(cards: &mut Vec<LiveRoomCard>, page: Vec<LiveRoomCard>, room: NonZeroU64) {
    for card in page {
        if cards.len() == MAX_COLUMNS {
            break;
        }
        if card.live && card.room != room && cards.iter().all(|current| current.room != card.room) {
            cards.push(card);
        }
    }
}

fn log_failure(room: NonZeroU64, source: Source, error: &RequestError) {
    let reason = error.diagnostic();
    eprintln!("直播间 {room} 加载「{}」失败：{reason}", source.label());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_switch_excludes_current_offline_and_duplicate_rooms_across_pages() {
        let room = |id, live| LiveRoomCard {
            room: NonZeroU64::new(id).unwrap(),
            title: id.to_string(),
            streamer_id: None,
            streamer: None,
            area: None,
            cover: None,
            first_frame: None,
            live,
            online: None,
        };
        let mut cards = Vec::new();
        let current = NonZeroU64::MIN;
        append_cards(&mut cards, vec![room(1, true), room(2, false), room(3, true)], current);
        append_cards(&mut cards, (3..=7).map(|id| room(id, true)).collect(), current);
        assert_eq!(cards.iter().map(|card| card.room.get()).collect::<Vec<_>>(), vec![3, 4, 5, 6]);
    }
}
