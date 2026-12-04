use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, CursorStyle, DisplayId, Div, Entity, FocusHandle,
    Global, KeyDownEvent, KeyUpEvent, MouseButton, Pixels, Point, ResizeEdge, ScrollEvent, Size,
    Subscription, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowDecorations,
    WindowHandle, WindowOptions, assets::IconName, div, point, prelude::*, px, rgb, rgba, size,
};
use media_core::playback::{PictureFit, Player};

use platform::desktop::set_topmost;

use crate::{
    shortcuts::{Shortcut, ShortcutBindings, dismiss_key},
    ui::{self, Palette},
};

use crate::playback::VideoFrame;

use super::{DetailView, Phase, Playback, input::PressedKeys, video_layout};

const MIN_SIZE: Size<Pixels> = size(px(250.), px(140.));
const MARGIN: Pixels = px(24.);

pub(crate) trait PipSource: Sized + 'static {
    fn pip_window(&self) -> &PlayerWindow<Self>;
    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self>;
    fn pip_focus(&self) -> &FocusHandle;
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>);
    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]>;
    fn pip_content(&self, available: [f32; 2], window: &mut Window, cx: &App) -> PipContent;
    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>);
    fn pip_fullscreen(&self, window: &Window) -> bool;
    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult;
    fn pip_keys(&mut self) -> &mut PressedKeys;
    fn pip_key_up(&mut self, event: &KeyUpEvent, _: &mut Context<Self>) -> bool {
        self.pip_keys().release(event)
    }
    fn pip_cancel_input(&mut self, _: &mut Context<Self>) {}
    fn pip_scroll(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;
}

pub(crate) enum PipKeyResult {
    Ignored,
    Handled,
    RestoreParent,
}

#[derive(Clone, Copy)]
pub(crate) enum PipAction {
    PlayPause,
    Refresh,
    ToggleDanmaku,
    Dismiss,
}

pub(crate) enum PipControls {
    Video {
        paused: bool,
    },
    Live {
        playback: Option<PipPlayback>,
        danmaku: bool,
    },
}

pub(crate) enum PipPlayback {
    Playing,
    Paused,
    Notice,
}

pub(crate) struct PipContent {
    pub(crate) stage: Div,
    pub(crate) controls: PipControls,
}

pub(crate) struct PlayerWindow<T: PipSource> {
    pip: Option<WindowHandle<MiniPlayer<T>>>,
    pinned: bool,
    notice: Option<String>,
}

impl<T: PipSource> Default for PlayerWindow<T> {
    fn default() -> Self {
        Self {
            pip: None,
            pinned: false,
            notice: None,
        }
    }
}

impl<T: PipSource> PlayerWindow<T> {
    pub(crate) fn in_pip(&self) -> bool {
        self.pip.is_some()
    }

    pub(crate) fn enter(&self, window: &Window, cx: &mut Context<T>) {
        if self.in_pip() || window.is_fullscreen() {
            return;
        }
        let source = cx.weak_entity();
        let parent = window.window_handle();
        cx.defer(move |cx| {
            let _ = parent.update(cx, |_, window, cx| {
                let Some(source) = source.upgrade() else {
                    return;
                };
                let view = source.read(cx);
                if view.pip_window().in_pip() || view.pip_fullscreen(window) {
                    return;
                }
                let opened = match view.pip_display_size(cx) {
                    Some([width, height]) => {
                        let height = (360. * height as f32 / width.max(1) as f32).clamp(140., 420.);
                        let initial = size(px(360.), px(height));
                        MiniPlayer::open(&source, window, initial, true, cx)
                            .map_err(|error| format!("无法打开画中画。{error}"))
                    }
                    None => Err("画面尚未就绪，无法进入画中画。".into()),
                };
                source.update(cx, |view, cx| {
                    let player_window = view.pip_window_mut();
                    player_window.notice = match opened {
                        Ok(handle) => {
                            player_window.pip = Some(handle);
                            if !wayland(cx) {
                                window.minimize_window();
                            }
                            None
                        }
                        Err(error) => Some(error),
                    };
                    cx.notify();
                });
            });
        });
    }

