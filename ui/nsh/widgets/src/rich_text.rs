use crate::{icons::icon, tokens::*};
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    Before(&'static str),
    After(&'static str),
    Image(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run<A> {
    Plain(String),
    Highlight(String),
    Emote {
        source: String,
        label: String,
        large: bool,
    },
    Link {
        label: String,
        action: A,
        marker: Option<Marker>,
        preview: Option<String>,
    },
}

impl<A> Run<A> {
    pub fn link(label: impl Into<String>, action: A) -> Self {
        Self::Link {
            label: label.into(),
            action,
            marker: None,
            preview: None,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Plain(s)
            | Self::Highlight(s)
            | Self::Emote { label: s, .. }
            | Self::Link { label: s, .. } => s,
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
        .children(runs.into_iter().map(move |run| {
            match run {
                Run::Plain(s) => text(s).into_element(),
                Run::Highlight(s) => text(s)
                    .text_color(ACCENT)
                    .font_weight(FontWeight::MEDIUM)
                    .into_element(),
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
                Run::Link {
                    label,
                    action,
                    marker,
                    preview,
                } => {
                    let activate = activate.clone();
                    let press = activate.clone();
                    let marker_action = action.clone();
                    let marker_view = move |size: f32| {
                        view()
                            .size(px(size))
                            .align_middle()
                            .on_press(move || press(marker_action.clone()))
                    };
                    let open = activate.clone();
                    let destination = action.clone();
                    let mut link = text("")
                        .text_color(ACCENT)
                        .on_press(move || activate(action.clone()));
                    if let Some(hint) = preview {
                        link = link.child(self::preview(label.clone(), hint, move || {
                            open(destination.clone())
                        }));
                    }
                    match marker {
                        Some(Marker::Image(url)) => link
                            .child(marker_view(font).child(image(ImageSrc::from(url)).size_full()))
                            .child(text(label)),
                        Some(Marker::Before(glyph)) => link
                            .child(
                                marker_view(font * 0.9)
                                    .child(icon(glyph, font * 0.9, || ACCENT.rgba())),
                            )
                            .child(text(label)),
                        Some(Marker::After(glyph)) => {
                            link.child(text(label))
                                .child(marker_view(font * 0.72).child(icon(
                                    glyph,
                                    font * 0.72,
                                    || ACCENT.rgba(),
                                )))
                        }
                        None => link.child(text(label).underline()),
                    }
                    .into_element()
                }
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

#[derive(Clone, PartialEq)]
pub struct Preview {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub image: Option<ImageSrc>,
}

type Loader = std::sync::Arc<dyn Fn(&str) -> Option<Preview> + Send + Sync>;

pub fn provide_previews(load: impl Fn(&str) -> Option<Preview> + Send + Sync + 'static) {
    provide_context::<Loader>(std::sync::Arc::new(load))
}

fn preview(label: String, url: String, open: impl Fn() + 'static) -> impl IntoElement {
    use std::time::Duration;
    let result = signal(None::<Preview>);
    let loader = stored(use_context::<Loader>());
    let copied = signal(false);
    let shown = signal(false);
    let inside = signal(false);
    let requested = signal(false);
    let address = url.clone();
    let copy = url.clone();
    overlay()
        .hint(Duration::from_millis(500))
        .hint_open(move || Some(shown.get()))
        .offset(px(4.))
        .margin(px(5.))
        .on_hint_show(move |_: &HintReason| {
            requested.set(true);
            shown.set(true);
            copied.set(false);
            if let Some(load) = loader.get() {
                loader.replace(None);
                let address = address.clone();
                spawn(async move {
                    if let Ok(value) = blocking(move || load(&address)).await {
                        result.set(value);
                    }
                });
            }
        })
        .on_hint_hide(move |_: &HintReason| {
            requested.set(false);
            spawn(async move {
                timer(Duration::from_millis(190)).await;
                if !inside.get_untracked() && !requested.get_untracked() {
                    shown.set(false);
                }
            });
        })
        .on_cancel(move || shown.set(false))
        .child(
            view()
                .test_id("web-preview")
                .w(px(274.))
                .p(px(10.))
                .bg(POPOVER)
                .border_1()
                .border_color(BORDER)
                .rounded(px(7.))
                .gap(px(5.))
                .on_mouse_enter(move |_: &MouseEvent| inside.set(true))
                .on_mouse_leave(move |_: &MouseEvent| {
                    inside.set(false);
                    if !requested.get_untracked() {
                        shown.set(false);
                    }
                })
                .child(dynamic(move || {
                    let data = result.get();
                    let title = data
                        .as_ref()
                        .and_then(|page| page.title.clone())
                        .unwrap_or_else(|| label.clone());
                    let summary = data.as_ref().and_then(|page| page.summary.clone());
                    view()
                        .gap(px(4.))
                        .child(data.and_then(|page| page.image).map(|src| {
                            image(src)
                                .w_full()
                                .h(px(122.))
                                .object_fit(ResizeMode::Contain)
                        }))
                        .child(
                            text(title.clone())
                                .text_color(INK)
                                .text_size(px(14.))
                                .number_of_lines(2),
                        )
                        .child(summary.map(|s| {
                            text(s)
                                .text_color(MUTED)
                                .text_size(px(12.))
                                .number_of_lines(4)
                        }))
                        .child((title != url).then(|| {
                            text(url.clone())
                                .text_color(MUTED)
                                .text_size(px(12.))
                                .number_of_lines(2)
                        }))
                }))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            view()
                                .role(AccessibilityRole::Button)
                                .label("复制链接")
                                .size(px(28.))
                                .items_center()
                                .justify_center()
                                .on_press(move || {
                                    let copy = copy.clone();
                                    spawn(async move {
                                        copied.set(!matches!(
                                            set_clipboard_text(copy).await,
                                            ClipboardWrite::Failed
                                        ));
                                    });
                                })
                                .child(dynamic(move || {
                                    icon(
                                        if copied.get() {
                                            crate::icons::DONE
                                        } else {
                                            crate::icons::COPY
                                        },
                                        16.,
                                        || INK.rgba(),
                                    )
                                })),
                        )
                        .child(
                            view()
                                .role(AccessibilityRole::Button)
                                .label("打开链接")
                                .size(px(28.))
                                .items_center()
                                .justify_center()
                                .on_press(open)
                                .child(icon(crate::icons::SHARE, 16., || INK.rgba())),
                        ),
                ),
        )
}
