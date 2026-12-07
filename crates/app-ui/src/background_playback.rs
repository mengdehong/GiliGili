mod resize;

use gpui_kit::{
    Context, Div, FocusHandle, Stateful, Window, base::Button, div, prelude::*, px, rgb, rgba,
};

use crate::{
    Dismiss, MainView,
    navigation::{Page, Route},
    ui::{player, theme::player as color},
};

use resize::{INSET, Resize, Size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Departure {
    Other,
    HomeMiniPlayer,
    Playback,
    FullscreenPlayback,
    Closing,
    SameView,
}

impl Departure {
    pub(crate) fn to_page(page: Page, enabled: bool) -> Self {
        if enabled && matches!(page, Page::Home(_)) {
            Self::HomeMiniPlayer
        } else {
            Self::Other
        }
    }

    pub(crate) fn presentation(self, external: bool, can_embed: bool) -> Option<Presentation> {
        if matches!(
            self,
            Self::Playback | Self::FullscreenPlayback | Self::Closing
        ) {
            None
        } else if external {
            Some(Presentation::External)
        } else if self == Self::HomeMiniPlayer && can_embed {
            Some(Presentation::Embedded)
        } else {
            None
        }
    }

    pub(crate) fn allows_suspend(self) -> bool {
        matches!(self, Self::Other | Self::HomeMiniPlayer)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presentation {
    External,
    Embedded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaybackSurface {
    Page,
    Embedded,
    Hidden,
}

impl PlaybackSurface {
    pub(crate) fn on_departure(presentation: Option<Presentation>) -> Self {
        match presentation {
            Some(Presentation::Embedded) => Self::Embedded,
            _ => Self::Hidden,
        }
    }
}

enum BackgroundSurface {
    External,
    Embedded { focus: FocusHandle, resize: Resize },
}

pub(crate) struct BackgroundPlayback {
    pub(crate) visit_id: u64,
    pub(crate) route: Route,
    surface: BackgroundSurface,
}

impl BackgroundPlayback {
    pub(crate) fn new(
        visit_id: u64,
        route: Route,
        presentation: Presentation,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let surface = match presentation {
            Presentation::External => BackgroundSurface::External,
            Presentation::Embedded => BackgroundSurface::Embedded {
                focus: cx.focus_handle(),
                resize: Resize::new(window, cx),
            },
        };
        Self {
            visit_id,
            route,
            surface,
        }
    }

    pub(crate) fn is_external(&self) -> bool {
        matches!(self.surface, BackgroundSurface::External)
    }

    fn embedded_focus(&self) -> Option<&FocusHandle> {
        match &self.surface {
            BackgroundSurface::Embedded { focus, .. } => Some(focus),
            BackgroundSurface::External => None,
        }
    }
}

pub(crate) struct MiniPlayerContent {
    pub(crate) stage: Div,
    pub(crate) notice: Option<&'static str>,
    pub(crate) playback: Option<MiniPlayerToggle>,
}

#[derive(Clone, Copy)]
pub(crate) enum MiniPlayerToggle {
    Pause,
    Resume,
}

impl MainView {
    pub(crate) fn embedded_player(&self) -> Option<&BackgroundPlayback> {
        self.background_playback
            .as_ref()
            .filter(|playback| playback.embedded_focus().is_some())
    }

    pub(crate) fn close_embedded_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focus) = self
            .embedded_player()
            .and_then(BackgroundPlayback::embedded_focus)
        else {
            return;
        };
        let was_focused = focus.contains_focused(window, cx);
        self.stop_background_playback(Some(window), cx);
        if was_focused {
            self.restore_page_focus(window, cx);
        }
        cx.notify();
    }

    fn restore_embedded_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((visit_id, route)) = self
            .embedded_player()
            .map(|playback| (playback.visit_id, playback.route.clone()))
        else {
            return;
        };
        self.leave_current(window, cx);
        if let Route::Detail { view, .. } = &route {
            self.archive_detail(visit_id, view, window, cx);
        }
        self.history.push(route);
        self.show_current(window, cx);
    }

    fn toggle_embedded_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playback) = self.embedded_player() else {
            return;
        };
        match &playback.route {
            Route::Detail { view, .. } => {
                view.update(cx, |view, cx| view.toggle_mini_player(window, cx))
            }
            Route::Live { view, .. } => view.update(cx, |view, cx| view.toggle_mini_player(cx)),
            _ => unreachable!(),
        }
    }

    pub(crate) fn mini_player(
        &self,
        available: [f32; 2],
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let playback = self.embedded_player()?;
        let BackgroundSurface::Embedded { focus, resize } = &playback.surface else {
            return None;
        };
        let size = Size::new(available, self.settings.scale());
        let width = resize.width(size, self.settings.media.mini_player_width);
        let height = width / player::ASPECT_RATIO;
        let MiniPlayerContent {
            stage,
            notice,
            playback,
        } = match &playback.route {
            Route::Detail { view, .. } => view.read(cx).mini_player([width, height], window, cx),
            Route::Live { view, .. } => view.read(cx).mini_player([width, height], window, cx),
            _ => unreachable!(),
        };
        let label = match playback {
            Some(MiniPlayerToggle::Pause) => "暂停",
            Some(MiniPlayerToggle::Resume) | None => "继续播放",
        };
        let accent = rgb(self.palette(window).accent);
        let button = |id, icon, label| {
            player::icon_button(id, icon, label, cx)
                .bg(rgb(color::STRIP).opacity(0.60))
                .text_color(rgb(color::INK).opacity(0.90))
        };
        Some(
            div()
                .id("embedded-player")
                .absolute()
                .right(px(INSET))
                .bottom(px(INSET))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .rounded_md()
                .overflow_hidden()
                .border_1()
                .border_color(rgb(color::BORDER))
                .bg(rgb(color::CANVAS))
                .text_color(rgb(color::INK))
                .shadow_md()
                .occlude()
                .on_scroll(|_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .track_focus(focus)
                .on_action(cx.listener(|view, _: &Dismiss, window, cx| {
                    view.close_embedded_player(window, cx);
                }))
                .children(resize.events(size, cx))
                .child(
                    div()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .child(stage)
                        .children(notice.map(|text| {
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgba(color::OVERLAY))
                                .text_sm()
                                .child(text)
                        }))
                        .child(
                            Button::new("mini-player-picture")
                                .absolute()
                                .inset_0()
                                .accessibility_label(label)
                                .disabled(playback.is_none())
                                .when(playback.is_some(), |picture| picture.cursor_pointer())
                                .focus_visible(move |picture| {
                                    picture.border_1().border_color(accent)
                                })
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.toggle_embedded_player(window, cx);
                                })),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_2()
                                .right_2()
                                .flex()
                                .gap_1()
                                .child(div().occlude().child(
                                    button("mini-player-restore", "expand", "返回播放页").on_click(
                                        cx.listener(|view, _, window, cx| {
                                            view.restore_embedded_player(window, cx);
                                        }),
                                    ),
                                ))
                                .child(
                                    div().occlude().child(
                                        button("mini-player-close", "xmark", "关闭小窗并停止播放")
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.close_embedded_player(window, cx);
                                            })),
                                    ),
                                ),
                        )
                        .child(resize.grip(size, width, accent, cx)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Departure, Presentation};
    use crate::navigation::{Destination, HomeTab, Page};

    #[test]
    fn only_an_enabled_departure_to_home_opens_the_mini_player() {
        let home = Page::Home(HomeTab::Recommend);
        let other = Page::Section(Destination::Search);
        assert_eq!(
            Departure::to_page(home, true).presentation(false, true),
            Some(Presentation::Embedded)
        );
        assert_eq!(
            Departure::to_page(home, false).presentation(false, true),
            None
        );
        assert_eq!(
            Departure::to_page(other, true).presentation(false, true),
            None
        );
        assert_eq!(
            Departure::to_page(home, true).presentation(false, false),
            None
        );
    }

    #[test]
    fn opening_another_player_does_not_keep_the_previous_presentation() {
        for departure in [Departure::Playback, Departure::FullscreenPlayback] {
            assert_eq!(departure.presentation(true, true), None);
        }
    }

    #[test]
    fn external_playback_continues_without_opening_the_mini_player() {
        for departure in [Departure::HomeMiniPlayer, Departure::Other] {
            assert_eq!(
                departure.presentation(true, true),
                Some(Presentation::External)
            );
            assert_eq!(
                departure.presentation(true, false),
                Some(Presentation::External)
            );
        }
    }
}