    pub(crate) fn placeholder(&self, cx: &Context<T>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .p_4()
            .child("正在画中画播放")
            .child(
                ui::button("leave-pip", "退出画中画", false).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.pip_window_mut().remove(cx);
                        window.focus(view.pip_focus(), cx);
                        cx.notify();
                    },
                )),
            )
    }

    pub(crate) fn notice(&self, palette: Palette) -> Option<Div> {
        self.notice.clone().map(|notice| {
            div()
                .px_4()
                .pb_2()
                .text_sm()
                .text_color(rgb(palette.accent))
                .child(notice)
        })
    }

    pub(crate) fn remove(&mut self, cx: &mut Context<T>) {
        if let Some(handle) = self.pip.take() {
            let _ = handle.update(cx, |view, window, cx| {
                view.remember(window, cx);
                window.remove_window();
            });
        }
    }
}

#[derive(Clone, Copy)]
struct Placement {
    display: DisplayId,
    rect: Bounds<Pixels>,
}

impl Global for Placement {}

#[derive(Clone, Copy)]
enum Gesture {
    Move,
    Resize,
}

struct Drag {
    gesture: Gesture,
    start: Point<Pixels>,
    rect: Bounds<Pixels>,
}

struct Overlay {
    rect: Bounds<Pixels>,
    input_region: Option<Bounds<Pixels>>,
}

struct MiniPlayer<T: PipSource> {
    source: WeakEntity<T>,
    parent: AnyWindowHandle,
    display: DisplayId,
    overlay: Option<Overlay>,
    drag: Option<Drag>,
    pinned: bool,
    locked: bool,
    hovered: bool,
    focus: FocusHandle,
    notice: Option<String>,
    _source: Subscription,
    _input: [Subscription; 2],
}

impl DetailView {
    pub(super) fn player_pin_button(
        &self,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::component::button::Button> {
        if wayland(cx) {
            return None;
        }
        let label = if self.player_window.pinned {
            "取消置顶"
        } else {
            "窗口置顶"
        };
        let pin =
            ui::button("pin-player", label, false).on_click(cx.listener(|view, _, window, cx| {
                view.close_control_panel();
                let pinned = !view.player_window.pinned;
                view.player_window.notice = match set_topmost(window, pinned, cx) {
                    Ok(()) => {
                        view.player_window.pinned = pinned;
                        None
                    }
                    Err(error) => Some(error),
                };
                cx.notify();
            }));
        Some(self.menu_row(pin, "arrow-up", None, cx))
    }

    pub(super) fn enter_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player_window.in_pip()
            || self.is_player_fullscreen(window)
            || !matches!(self.playback, Playback::Active { .. })
        {
            return;
        }
        if self.pip_display_size(cx).is_some() {
            self.cancel_player_input(cx);
        }
        self.player_window.enter(window, cx);
    }

    pub(super) fn pip_placeholder(&self, cx: &Context<Self>) -> Div {
        self.player_window.placeholder(cx)
    }

    pub(super) fn player_window_notice(&self) -> Option<Div> {
        self.player_window.notice(self.palette)
    }

    pub(super) fn stop_player_window(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.player_window.remove(cx);
        if self.player_window.pinned
            && let Some(window) = window
        {
            let _ = set_topmost(window, false, cx);
        }
        self.player_window = PlayerWindow::default();
    }
}

