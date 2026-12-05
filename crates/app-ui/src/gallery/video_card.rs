use app_core::accounts::LoginTarget;
use std::{num::NonZeroU64, rc::Rc};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    favorites::Folder,
    links::{CommentAnchor, LinkTarget, VideoId, VideoLink},
    video::VideoTarget,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Stateful, Window,
    component::{
        Disableable, WindowExt,
        button::Button,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
};

use crate::{
    MainView,
    account_view::{AccountChanges, offer_login},
    detail::VideoIdentity,
    navigation::Route,
};

use super::{CoverActivation, VideoCover};

#[derive(Clone, PartialEq)]
pub(crate) struct VideoCreator {
    pub id: NonZeroU64,
    pub name: String,
}

impl VideoCreator {
    pub(crate) fn known(id: Option<NonZeroU64>, name: &str) -> Option<Self> {
        Some(Self {
            id: id?,
            name: name.to_owned(),
        })
    }
}

type PlayCard = dyn Fn(&ClickEvent, &mut Window, &mut App);

pub(crate) struct VideoCardMenu {
    link: VideoLink,
    anchor: Option<CommentAnchor>,
    play: Option<Rc<PlayCard>>,
    watch_later_item: Option<Box<dyn Fn() -> PopupMenuItem>>,
    creator: Option<VideoCreator>,
    cover: Option<VideoCover>,
}

impl VideoCardMenu {
    pub(crate) fn new(
        link: VideoLink,
        title: &str,
        image: Option<&str>,
        creator: Option<VideoCreator>,
    ) -> Self {
        let cover = VideoCover::new(&link.id, title, image);
        Self {
            link,
            anchor: None,
            play: None,
            watch_later_item: None,
            creator,
            cover,
        }
    }

    pub(crate) fn from_link(
        target: &LinkTarget,
        title: &str,
        image: Option<&str>,
        creator: Option<VideoCreator>,
    ) -> Option<Self> {
        let (link, anchor) = match target {
            LinkTarget::Video(link) => (link, None),
            LinkTarget::VideoComment(link, anchor) => (link, Some(*anchor)),
            _ => return None,
        };
        let mut video = Self::new(link.clone(), title, image, creator);
        video.anchor = anchor;
        Some(video)
    }

    pub(crate) fn on_play(
        mut self,
        play: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.play = Some(Rc::new(play));
        self
    }

    pub(crate) fn watch_later_item(mut self, item: impl Fn() -> PopupMenuItem + 'static) -> Self {
        self.watch_later_item = Some(Box::new(item));
        self
    }

    pub(crate) fn bind(card: Stateful<Div>, video: Option<Self>) -> AnyElement {
        if video.is_none() {
            return card.into_any_element();
        }
        Self::bind_with_menu(card, video, |menu, _, _| menu)
    }

    pub(crate) fn bind_with_menu(
        card: Stateful<Div>,
        video: Option<Self>,
        extra: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnyElement {
        let Some(video) = video else {
            return card.context_menu(extra).into_any_element();
        };
        let card = VideoCover::bind(card, video.cover.clone());
        card.context_menu(move |menu, window, cx| {
            let menu = if let Some(play) = &video.play {
                let play = play.clone();
                menu.item(
                    PopupMenuItem::new("播放").on_click(move |event, window, cx| {
                        play(event, window, cx);
                    }),
                )
            } else {
                menu.menu(
                    "播放",
                    Box::new(VideoCardAction::Play(video.link.clone(), video.anchor)),
                )
            };
            let link = video.link.to_url().to_string();
            let revision = AccountChanges::revision(cx, Purpose::Main);
            let menu = if let Some(item) = &video.watch_later_item {
                menu.item(item())
            } else {
                menu.menu(
                    "加入稍后再看",
                    Box::new(VideoCardAction::Write(
                        VideoCardWrite::WatchLater(video.link.id.clone()),
                        revision,
                    )),
                )
            };
            let menu = menu
                .menu(
                    "收藏",
                    Box::new(VideoCardAction::Write(
                        VideoCardWrite::Favorite(video.link.id.clone()),
                        revision,
                    )),
                )
                .item(
                    PopupMenuItem::new("复制链接").on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        window.push_notification("已复制视频链接", cx);
                    }),
                )
                .menu(
                    "本地屏蔽 UP 主",
                    Box::new(VideoCardAction::Block(
                        video.link.id.clone(),
                        video.creator.clone(),
                    )),
                );
            let menu = if let Some(cover) = &video.cover {
                menu.separator()
                    .menu("查看封面", Box::new(CoverActivation::Open(cover.clone())))
            } else {
                menu
            };
            extra(menu, window, cx)
        })
        .into_any_element()
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) enum VideoCardAction {
    Play(VideoLink, Option<CommentAnchor>),
    Write(VideoCardWrite, u64),
    Block(VideoId, Option<VideoCreator>),
}

