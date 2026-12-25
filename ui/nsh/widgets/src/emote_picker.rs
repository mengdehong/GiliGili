use crate::{controls::selection, rich_text::emote, tokens::*};
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Image {
        source: String,
        label: String,
        large: bool,
    },
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Pack(usize),
    Item(usize),
}

pub fn picker(
    packs: &[Pack],
    selected: usize,
    items: Vec<Choice>,
    disabled: bool,
    choose: impl Fn(Selection) + 'static,
) -> View {
    let choose = Rc::new(choose);
    let Some(pack) = packs.get(selected) else {
        return view().child(text("暂无可用表情").text_color(MUTED));
    };
    let select = choose.clone();
    let (width, height) = match items.first() {
        Some(Choice::Text(_)) => (136., 32.),
        Some(Choice::Image { large: true, .. }) => (56., 58.),
        _ => (36., 36.),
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
            text(pack.name.clone())
                .text_size(px(13.))
                .text_color(MUTED)
                .number_of_lines(1),
        )
        .child(
            list(
                move || count.div_ceil(columns.get()),
                move |at| {
                    let select = select.clone();
                    let items = items.clone();
                    dynamic(move || {
                        let cols = columns.get();
                        let start = at.index() * cols;
                        view().flex_row().w_full().h(px(height)).children(
                            items
                                .iter()
                                .enumerate()
                                .skip(start)
                                .take(cols)
                                .map(|(index, item)| {
                                    let select = select.clone();
                                    let (name, content) = match item {
                                        Choice::Image {
                                            source,
                                            label,
                                            large,
                                        } => (
                                            label,
                                            emote(
                                                source.clone(),
                                                label.clone(),
                                                if *large { 44. } else { 26. },
                                            )
                                            .into_element(),
                                        ),
                                        Choice::Text(label) => (
                                            label,
                                            text(label.clone())
                                                .text_color(INK)
                                                .text_size(px(14.))
                                                .number_of_lines(1)
                                                .into_element(),
                                        ),
                                    };
                                    view()
                                        .w(relative(1. / cols as f32))
                                        .h_full()
                                        .role(AccessibilityRole::Button)
                                        .label(name.clone())
                                        .tooltip(
                                            text(name.clone()).text_size(px(13.)).text_color(INK),
                                        )
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .hover(|s| s.bg(HOVER))
                                        .disabled(disabled)
                                        .on_press(move || {
                                            if !disabled {
                                                select(Selection::Item(index))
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
        .child(
            scroll()
                .horizontal()
                .h(px(36.))
                .child(
                    view()
                        .flex_row()
                        .children(packs.iter().enumerate().map(|(i, pack)| {
                            let choose = choose.clone();
                            let active = i == selected;
                            view()
                                .min_w(px(40.))
                                .h(px(34.))
                                .px(px(5.))
                                .rounded(px(5.))
                                .items_center()
                                .justify_center()
                                .role(AccessibilityRole::Tab)
                                .label(pack.name.clone())
                                .tooltip(text(pack.name.clone()).text_size(px(13.)).text_color(INK))
                                .accessibility_state(move || selection(active))
                                .when(active, |v| v.bg(SELECTION))
                                .hover(|s| s.bg(HOVER))
                                .on_press(move || choose(Selection::Pack(i)))
                                .child(match &pack.cover {
                                    Some(url) => {
                                        emote(url.clone(), pack.name.clone(), 24.).into_element()
                                    }
                                    None => text(pack.name.clone())
                                        .text_color(INK)
                                        .text_size(px(13.))
                                        .into_element(),
                                })
                        })),
                ),
        )
}

#[derive(Clone, PartialEq, Eq)]
pub enum Panel {
    Loading,
    Failed(String),
    Ready {
        packs: Vec<Pack>,
        selected: usize,
        items: Vec<Choice>,
        disabled: bool,
    },
}

pub fn popover(
    anchor: ElementRef,
    width: Signal<f32>,
    panel: Panel,
    choose: impl Fn(Selection) + 'static,
    close: impl Fn() + Copy + 'static,
    retry: impl Fn() + 'static,
) -> impl IntoElement {
    let body = match panel {
        Panel::Loading => {
            crate::status::Notice::Loading.inline(computed(ControlStyle::default), "正在加载表情…")
        }
        Panel::Failed(message) => crate::status::Notice::Error.action(
            computed(ControlStyle::default),
            message,
            "重试",
            || false,
            retry,
        ),
        Panel::Ready {
            packs,
            selected,
            items,
            disabled,
        } => picker(&packs, selected, items, disabled, choose),
    };
    overlay()
        .anchor(&anchor)
        .align(Align::Start)
        .offset(px(4.))
        .margin(px(6.))
        .on_press_outside(move |_: &Point<Points>| close())
        .on_cancel(close)
        .child(
            body.w(move || px(width.get().clamp(180., 420.)))
                .bg(POPOVER),
        )
}