impl PipSource for DetailView {
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
    }

    fn pip_window(&self) -> &PlayerWindow<Self> {
        &self.player_window
    }

    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self> {
        &mut self.player_window
    }

    fn pip_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]> {
        let Playback::Active { status, .. } = &self.playback else {
            return None;
        };
        self.frame
            .read(cx)
            .current
            .is_some()
            .then(|| status.display_size.unwrap_or([16, 9]))
    }

    fn pip_content(&self, available: [f32; 2], window: &mut Window, cx: &App) -> PipContent {
        let Playback::Active {
            player,
            status,
            progress,
            ..
        } = &self.playback
        else {
            return PipContent {
                stage: div(),
                controls: PipControls::Video { paused: false },
            };
        };
        let (frame, picture) = render_frame(
            player.as_ref(),
            self.video_options().fit,
            status.display_size,
            &self.frame,
            available,
            window.scale_factor(),
        );
        PipContent {
            stage: div()
                .size_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(frame)
                .children(
                    self.danmaku_overlay(status, progress, false, picture, None, cx)
                        .map(|overlay| div().absolute().inset_0().child(overlay)),
                ),
            controls: PipControls::Video {
                paused: matches!(status.phase, Phase::Paused | Phase::Ended),
            },
        }
    }

    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(action, PipAction::PlayPause) {
            self.toggle(window, cx);
        }
    }

    fn pip_fullscreen(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window)
    }

    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult {
        match shortcut {
            _ if !self.player_window.in_pip() && self.playback_key(shortcut, event, window, cx) => {
                PipKeyResult::Handled
            }
            Shortcut::SkipOrCompose if !event.is_held && !self.media.audio_only => {
                if self.skip_manual_segment() {
                    cx.notify();
                    PipKeyResult::Handled
                } else if self.cached.is_none() {
                    PipKeyResult::RestoreParent
                } else {
                    PipKeyResult::Ignored
                }
            }
            Shortcut::PreviousEpisode | Shortcut::NextEpisode if !event.is_held => {
                let parent = window.window_handle();
                let entity = cx.weak_entity();
                let event = event.clone();
                cx.defer(move |cx| {
                    let _ = parent.update(cx, |_, window, cx| {
                        let _ = entity.update(cx, |view, cx| {
                            view.playback_key(shortcut, &event, window, cx)
                        });
                    });
                });
                PipKeyResult::Handled
            }
            Shortcut::Coin | Shortcut::Favorite if !event.is_held => PipKeyResult::RestoreParent,
            _ if self.playback_key(shortcut, event, window, cx) => PipKeyResult::Handled,
            _ => PipKeyResult::Ignored,
        }
    }

    fn pip_keys(&mut self) -> &mut PressedKeys {
        &mut self.pressed_keys
    }

    fn pip_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) -> bool {
        self.on_key_up(event, cx)
    }

    fn pip_cancel_input(&mut self, cx: &mut Context<Self>) {
        self.cancel_player_input(cx);
    }

    fn pip_scroll(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.player_scroll(event, size, window, cx)
    }
}

pub(crate) fn render_frame(
    player: &dyn Player,
    fit: PictureFit,
    display_size: Option<[u32; 2]>,
    frame: &Entity<VideoFrame>,
    available: [f32; 2],
    scale: f32,
) -> (Div, Size<Pixels>) {
    let (width, height) = video_layout(fit, available, display_size, scale);
    player.resize(width.min(available[0]), height.min(available[1]), scale);
    let picture = size(px(width), px(height));
    (
        div()
            .flex_none()
            .w(picture.width)
            .h(picture.height)
            .child(frame.clone()),
        picture,
    )
}

