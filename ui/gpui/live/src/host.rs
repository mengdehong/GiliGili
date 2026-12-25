use std::sync::{Arc, Mutex};
use app_core::{
    accounts::Purpose,
    links::{LinkTarget, SpaceLink},
    messages::{ShareCard, ShareSource},
};
use gpui_kit::{App, AppContext, ClipboardItem, Context, Entity, Focusable, Window, component::WindowExt};
use nsh_core::{JsonValue, element::EngineContext, prelude as ns};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_core::{
    actions::{OpenContentLink, OpenSpace, OpenInWindow, WindowMode, ShareMessage},
    playback::PlaybackTitlePlacement,
    snapshot::Load,
};
use ui_kit::ui::{
    self, Palette,
    nsh_host::{DesktopTheme, provide_desktop_theme},
};
use ui_nsh_widgets::{
    composer::Draft,
    live::{self, Action},
    tokens::ControlStyle,
};
use super::{LiveView, rooms::Following};

type Sender = async_channel::Sender<Action>;
type Style = ns::Memo<ControlStyle>;
struct Scene(Box<dyn Fn(Style) -> ns::View + Send + Sync>);

#[ns::component]
fn RoomSurface() -> impl ns::IntoElement {
    let style = provide_desktop_theme();
    ns::engine_context::<Scene>().map_or_else(ns::view, |scene| (scene.0)(style))
}

struct Mount<T> {
    app: Entity<AppView>,
    theme: DesktopTheme,
    state: Arc<Mutex<T>>,
}

impl<T: Clone + PartialEq + Send + Sync + 'static> Mount<T> {
    fn show(
        slot: &mut Option<Self>,
        model: T,
        palette: Palette,
        fit: bool,
        window: &mut Window,
        cx: &mut Context<LiveView>,
        render: fn(Style, ns::Signal<T>, ns::Stored<Sender>) -> ns::View,
    ) -> Entity<AppView> {
        let scale = ui::scale(window);
        if let Some(current) = slot
            && current.theme.sync(&current.app, palette, scale, cx).is_ok()
        {
            let mut previous = current.state.lock().unwrap_or_else(|e| e.into_inner());
            if *previous == model {
                return current.app.clone();
            }
            *previous = model.clone();
            drop(previous);
            if current
                .app
                .read(cx)
                .send_host_event_now("room", JsonValue::Null)
                .is_ok()
            {
                return current.app.clone();
            }
        }
        let theme = DesktopTheme::new(palette, scale);
        let state = Arc::new(Mutex::new(model));
        let data = state.clone();
        let (tx, rx) = async_channel::bounded(64);
        let scene = Scene(Box::new(move |style| {
            let data = data.clone();
            let read = move || data.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let model = ns::signal(read());
            ns::on_host_event("room", move |_| model.set(read()));
            render(style, model, ns::stored(tx.clone()))
        }));
        let app = cx.new(|cx| {
            let app = theme.view(
                AppOptions {
                    context: EngineContext::default().with(scene),
                    cache: CacheOptions::off(),
                    transparent: true,
                    ..Default::default()
                },
                window,
                cx,
            );
            let app = if fit {
                app.fit_content_height(window)
            } else {
                app.hosted(window)
            };
            let app = app.overflow_visible();
            app.load(nsh_platform_gpui::App::Rust(Root::of::<RoomSurface>()));
            app
        });
        let id = app.entity_id();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(action) = rx.recv().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        if view.host.contains(id) {
                            if view.host.player_input().is_some_and(|e| e.entity_id() == id)
                                && let Action::Send(ref text) = action
                            {
                                view.send_player_chat(text.clone(), window, cx);
                            } else {
                                view.live_action(action, window, cx)
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        *slot = Some(Self { app: app.clone(), theme, state });
        app
    }
}

fn dispatch(tx: ns::Stored<Sender>) -> impl Fn(Action) + Copy {
    move |action| {
        let _ = tx.with(|tx| tx.try_send(action));
    }
}

#[derive(Default)]
pub(super) struct Host {
    header: Option<Mount<live::Header>>,
    related: Option<Mount<live::Related>>,
    chat: Option<Mount<live::Chat>>,
    editor: Option<Mount<live::Composer>>,
    status: Option<Mount<live::PlaybackStatus>>,
}

impl Host {
    fn contains(&self, id: gpui_kit::EntityId) -> bool {
        [
            self.header.as_ref().map(|m| &m.app),
            self.related.as_ref().map(|m| &m.app),
            self.chat_app(),
            self.editor.as_ref().map(|m| &m.app),
            self.status.as_ref().map(|m| &m.app),
        ]
        .into_iter()
        .flatten()
        .any(|a| a.entity_id() == id)
    }
    pub(super) fn player_event(&self, name: &str, value: JsonValue, cx: &App) {
        if let Some(editor) = &self.editor {
            let _ = editor.app.read(cx).send_host_event_now(name, value);
        }
    }
    pub(super) fn player_input(&self) -> Option<&Entity<AppView>> {
        self.editor.as_ref().map(|m| &m.app)
    }
    pub(super) fn chat_app(&self) -> Option<&Entity<AppView>> {
        self.chat.as_ref().map(|m| &m.app)
    }
    pub(super) fn chat_event(&self, name: &str, value: JsonValue, cx: &App) {
        if let Some(app) = self.chat_app() {
            let _ = app.read(cx).send_host_event_now(name, value);
        }
    }
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(app) = self.chat_app() {
            window.focus(&app.focus_handle(cx), cx);
            self.chat_event("focus", JsonValue::Null, cx);
        }
    }
}

