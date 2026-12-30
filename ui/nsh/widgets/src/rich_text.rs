use crate::{icons::*, tokens::*};
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkIcon {
    Search,
    Link,
    Video,
    Comment,
}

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
        icon: Option<LinkIcon>,
        action: A,
    },
}

impl<A> Run<A> {
    pub fn link(label: impl Into<String>, action: A) -> Self {
        Self::Link {
            label: label.into(),
            icon: None,
            action,
        }
    }

    pub fn link_with_icon(label: impl Into<String>, icon: Option<LinkIcon>, action: A) -> Self {
        Self::Link {
            label: label.into(),
            icon,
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
    let margin = if size >= 28. { 2. } else { 1. };
    view()
        .size(px(size))
        .mx(px(margin))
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

pub(crate) fn emote_side(font: f32, large: bool) -> f32 {
    font * if large { 2.4 } else { 1.25 }
}

pub(crate) fn paragraph_line_height(font: f32, large: bool) -> f32 {
    line_height_for(font, large).max(font * 1.56)
}

pub fn line_height_for(font: f32, has_large_emote: bool) -> f32 {
    if has_large_emote {
        (emote_side(font, true) + 6.).max(font * 1.45)
    } else {
        font * 1.45
    }
}

pub fn join_mention_prefix(label: &str) -> String {
    if let Some(rest) = label.strip_prefix('@')
        && rest.chars().next().is_some_and(|ch| !ch.is_whitespace())
    {
        return format!("@\u{2060}{rest}");
    }
    label.to_owned()
}

pub fn paragraph<A: Clone + 'static>(
    runs: impl IntoIterator<Item = Run<A>>,
    font: f32,
    selectable: bool,
    activate: impl Fn(A) + 'static,
) -> Text {
    let activate = Rc::new(activate);
    let runs: Vec<_> = runs.into_iter().collect();
    let has_large_emote = runs
        .iter()
        .any(|run| matches!(run, Run::Emote { large: true, .. }));
    let line_height = paragraph_line_height(font, has_large_emote);
    text("")
        .text_color(INK)
        .text_size(px(font))
        .line_height(px(line_height))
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
                    emote(source, label, emote_side(font, large)).into_element()
                }
            }
            Run::Link {
                label,
                icon: link_icon,
                action,
            } => {
                let activate = activate.clone();
                let trigger = move || activate(action.clone());
                let inline_icon = |glyph: &'static str, size: f32, ml: f32, mr: f32| {
                    let trigger = trigger.clone();
                    view()
                        .size(px(size))
                        .ml(px(ml))
                        .mr(px(mr))
                        .align_middle()
                        .items_center()
                        .justify_center()
                        .on_press(trigger)
                        .child(icon(glyph, size, || ACCENT.rgba()))
                };
                let label = join_mention_prefix(&label);
                match link_icon {
                    Some(LinkIcon::Search) => {
                        let span = text(label).text_color(ACCENT).on_press(trigger.clone());
                        text("")
                            .child(span)
                            .child(inline_icon(SEARCH, (font * 0.72).max(10.), 1.5, 1.))
                            .into_element()
                    }
                    Some(kind) => {
                        let glyph = match kind {
                            LinkIcon::Link => LINK,
                            LinkIcon::Video => PLAY,
                            LinkIcon::Comment => COMMENT,
                            LinkIcon::Search => SEARCH,
                        };
                        let span = text(label).text_color(ACCENT).on_press(trigger.clone());
                        text("")
                            .child(inline_icon(glyph, (font * 0.78).max(11.), 0., 2.))
                            .child(span)
                            .into_element()
                    }
                    None => text(label)
                        .text_color(ACCENT)
                        .on_press(trigger)
                        .into_element(),
                }
            }
        }))
}

pub(crate) fn limit_lines(
    body: Text,
    lines: u32,
    line_height: impl Fn() -> f32 + 'static,
    expanded: Signal<bool>,
    more: Signal<bool>,
) -> Text {
    let sample = signal(None::<(Size<Points>, f32)>);
    body.number_of_lines(move || {
        if expanded.get() {
            0
        } else if sample.get().is_some() {
            lines
        } else {
            lines.saturating_add(1)
        }
    })
    .on_layout(move |bounds: &Bounds<Points>| {
        let size = bounds.size;
        let height = line_height();
        if expanded.get_untracked() {
            sample.set(Some((size, height)));
            more.set(false);
            return;
        }
        match sample.get_untracked() {
            Some((previous, line)) if previous.width == size.width && line == height => {
                more.set(size.height < previous.height);
            }
            Some(_) => {
                sample.set(None);
                more.set(false);
            }
            None => {
                let near_limit = size.height.0 + 1. >= height * lines as f32;
                after_answer(move || sample.set(near_limit.then_some((size, height))));
            }
        }
    })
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
    let body = body.line_height(px(line_height));
    if lines == 0 && !forced {
        return view().min_w_0().child(body);
    }
    let more = signal(forced);
    let body = if forced {
        body.number_of_lines(move || if expanded.get() { 0 } else { lines })
    } else {
        limit_lines(body, lines, move || line_height, expanded, more)
    };
    let toggle = Rc::new(toggle);
    let visible = move || expanded.get() || more.get();
    view().min_w_0().child(body).child(when(visible, move || {
        let toggle = toggle.clone();
        view().flex_row().pt(px(2.)).child(
            view()
                .test_id(&format!("comment-expand-{id}"))
                .role(AccessibilityRole::Button)
                .label(move || {
                    if expanded.get() {
                        "收起"
                    } else {
                        "展开全文"
                    }
                })
                .accessibility_state(move || AccessibilityState {
                    expanded: Some(expanded.get()),
                    ..Default::default()
                })
                .flex_row()
                .items_center()
                .gap(px(2.))
                .hit_slop(EdgeInsets {
                    top: px(8.),
                    bottom: px(8.),
                    left: px(4.),
                    right: px(12.),
                })
                .on_press(move || toggle())
                .child(dynamic(move || {
                    let is_expanded = expanded.get();
                    let tint = if is_expanded { MUTED } else { ACCENT };
                    let glyph = if is_expanded {
                        CHEVRON_UP
                    } else {
                        CHEVRON_DOWN
                    };
                    let label_text = if is_expanded {
                        "收起"
                    } else {
                        "展开全文"
                    };
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            text(label_text)
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(tint),
                        )
                        .child(icon(glyph, 12., move || tint.rgba()))
                })),
        )
    }))
}
