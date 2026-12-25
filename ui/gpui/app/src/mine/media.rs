use std::{cell::RefCell, rc::Rc};
use app_core::{
    accounts::Purpose,
    favorites::SubscriptionId,
    links::SpaceLink,
    space::relations::{FollowOrder, RelationList},
};
use ui_core::{
    accounts::{AccountChanges, VideoIdentity},
    network::{ReadExecutor, Priority},
};
use ui_nsh_widgets::mine::{self as widgets, Entry, Preview, Shortcut};
use ui_library::{
    relations_view::{host, OwnRelationsTab},
    favorites_view::{Location, DetailOrigin},
};
use std::num::NonZeroU64;
use gpui_kit::Task;

use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, Subscription, Window,
    assets::IconName,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px,
};
use ui_library::library_view::{LibraryList, LibraryView};
use super::AccountPage;
use crate::{
    MainView, PageContent, PageState, downloads,
    navigation::{Library, MineTab, Page, Subpage},
    offline_view::OfflinePreview,
    space_view::SpaceSubpage,
    ui::{self, Palette},
};

#[derive(Default)]
struct Shelves {
    revision: Option<u64>,
    preview: Preview,
    reads: Vec<Task<()>>,
}
enum Action {
    Shortcut(Shortcut),
    Entry(u64, Entry),
    Login,
}
pub(crate) struct MediaPage {
    account: RefCell<Option<AccountPage>>,
    pub(super) history: Entity<LibraryView>,
    pub(super) later: Entity<LibraryView>,
    offline: Rc<OfflinePreview>,
    shelves: Rc<RefCell<Shelves>>,
    actions: async_channel::Sender<Action>,
    _events: [Subscription; 3],
}

impl PageContent {
    pub(crate) fn mine_account(&self) -> Option<&RefCell<Option<AccountPage>>> {
        match self {
            Self::MineAccount(account) => Some(account),
            Self::Media(media) => Some(&media.account),
            _ => None,
        }
    }
}

impl MediaPage {
    #[cfg(feature = "playback-test")]
    pub(crate) fn cached_scroll(&self) -> gpui_kit::ScrollHandle {
        self.offline.scroll.clone()
    }

    #[cfg(feature = "playback-test")]
    pub(crate) fn preview(&self, list: LibraryList) -> &Entity<LibraryView> {
        match list {
            LibraryList::History => &self.history,
            LibraryList::WatchLater => &self.later,
        }
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let history = cx.new(|cx| LibraryView::preview(LibraryList::History, window, cx));
        let later = cx.new(|cx| LibraryView::preview(LibraryList::WatchLater, window, cx));
        let offline = Rc::new(OfflinePreview::default());
        let preview = offline.clone();
        let events = [
            MainView::subscribe_library(&history, true, window, cx),
            MainView::subscribe_library(&later, false, window, cx),
            cx.observe(&downloads::global(cx), move |view, _, cx| {
                preview.invalidate();
                if view.history.current().mine_tab() == Some(MineTab::Media) {
                    cx.notify();
                }
            }),
        ];
        Self {
            account: RefCell::default(),
            history,
            later,
            offline,
            shelves: Default::default(),
            actions: host::events(window, cx, MainView::media_action),
            _events: events,
        }
    }

