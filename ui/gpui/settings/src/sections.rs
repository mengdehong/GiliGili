use gpui_kit::{Context, Div, FontWeight, div, prelude::*};
use ui_kit::ui::{
    Palette,
    page::{underline_tab, underline_tabs},
    rem,
};

use crate::{Section, SettingsEvent, SettingsView};

pub(super) fn tabs(active: Section, palette: Palette, cx: &Context<SettingsView>) -> Option<Div> {
    let tabs = active.category().tabs();
    if tabs.is_empty() {
        return None;
    }
    let controls = underline_tabs("settings-tabs")
        .gap_x_5()
        .children(tabs.iter().copied().map(|tab| {
            underline_tab(tab.label(), tab.label(), active == tab, palette)
                .px_0()
                .text_size(rem(16.))
                .font_weight(FontWeight::BOLD)
                .on_click(cx.listener(move |_, _, _, cx| {
                    if active != tab {
                        cx.emit(SettingsEvent::SelectSection(tab));
                    }
                }))
        }));
    Some(
        div()
            .w_full()
            .border_b_1()
            .border_color(palette.panel_border())
            .child(controls),
    )
}