#[derive(Clone, PartialEq)]
pub(crate) enum VideoCardWrite {
    WatchLater(VideoId),
    Favorite(VideoId),
    AddToFolder(VideoTarget, NonZeroU64),
}

enum WriteResult {
    WatchLater,
    Favorited(String),
    ChooseFolder(VideoTarget, Vec<Folder>),
}

impl VideoCardWrite {
    fn submit(
        self,
        api: &Application,
        identity: &VideoIdentity,
        preferred_folder: Option<NonZeroU64>,
    ) -> Result<WriteResult, RequestError> {
        let account = identity.account();
        match self {
            Self::WatchLater(id) => {
                let csrf = account.csrf.ok_or_else(|| {
                    RequestError::SignIn("当前登录缺少 CSRF 凭据，请重新登录。".into())
                })?;
                api.feed_actions().watch_later(account.cookie, csrf, &id)?;
                Ok(WriteResult::WatchLater)
            }
            Self::Favorite(id) => {
                let target = api
                    .catalog()
                    .detail_for_playback(&id, Some(account.cookie), true)?
                    .target()
                    .ok_or_else(|| RequestError::Unavailable("无法识别要收藏的视频。".into()))?;
                let folders = api.video_actions().video_folders(&target, &account)?;
                match preferred_folder {
                    Some(id) => {
                        let folder =
                            folders
                                .iter()
                                .find(|folder| folder.id == id)
                                .ok_or_else(|| {
                                    RequestError::Unavailable(
                                        "默认收藏夹已移除，请重新选择。".into(),
                                    )
                                })?;
                        Self::add_to_folder(api, &target, &account, folder)
                    }
                    None => Ok(WriteResult::ChooseFolder(target, folders)),
                }
            }
            Self::AddToFolder(target, id) => {
                let folders = api.video_actions().video_folders(&target, &account)?;
                let folder = folders
                    .iter()
                    .find(|folder| folder.id == id)
                    .ok_or_else(|| RequestError::Unavailable("该收藏夹已移除。".into()))?;
                Self::add_to_folder(api, &target, &account, folder)
            }
        }
    }

    fn add_to_folder(
        api: &Application,
        target: &VideoTarget,
        account: &app_core::video::VideoAccount<'_>,
        folder: &Folder,
    ) -> Result<WriteResult, RequestError> {
        if !folder.contains_video {
            if folder.is_full() {
                return Err(RequestError::Unavailable(format!(
                    "收藏夹「{}」已满。",
                    folder.title
                )));
            }
            api.video_actions()
                .set_video_folders(target, account, &[folder.id], &[])?;
        }
        Ok(WriteResult::Favorited(folder.title.clone()))
    }
}

