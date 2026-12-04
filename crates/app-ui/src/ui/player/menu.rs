use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Anchor, App, Context, Div, ElementId, FocusHandle, Stateful, Task, Window,
    component::{button::Button, popover::Popover},
    div,
    prelude::*,
    px,
};

const MENU_DISMISS_DELAY: Duration = Duration::from_millis(250);

pub(crate) trait MenuPanel: Copy + Eq {
    fn trigger(self) -> Self;
}

#[derive(Clone, Copy)]
pub(crate) enum HoverScope {
    Panel,
    Trigger,
}

pub(crate) struct HoverTarget<'a, P> {
    pub(crate) panel: P,
    pub(crate) scope: HoverScope,
    pub(crate) locked: bool,
    pub(crate) player_focus: &'a FocusHandle,
}

pub(crate) struct MenuOpened<P> {
    pub(crate) previous: Option<P>,
}

pub(crate) struct ControlMenu<P> {
    active: Option<P>,
    hover: Option<MenuHover>,
}

impl<P> Default for ControlMenu<P> {
    fn default() -> Self {
        Self {
            active: None,
            hover: None,
        }
    }
}

impl<P: MenuPanel> ControlMenu<P> {
    pub(crate) fn active(&self) -> Option<P> {
        self.active
    }

    pub(crate) fn is_open_for(&self, panel: P) -> bool {
        self.active.map(MenuPanel::trigger) == Some(panel)
    }

    pub(crate) fn replace_content(&mut self, panel: P) {
        self.active = Some(panel);
    }

    pub(crate) fn open(&mut self, panel: P) -> Option<P> {
        if self.active == Some(panel) {
            return None;
        }
        self.hover = None;
        self.active.replace(panel)
    }

    pub(crate) fn close(&mut self) -> Option<P> {
        self.hover = None;
        self.active.take()
    }

    fn matches(&self, panel: P, scope: HoverScope) -> bool {
        match scope {
            HoverScope::Panel => self.active == Some(panel),
            HoverScope::Trigger => self.is_open_for(panel),
        }
    }

    pub(crate) fn popover(
        &self,
        id: &'static str,
        panel: P,
        trigger: Button,
        scope: HoverScope,
    ) -> Popover {
        let open = self.is_open_for(panel);
        let focus = self
            .hover
            .as_ref()
            .filter(|_| self.matches(panel, scope))
            .map(|hover| &hover.focus);
        Popover::new(id)
            .anchor(Anchor::BottomCenter)
            .offset(px(6.))
            .open(open)
            .trigger(trigger.aria_expanded(open))
            .when_some(focus, |popover, focus| popover.track_focus(focus))
    }

    pub(crate) fn hover<T: 'static>(
        &mut self,
        target: HoverTarget<'_, P>,
        event: MenuEvent,
        window: &Window,
        cx: &mut Context<T>,
        dismiss: fn(&mut T, &Window, &mut Context<T>),
    ) -> Option<MenuOpened<P>> {
        if event == MenuEvent::Trigger(true)
            && !self.is_open_for(target.panel)
            && window.is_window_active()
            && !target.locked
        {
            let hover = MenuHover::begin(
                self.hover.as_ref(),
                self.active.is_some(),
                target.player_focus,
                window,
                cx,
            );
            let previous = self.active.replace(target.panel);
            self.hover = Some(hover);
            return Some(MenuOpened { previous });
        }
        if self.matches(target.panel, target.scope) {
            MenuHover::update(&mut self.hover, event, window, cx, dismiss);
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuEvent {
    Trigger(bool),
    Content(bool),
    Press,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuRegion {
    Trigger,
    Content,
}

enum MenuPointer {
    Inside(MenuRegion),
    Leaving { _task: Task<()> },
}

struct MenuHover {
    focus: FocusHandle,
    pointer: MenuPointer,
}

impl MenuHover {
    fn begin(
        previous: Option<&Self>,
        menu_open: bool,
        player_focus: &FocusHandle,
        window: &Window,
        cx: &App,
    ) -> Self {
        let focus = previous
            .map(|hover| hover.focus.clone())
            .or_else(|| (!menu_open).then(|| window.focused(cx)).flatten())
            .unwrap_or_else(|| player_focus.clone());
        Self {
            focus,
            pointer: MenuPointer::Inside(MenuRegion::Trigger),
        }
    }

    fn update<T: 'static>(
        state: &mut Option<Self>,
        event: MenuEvent,
        window: &Window,
        cx: &mut Context<T>,
        dismiss: fn(&mut T, &Window, &mut Context<T>),
    ) {
        let (region, hovered) = match event {
            MenuEvent::Trigger(hovered) => (MenuRegion::Trigger, hovered),
            MenuEvent::Content(hovered) => (MenuRegion::Content, hovered),
            MenuEvent::Press => {
                state.take();
                return;
            }
        };
        let Some(hover) = state else {
            return;
        };
        if hovered {
            hover.pointer = MenuPointer::Inside(region);
        } else if matches!(hover.pointer, MenuPointer::Inside(current) if current == region) {
            hover.pointer = MenuPointer::Leaving {
                _task: cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(MENU_DISMISS_DELAY).await;
                    let _ = view.update_in(cx, |view, window, cx| dismiss(view, window, cx));
                }),
            };
        }
    }
}

pub(crate) enum MenuActivation<F> {
    Click,
    Hover(F),
}

pub(crate) fn render_popover<T: 'static>(
    id: &'static str,
    popover: Popover,
    content: Option<Stateful<Div>>,
    activation: MenuActivation<impl Fn(&mut T, &MenuEvent, &mut Window, &mut Context<T>) + 'static>,
    cx: &Context<T>,
) -> Stateful<Div> {
    let container = div().id((ElementId::from("control-menu"), id));
    let on_event = match activation {
        MenuActivation::Click => {
            return container.child(popover.children(
                content.map(|content| div().id("control-popover-content").child(content)),
            ));
        }
        MenuActivation::Hover(on_event) => Rc::new(cx.listener(on_event)),
    };
    let content = content.map(|content| {
        let on_hover = on_event.clone();
        let on_press = on_event.clone();
        div()
            .id("control-popover-content")
            .p_3()
            .on_hover(move |hovered, window, cx| {
                on_hover(&MenuEvent::Content(*hovered), window, cx);
            })
            .capture_any_mouse_down(move |_, window, cx| on_press(&MenuEvent::Press, window, cx))
            .child(content)
    });
    container
        .on_hover(move |hovered, window, cx| on_event(&MenuEvent::Trigger(*hovered), window, cx))
        .child(popover.p_0().children(content))
}
