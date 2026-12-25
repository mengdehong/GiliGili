use crate::{
    focus::{focus_chrome, reveal_focused},
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub type Keycaps = Vec<Vec<String>>;

#[derive(Clone, PartialEq)]
pub struct Group {
    pub heading: &'static str,
    pub rows: Vec<(&'static str, Keycaps)>,
}

impl Group {
    pub fn new(heading: &'static str) -> Self {
        Self {
            heading,
            rows: Vec::new(),
        }
    }

    pub fn bindings<'a>(
        heading: &'static str,
        rows: impl IntoIterator<Item = (&'static str, Vec<&'a str>)>,
        format: impl Fn(&[&str]) -> Keycaps,
    ) -> Self {
        let mut merged: Vec<(&'static str, Vec<&str>)> = Vec::new();
        for (label, keys) in rows.into_iter().filter(|(_, keys)| !keys.is_empty()) {
            if let Some((_, row)) = merged.iter_mut().find(|(name, _)| *name == label) {
                row.extend(keys);
            } else {
                merged.push((label, keys));
            }
        }
        Self {
            heading,
            rows: merged
                .into_iter()
                .map(|(label, keys)| (label, format(&keys)))
                .collect(),
        }
    }

    pub fn add(&mut self, label: &'static str, keys: Keycaps) {
        if let Some((_, current)) = self.rows.iter_mut().find(|(name, _)| *name == label) {
            current.extend(keys);
        } else {
            self.rows.push((label, keys));
        }
    }
}

pub fn keycaps(keys: Keycaps, size: f32) -> View {
    let mut caps = view()
        .flex_row()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(px(4.))
        .min_w_0();
    if keys.is_empty() {
        return caps.child(text("未绑定").text_color(tokens::MUTED).text_size(px(size)));
    }
    for (i, chord) in keys.into_iter().enumerate() {
        if i > 0 {
            caps = caps.child(text("/").text_color(tokens::MUTED).text_size(px(size)));
        }
        caps = caps.child(view().flex_row().items_center().gap(px(3.)).children(
            chord.into_iter().map(move |key| {
                view()
                    .min_w(px(24.))
                    .min_h(px(size + 11.))
                    .px(px(5.))
                    .justify_center()
                    .items_center()
                    .rounded(px(tokens::radius::XS))
                    .border_1()
                    .border_color(tokens::hairline_strong)
                    .bg(|| tokens::INK.rgba().opacity(0.045))
                    .child(text(key).text_size(px(size)).text_color(tokens::INK))
            }),
        ));
    }
    caps
}

pub fn guide(
    ctx: Memo<impl ControlContext>,
    groups: Vec<Group>,
    focused: impl Fn(usize) -> bool + Copy + 'static,
    dismiss: Option<impl Fn() + Copy + 'static>,
) -> View {
    let wide = signal(false);
    let mut start = 0;
    view()
        .w_full()
        .gap(px(16.))
        .on_layout(move |bounds: &Bounds<Points>| {
            wide.set(bounds.size.width.0 >= 628.);
        })
        .children(
            groups
                .into_iter()
                .filter(|g| !g.rows.is_empty())
                .map(move |group| {
                    let base = start;
                    start += group.rows.len();
                    view()
                        .w_full()
                        .gap(px(4.))
                        .child(
                            view()
                                .border_b_1()
                                .border_color(tokens::hairline)
                                .pb(px(5.))
                                .child(
                                    text(group.heading)
                                        .text_size(move || px(ctx.get().controls().typography.meta))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens::MUTED),
                                ),
                        )
                        .child(dynamic(move || {
                            let count = if wide.get() { 2 } else { 1 };
                            let ty = ctx.get().controls().typography;
                            view()
                                .gap(px(3.))
                                .children(group.rows.chunks(count).enumerate().map(|(i, items)| {
                                    let row =
                                        view().flex_row().gap(px(20.)).items_center().children(
                                            items.iter().enumerate().map(|(j, (name, keys))| {
                                                let index = base + i * count + j;
                                                let target = view()
                                                    .flex_1()
                                                    .flex_row()
                                                    .min_w_0()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(6.))
                                                    .min_h(px(28.))
                                                    .child(
                                                        view().flex_1().min_w_0().child(
                                                            text(*name)
                                                                .text_size(px(ty.label))
                                                                .text_color(tokens::INK),
                                                        ),
                                                    )
                                                    .child(keycaps(keys.clone(), ty.badge));
                                                if let Some(close) = dismiss {
                                                    let active = move || focused(index);
                                                    let anchor = reveal_focused(ctx, active);
                                                    focus_chrome(
                                                        target
                                                            .on_press(close)
                                                            .element_ref(&anchor)
                                                            .min_h(px(40.)),
                                                        ctx,
                                                        active,
                                                        || false,
                                                        tokens::radius::SM,
                                                    )
                                                } else {
                                                    target
                                                }
                                            }),
                                        );
                                    row.children((items.len() < count).then(|| view().flex_1()))
                                }))
                        }))
                }),
        )
}
