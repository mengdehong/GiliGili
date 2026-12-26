use gpui_kit::{
    App, Context, CursorStyle, EventEmitter, MouseButton, MouseMoveEvent, Pixels, SharedString, Window,
    div, prelude::*, px,
};
use media_core::playback::SubtitleOptions;

use super::{DetailView, caption};

struct Drag {
    origin: Pixels,
    start_margin: u16,
    margin: u16,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct OverlayState {
    text: Option<SharedString>,
    style: SubtitleOptions,
    fullscreen: bool,
    draggable: bool,
}

pub(crate) struct DragStarted;

impl EventEmitter<DragStarted> for SubtitleOverlay {}

#[derive(Default)]
pub(crate) struct SubtitleOverlay {
    state: OverlayState,
    drag: Option<Drag>,
}

impl SubtitleOverlay {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn sync_from(
        &mut self,
        text: Option<&str>,
        style: SubtitleOptions,
        fullscreen: bool,
        draggable: bool,
        notify: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let text_changed = self.state.text.as_deref() != text;
        let drag_invalidated = !draggable && self.drag.take().is_some();
        let changed = text_changed
            || self.state.style != style
            || self.state.fullscreen != fullscreen
            || self.state.draggable != draggable
            || drag_invalidated;
        if changed {
            if text_changed {
                self.state.text = text.map(|text| SharedString::from(text.to_owned()));
            }
            self.state.style = style;
            self.state.fullscreen = fullscreen;
            self.state.draggable = draggable;
            if notify {
                cx.notify();
            }
        }
        changed
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        let had_text = self.state.text.take().is_some();
        let had_drag = self.drag.take().is_some();
        if had_text || had_drag {
            cx.notify();
        }
    }

    fn begin_drag(&mut self, origin: Pixels) {
        let margin = self.state.style.bottom_margin;
        self.drag = Some(Drag { origin, start_margin: margin, margin });
    }

    fn drag_to(&mut self, y: Pixels, cx: &mut Context<Self>) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let offset = f32::from(drag.origin - y);
        let margin = (f32::from(drag.start_margin) + offset)
            .clamp(0., f32::from(SubtitleOptions::MAX_MARGIN))
            .round() as u16;
        if drag.margin != margin {
            drag.margin = margin;
            cx.notify();
            return true;
        }
        false
    }

    fn finish_drag(&mut self) -> Option<u16> {
        self.drag
            .take()
            .filter(|drag| drag.margin != drag.start_margin)
            .map(|drag| drag.margin)
    }

    fn margin(&self) -> u16 {
        self.drag
            .as_ref()
            .map_or(self.state.style.bottom_margin, |drag| drag.margin)
    }
}

impl Render for SubtitleOverlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(text) = self.state.text.clone() else {
            return div();
        };
        let style = self.state.style;
        let margin = self.margin();
        let caption =
            caption(text, style, self.state.fullscreen, 1.).when(self.state.draggable, |caption| {
                caption
                    .debug_selector(|| "drag-caption".into())
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|overlay, event: &gpui_kit::MouseDownEvent, _, cx| {
                            overlay.begin_drag(event.position.y);
                            cx.emit(DragStarted);
                            cx.stop_propagation();
                        }),
                    )
            });
        div()
            .flex()
            .justify_center()
            .mx(px(f32::from(style.side_margin)))
            .mb(px(f32::from(margin)))
            .child(caption)
    }
}

impl DetailView {
    fn sync_subtitle_overlay_inner(&self, window: &Window, notify: bool, cx: &mut Context<Self>) {
        let text = if self.subtitles.active.is_some() && !self.media.audio_only {
            self.playback
                .active()
                .and_then(|active| self.subtitles.status(&active.status))
                .and_then(|status| status.subtitle_text.as_deref())
        } else {
            None
        };
        let style = self.options.subtitles;
        let fullscreen = self.is_player_fullscreen(window);
        let draggable = style.draggable && !self.controls_locked(window);
        self.subtitle_overlay.update(cx, |overlay, cx| {
            overlay.sync_from(text, style, fullscreen, draggable, notify, cx);
        });
    }

    pub(crate) fn sync_subtitle_overlay(&self, window: &Window, cx: &mut Context<Self>) {
        self.sync_subtitle_overlay_inner(window, true, cx);
    }

    pub(crate) fn sync_subtitle_overlay_for_render(&self, window: &Window, cx: &mut Context<Self>) {
        self.sync_subtitle_overlay_inner(window, false, cx);
    }

    pub(crate) fn clear_subtitle_overlay(&self, cx: &mut Context<Self>) {
        self.subtitle_overlay.update(cx, |overlay, cx| overlay.clear(cx));
    }

    pub(crate) fn subtitle_dragging(&self, cx: &App) -> bool {
        self.subtitle_overlay.read(cx).dragging()
    }