impl LiveView {
    pub(super) fn input_active(app: &Entity<AppView>, window: &mut Window, cx: &mut App) -> bool {
        use gpui_kit::EntityInputHandler;
        app.focus_handle(cx).is_focused(window)
            && app.update(cx, |field, cx| field.selected_text_range(false, window, cx).is_some())
    }

    pub(super) fn anchor_name(&self) -> Option<&str> {
        self.anchor
            .as_ref()?
            .profile
            .as_ref()
            .map(|p| p.name.trim())
            .filter(|s| !s.is_empty())
    }
    pub(super) fn room_share_card(&self) -> ShareCard {
        ShareCard {
            title: self.title(),
            description: String::new(),
            cover: self.info.as_ref().and_then(|info| info.cover.clone()),
            url: self.url(),
            source: ShareSource::Live,
        }
    }
    pub(super) fn close_room_details(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.details_open) {
            return false;
        }
        window.focus(&self.interaction_focus, cx);
        cx.notify();
        true
    }
    pub(super) fn room_info(&self) -> live::RoomInfo {
        live::RoomInfo {
            room: Some(self.canonical_room()),
            title: self.title(),
            description: self
                .anchor
                .as_ref()
                .and_then(|a| a.profile.as_ref())
                .map(|p| p.description.clone())
                .unwrap_or_default(),
            tags: self
                .info
                .as_ref()
                .and_then(|i| i.area_name.clone())
                .into_iter()
                .collect(),
            notice: None,
        }
    }
    pub(super) fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AppView> {
        let anchor = self.anchor.as_ref();
        let follow = match anchor.map(|a| &a.following) {
            Some(Load::Ready(Following::Signed { follows, .. })) => live::Follow::Available {
                following: *follows,
                busy: anchor.is_some_and(|a| a.follow_request.is_some()),
            },
            Some(Load::Ready(Following::Guest)) => {
                live::Follow::Available { following: false, busy: false }
            }
            Some(Load::Failed(_)) => live::Follow::Retry,
            _ => live::Follow::Hidden,
        };
        let model = live::Header {
            title: self.title(),
            show_title: self.title_placement == PlaybackTitlePlacement::Page,
            name: self.anchor_name().unwrap_or("主播主页").into(),
            space: anchor.map(|a| a.uid),
            avatar: anchor.and_then(|a| a.profile.as_ref()?.avatar.clone()),
            follow,
            area: self.info.as_ref().and_then(|i| i.area_name.clone()),
            popularity: self.info.as_ref().and_then(|i| i.popularity).map(ui::abbreviated_count),
            status: self.room_status().label().into(),
            info: self.room_info(),
            expanded: self.details_open,
            like: Some(self.like_label()),
            share: true,
            ..Default::default()
        };
        Mount::show(
            &mut self.host.header,
            model,
            self.palette,
            true,
            window,
            cx,
            |style, m, tx| {
                use ns::*;
                view()
                    .w_full()
                    .child(dynamic(move || live::anchor_bar(style, m.get(), dispatch(tx))))
            },
        )
    }
    pub(super) fn related_view(
        &mut self,
        width: f32,
        strip_height: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<AppView>> {
        let mut model = self.related_model(width)?;
        model.available_height = strip_height.map(|h| h.floor() as u32);
        Some(Mount::show(
            &mut self.host.related,
            model,
            self.palette,
            true,
            window,
            cx,
            |style, m, tx| {
                use ns::*;
                view()
                    .w_full()
                    .child(dynamic(move || live::related_strip(style, m.get(), dispatch(tx))))
            },
        ))
    }
    pub(super) fn editor_view(
        &mut self,
        model: live::Composer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AppView> {
        Mount::show(
            &mut self.host.editor,
            model,
            self.palette.player(),
            false,
            window,
            cx,
            |style, m, tx| {
                use ns::*;
                let draft = Draft::new();
                let send = dispatch(tx);
                on_host_event("focus", move |_| draft.input.focus());
                on_host_event("sent", move |v| {
                    if let Some(submitted) = v.as_str() {
                        draft.text.update(|s| {
                            if live::clear_sent(s, submitted) {
                                send(Action::PlayerSubmitted)
                            }
                        });
                    }
                });
                live::composer(style, computed(move || m.get()), draft, true, send)
            },
        )
    }
    pub(super) fn chat_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AppView> {
        let model = self.chat_model();
        Mount::show(&mut self.host.chat, model, self.palette, false, window, cx, |style, m, tx| {
            use ns::*;
            let draft = Draft::new();
            let shield = signal(String::new());
            on_host_event("focus", move |_| draft.input.focus());
            on_host_event("sent", move |v| {
                if draft.text.with_untracked(|s| Some(s.as_str()) == v.as_str()) {
                    draft.text.set(String::new())
                }
            });
            on_host_event("shield", move |v| {
                if shield.with_untracked(|s| Some(s.trim()) == v.as_str()) {
                    shield.set(String::new())
                }
            });
            view().size_full().focusable(true).child(live::chat_panel(
                style,
                computed(move || m.get()),
                draft,
                shield,
                true,
                dispatch(tx),
            ))
        })
    }
    pub(super) fn status_view(
        &mut self,
        status: live::PlaybackStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AppView> {
        Mount::show(
            &mut self.host.status,
            status,
            Palette::DARK,
            false,
            window,
            cx,
            |style, m, tx| {
                use ns::*;
                view()
                    .size_full()
                    .child(dynamic(move || live::playback_status(style, m.get(), true, dispatch(tx))))
            },
        )
    }
    fn live_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Follow => match self.anchor.as_ref().map(|a| &a.following) {
                Some(Load::Ready(Following::Guest)) => {
                    ui_account::open_guest_login(Purpose::Main, window, cx)
                }
                Some(Load::Failed(_)) => self.refresh_anchor_follow(cx),
                _ => self.toggle_anchor_follow(window, cx),
            },
            Action::Space(id) => window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(id))), cx),
            Action::Share => window.dispatch_action(Box::new(ShareMessage(self.room_share_card())), cx),
            Action::CopyLink => copy(self.url(), window, cx),
            Action::CopyRoom => copy(self.canonical_room().to_string(), window, cx),
            Action::CopyText => copy(format!("{}\n{}", self.title(), self.url()), window, cx),
            Action::Browser => cx.open_url(&self.url()),
            Action::Details => self.details_open = !self.details_open,
            Action::InputFocusChanged => {}
            Action::Refresh => {
                window.focus(&self.focus, cx);
                self.load(window, cx);
            }
            Action::Dismiss => {
                window.focus(&self.focus, cx);
                self.dismiss_notice(cx);
            }
            Action::Related(following) => self.select_related(following, cx),
            Action::FocusPlayerInput => {
                self.close_control_panel();
                self.show_controls(window, cx);
            }
            Action::PlayerSubmitted => {
                self.dismiss_player_chat(window, cx);
            }
            Action::CopyRelated(id, number) => copy(
                if number {
                    id.to_string()
                } else {
                    format!("https://live.bilibili.com/{id}")
                },
                window,
                cx,
            ),
            Action::Open(id) | Action::OpenWindow(id, _) => {
                if let Ok(url) = url::Url::parse(&format!("https://live.bilibili.com/{id}")) {
                    if matches!(action, Action::OpenWindow(_, _))
                        || window.modifiers() == gpui_kit::Modifiers::secondary_key(cx)
                    {
                        window.dispatch_action(
                            Box::new(OpenInWindow(
                                LinkTarget::Page(url),
                                if matches!(action, Action::OpenWindow(_, true)) {
                                    WindowMode::Player
                                } else {
                                    WindowMode::Browser
                                },
                            )),
                            cx,
                        )
                    } else {
                        window.dispatch_action(Box::new(OpenContentLink(url)), cx)
                    }
                }
            }
            action => self.chat_action(action, window, cx),
        }
        cx.notify();
    }
}

