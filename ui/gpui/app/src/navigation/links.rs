use ui_core::{
    actions::OpenSettings,
    content_links::{LinkPlayback, NativePageLink, PlaybackLink, SeasonOpen},
    navigation::SettingsSection,
    network::{Priority, ReadExecutor},
};
use std::{num::NonZeroU64, rc::Rc, time::Duration};

use app_core::{
    RequestError,
    dynamics::{DetailTarget, Topic},
    favorites::SubscriptionId,
    links::{CommentAnchor, LinkTarget, PageLink, SpaceLink, SpaceSection},
    pgc::SeasonLink,
    space::content::{CollectionId, ContentKind, SpaceTab},
};
use gpui_kit::{
    Context, Div, Window,
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};
use ui_kit::ui::{self, Palette};

use crate::{
    VideoOpen, MainView, application, browser, dynamics_view::Screen as DynamicsScreen, favorites_view,
    space_view::SpaceSubpage,
};

use super::{Destination, Library, Route, Subpage};

#[derive(Clone)]
pub(crate) enum LinkStatus {
    Loading(String),
    Error {
        message: String,
        action: LinkErrorAction,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum LinkErrorAction {
    None,
    SignIn,
    RetrySeason {
        source: SeasonLink,
        start: Option<Duration>,
        open: SeasonOpen,
    },
}

impl LinkStatus {
    pub(crate) fn loading(message: impl Into<String>) -> Self {
        Self::Loading(message.into())
    }

    pub(crate) fn error(message: impl Into<String>) -> Self {
        Self::Error { message: message.into(), action: LinkErrorAction::None }
    }

    pub(crate) fn from_season_error(
        name: &str,
        source: SeasonLink,
        start: Option<Duration>,
        open: SeasonOpen,
        error: &RequestError,
    ) -> Self {
        let action = match ui::request_notice_spec("", error).action {
            ui::RequestNoticeAction::SignIn => LinkErrorAction::SignIn,
            ui::RequestNoticeAction::Retry => LinkErrorAction::RetrySeason { source, start, open },
            ui::RequestNoticeAction::None => LinkErrorAction::None,
        };
        Self::Error { message: format!("无法打开{name}。{error}"), action }
    }

    pub(crate) fn is_error(&self) -> bool {
        matches!(self, Self::Error { .. })
    }

    pub(crate) fn dismiss_error(status: &mut Option<Self>) -> bool {
        if status.as_ref().is_some_and(Self::is_error) {
            *status = None;
            true
        } else {
            false
        }
    }
}

impl MainView {
    pub(crate) fn open_content_url(
        &mut self,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = LinkTarget::parse(address) {
            self.open_link_target(&target, window, cx);
        } else {
            self.cancel_pending_link(cx);
            browser::open(address, cx);
        }
    }

    pub(crate) fn open_link_target(
        &mut self,
        target: &LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_link_target_with_playback(target, LinkPlayback::default(), window, cx);
    }

    pub(crate) fn open_link_target_with_playback(
        &mut self,
        target: &LinkTarget,
        playback: LinkPlayback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_pending_link(cx);
        if let LinkTarget::Short(url) = target {
            self.open_short_link(url.clone(), playback, window, cx);
        } else if !self.open_resolved_link_target(target, playback, window, cx)
            && let LinkTarget::Page(url) = target
        {
            browser::open(url.as_str(), cx);
        }
    }

    fn open_short_link(
        &mut self,
        original: url::Url,
        playback: LinkPlayback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let api = application(cx);
        let short = original.clone();
        self.link_status = Some(LinkStatus::loading("正在解析短链接…"));
        self.link_request = Some(cx.spawn_in(window, async move |view, cx| {
            let target = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move { api.links().resolve_short_link(&short) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.link_request.take();
                view.link_status = None;
                if !target
                    .is_ok_and(|target| view.open_resolved_link_target(&target, playback, window, cx))
                {
                    browser::open(original.as_str(), cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn cancel_pending_link(&mut self, cx: &mut Context<Self>) {
        self.link_request.take();
        if self.link_status.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn dismiss_link_status(&mut self, cx: &mut Context<Self>) -> bool {
        if LinkStatus::dismiss_error(&mut self.link_status) {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn link_status_banner(&self, palette: Palette, cx: &Context<Self>) -> Option<Div> {
        let status = self.link_status.as_ref()?;
        let banner = match status {
            LinkStatus::Loading(message) => div()
                .flex()
                .items_center()
                .gap_2()
                .max_w(px(560.))
                .rounded_md()
                .bg(palette.field_fill())
                .border_1()
                .border_color(palette.panel_border())
                .shadow_sm()
                .px_3()
                .py_1()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(message.clone()),
            LinkStatus::Error { message, action } => {
                let (icon, tint) = if matches!(action, LinkErrorAction::SignIn) {
                    (IconName::CircleUser, palette.accent)
                } else {
                    (IconName::CircleAlert, palette.danger.ink)
                };
                let action_button = match *action {
                    LinkErrorAction::SignIn => Some(
                        Button::new("link-status-sign-in")
                            .ghost()
                            .small()
                            .label("账号与登录")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.dismiss_link_status(cx);
                                view.open_settings(
                                    OpenSettings::Section(SettingsSection::Accounts),
                                    window,
                                    cx,
                                );
                            })),
                    ),
                    LinkErrorAction::RetrySeason { source, start, open } => Some(
                        Button::new("link-status-retry")
                            .ghost()
                            .small()
                            .label("重试")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.load_season(source, start, open, window, cx);
                            })),
                    ),
                    LinkErrorAction::None => None,
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .max_w(px(560.))
                    .block_mouse_except_scroll()
                    .rounded_md()
                    .bg(palette.field_fill())
                    .border_1()
                    .border_color(palette.panel_border())
                    .shadow_sm()
                    .pl_3()
                    .pr_1()
                    .py_1()
                    .child(Icon::new(icon).size(px(14.)).text_color(rgb(tint)).flex_none())
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child(message.clone()),
                    )
                    .children(action_button)
                    .child(
                        ui::page::icon_button("link-status-dismiss", IconName::X, "关闭")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.dismiss_link_status(cx);
                            })),
                    )
            }
        };
        Some(
            div()
                .absolute()
                .top_3()
                .left_0()
                .right_0()
                .px_4()
                .flex()
                .justify_center()
                .child(banner),
        )
    }

    fn open_resolved_link_target(
        &mut self,
        target: &LinkTarget,
        playback: LinkPlayback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            LinkTarget::Video(link) => {
                let mut link = link.clone();
                link.start = playback.history_start.or(link.start);
                self.open_detail(
                    link,
                    VideoOpen {
                        play_now: playback.play_now || playback.history_start.is_some(),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
            LinkTarget::VideoComment(link, anchor) => {
                self.open_detail(
                    link.clone(),
                    VideoOpen {
                        anchor: Some(*anchor),
                        play_now: playback.play_now,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
            LinkTarget::Page(url) => {
                let Some(page) = NativePageLink::from_url(url) else {
                    return false;
                };
                match page {
                    NativePageLink::Playback(link) => {
                        self.open_playback_link(link, playback.history_start, window, cx)
                    }
                    NativePageLink::FavoriteFolder(id) => self.open_favorite_folder(id, window, cx),
                    NativePageLink::Page(link) => self.open_page_link(link, window, cx),
                    NativePageLink::Space(link) => self.open_space(link, window, cx),
                    NativePageLink::Article(source) => {
                        self.open_article(source, CommentAnchor::parse(url), window, cx)
                    }
                    NativePageLink::Album(id) => {
                        self.open_dynamics(DynamicsScreen::Post(DetailTarget::Album(id)), window, cx)
                    }
                    NativePageLink::Comments(source) => {
                        self.open_comments(source, url.clone(), window, cx)
                    }
                }
            }
            LinkTarget::Short(_) => return false,
        }
        true
    }

    fn open_page_link(&mut self, link: PageLink, window: &mut Window, cx: &mut Context<Self>) {
        match link {
            PageLink::Topic(id) => {
                self.open_dynamics(DynamicsScreen::Topic(Topic { id, name: String::new() }), window, cx)
            }
            PageLink::SpaceCollection { uid, id } => {
                self.open_space_collection(uid, id, None, window, cx)
            }
            PageLink::WatchLater => self.open_page(self.library_page(Library::WatchLater), window, cx),
            PageLink::History => self.open_page(self.library_page(Library::History), window, cx),
            PageLink::Search(keyword) => {
                self.navigate(Destination::Search, window, cx);
                if let Some(search) = self.current_search() {
                    search.update(cx, |search, cx| search.search_text(&keyword, window, cx));
                }
            }
        }
    }

    pub(crate) fn open_space_collection(
        &mut self,
        uid: NonZeroU64,
        id: CollectionId,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.global::<ui_core::incognito::Incognito>().is_enabled()
            || matches!(id, CollectionId::Article(_) | CollectionId::Favorite(_))
        {
            self.browse_collection(uid, id, title, window, cx);
            return;
        }
        self.cancel_pending_link(cx);
        let api = application(cx);
        let scope = ui_core::playback::ResumeScope::read(cx);
        let sync = ui_core::watch_sync::scope(cx).is_some();
        self.link_status = Some(LinkStatus::loading("正在读取合集进度…"));
        self.link_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    api.collection_playback(uid, id, sync, || true)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.link_request.take();
                view.link_status = None;
                if scope != ui_core::playback::ResumeScope::read(cx) {
                    cx.notify();
                    return;
                }
                if let Ok(Some((entries, target))) = result
                    && let Some(list) = media_core::playlist::Playlist::new(
                        entries,
                        target.index(),
                        media_core::playlist::Order::Forward,
                    )
                {
                    view.open_detail(
                        target.link(list.current()),
                        VideoOpen { playlist: Some(list), ..Default::default() },
                        window,
                        cx,
                    );
                } else {
                    view.browse_collection(uid, id, title, window, cx);
                }
            });
        }));
        cx.notify();
    }

    fn browse_collection(
        &mut self,
        uid: NonZeroU64,
        id: CollectionId,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use favorites_view::DetailOrigin;

        let (id, title, origin) = match id {
            CollectionId::Season(id) => {
                (SubscriptionId::Season(id), "视频合集", DetailOrigin::Member(uid))
            }
            CollectionId::SubscribedSeason(id) => {
                (SubscriptionId::Season(id), "视频合集", DetailOrigin::Subscription)
            }
            CollectionId::Favorite(id) => return self.open_favorite_folder(id, window, cx),
            CollectionId::Series(_) | CollectionId::Article(_) => {
                let (section, kind, title) = match id {
                    CollectionId::Series(_) => {
                        (SpaceSection::Collections, ContentKind::Collections, "视频系列")
                    }
                    _ => (SpaceSection::Articles, ContentKind::ArticleCollections, "专栏文集"),
                };
                self.open_space_at(
                    SpaceLink { uid, section },
                    Some(SpaceSubpage::Collection {
                        tab: SpaceTab::Uploads,
                        kind,
                        id,
                        title: name.unwrap_or_else(|| title.into()),
                    }),
                    window,
                    cx,
                );
                return;
            }
        };
        self.open_favorites(
            favorites_view::Location::Detail {
                id,
                title: name.unwrap_or_else(|| title.into()),
                origin,
            },
            window,
            cx,
        );
    }

    fn open_favorite_folder(&mut self, id: NonZeroU64, window: &mut Window, cx: &mut Context<Self>) {
        self.open_favorites(
            favorites_view::Location::Detail {
                id: SubscriptionId::Folder(id),
                title: "收藏夹".into(),
                origin: favorites_view::DetailOrigin::Folder,
            },
            window,
            cx,
        );
    }

    pub(crate) fn open_space(&mut self, link: SpaceLink, window: &mut Window, cx: &mut Context<Self>) {
        self.open_space_at(link, None, window, cx);
    }

    fn open_space_at(
        &mut self,
        link: SpaceLink,
        subpage: Option<SpaceSubpage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subpage = subpage.map(Subpage::Space);
        if matches!(self.history.current(), Route::Space { view, .. } if view.read(cx).link() == link) {
            if let Some(subpage) = subpage {
                self.open_subpage(subpage, window, cx);
                return;
            }
            if !matches!(self.history.subpage(), Some(Subpage::Space(SpaceSubpage::Collection { .. }))) {
                return;
            }
        }
        self.leave_current(window, cx);
        let (view, events) = Self::space_view(link, None, window, cx);
        self.history
            .push_at(Route::Space { view, _events: Rc::new(events) }, subpage);
        self.show_current(window, cx);
    }

    pub(crate) fn open_playback_link(
        &mut self,
        link: PlaybackLink,
        start: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (source, offset) = match link {
            PlaybackLink::Live(room) => {
                self.cancel_pending_link(cx);
                self.open_live(room, window, cx);
                return;
            }
            PlaybackLink::Season(source, offset) => (source, offset),
        };
        self.load_season(source, start.or(offset), SeasonOpen::Default, window, cx);
    }

    pub(crate) fn load_season(
        &mut self,
        source: SeasonLink,
        start: Option<Duration>,
        open: SeasonOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_pending_link(cx);
        let name = if source.is_course() { "课堂" } else { "作品" };
        let remember = !cx.global::<ui_core::incognito::Incognito>().is_enabled();
        let sync = ui_core::watch_sync::scope(cx).is_some();
        let scope = ui_core::playback::ResumeScope::read(cx);
        self.link_status = Some(LinkStatus::loading(format!("正在打开{name}…")));
        let api = crate::application(cx);
        self.link_request = Some(cx.spawn_in(window, async move |view, cx| {
            let season = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    let follow = match open {
                        SeasonOpen::Resume(resume) => Some(resume),
                        _ => None,
                    };
                    let season = api.viewing_season(
                        source,
                        remember,
                        sync,
                        follow,
                        start.is_none() && !matches!(open, SeasonOpen::Episodes),
                    )?;
                    if matches!(open, SeasonOpen::Advance) && !season.can_advance() {
                        return Err(app_core::RequestError::Unavailable(
                            "下一季暂无可连播正片。".into(),
                        ));
                    }
                    Ok::<_, app_core::RequestError>((season, start))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.link_request.take();
                if scope != ui_core::playback::ResumeScope::read(cx) {
                    view.link_status = None;
                    cx.notify();
                    return;
                }
                match season {
                    Ok((season, start)) => view.open_season(season, start, open, window, cx),
                    Err(error) => {
                        view.link_status =
                            Some(LinkStatus::from_season_error(name, source, start, open, &error));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_status_dismiss_only_clears_error_state() {
        let mut status = Some(LinkStatus::loading("正在打开作品…"));
        assert!(!LinkStatus::dismiss_error(&mut status));
        assert!(matches!(status, Some(LinkStatus::Loading(_))));

        status = Some(LinkStatus::error("无法打开作品。"));
        assert!(LinkStatus::dismiss_error(&mut status));
        assert!(status.is_none());
        assert!(!LinkStatus::dismiss_error(&mut status));
    }

    #[test]
    fn season_error_maps_sign_in_risk_control_retryable_and_unavailable() {
        let source = SeasonLink::Season(NonZeroU64::MIN);
        let open = SeasonOpen::Default;

        let sign_in = LinkStatus::from_season_error(
            "作品",
            source,
            None,
            open,
            &RequestError::SignIn("请重新登录。".into()),
        );
        assert!(matches!(
            sign_in,
            LinkStatus::Error { action: LinkErrorAction::SignIn, .. }
        ));

        let risk = LinkStatus::from_season_error("作品", source, None, open, &RequestError::RiskControl);
        assert!(matches!(
            risk,
            LinkStatus::Error {
                action: LinkErrorAction::RetrySeason { source: s, start: None, .. },
                ..
            } if s == source
        ));

        let retryable = LinkStatus::from_season_error(
            "课堂",
            source,
            Some(Duration::from_secs(12)),
            open,
            &RequestError::Retryable("服务暂时不可用".into()),
        );
        assert!(matches!(
            retryable,
            LinkStatus::Error {
                action: LinkErrorAction::RetrySeason { source: s, start: Some(d), .. },
                ..
            } if s == source && d == Duration::from_secs(12)
        ));

        let unavailable = LinkStatus::from_season_error(
            "作品",
            source,
            None,
            open,
            &RequestError::Unavailable("内容不存在".into()),
        );
        assert!(matches!(
            unavailable,
            LinkStatus::Error { action: LinkErrorAction::None, .. }
        ));
    }
}
