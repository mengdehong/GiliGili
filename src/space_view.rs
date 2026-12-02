mod render;

use std::num::NonZeroU64;

use giligili::bilibili::{
    Api, RequestError,
    accounts::{AccountStore, Purpose},
    favorites::SubscriptionId,
    links::{LinkTarget, SpaceLink, SpaceSection, VideoId},
    space::{
        SpaceClient,
        content::{CollectionId, ContentKind, ContentPage, Cursor, Medal, Profile, SpaceTab},
    },
};
use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
};

use crate::{
    account_view::AccountChanges,
    data_dir,
    favorites_view::{DetailOrigin, Location},
    relations_view::{RelationsEvent, RelationsView},
    space_account_view::{SpaceAccountEvent, SpaceAccountView},
    ui::{Load, Palette},
};

pub(crate) fn member_client(api: Api) -> Result<SpaceClient, RequestError> {
    let error = |message| RequestError::Retryable(format!("无法读取主账号。{message}"));
    let store = AccountStore::open(data_dir().map_err(error)?.join(AccountStore::FILENAME))
        .map_err(|reason| error(reason.to_string()))?;
    SpaceClient::new(api, &store)
}

pub enum SpaceEvent {
    SignIn,
    Profile(NonZeroU64),
    Content(LinkTarget),
    Favorites(Location),
}

struct Content {
    tab: SpaceTab,
    kind: ContentKind,
    collection: Option<(CollectionId, String)>,
    keyword: String,
    cursors: Vec<Option<Cursor>>,
    data: Load<ContentPage>,
}

impl Content {
    fn new(tab: SpaceTab, kind: ContentKind) -> Self {
        Self {
            tab,
            kind,
            collection: None,
            keyword: String::new(),
            cursors: vec![None],
            data: Load::Loading,
        }
    }
}

enum Panel {
    Home,
    Content(Content),
    Medals(Load<Vec<Medal>>),
    Account,
}

pub struct SpaceView {
    link: SpaceLink,
    viewer: Option<NonZeroU64>,
    profile: Load<Profile>,
    panel: Panel,
    relations: Option<(Entity<RelationsView>, Subscription)>,
    account: Option<(Entity<SpaceAccountView>, Subscription)>,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    copied: Option<&'static str>,
    profile_notice: Option<RequestError>,
    later_notice: Option<String>,
    later_request: Option<Task<()>>,
    unavailable_tab: bool,
    profile_request: Option<Task<()>>,
    panel_request: Option<Task<()>>,
    palette: Palette,
    width: f32,
    _input_events: Subscription,
}

impl EventEmitter<SpaceEvent> for SpaceView {}

