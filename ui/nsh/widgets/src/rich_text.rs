use crate::tokens::*;
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run<A> {
    Plain(String),
    Emote {
        source: String,
        label: String,
        large: bool,
    },
    Link {
        label: String,
        action: A,
    },
}

impl<A> Run<A> {
    pub fn link(label: impl Into<String>, action: A) -> Self {
        Self::Link {
            label: label.into(),
            action,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Plain(s) | Self::Emote { label: s, .. } | Self::Link { label: s, .. } => s,
        }
    }

    pub fn action(&self) -> Option<&A> {
        match self {
            Self::Link { action, .. } => Some(action),
            _ => None,
        }
    }
}

pub fn references<A>(plain: &str, resolve: impl Fn(&str) -> Option<A>) -> Vec<Run<A>> {
    let mut runs = Vec::new();
    let mut last = 0;
    let identifier = |c: char| c.is_ascii_alphanumeric() || "_/@.-".contains(c);
    for (at, c) in plain.char_indices() {
        if at < last {
            continue;
        }
        let rest = &plain[at..];
        let end = if c == '#' {
            let Some((topic, _)) = rest[1..].split_once('#') else {
                continue;
            };
            if topic.trim().is_empty() || topic.len() > 256 || topic.contains('\n') {
                continue;
            }
            at + topic.len() + 2
        } else if let Some(rest) = rest.strip_prefix("cv") {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if plain[..at].ends_with(identifier)
                || rest[digits..].starts_with(identifier)
                || rest[..digits].parse::<std::num::NonZeroU64>().is_err()
            {
                continue;
            }
            at + 2 + digits
        } else {
            continue;
        };
        let label = &plain[at..end];
        if let Some(action) = resolve(label) {
            if at > last {
                runs.push(Run::Plain(plain[last..at].to_owned()));
            }
            runs.push(Run::link(label, action));
            last = end;
        }
    }
    if last < plain.len() {
        runs.push(Run::Plain(plain[last..].to_owned()));
    }
    runs
}

pub fn emote(source: String, label: String, size: f32) -> impl IntoElement {
    let failed = signal(false);
    view()
        .size(px(size))
        .copy_text(label.clone())
        .align_middle()
        .items_center()
        .justify_center()
        .child(
            image(ImageSrc::from(source))
                .size_full()
                .label(label.clone())
                .object_fit(ResizeMode::Contain)
                .on_error(move |_: &str| failed.set(true)),
        )
        .child(when(failed, move || {
            text(label.clone())
                .absolute()
                .max_w_full()
                .text_color(MUTED)
                .text_size(px((size / 2.).max(9.)))
                .number_of_lines(2)
        }))
}

pub fn paragraph<A: Clone + 'static>(
    runs: impl IntoIterator<Item = Run<A>>,
    font: f32,
    selectable: bool,
    activate: impl Fn(A) + 'static,
) -> Text {
    let activate = Rc::new(activate);
    text("")
        .text_color(INK)
        .text_size(px(font))
        .line_height(px(font * 1.56))
        .selectable(selectable)
        .children(runs.into_iter().map(move |run| match run {
            Run::Plain(s) => text(s).into_element(),
            Run::Emote {
                source,
                label,
                large,
            } => {
                if source.is_empty() {
                    text(label).into_element()
                } else {
                    emote(source, label, font * if large { 1.65 } else { 1.2 }).into_element()
                }
            }
            Run::Link { label, action } => {
                let activate = activate.clone();
                text(label)
                    .text_color(ACCENT)
                    .underline()
                    .on_press(move || activate(action.clone()))
                    .into_element()
            }
        }))
}

pub fn expandable(
    body: Text,
    id: String,
    lines: u32,
    line_height: f32,
    expanded: Signal<bool>,
    forced: bool,
    toggle: impl Fn() + 'static,
) -> View {
    let more = signal(forced || expanded.get_untracked());
    let body = body
        .line_height(px(line_height))
        .number_of_lines(move || if expanded.get() { 0 } else { lines })
        .when(!forced && lines > 0, |body| {
            body.on_layout(move |bounds: &Bounds<Points>| {
                if !expanded.get_untracked() {
                    more.set(bounds.size.height.0 + 1. >= line_height * lines as f32);
                }
            })
        });
    let toggle = Rc::new(toggle);
    view().min_w_0().child(body).child(when(more, move || {
        let toggle = toggle.clone();
        view()
            .test_id(&format!("comment-expand-{id}"))
            .role(AccessibilityRole::Button)
            .h(px(32.))
            .justify_center()
            .on_press(move || toggle())
            .child(
                text(move || {
                    if expanded.get() {
                        "收起"
                    } else {
                        "展开全文"
                    }
                })
                .text_size(px(13.))
                .text_color(ACCENT),
            )
    }))
}