pub(super) fn copy(text: String, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    window.push_notification("已复制", cx);
}

#[derive(PartialEq)]
enum Overlay {
    Status(live::PlaybackStatus),
    Highlight(live::Highlight, f32),
}
impl ui::nsh_host::Widget for Overlay {
    fn render(&self) -> ns::View {
        use ns::Styled;
        match self {
            Self::Status(s) => {
                let scale = ui::nsh_host::desktop_scale();
                let style = ns::computed(move || {
                    ui::nsh_host::control_style_from_desktop(&Palette::DARK, scale)
                });
                live::playback_status(style, s.clone(), false, |_| {})
                    .flex_none()
                    .min_h(ns::px(110. * scale))
            }
            Self::Highlight(item, scale) => live::super_chat_card(item, *scale),
        }
    }
}
impl LiveView {
    fn passive_status(&self, status: live::PlaybackStatus) -> gpui_kit::Div {
        use gpui_kit::prelude::*;
        gpui_kit::div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_center()
            .child(ui::nsh_host::Surface {
                id: "live-status".into(),
                model: Overlay::Status(status),
                palette: Palette::DARK,
                slots: vec![],
            })
    }
    pub(super) fn waiting_notice(&self, label: &str) -> gpui_kit::Div {
        self.passive_status(live::PlaybackStatus::Loading(label.into()))
    }
    pub(super) fn playback_notice(&self) -> Option<gpui_kit::Div> {
        match &self.state {
            super::State::Offline => Some(self.passive_status(live::PlaybackStatus::Offline)),
            super::State::Failed(e) => {
                Some(self.passive_status(live::PlaybackStatus::Failed(e.to_string())))
            }
            _ => None,
        }
    }
    pub(super) fn super_chat_card(
        &self,
        chat: &app_core::live_events::SuperChat,
    ) -> impl gpui_kit::IntoElement + use<> {
        let item = super::chat::highlight(chat, std::time::SystemTime::now());
        ui::nsh_host::Surface {
            id: "live-highlight".into(),
            model: Overlay::Highlight(item, f32::from(self.prefs.live_display.super_chat_scale) / 100.),
            palette: self.palette,
            slots: vec![],
        }
    }
}