    fn load_shelves(&self, refresh: bool, cx: &mut Context<MainView>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let mut shelves = self.shelves.borrow_mut();
        if shelves.revision != Some(revision) {
            *shelves = Shelves { revision: Some(revision), ..Default::default() };
        } else if !refresh {
            return;
        }
        shelves.reads.clear();
        for folders in [true, false] {
            let app = crate::application(cx);
            let weak = Rc::downgrade(&self.shelves);
            shelves.reads.push(cx.spawn(async move |owner, cx| {
                let result = cx
                    .background_executor()
                    .spawn_read(Priority::Background, async move {
                        let identity = VideoIdentity::required(&app)?;
                        let uid = identity.mid();
                        let mut data = Preview::default();
                        if folders {
                            data.folders = app
                                .favorites()
                                .owned_favorite_folders(uid, identity.account().cookie)?
                                .into_iter()
                                .take(Preview::LIMIT)
                                .map(|f| (f.id, f.title, f.media_count))
                                .collect();
                        } else {
                            let client = app.space_client()?;
                            if client.uid() != Some(uid) {
                                return Err(app_core::RequestError::PermissionDenied);
                            }
                            data.following = client
                                .relation_list(
                                    &RelationList::Following { uid, order: FollowOrder::Recent },
                                    NonZeroU64::MIN,
                                )?
                                .users
                                .into_iter()
                                .take(Preview::LIMIT)
                                .map(|u| (u.uid, u.name, u.avatar))
                                .collect();
                        }
                        Ok(data)
                    })
                    .await;
                let _ = owner.update(cx, |_, cx| {
                    if revision != AccountChanges::revision(cx, Purpose::Main) {
                        return;
                    }
                    if let (Some(shelves), Ok(data)) = (weak.upgrade(), result) {
                        let mut shelves = shelves.borrow_mut();
                        if folders {
                            shelves.preview.folders = data.folders;
                        } else {
                            shelves.preview.following = data.following;
                        }
                        cx.notify();
                    }
                });
            }));
        }
    }

    pub(super) fn activate(&self, entering: bool, cx: &mut Context<MainView>) {
        self.load_shelves(entering, cx);
        if entering {
            downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
        }
        for list in [&self.history, &self.later] {
            list.update(cx, |view, cx| view.activate_preview(entering, cx));
        }
    }

    pub(super) fn refresh(&self, cx: &mut Context<MainView>) {
        self.load_shelves(true, cx);
        downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
        for list in [&self.history, &self.later] {
            list.update(cx, |view, cx| {
                if view.can_refresh() {
                    view.refresh(cx);
                }
            });
        }
    }
}

impl MainView {
    fn media_action(&mut self, event: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.current_page() else {
            return;
        };
        let PageContent::Media(media) = &page.content else {
            return;
        };
        match event {
            Action::Entry(revision, _) if AccountChanges::revision(cx, Purpose::Main) != revision => (),
            Action::Login => crate::account_view::open_guest_login(Purpose::Main, window, cx),
            Action::Shortcut(Shortcut::Blacklist) => {
                self.open_page(Page::Mine(MineTab::Blacklist), window, cx)
            }
            Action::Shortcut(Shortcut::Favorites) | Action::Entry(_, Entry::AllFolders) => {
                self.open_page(Page::Mine(MineTab::Library(Library::Favorites)), window, cx)
            }
            Action::Shortcut(Shortcut::Following) | Action::Entry(_, Entry::AllFollowing) => {
                self.open_mine_connections(OwnRelationsTab::Following, window, cx)
            }
            Action::Entry(_, Entry::Folder(id)) => {
                let title = media
                    .shelves
                    .borrow()
                    .preview
                    .folders
                    .iter()
                    .find(|f| f.0 == id)
                    .map(|f| f.1.clone());
                if let Some(title) = title {
                    self.open_favorites(
                        Location::Detail {
                            id: SubscriptionId::Folder(id),
                            title,
                            origin: DetailOrigin::Folder,
                        },
                        window,
                        cx,
                    );
                }
            }
            Action::Entry(_, Entry::Creator(uid)) => self.open_space(SpaceLink::home(uid), window, cx),
            _ => (),
        }
    }