impl SpaceView {
    pub fn new(link: SpaceLink, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let input_events = cx.subscribe_in(&input, window, |view, _, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.search(cx);
            }
        });
        Self {
            link,
            viewer: None,
            profile: Load::Loading,
            panel: Panel::Home,
            relations: None,
            account: None,
            input,
            scroll: ScrollHandle::new(),
            copied: None,
            profile_notice: None,
            later_notice: None,
            later_request: None,
            unavailable_tab: false,
            profile_request: None,
            panel_request: None,
            palette: Palette::LIGHT,
            width: 0.,
            _input_events: input_events,
        }
    }

    pub fn link(&self) -> SpaceLink {
        self.link
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let client = member_client(cx.global::<Api>().clone());
        let viewer = client.as_ref().ok().and_then(SpaceClient::uid);
        if viewer != self.viewer || (client.is_err() && matches!(self.profile, Load::Ready(_))) {
            self.viewer = viewer;
            self.panel = Panel::Home;
            self.relations = None;
            self.account = None;
            self.panel_request = None;
            self.profile_request = None;
            self.profile = Load::Loading;
            self.profile_notice = None;
            self.later_notice = None;
            self.later_request = None;
            self.scroll.set_offset(Default::default());
        }
        if let Some((relations, _)) = &self.relations {
            relations.update(cx, |view, cx| view.activate(cx));
        }
        if self.profile_request.is_none() && !matches!(self.profile, Load::Ready(_)) {
            self.fetch_profile(client, window, cx);
        }
    }

    fn add_watch_later(&mut self, video: VideoId, cx: &mut Context<Self>) {
        if self.later_request.is_some() {
            return;
        }
        let client = match member_client(cx.global::<Api>().clone()) {
            Ok(client) if client.uid().is_some() => client,
            Ok(_) => {
                cx.emit(SpaceEvent::SignIn);
                return;
            }
            Err(error) => {
                self.later_notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let revision = AccountChanges::revision(cx, Purpose::Main);
        self.later_notice = None;
        self.later_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.add_watch_later(&video) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.later_request = None;
                if revision == AccountChanges::revision(cx, Purpose::Main) {
                    view.later_notice = Some(match result {
                        Ok(()) => "已加入稍后再看".into(),
                        Err(error) => format!("无法加入稍后再看。{error}"),
                    });
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn set_layout(&mut self, width: f32, palette: Palette, cx: &mut Context<Self>) {
        let changed = self.width != width || self.palette != palette;
        self.width = width;
        if self.palette != palette {
            self.palette = palette;
            if let Some((view, _)) = &self.relations {
                view.update(cx, |view, cx| view.set_palette(palette, cx));
            }
            if let Some((view, _)) = &self.account {
                view.update(cx, |view, cx| view.set_palette(palette, cx));
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn fetch_profile(
        &mut self,
        client: Result<SpaceClient, RequestError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let uid = self.link.uid;
        self.profile_request = Some(cx.spawn_in(window, async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move { client?.profile(uid) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.profile_request = None;
                match response {
                    Ok(profile) => {
                        view.profile_notice = None;
                        view.install_profile(profile, window, cx);
                    }
                    Err(error) if matches!(view.profile, Load::Ready(_)) => {
                        view.profile_notice = Some(error)
                    }
                    Err(error) => view.profile = Load::Failed(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn install_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let initial = !matches!(self.profile, Load::Ready(_));
        let (relations, _) = self.relations.get_or_insert_with(|| {
            let view = cx.new(|cx| {
                let mut view = RelationsView::new(self.link.uid, self.viewer, window, cx);
                view.set_palette(self.palette, cx);
                view.activate(cx);
                view
            });
            let events = cx.subscribe(&view, |_, _, event: &RelationsEvent, cx| {
                let RelationsEvent::OpenSpace(uid) = *event;
                cx.emit(SpaceEvent::Profile(uid));
            });
            (view, events)
        });
        relations.update(cx, |view, cx| {
            view.set_counts(profile.following, profile.followers, cx);
            view.set_name(&profile.name, cx);
        });
        self.profile = Load::Ready(profile);
        if initial {
            self.apply_link(window, cx);
        }
    }

    fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(profile) = &self.profile else {
            return;
        };
        let preferred = match self.link.section {
            SpaceSection::Home => None,
            SpaceSection::Dynamics => Some((SpaceTab::Dynamics, ContentKind::Dynamics)),
            SpaceSection::Videos => Some((SpaceTab::Uploads, ContentKind::Videos)),
            SpaceSection::Collections => Some((SpaceTab::Uploads, ContentKind::Collections)),
            SpaceSection::Articles => Some((SpaceTab::Uploads, ContentKind::Articles)),
            SpaceSection::Favorites => Some((SpaceTab::Favorites, ContentKind::Favorites)),
            SpaceSection::Bangumi => Some((SpaceTab::Bangumi, ContentKind::Bangumi)),
            SpaceSection::Courses => Some((SpaceTab::Courses, ContentKind::Courses)),
        };
        if let Some((tab, kind)) = preferred
            && profile
                .tabs
                .iter()
                .any(|entry| entry.kind == tab && entry.sections.contains(&kind))
        {
            self.open_kind(tab, kind, window, cx);
            return;
        }
        let default = profile
            .default_tab
            .filter(|default| profile.tabs.iter().any(|tab| tab.kind == *default))
            .or_else(|| profile.tabs.first().map(|tab| tab.kind));
        if let Some(tab) = default {
            self.open_tab(tab, window, cx);
        }
        self.unavailable_tab = preferred.is_some();
    }

    fn open_tab(&mut self, kind: SpaceTab, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(profile) = &self.profile else {
            return;
        };
        let first = profile
            .tabs
            .iter()
            .find(|tab| tab.kind == kind)
            .and_then(|tab| tab.sections.first())
            .copied();
        self.unavailable_tab = false;
        if kind != SpaceTab::Home
            && let Some(first) = first
        {
            self.open_kind(kind, first, window, cx);
        } else {
            self.panel_request = None;
            self.panel = Panel::Home;
            cx.notify();
        }
    }

    fn open_kind(
        &mut self,
        tab: SpaceTab,
        kind: ContentKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unavailable_tab = false;
        self.panel = Panel::Content(Content::new(tab, kind));
        if let Some(label) = search_label(kind) {
            self.input.update(cx, |input, cx| {
                input.set_placeholder(label, window, cx);
                input.set_value("", window, cx);
            });
        }
        self.load_content(cx);
    }

    fn open_collection(
        &mut self,
        tab: SpaceTab,
        kind: ContentKind,
        collection: CollectionId,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        let location = match collection {
            CollectionId::Favorite(id) => Some((SubscriptionId::Folder(id), DetailOrigin::Folder)),
            CollectionId::Season(id) => Some((SubscriptionId::Season(id), DetailOrigin::Member(self.link.uid))),
            CollectionId::SubscribedSeason(id) => Some((SubscriptionId::Season(id), DetailOrigin::Subscription)),
            _ => None,
        };
        if let Some((id, origin)) = location {
            cx.emit(SpaceEvent::Favorites(Location::Detail { id, title: title.to_owned(), origin }));
            return;
        }
        let mut content = Content::new(tab, kind);
        content.collection = Some((collection, title.to_owned()));
        self.panel = Panel::Content(content);
        self.load_content(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        if content.collection.is_some() || search_label(content.kind).is_none() {
            return;
        }
        self.input
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut content.keyword);
        content.cursors.truncate(1);
        self.load_content(cx);
    }

    fn paginate(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        if forward {
            let Load::Ready(page) = &content.data else {
                return;
            };
            let Some(next) = &page.next else { return };
            content.cursors.push(Some(next.clone()));
        } else if content.cursors.len() > 1 {
            content.cursors.pop();
        } else {
            return;
        }
        self.scroll.set_offset(Default::default());
        self.load_content(cx);
    }

    fn load_content(&mut self, cx: &mut Context<Self>) {
        let Panel::Content(content) = &mut self.panel else {
            return;
        };
        let uid = self.link.uid;
        let viewer = self.viewer;
        let api = cx.global::<Api>().clone();
        let (kind, collection, keyword, cursor) = (
            content.kind,
            content.collection.as_ref().map(|(id, _)| id.clone()),
            content.keyword.clone(),
            content.cursors.last().cloned().flatten(),
        );
        content.data = Load::Loading;
        self.panel_request = Some(cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move {
                    let client = current_client(api, viewer)?;
                    match collection {
                        Some(id) => client.collection(uid, id, cursor.as_ref()),
                        None => client.content(uid, kind, &keyword, cursor.as_ref()),
                    }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.panel_request = None;
                if let Panel::Content(content) = &mut view.panel {
                    content.data = response.into();
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn open_medals(&mut self, cx: &mut Context<Self>) {
        let uid = self.link.uid;
        let viewer = self.viewer;
        let api = cx.global::<Api>().clone();
        self.panel = Panel::Medals(Load::Loading);
        self.panel_request = Some(cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn(async move { current_client(api, viewer)?.medals(uid) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.panel_request = None;
                view.panel = Panel::Medals(response.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(uid) = self.viewer.filter(|uid| *uid == self.link.uid) else {
            return;
        };
        self.account.get_or_insert_with(|| {
            let view = cx.new(|cx| {
                let mut view = SpaceAccountView::new(uid, window, cx);
                view.set_palette(self.palette, cx);
                view
            });
            let events = cx.subscribe_in(
                &view,
                window,
                |view, _, _: &SpaceAccountEvent, window, cx| {
                    let client = current_client(cx.global::<Api>().clone(), view.viewer);
                    view.fetch_profile(client, window, cx);
                },
            );
            (view, events)
        });
        self.panel_request = None;
        self.panel = Panel::Account;
        cx.notify();
    }
}

fn current_client(api: Api, viewer: Option<NonZeroU64>) -> Result<SpaceClient, RequestError> {
    let client = member_client(api)?;
    if client.uid() != viewer {
        return Err(RequestError::Unavailable(
            "主账号已切换，请重新打开用户空间。".into(),
        ));
    }
    Ok(client)
}

fn search_label(kind: ContentKind) -> Option<&'static str> {
    match kind {
        ContentKind::Videos => Some("搜索此用户的投稿"),
        ContentKind::Dynamics => Some("搜索此用户的动态"),
        _ => None,
    }
}