impl<T: PipSource> MiniPlayer<T> {
    fn open(
        source: &Entity<T>,
        window: &Window,
        initial: Size<Pixels>,
        pinned: bool,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>, String> {
        let saved = cx.try_global::<Placement>().copied();
        let wayland = wayland(cx);
        let display = saved
            .filter(|_| !wayland)
            .and_then(|saved| {
                cx.displays()
                    .into_iter()
                    .find(|display| display.id() == saved.display)
            })
            .or_else(|| window.display(cx))
            .or_else(|| cx.primary_display())
            .ok_or("找不到显示器。")?;
        let overlay = wayland && pinned;
        let area = if wayland {
            let scale = window.scale_factor();
            Bounds::new(
                Point::default(),
                display
                    .bounds()
                    .size
                    .map(|side| side * (scale.ceil() / scale)),
            )
        } else {
            display.visible_bounds()
        };
        let previous = saved
            .filter(|saved| saved.display == display.id())
            .map(|saved| saved.rect);
        let rect = fit(
            previous.unwrap_or_else(|| initial_rect(initial, area)),
            area,
        );
        let parent = window.window_handle();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(rect)),
            window_min_size: Some(MIN_SIZE),
            display_id: Some(display.id()),
            app_id: Some("giligili-pip".into()),
            titlebar: Some(TitlebarOptions {
                title: Some("画中画 · GiliGili".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_decorations: Some(WindowDecorations::Client),
            is_minimizable: false,
            ..Default::default()
        };
        #[cfg(target_os = "linux")]
        let options = if overlay {
            use gpui_kit::{
                WindowBackgroundAppearance, WindowKind,
                layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
            };
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(area)),
                window_min_size: None,
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "giligili-pip".into(),
                    layer: Layer::Overlay,
                    anchor: Anchor::all(),
                    exclusive_zone: Some(px(-1.)),
                    keyboard_interactivity: KeyboardInteractivity::OnDemand,
                    ..Default::default()
                }),
                focus: false,
                titlebar: None,
                window_decorations: Some(WindowDecorations::Client),
                ..options
            }
        } else if wayland {
            WindowOptions {
                kind: gpui_kit::WindowKind::Floating,
                ..options
            }
        } else {
            options
        };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx: &mut Context<Self>| {
                let watch = cx.observe(source, |_, _, cx| cx.notify());
                let focus = cx.focus_handle().tab_stop(true);
                window.focus(&focus, cx);
                let input = [
                    cx.on_blur(&focus, window, |view, _, cx| view.player_focus_lost(cx)),
                    cx.observe_window_activation(window, |view, window, cx| {
                        if window.is_window_active() {
                            let _ = view
                                .source
                                .update(cx, |source, cx| source.pip_activated(window, cx));
                        } else {
                            view.player_focus_lost(cx);
                        }
                    }),
                ];
                Self {
                    source: source.downgrade(),
                    parent,
                    display: display.id(),
                    overlay: overlay.then_some(Overlay {
                        rect,
                        input_region: None,
                    }),
                    drag: None,
                    pinned: overlay,
                    locked: false,
                    hovered: false,
                    focus,
                    notice: None,
                    _source: watch,
                    _input: input,
                }
            });
            let close = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let _ = close.update(cx, |view, cx| view.restore_parent(window, cx));
                true
            });
            if !wayland {
                let view = view.downgrade();
                window.defer(cx, move |window, cx| {
                    #[cfg(target_os = "linux")]
                    let _ = platform::desktop::place_x11(window, rect.origin, cx);
                    if pinned {
                        let _ = view.update(cx, |view, cx| view.toggle_pin(window, cx));
                    }
                });
            }
            view
        })
        .map_err(|error| error.to_string())
    }

    fn remember(&self, window: &Window, cx: &mut App) {
        let mut rect = self.overlay.as_ref().map_or_else(
            || window.inner_window_bounds().get_bounds(),
            |overlay| overlay.rect,
        );
        let display = window
            .display(cx)
            .map_or(self.display, |display| display.id());
        if self.overlay.is_none()
            && wayland(cx)
            && let Some(saved) = cx.try_global::<Placement>()
        {
            rect.origin = saved.rect.origin;
        }
        cx.set_global(Placement { display, rect });
    }

    fn restore_parent(&self, window: &Window, cx: &mut Context<Self>) {
        self.remember(window, cx);
        let _ = self.source.update(cx, |view, cx| {
            view.pip_window_mut().pip = None;
            view.pip_cancel_input(cx);
            cx.notify();
        });
        let parent = self.parent;
        let source = self.source.clone();
        cx.defer(move |cx| {
            let _ = parent.update(cx, |_, window, cx| {
                window.activate_window();
                if let Some(source) = source.upgrade() {
                    window.focus(&source.read(cx).pip_focus().clone(), cx);
                }
            });
        });
    }

    fn player_focus_lost(&mut self, cx: &mut Context<Self>) {
        let _ = self.source.update(cx, |source, cx| {
            if source.pip_window().in_pip() {
                source.pip_keys().clear();
            }
            source.pip_cancel_input(cx);
        });
    }

    fn cancel_player_input(&mut self, cx: &mut Context<Self>) {
        let _ = self.source.update(cx, T::pip_cancel_input);
    }

    fn toggle_control_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.locked = !self.locked;
        if self.locked {
            self.cancel_player_input(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if dismiss_key(&event.keystroke) {
            self.restore_parent(window, cx);
            window.remove_window();
            cx.stop_propagation();
            return;
        }
        let Some(shortcut) = ShortcutBindings::resolve(&event.keystroke, cx) else {
            return;
        };
        let accepted = self
            .source
            .update(cx, |view, cx| view.pip_keys().accept(event, shortcut, cx));
        if !matches!(accepted, Ok(true)) {
            cx.stop_propagation();
            return;
        }
        match shortcut {
            Shortcut::Pip => {
                self.restore_parent(window, cx);
                window.remove_window();
            }
            Shortcut::Lock => self.toggle_control_lock(window, cx),
            _ if self.locked => return,
            _ => {
                let Ok(Ok(result)) = self.parent.update(cx, |_, window, cx| {
                    self.source.update(cx, |view, cx| {
                        view.pip_key_down(shortcut, event, window, cx)
                    })
                }) else {
                    return;
                };
                match result {
                    PipKeyResult::Ignored => return,
                    PipKeyResult::Handled => {}
                    PipKeyResult::RestoreParent => {
                        self.restore_parent(window, cx);
                        window.remove_window();
                        let parent = self.parent;
                        let source = self.source.clone();
                        let event = event.clone();
                        cx.defer(move |cx| {
                            let _ = parent.update(cx, |_, window, cx| {
                                let _ = source.update(cx, |view, cx| {
                                    view.pip_key_down(shortcut, &event, window, cx)
                                });
                            });
                        });
                    }
                }
            }
        }
        cx.stop_propagation();
    }

    fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = !self.pinned;
        if wayland(cx) {
            self.remember(window, cx);
            let initial = cx.global::<Placement>().rect.size;
            self.notice = match self.parent.update(cx, |_, parent, cx| {
                let source = self.source.upgrade().ok_or("播放器已关闭。")?;
                let handle = Self::open(&source, parent, initial, pinned, cx)?;
                source.update(cx, |view, cx| {
                    view.pip_window_mut().pip = Some(handle);
                    cx.notify();
                });
                Ok::<_, String>(())
            }) {
                Ok(Ok(())) => {
                    window.remove_window();
                    None
                }
                Ok(Err(error)) => Some(error),
                Err(error) => Some(error.to_string()),
            };
            cx.notify();
            return;
        }
        self.notice = match set_topmost(window, pinned, cx) {
            Ok(()) => {
                self.pinned = pinned;
                None
            }
            Err(error) => Some(error),
        };
        cx.notify();
    }

    fn action_button(
        cx: &Context<Self>,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        selected: bool,
        action: PipAction,
    ) -> Button {
        Self::control(cx, id, icon, label, selected).on_click(cx.listener(move |view, _, _, cx| {
            let _ = view.parent.update(cx, |_, window, cx| {
                let _ = view
                    .source
                    .update(cx, |source, cx| source.pip_action(action, window, cx));
            });
        }))
    }

    fn control(
        cx: &App,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        selected: bool,
    ) -> Button {
        ui::player::icon_button(id, "play", label, cx)
            .icon(icon)
            .toggled(selected)
            .when(selected, |button| {
                button.text_color(rgb(Palette::DARK.accent))
            })
    }

    fn gesture(&mut self, event: &gpui_kit::MouseDownEvent, gesture: Gesture, window: &Window) {
        if let Some(overlay) = &self.overlay {
            self.drag = Some(Drag {
                gesture,
                start: event.position,
                rect: overlay.rect,
            });
        } else {
            match gesture {
                Gesture::Move => window.start_window_move(),
                Gesture::Resize if cfg!(target_os = "macos") => {
                    let rect = window.inner_window_bounds().get_bounds();
                    self.drag = Some(Drag {
                        gesture,
                        start: rect.origin + event.position,
                        rect,
                    });
                }
                Gesture::Resize => window.start_window_resize(ResizeEdge::BottomRight),
            }
        }
    }

    fn drag(
        &mut self,
        event: &gpui_kit::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !event.dragging() {
            self.drag = None;
            return;
        }
        let Some(drag) = &self.drag else { return };
        let Some(overlay) = &mut self.overlay else {
            let bounds = window.inner_window_bounds().get_bounds();
            let delta = bounds.origin + event.position - drag.start;
            let target = size(
                drag.rect.size.width + delta.x,
                drag.rect.size.height + delta.y,
            )
            .max(&MIN_SIZE);
            if bounds.size != target {
                window.resize(target);
            }
            return;
        };
        let delta = event.position - drag.start;
        let mut rect = drag.rect;
        match drag.gesture {
            Gesture::Move => rect.origin += delta,
            Gesture::Resize => {
                rect.size.width += delta.x;
                rect.size.height += delta.y;
                rect.size = rect.size.min(&size(
                    window.viewport_size().width - rect.origin.x,
                    window.viewport_size().height - rect.origin.y,
                ));
            }
        }
        overlay.rect = fit(rect, Bounds::new(Point::default(), window.viewport_size()));
        cx.notify();
    }
}