    pub(super) fn media_detail(
        &self,
        title: &'static str,
        body: impl IntoElement,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .pt_2()
                    .child(
                        Button::new("back-to-media")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label("返回媒体库")
                            .on_click(cx.listener(|view, _, window, cx| {
                                if view.history.route_at_offset(-1).and_then(|route| route.list_page())
                                    == Some(Page::Mine(MineTab::Media))
                                {
                                    view.travel(-1, window, cx);
                                } else {
                                    view.open_page(Page::Mine(MineTab::Media), window, cx);
                                }
                            })),
                    )
                    .child(div().w_px().h_4().bg(palette.panel_border()))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title)),
            )
            .child(body)
            .into_any_element()
    }

    pub(super) fn media_page(
        &self,
        media: &MediaPage,
        page: &PageState,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let profile = self.mine_profile();
        let scale = self.settings.scale();
        let inset = ui::page::PAGE_INSET * scale;
        let account = media.account.borrow();
        let guest = matches!(account.as_ref().map(|account| &account.view), Some(Ok(None)));
        let mut body_width = (width - 2. * inset).max(1.);
        if guest {
            body_width = body_width.min(1120. * scale);
        }
        if let Some(profile) = &profile {
            profile.update(cx, |view, cx| view.set_layout(width, palette, &self.settings, cx));
            if let Some(Subpage::Space(SpaceSubpage::Content { kind, .. })) = self.history.subpage() {
                return self.media_detail(kind.label(), profile.clone(), palette, cx);
            }
        }
        let saved = self.account_view.read(cx).snapshot();

        let mut body = div()
            .flex()
            .flex_col()
            .min_w_0()
            .w_full()
            .gap_4()
            .when(guest, |body| body.max_w(px(body_width)).mx_auto().gap_6());
        let (header, activity) = if let Some(profile) = profile {
            profile.update(cx, |view, cx| view.media_sections(window, cx))
        } else if guest {
            let first_login = saved.is_ok_and(|accounts| accounts.accounts.is_empty());
            (
                div().w_full().child(host::panel(
                    "media-login",
                    palette,
                    (first_login, body_width / scale < 480.),
                    &media.actions,
                    vec![],
                    |&(first, compact), ctx, _, tx| {
                        widgets::login(ctx, first, compact, move || tx.send(Action::Login))
                    },
                )),
                None,
            )
        } else if account.is_some() {
            (ui::notice(palette, "无法读取主账号", None), None)
        } else {
            (ui::notice(palette, "正在读取主账号…", None), None)
        };
        body = body.child(header);
        if !guest {
            body = body.child(host::panel(
                "mine-shortcuts",
                palette,
                (),
                &media.actions,
                vec![],
                |_, ctx, _, tx| widgets::shortcuts(ctx, move |a| tx.send(Action::Shortcut(a))),
            ));
        }

        for list in [Some(&media.history), (!guest).then_some(&media.later)]
            .into_iter()
            .flatten()
        {
            list.update(cx, |view, cx| view.set_layout(body_width, palette, cx));
            body = body.child(list.clone());
        }
        let shelves = media.shelves.borrow();
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let strips = (!guest
            && shelves.revision == Some(revision)
            && (!shelves.preview.folders.is_empty() || !shelves.preview.following.is_empty()))
        .then(|| {
            host::panel(
                "mine-shelves",
                palette,
                (revision, shelves.preview.clone()),
                &media.actions,
                vec![],
                |(revision, preview), ctx, _, tx| {
                    use nsh_core::prelude::*;
                    let revision = *revision;
                    preview.render(ctx, move |entry, base, label| {
                        base.test_id(&entry.id())
                            .role(AccessibilityRole::Button)
                            .label(label)
                            .hover(|style| style.bg(ui_nsh_widgets::tokens::HOVER))
                            .on_press(move || tx.send(Action::Entry(revision, entry)))
                    })
                },
            )
        });
        ui::scroll_area(
            &page.scroll,
            div()
                .id("media-library")
                .restrict_scroll_to_axis()
                .px(px(inset))
                .py_4()
                .child(
                    body.children(activity)
                        .child(self.offline_preview(&media.offline, body_width, palette, cx))
                        .children(strips),
                ),
        )
        .into_any_element()
    }
}
