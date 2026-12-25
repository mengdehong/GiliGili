use app_core::accounts::{Identity, Purpose};
use gpui_kit::{
    Anchor, Context, Div, Entity, MouseButton, StyleRefinement, Window,
    component::{
        WindowExt,
        button::Button,
        popover::{Popover, PopoverState},
    },
    div,
    prelude::*,
    px, rgb,
};
use ui_core::{
    accounts::AccountChanges, actions::OpenSettings, navigation::SettingsSection as Section,
    services::application,
};
use ui_kit::ui::Palette;
use super::AccountView;

#[derive(IntoElement)]
pub struct Switcher {
    menu: Popover,
    accounts: Entity<AccountView>,
    right_click: bool,
}

impl RenderOnce for Switcher {
    fn render(self, window: &mut Window, cx: &mut gpui_kit::App) -> impl IntoElement {
        let accounts = self.accounts;
        if !self.right_click {
            return self
                .menu
                .on_open_change(move |open, _, cx| {
                    if *open {
                        accounts.update(cx, AccountView::refresh_memberships);
                    }
                })
                .into_any_element();
        }
        let state = window.use_keyed_state("account-switcher-open", cx, |_, _| false);
        let changed = state.clone();
        let held = accounts.clone();
        let menu = self.menu.open(*state.read(cx)).on_open_change(move |open, _, cx| {
            if *open {
                accounts.update(cx, AccountView::refresh_memberships);
            }
            changed.update(cx, |value, cx| {
                *value = *open;
                cx.notify();
            });
        });
        div()
            .relative()
            .w_full()
            .child(menu)
            .child(ui_kit::ui::page::long_press_menu(move |_, cx| {
                held.update(cx, AccountView::refresh_memberships);
                state.update(cx, |open, cx| {
                    *open = true;
                    cx.notify();
                });
            }))
            .into_any_element()
    }
}

pub fn switcher(
    accounts: Entity<AccountView>,
    trigger: Button,
    anchor: Anchor,
    mouse_button: MouseButton,
    scale: f32,
    palette: Palette,
) -> Switcher {
    let id = match mouse_button {
        MouseButton::Right => "navigation-accounts",
        _ => "mine-accounts",
    };
    let owner = accounts.clone();
    let menu = Popover::new(id)
        .anchor(anchor)
        .offset(px(6. * scale))
        .mouse_button(mouse_button)
        .bg(rgb(palette.popover))
        .trigger_style(StyleRefinement::default().w_full())
        .trigger(trigger)
        .p_1()
        .content(move |_, window, cx| account_menu(accounts.read(cx), scale, palette, window, cx));
    Switcher {
        menu,
        accounts: owner,
        right_click: mouse_button == MouseButton::Right,
    }
}

use super::{Action, Manager, Scene, View, ControlStyle, Memo, surface, Prompt};

#[derive(PartialEq)]
struct Menu(Manager<Purpose>);
impl Scene for Menu {
    type Event = Action<Purpose>;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(Self::Event) + Copy + 'static) -> View {
        self.0.switcher(ctx, send)
    }
}

fn switch(identity: Identity, window: &mut Window, cx: &mut gpui_kit::App) {
    if let Err(error) = application(cx)
        .accounts()
        .and_then(|store| AccountChanges::switch(store.as_ref(), None, identity, cx))
    {
        window.push_notification(format!("无法切换账号：{error}"), cx);
    }
}

fn account_menu(
    accounts: &AccountView,
    scale: f32,
    palette: Palette,
    window: &Window,
    cx: &Context<PopoverState>,
) -> Div {
    let viewport = window.viewport_size();
    let weak = cx.weak_entity();
    let mut model = accounts.model();
    model.device = None;
    div()
        .w(px(288. * scale).min((viewport.width - px(40. * scale)).max(px(1.))))
        .child(
            div()
                .id("account-choices")
                .max_h(viewport.height * 0.72)
                .overflow_y_scroll()
                .child(ui_kit::ui::page::scaled_content(
                    scale,
                    surface(("switcher", cx.entity_id()), Menu(model), move |event, window, cx| {
                        if weak.update(cx, |state, cx| state.dismiss(window, cx)).is_err() {
                            return;
                        }
                        match event {
                            Action::Add => super::open_add_account(window, cx),
                            Action::Manage => window
                                .dispatch_action(Box::new(OpenSettings::Section(Section::Accounts)), cx),
                            Action::Switch(None) => super::confirm(
                                "游客模式",
                                Prompt::Guest,
                                window,
                                cx,
                                |window, cx| switch(Identity::Guest, window, cx),
                            ),
                            Action::Switch(uid) => switch(super::identity(uid), window, cx),
                            _ => {}
                        }
                    })
                    .palette(palette),
                )),
        )
}
