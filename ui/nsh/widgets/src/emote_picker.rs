use super::{Action, Data, Emote, Notice, Style};
use crate::{rich_text::emote, tokens::*};
use nsh_core::prelude::*;
use std::rc::Rc;

fn picker(items: Vec<Emote>, disabled: bool, choose: impl Fn(&Emote) + Copy + 'static) -> View {
    let (width, height) = if items.first().is_some_and(|item| item.image.is_none()) {
        (136., 32.)
    } else {
        (36., 36.)
    };
    let columns = signal(1usize);
    let items = Rc::new(items);
    let count = items.len();
    view()
        .w_full()
        .rounded(px(8.))
        .bg(POPOVER)
        .border_1()
        .border_color(BORDER)
        .p(px(6.))
        .gap(px(4.))
        .child(
            text("直播表情")
                .text_size(px(13.))
                .text_color(MUTED)
                .number_of_lines(1),
        )
        .child(
            list(
                move || count.div_ceil(columns.get()),
                move |at| {
                    let items = items.clone();
                    dynamic(move || {
                        let cols = columns.get();
                        let start = at.index() * cols;
                        view().flex_row().w_full().h(px(height)).children(
                            items.iter().skip(start).take(cols).map(|item| {
                                let name = item.label.clone();
                                let content = match &item.image {
                                    Some(url) => {
                                        emote(url.clone(), name.clone(), 26.).into_element()
                                    }
                                    None => text(name.clone())
                                        .text_color(INK)
                                        .text_size(px(14.))
                                        .number_of_lines(1)
                                        .into_element(),
                                };
                                let item = item.clone();
                                view()
                                    .w(relative(1. / cols as f32))
                                    .h_full()
                                    .role(AccessibilityRole::Button)
                                    .label(name.clone())
                                    .tooltip(text(name).text_size(px(13.)).text_color(INK))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .hover(|s| s.bg(HOVER))
                                    .disabled(disabled)
                                    .on_press(move || {
                                        if !disabled {
                                            choose(&item)
                                        }
                                    })
                                    .child(content)
                            }),
                        )
                    })
                },
            )
            .estimated_item_size(px(height))
            .h(px(180.))
            .w_full()
            .on_layout(move |b: &Bounds<Points>| {
                columns.set((b.size.width.0 / width).floor().max(1.) as usize)
            }),
        )
}

pub(super) fn popover(
    style: Style,
    anchor: ElementRef,
    width: Signal<f32>,
    panel: Data<Vec<Emote>>,
    disabled: bool,
    choose: impl Fn(&Emote) + Copy + 'static,
    send: impl Fn(Action) + Copy + 'static,
) -> impl IntoElement {
    let body = match panel {
        Data::Loading => Notice::Loading.inline(style, "正在加载表情…"),
        Data::Failed(message) => Notice::Error.action(
            style,
            message,
            "重试",
            || false,
            move || send(Action::Retry),
        ),
        Data::Ready(items) => picker(items, disabled, choose),
    };
    overlay()
        .anchor(&anchor)
        .align(Align::Start)
        .offset(px(4.))
        .margin(px(6.))
        .on_press_outside(move |_: &Point<Points>| send(Action::Close))
        .on_cancel(move || send(Action::Close))
        .child(
            body.w(move || px(width.get().clamp(180., 420.)))
                .bg(POPOVER),
        )
}