impl MainView {
    pub(crate) fn run_video_card_action(
        &mut self,
        action: &VideoCardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            VideoCardAction::Play(link, anchor) => {
                self.open_detail(link.clone(), None, None, *anchor, true, window, cx);
            }
            VideoCardAction::Write(action, revision) => {
                if video_card_account_current(*revision, window, cx) {
                    self.run_video_card_write(action.clone(), window, cx);
                }
            }
            VideoCardAction::Block(id, creator) => {
                if let Some(creator) = creator {
                    self.block_video_creator(creator, window, cx);
                    return;
                }
                let id = id.clone();
                let api = crate::application(cx);
                cx.spawn_in(window, async move |view, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let detail = api.catalog().detail(&id)?;
                            VideoCreator::known(detail.owner_id, &detail.owner).ok_or_else(|| {
                                RequestError::Unavailable("无法识别该视频的 UP 主。".into())
                            })
                        })
                        .await;
                    let _ = view.update_in(cx, |view, window, cx| match result {
                        Ok(creator) => view.block_video_creator(&creator, window, cx),
                        Err(error) => window.push_notification(error.to_string(), cx),
                    });
                })
                .detach();
            }
        }
    }

    pub(crate) fn run_video_card_write(
        &mut self,
        action: VideoCardWrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let identity = match VideoIdentity::required(&crate::application(cx)) {
            Ok(identity) => identity,
            Err(error) if error.needs_sign_in() => {
                offer_login(
                    LoginTarget::for_account(Purpose::Main, None),
                    window,
                    cx,
                    move |view, window, cx| {
                        view.run_video_card_write(action, window, cx);
                    },
                );
                return;
            }
            Err(error) => {
                window.push_notification(error.to_string(), cx);
                return;
            }
        };
        let preferred_folder = self
            .settings
            .video
            .quick_favorite
            .then(|| {
                self.settings
                    .video
                    .default_folders
                    .get(&identity.mid())
                    .copied()
            })
            .flatten();
        let api = crate::application(cx);
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let target = LoginTarget::for_account(Purpose::Main, Some(identity.mid()));
        let retry = action.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { action.submit(&api, &identity, preferred_folder) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if !video_card_account_current(revision, window, cx) {
                    return;
                }
                match result {
                    Ok(WriteResult::WatchLater) => window.push_notification("已加入稍后再看", cx),
                    Ok(WriteResult::Favorited(folder)) => {
                        window.push_notification(format!("已收藏到 {folder}"), cx)
                    }
                    Ok(WriteResult::ChooseFolder(target, folders)) => {
                        view.choose_video_card_folder(target, folders, revision, window, cx);
                    }
                    Err(error) if error.needs_sign_in() => {
                        offer_login(target, window, cx, move |view, window, cx| {
                            view.run_video_card_write(retry, window, cx);
                        });
                    }
                    Err(error) => window.push_notification(error.to_string(), cx),
                }
            });
        })
        .detach();
    }

    fn choose_video_card_folder(
        &mut self,
        target: VideoTarget,
        folders: Vec<Folder>,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if folders.is_empty() {
            window.push_notification("当前账号没有收藏夹", cx);
            return;
        }
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            crate::ui::dialog(dialog, window, crate::ui::DialogSize::Large)
                .title("选择收藏夹")
                .child(
                    div()
                        .id("video-card-favorite-folders")
                        .flex()
                        .flex_col()
                        .gap_2()
                        .max_h(window.viewport_size().height / 2.)
                        .overflow_y_scroll()
                        .children(folders.iter().map(|folder| {
                            let id = folder.id;
                            let view = view.clone();
                            let target = target.clone();
                            let label = if folder.contains_video {
                                format!("{} · 已收藏", folder.title)
                            } else if folder.is_full() {
                                format!("{} · 已满", folder.title)
                            } else {
                                folder.title.clone()
                            };
                            Button::new(format!("video-card-favorite-{id}"))
                                .label(label)
                                .disabled(folder.contains_video || folder.is_full())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = view.update(cx, |view, cx| {
                                        if video_card_account_current(revision, window, cx) {
                                            view.run_video_card_write(
                                                VideoCardWrite::AddToFolder(target.clone(), id),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                })
                        })),
                )
        });
    }

    fn block_video_creator(
        &mut self,
        creator: &VideoCreator,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = cx
            .global::<crate::LocalHistory>()
            .store()
            .and_then(|store| {
                store
                    .block_author(creator.id, &creator.name)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => {
                self.refresh_local_blocks(cx);
                if let Some(search) = self.current_search() {
                    search.update(cx, |search, cx| search.refresh_local_blocks(cx));
                }
                match self.history.current() {
                    Route::Dynamics { view, .. } => view.update(cx, |dynamics, cx| {
                        dynamics.refresh_local_blocks(cx);
                        cx.notify();
                    }),
                    Route::Detail { view, .. } => view.update(cx, |detail, cx| {
                        detail.hide_blocked_related_creator(creator.id, cx);
                    }),
                    _ => {}
                }
                window.push_notification("已在本地屏蔽该 UP 主", cx);
            }
            Err(error) => window.push_notification(error, cx),
        }
    }
}

fn video_card_account_current(revision: u64, window: &mut Window, cx: &mut App) -> bool {
    if AccountChanges::revision(cx, Purpose::Main) == revision {
        return true;
    }
    window.push_notification("账号已切换，请重新操作", cx);
    false
}