impl<T: PipSource> Render for MiniPlayer<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        if viewport.width <= Pixels::ZERO || viewport.height <= Pixels::ZERO {
            return div();
        }
        let rect = if let Some(overlay) = &mut self.overlay {
            let rect = fit(overlay.rect, Bounds::new(Point::default(), viewport));
            overlay.rect = rect;
            if overlay.input_region != Some(rect) {
                window.set_input_region(Some(&[rect]));
                overlay.input_region = Some(rect);
            }
            rect
        } else {
            Bounds::new(Point::default(), viewport)
        };
        let palette = Palette::DARK;
        let available = [f32::from(rect.size.width), f32::from(rect.size.height)];
        let Some(source) = self.source.upgrade() else {
            window.remove_window();
            return div();
        };
        let PipContent { stage, controls } = source.read(cx).pip_content(available, window, cx);
        let (playback, danmaku) = match controls {
            PipControls::Video { paused } => (
                Some(if paused {
                    PipPlayback::Paused
                } else {
                    PipPlayback::Playing
                }),
                None,
            ),
            PipControls::Live { playback, danmaku } => (playback, Some(danmaku)),
        };
        let show_tools = self.hovered
            || self.focus.contains_focused(window, cx) && !self.focus.is_focused(window)
            || matches!(playback, Some(PipPlayback::Notice));
        let control_group = || {
            div()
                .absolute()
                .flex()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded_md()
                .bg(rgba(ui::theme::player::OVERLAY))
                .when(!show_tools, |controls| controls.opacity(0.))
        };
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event, window, cx| view.key_down(event, window, cx)))
            .on_key_up(cx.listener(|view, event, _, cx| {
                if view
                    .source
                    .update(cx, |source, cx| source.pip_key_up(event, cx))
                    .unwrap_or(false)
                {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|view, event, window, cx| view.drag(event, window, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.drag = None),
            )
            .child(
                div()
                    .absolute()
                    .left(rect.origin.x)
                    .top(rect.origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .overflow_hidden()
                    .bg(rgb(ui::theme::player::CANVAS))
                    .text_color(rgb(palette.ink))
                    .id("pip-canvas")
                    .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                        if view.hovered != *hovered {
                            view.hovered = *hovered;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, event, window, cx| {
                                    window.focus(&view.focus, cx);
                                    view.gesture(event, Gesture::Move, window);
                                }),
                            )
                            .on_scroll(cx.listener(move |view, event, _, cx| {
                                if !view.locked
                                    && matches!(
                                        view.parent.update(cx, |_, window, cx| {
                                            view.source.update(cx, |source, cx| {
                                                source.pip_scroll(event, available, window, cx)
                                            })
                                        }),
                                        Ok(Ok(true))
                                    )
                                {
                                    cx.stop_propagation();
                                }
                            }))
                            .child(stage)
                            .children(self.notice.clone().map(|notice| {
                                div()
                                    .absolute()
                                    .top_1()
                                    .px_2()
                                    .text_sm()
                                    .bg(rgb(palette.surface))
                                    .child(notice)
                            })),
                    )
                    .child(
                        control_group()
                            .top_2()
                            .right_2()
                            .when(!self.locked, |group| {
                                group.child(
                                    Self::control(
                                        cx,
                                        "pin-pip",
                                        if self.pinned {
                                            IconName::PinOff
                                        } else {
                                            IconName::Pin
                                        },
                                        if self.pinned {
                                            "取消置顶"
                                        } else {
                                            "置顶"
                                        },
                                        self.pinned,
                                    )
                                    .on_click(cx.listener(
                                        |view, _, window, cx| {
                                            view.toggle_pin(window, cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                Self::control(
                                    cx,
                                    "pip-lock",
                                    if self.locked {
                                        IconName::LockOpen
                                    } else {
                                        IconName::Lock
                                    },
                                    if self.locked { "解锁" } else { "锁定" },
                                    self.locked,
                                )
                                .on_click(cx.listener(
                                    |view, _, window, cx| {
                                        view.toggle_control_lock(window, cx);
                                    },
                                )),
                            )
                            .child(
                                Self::control(
                                    cx,
                                    "close-pip",
                                    IconName::ExternalLink,
                                    "返回主窗口",
                                    false,
                                )
                                .on_click(cx.listener(
                                    |view, _, window, cx| {
                                        view.restore_parent(window, cx);
                                        window.remove_window();
                                    },
                                )),
                            ),
                    )
                    .when(
                        !self.locked && (playback.is_some() || danmaku.is_some()),
                        |window| {
                            window.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_2()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        control_group()
                                            .relative()
                                            .children(playback.map(|playback| {
                                                let (id, icon, label, action) = match playback {
                                                    PipPlayback::Playing => (
                                                        "pip-play",
                                                        IconName::Pause,
                                                        "暂停",
                                                        PipAction::PlayPause,
                                                    ),
                                                    PipPlayback::Paused => (
                                                        "pip-play",
                                                        IconName::Play,
                                                        "播放",
                                                        PipAction::PlayPause,
                                                    ),
                                                    PipPlayback::Notice => (
                                                        "pip-dismiss-notice",
                                                        IconName::X,
                                                        "关闭提示",
                                                        PipAction::Dismiss,
                                                    ),
                                                };
                                                Self::action_button(
                                                    cx, id, icon, label, false, action,
                                                )
                                            }))
                                            .children(danmaku.map(|_| {
                                                Self::action_button(
                                                    cx,
                                                    "pip-refresh",
                                                    IconName::RefreshCw,
                                                    "刷新",
                                                    false,
                                                    PipAction::Refresh,
                                                )
                                            }))
                                            .children(danmaku.map(|enabled| {
                                                Self::action_button(
                                                    cx,
                                                    "pip-danmaku",
                                                    IconName::MessageSquare,
                                                    "弹幕",
                                                    enabled,
                                                    PipAction::ToggleDanmaku,
                                                )
                                            })),
                                    ),
                            )
                        },
                    )
                    .child(
                        div()
                            .absolute()
                            .right_1()
                            .bottom_1()
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::ResizeUpDown)
                            .text_color(rgb(palette.ink))
                            .rounded_sm()
                            .bg(rgba(ui::theme::player::OVERLAY))
                            .when(!show_tools, |grip| grip.opacity(0.))
                            .child(
                                gpui_kit::component::Icon::new(IconName::Maximize2).size(px(14.)),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, event, window, _| {
                                    view.gesture(event, Gesture::Resize, window)
                                }),
                            ),
                    ),
            )
    }
}

fn fit(mut rect: Bounds<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    rect.size = rect.size.max(&MIN_SIZE).min(&area.size);
    rect.origin = rect.origin.max(&area.origin).min(&point(
        area.right() - rect.size.width,
        area.bottom() - rect.size.height,
    ));
    rect
}

fn initial_rect(size: Size<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(
            area.right() - size.width - MARGIN,
            area.bottom() - size.height - MARGIN,
        ),
        size,
    )
}

fn wayland(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == "Wayland"
}