    pub(crate) fn move_subtitle(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_subtitle_drag(cx);
            return;
        }
        self.subtitle_overlay.update(cx, |overlay, cx| {
            overlay.drag_to(event.position.y, cx);
        });
    }

    pub(crate) fn finish_subtitle_drag(&mut self, cx: &mut Context<Self>) {
        let margin = self.subtitle_overlay.update(cx, |overlay, _| overlay.finish_drag());
        if let Some(margin) = margin {
            self.edit_options(cx, |options| options.subtitles.bottom_margin = margin);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Entity, TestAppContext, TestDispatcher};
    use ui_kit::ui::player::CachedPanel;

    struct Host {
        overlay: Entity<SubtitleOverlay>,
        panel: CachedPanel<Self>,
        strip: CachedPanel<Self>,
        panel_draws: usize,
        strip_draws: usize,
        overlay_updates: usize,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(self.panel.element()).child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(self.overlay.clone())
                    .child(div().h(px(64.)).w_full().child(self.strip.element())),
            )
        }
    }

    #[test]
    fn mouse_down_allows_controls_to_read_the_drag_state() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (overlay, cx) = app.add_window_view(|_, cx| {
            let mut overlay = SubtitleOverlay::default();
            overlay.sync_from(Some("字幕"), SubtitleOptions::default(), false, true, false, cx);
            overlay
        });
        let started = std::rc::Rc::new(std::cell::Cell::new(false));
        let observed = started.clone();
        cx.update(|_, cx| {
            cx.subscribe(&overlay, move |overlay, _: &DragStarted, cx| {
                observed.set(overlay.read(cx).dragging());
            })
            .detach();
        });
        cx.run_until_parked();
        let center = cx.debug_bounds("drag-caption").unwrap().center();
        cx.simulate_mouse_move(center, None, Default::default());
        cx.simulate_mouse_down(center, MouseButton::Left, Default::default());
        assert!(started.get());
    }

    #[test]
    fn subtitle_cue_and_drag_updates_do_not_redraw_cached_panels() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (host, cx) = app.add_window_view(|_, cx| {
            let overlay = cx.new(|_| SubtitleOverlay::default());
            cx.observe(&overlay, |host: &mut Host, _, _| host.overlay_updates += 1)
                .detach();
            Host {
                overlay,
                panel: CachedPanel::new(cx, |view, _, _| {
                    view.panel_draws += 1;
                    div().size_full()
                }),
                strip: CachedPanel::new(cx, |view, _, _| {
                    view.strip_draws += 1;
                    div().size_full()
                }),
                panel_draws: 0,
                strip_draws: 0,
                overlay_updates: 0,
            }
        });
        cx.run_until_parked();

        let (overlay, baseline_draws, baseline_strip_draws) = cx.update(|_, cx| {
            let host = host.read(cx);
            (host.overlay.clone(), host.panel_draws, host.strip_draws)
        });
        assert!(baseline_draws > 0);
        assert!(baseline_strip_draws > 0);

        let style = SubtitleOptions {
            bottom_margin: 24,
            draggable: true,
            ..SubtitleOptions::default()
        };
        for text in [Some("第一句"), Some("第一句"), Some("第一句\n第二行"), None] {
            cx.update(|_, cx| {
                overlay.update(cx, |overlay, cx| {
                    overlay.sync_from(text, style, false, true, true, cx);
                });
            });
            cx.run_until_parked();
        }
        let updates_after_cues = cx.update(|_, cx| {
            let host = host.read(cx);
            assert_eq!(host.panel_draws, baseline_draws);
            assert_eq!(host.strip_draws, baseline_strip_draws);
            assert_eq!(host.overlay_updates, 3);
            host.overlay_updates
        });

        cx.update(|_, cx| {
            overlay.update(cx, |overlay, cx| {
                overlay.sync_from(Some("拖拽测试"), style, true, true, true, cx);
                overlay.begin_drag(px(200.));
                assert!(overlay.dragging());
                assert!(overlay.drag_to(px(180.), cx));
                assert_eq!(overlay.margin(), 44);
                assert!(!overlay.drag_to(px(180.), cx));
                assert!(overlay.drag_to(px(160.), cx));
                assert_eq!(overlay.margin(), 64);
            });
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let host = host.read(cx);
            assert_eq!(host.panel_draws, baseline_draws);
            assert_eq!(host.strip_draws, baseline_strip_draws);
            assert!(host.overlay_updates > updates_after_cues);
        });

        let committed = cx.update(|_, cx| overlay.update(cx, |overlay, _| overlay.finish_drag()));
        assert_eq!(committed, Some(64));
        cx.update(|_, cx| {
            assert!(!overlay.read(cx).dragging());
            assert_eq!(host.read(cx).panel_draws, baseline_draws);
            assert_eq!(host.read(cx).strip_draws, baseline_strip_draws);
        });

        cx.update(|_, cx| {
            overlay.update(cx, |overlay, cx| {
                overlay.begin_drag(px(100.));
                assert!(overlay.dragging());
                assert!(overlay.sync_from(Some("拖拽测试"), style, true, false, true, cx));
                assert!(!overlay.dragging());
            });
        });
    }
}
