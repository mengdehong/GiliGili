use super::*;
use crate::{icons, sheet, shortcuts};

#[derive(Clone, PartialEq)]
pub struct Picker {
    pub label: &'static str,
    pub value: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

#[derive(Clone, PartialEq)]
pub enum Control {
    Update(Update),
    Repository {
        feedback: &'static str,
    },
    Swatches {
        labels: Vec<String>,
        colors: Vec<(u32, u32, u32)>,
        expanded: bool,
        changed: bool,
        selected: Option<usize>,
    },
    Toggle(bool),
    Checks(Vec<(&'static str, bool)>),
    Choice {
        labels: Vec<String>,
        selected: Option<usize>,
    },
    Picker {
        labels: Vec<String>,
        selected: Option<usize>,
        value: String,
        action: Option<&'static str>,
    },
    Pickers(Vec<Picker>),
    Step {
        value: String,
        decrease: bool,
        increase: bool,
        reset: Option<&'static str>,
    },
    Entry {
        value: String,
        tooltip: Option<String>,
        warning: bool,
    },
    Value(String),
    Actions(Vec<&'static str>),
    AnnotatedActions(String, Vec<&'static str>),
    Binding {
        keys: shortcuts::Keycaps,
        editable: bool,
        modified: bool,
    },
    Danger {
        action: &'static str,
        message: &'static str,
    },
}

impl Control {
    pub fn entry(value: impl Into<String>) -> Self {
        Self::Entry {
            value: value.into(),
            tooltip: None,
            warning: false,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Row {
    pub title: &'static str,
    pub help: &'static str,
    pub control: Control,
    pub enabled: bool,
    pub nested: bool,
    pub status: Option<String>,
    pub subtitle: Option<String>,
}

fn chip(
    label: impl Into<String>,
    selected: bool,
    enabled: bool,
    sample: Option<View>,
    press: impl Fn() + 'static,
) -> View {
    let label = label.into();
    let ink = move || {
        if selected {
            tokens::ACCENT
        } else {
            tokens::INK
        }
        .rgba()
    };
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(move || {
            if selected {
                tokens::ACCENT.rgba().opacity(0.18)
            } else {
                tokens::BORDER.rgba()
            }
        })
        .bg(move || {
            if selected {
                tokens::ACCENT.rgba().opacity(0.14)
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(tokens::HOVER))
        .focusable(true)
        .focus_visible(|s| s.border_color(tokens::FOCUS_RING))
        .role(AccessibilityRole::Button)
        .accessibility_state(move || controls::selection(selected))
        .label(label.clone())
        .disabled(!enabled)
        .on_press(press)
        .children(selected.then(|| icons::icon(icons::DONE, 12., ink)))
        .children(sample)
        .child(
            text(label)
                .text_size(px(12.))
                .text_color(ink)
                .number_of_lines(1),
        )
}

pub(crate) fn desktop_switch(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    note: impl Into<controls::RowNote>,
    checked: bool,
    enabled: bool,
    press: impl Fn() + 'static,
) -> View {
    let track = view()
        .w(px(28.))
        .h(px(16.))
        .p(px(2.))
        .rounded(px(8.))
        .bg(move || {
            if checked {
                tokens::ACCENT.rgba().opacity(0.7)
            } else {
                tokens::MUTED.rgba().opacity(0.22)
            }
        })
        .child(
            view()
                .size(px(12.))
                .rounded(px(6.))
                .ml(px(if checked { 12. } else { 0. }))
                .bg(move || {
                    if checked {
                        tokens::ON_ACCENT.rgba()
                    } else {
                        tokens::MUTED.rgba().opacity(0.58)
                    }
                }),
        );
    controls::control_row(ctx, None, title, note, track, || false, false)
        .px(px(14.))
        .min_h(px(44.))
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || controls::switch_state(checked, false, enabled))
        .focusable(true)
        .focus_visible(|s| s.border_color(tokens::FOCUS_RING))
        .disabled(!enabled)
        .opacity(if enabled { 1. } else { 0.55 })
        .on_press(move || {
            if enabled {
                press()
            }
        })
}

fn repository(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    feedback: &'static str,
    send: impl Fn(usize) + Copy + 'static,
) -> View {
    let link = |label: &'static str, glyph, i| {
        button(
            ctx,
            glyph,
            label,
            ButtonVariant::Outlined,
            || false,
            || false,
            || true,
            move || send(i),
        )
        .max_h(px(22.))
        .px(px(6.))
        .gap(px(4.))
        .focusable(true)
        .child(icons::icon(
            include_str!("../../../../../assets/icons/iconoir/open-new-window.svg"),
            12.,
            || tokens::INK.rgba(),
        ))
    };
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_wrap()
        .min_h(px(44.))
        .px(px(16.))
        .gap(px(6.))
        .child(text(title).text_size(px(12.)).text_color(tokens::MUTED))
        .child(
            view()
                .flex_row()
                .gap(px(6.))
                .child(link(feedback, None, 0))
                .child(link("Star", Some(icons::STAR), 1)),
        )
}

fn choice_track(
    title: &'static str,
    labels: Vec<String>,
    selected: Option<usize>,
    stacked: bool,
    enabled: bool,
    send: impl Fn(usize) + Copy + 'static,
) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(2.))
        .p(px(1.))
        .border_1()
        .border_color(tokens::BORDER)
        .rounded(px(6.))
        .bg(|| tokens::INK.rgba().opacity(0.035))
        .when(stacked, |v| v.max_w_full())
        .when(!stacked, |v| v.max_w(px(440.)))
        .children(labels.into_iter().enumerate().map(move |(i, label)| {
            let active = selected == Some(i);
            view()
                .h(px(24.))
                .px(px(8.))
                .rounded(px(4.))
                .justify_center()
                .bg(move || {
                    if active {
                        tokens::INK.rgba().opacity(0.045)
                    } else {
                        tokens::transparent()
                    }
                })
                .hover(|s| s.bg(tokens::HOVER))
                .focusable(true)
                .focus_visible(|s| s.bg(tokens::SELECTION))
                .role(AccessibilityRole::Button)
                .label(label.clone())
                .disabled(!enabled)
                .accessibility_state(move || controls::selection(active))
                .test_id(&format!("{title}-option-{i}"))
                .on_press(move || {
                    if !active {
                        send(i)
                    }
                })
                .child(
                    text(label)
                        .number_of_lines(1)
                        .text_size(px(12.))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { tokens::INK } else { tokens::MUTED }),
                )
        }))
}

impl Row {
    pub fn new(title: &'static str, control: Control) -> Self {
        Self {
            title,
            help: "",
            control,
            enabled: true,
            nested: false,
            status: None,
            subtitle: None,
        }
    }

    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        stacked: bool,
        change: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let Self {
            title,
            help,
            enabled,
            control,
            status,
            subtitle,
            nested,
        } = self;
        let note = if help.is_empty() {
            controls::RowNote::Subtitle(subtitle.map(Into::into))
        } else {
            controls::RowNote::Help(title, help)
        };
        let active = signal(false);
        let focus = move || active.get();
        let allowed = move || enabled;
        let send = move |index| {
            if enabled {
                change(index)
            }
        };
        let row = match control {
            Control::Update(info) => return info.view(ctx, title, send),
            Control::Repository { feedback } => {
                return repository(ctx, title, feedback, send);
            }
            Control::Swatches {
                labels,
                colors,
                selected,
                expanded,
                changed,
            } => {
                let count = labels.len();
                let glyph = if expanded {
                    icons::CHEVRON_UP
                } else {
                    icons::CHEVRON_DOWN
                };
                return view()
                    .w_full()
                    .px(px(16.))
                    .py(px(8.))
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(labels.into_iter().zip(colors).enumerate().map(
                        move |(i, (label, color))| {
                            let sample = swatch(move || color).w(px(28.)).h(px(14.));
                            chip(
                                label,
                                selected == Some(i),
                                enabled,
                                Some(sample),
                                move || {
                                    if selected != Some(i) {
                                        send(i);
                                    }
                                },
                            )
                        },
                    ))
                    .child(view().flex_1())
                    .child(
                        button(
                            ctx,
                            Some(glyph),
                            "微调配色",
                            ButtonVariant::Ghost,
                            || false,
                            move || changed,
                            allowed,
                            move || send(count),
                        )
                        .focusable(true)
                        .px(px(6.))
                        .gap(px(4.))
                        .max_h(px(28.)),
                    );
            }
            Control::Toggle(checked) => {
                desktop_switch(ctx, title, note, checked, enabled, move || {
                    send(usize::from(!checked))
                })
            }
            Control::Entry {
                value,
                tooltip,
                warning,
            } => controls::control_row(
                ctx,
                None,
                title,
                note,
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        text(value)
                            .number_of_lines(1)
                            .text_size(px(13.))
                            .text_color(if warning {
                                tokens::status::WARNING
                            } else {
                                tokens::MUTED
                            }),
                    )
                    .child(icons::icon(icons::CHEVRON_RIGHT, 15., || {
                        tokens::META.rgba()
                    })),
                focus,
                stacked,
            )
            .map(move |row| {
                if let Some(message) = tooltip {
                    row.tooltip(
                        view()
                            .max_w(px(320.))
                            .p(px(10.))
                            .rounded(px(8.))
                            .bg(tokens::POPOVER)
                            .child(text(message).text_size(px(13.)).text_color(tokens::INK)),
                    )
                } else {
                    row
                }
            })
            .role(AccessibilityRole::Button)
            .focusable(true)
            .on_press(move || send(0)),
            control => {
                let group = view().flex_row().items_center().flex_wrap().gap(px(4.));
                let action = move |caption: &'static str, index: usize| {
                    button(
                        ctx,
                        None,
                        caption,
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        allowed,
                        move || send(index),
                    )
                    .h(px(28.))
                    .px(px(8.))
                    .focusable(true)
                };
                let trailing = match control {
                    Control::Choice { labels, selected } => {
                        choice_track(title, labels, selected, stacked, enabled, send)
                    }
                    Control::Picker {
                        labels,
                        selected,
                        value,
                        action: extra,
                    } => {
                        let index = labels.len();
                        let select =
                            picker(ctx, title, value, labels, selected, enabled, send).w(px(154.));
                        if let Some(label) = extra {
                            group.child(select).child(action(label, index))
                        } else {
                            select
                        }
                    }
                    Control::Pickers(fields) => {
                        let mut offset = 0;
                        group
                            .gap(px(8.))
                            .children(fields.into_iter().map(move |field| {
                                let start = offset;
                                offset += field.labels.len();
                                view()
                                    .flex_row()
                                    .gap(px(6.))
                                    .items_center()
                                    .child(
                                        text(field.label)
                                            .text_color(tokens::MUTED)
                                            .text_size(px(13.)),
                                    )
                                    .child(
                                        picker(
                                            ctx,
                                            field.label,
                                            field.value,
                                            field.labels,
                                            field.selected,
                                            enabled,
                                            move |i| send(start + i),
                                        )
                                        .w(px(82.)),
                                    )
                            }))
                    }
                    Control::Step {
                        value,
                        decrease,
                        increase,
                        reset,
                    } => {
                        let step = move |plus: bool, available: bool| {
                            let label = if plus { "增大" } else { "减小" };
                            button(
                                ctx,
                                None,
                                if plus { "+" } else { "−" },
                                ButtonVariant::Ghost,
                                || false,
                                || false,
                                move || enabled && available,
                                move || send(usize::from(plus)),
                            )
                            .label(format!("{label}{title}"))
                            .focusable(true)
                            .focus_visible(|s| s.border_color(tokens::FOCUS_RING))
                            .p(px(0.))
                            .size(px(28.))
                        };
                        group
                            .child(view().children(reset.map(|label| {
                                controls::render_icon_button(
                                    ctx,
                                    icons::REFRESH,
                                    label,
                                    Some(26.),
                                    || false,
                                    || false,
                                    allowed,
                                    move || send(2),
                                )
                                .focusable(true)
                            })))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(tokens::BORDER)
                                    .bg(tokens::CHROME)
                                    .child(step(false, decrease))
                                    .child(
                                        view()
                                            .min_w(px(66.))
                                            .h(px(28.))
                                            .justify_center()
                                            .items_center()
                                            .border_l_1()
                                            .border_r_1()
                                            .border_color(tokens::BORDER)
                                            .child(
                                                text(value)
                                                    .text_size(px(12.))
                                                    .text_color(tokens::INK),
                                            ),
                                    )
                                    .child(step(true, increase)),
                            )
                    }
                    Control::Value(value) => {
                        group.child(text(value).text_color(tokens::MUTED).text_size(px(13.)))
                    }
                    Control::Checks(checks) => group
                        .when(stacked, |v| v.max_w_full())
                        .when(!stacked, |v| v.max_w(px(440.)))
                        .children(checks.into_iter().enumerate().map(
                            move |(i, (label, checked))| {
                                chip(label, checked, enabled, None, move || send(i))
                                    .role(AccessibilityRole::Switch)
                                    .accessibility_state(move || {
                                        controls::switch_state(checked, false, enabled)
                                    })
                            },
                        )),
                    Control::Actions(actions) => group.children(
                        actions
                            .into_iter()
                            .enumerate()
                            .map(move |(i, label)| action(label, i)),
                    ),
                    Control::AnnotatedActions(hint, actions) => group
                        .gap(px(8.))
                        .max_w(px(420.))
                        .child(text(hint).text_size(px(12.)).text_color(tokens::MUTED))
                        .children(
                            actions
                                .into_iter()
                                .enumerate()
                                .map(move |(i, label)| action(label, i).max_h(px(22.))),
                        ),
                    Control::Binding {
                        keys,
                        editable,
                        modified,
                    } => group
                        .children(modified.then(|| action("恢复默认", 1)))
                        .child(
                            view()
                                .when(editable, |v| {
                                    v.role(AccessibilityRole::Button)
                                        .label(format!("录制{title}的快捷键"))
                                        .on_press(move || send(0))
                                })
                                .child(shortcuts::keycaps(keys, 12.)),
                        ),
                    Control::Danger {
                        action: label,
                        message,
                    } => {
                        let confirm = signal(false);
                        group.child(dynamic(move || {
                            if confirm.get() {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        text(message).text_size(px(13.)).text_color(tokens::MUTED),
                                    )
                                    .child(button(
                                        ctx,
                                        None,
                                        "取消",
                                        ButtonVariant::Outlined,
                                        || false,
                                        || false,
                                        || true,
                                        move || confirm.set(false),
                                    ))
                                    .child(button(
                                        ctx,
                                        None,
                                        "确认",
                                        ButtonVariant::Destructive,
                                        || false,
                                        || false,
                                        allowed,
                                        move || {
                                            confirm.set(false);
                                            send(0);
                                        },
                                    ))
                            } else {
                                button(
                                    ctx,
                                    None,
                                    label,
                                    ButtonVariant::Destructive,
                                    || false,
                                    || false,
                                    allowed,
                                    move || confirm.set(true),
                                )
                            }
                        }))
                    }
                    Control::Toggle(_)
                    | Control::Entry { .. }
                    | Control::Update(_)
                    | Control::Repository { .. }
                    | Control::Swatches { .. } => view(),
                };
                controls::control_row(ctx, None, title, note, trailing, focus, stacked)
            }
        };
        view()
            .w_full()
            .when(nested, |v| v.pl(px(20.)))
            .child(
                row.px(px(14.))
                    .py(px(5.))
                    .test_id(title)
                    .disabled(!enabled)
                    .on_focus(move || active.set(true))
                    .on_blur(move || active.set(false)),
            )
            .children(status.map(|s| {
                text(s)
                    .px(px(16.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .text_color(tokens::status::DANGER)
            }))
    }
}

pub fn panel(
    ctx: Memo<impl ControlContext>,
    title: Option<&'static str>,
    rows: Vec<Row>,
    note: Option<&'static str>,
    change: impl Fn(usize, usize) + Copy + 'static,
) -> View {
    let stacked = ctx.get_untracked().controls().safe_width < 540.;
    let count = rows.len();
    let entries = rows.into_iter().enumerate().map(move |(i, item)| {
        let content = item.view(ctx, stacked, move |value| change(i, value));
        view()
            .w_full()
            .child(content)
            .children((i + 1 < count).then(|| view().w_full().h(px(1.)).bg(tokens::BORDER)))
    });
    if let Some(title) = title {
        view()
            .w_full()
            .gap(px(8.))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .px(px(4.))
                    .child(text(title).text_size(px(12.)).text_color(tokens::MUTED))
                    .children(
                        note.map(|note| text(note).text_size(px(12.)).text_color(tokens::MUTED)),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(tokens::BORDER)
                    .bg(tokens::SURFACE)
                    .children(entries),
            )
    } else {
        view().w_full().children(entries)
    }
}

pub fn choice_list(
    ctx: Memo<impl ControlContext>,
    labels: Stored<Vec<String>>,
    selected: Option<usize>,
    cursor: Signal<usize>,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
    decorate: impl Fn(Position, View) -> View + 'static,
) -> List {
    let count = labels.with(|labels| labels.len());
    let height = move || px(ctx.get().controls().sheet_row_height);
    list(count, move |pos| {
        let row = sheet::option_row(
            ctx,
            None,
            move || labels.with(|l| l.get(pos.index()).cloned().unwrap_or_default()),
            "",
            move || cursor.get() == pos.index(),
            move || selected == Some(pos.index()),
            false,
            enabled,
            move || {
                if enabled() && pos.index() < count {
                    choose(pos.index());
                }
            },
        )
        .h(height);
        decorate(pos, row)
    })
    .flex_1()
    .initial_scroll_index(cursor.get_untracked())
    .estimated_item_size(height)
}

pub fn picker(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    value: String,
    labels: Vec<String>,
    selected: Option<usize>,
    enabled: bool,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    use nsh_core::keymap::{Key, Keystroke};
    let anchor = element_ref();
    let open = signal(false);
    let count = labels.len();
    let labels = stored(labels);
    let room = signal(None::<f32>);
    let close = move || {
        open.set(false);
        anchor.focus();
    };
    let index = signal(selected.unwrap_or_default().min(count.saturating_sub(1)));
    let list_ref = element_ref();
    let pick = move |i| {
        if enabled && i < count {
            close();
            choose(i)
        }
    };
    let trigger = view()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(10.))
        .gap(px(6.))
        .h(px(28.))
        .rounded(px(6.))
        .border_1()
        .border_color(tokens::BORDER)
        .bg(tokens::BG)
        .hover(|s| s.bg(tokens::HOVER))
        .focus_visible(|s| s.border_color(tokens::FOCUS_RING))
        .role(AccessibilityRole::Button)
        .accessibility_state(move || controls::selection(open.get()))
        .disabled(!enabled || count == 0)
        .on_press(move || open.set(!open.get_untracked()))
        .child(
            text(value)
                .min_w_0()
                .flex_1()
                .number_of_lines(1)
                .text_color(tokens::INK)
                .text_size(px(13.)),
        )
        .child(icons::icon(icons::CHEVRON_DOWN, 13., || {
            tokens::MUTED.rgba()
        }))
        .focusable(true)
        .label(title)
        .element_ref(&anchor)
        .capture_keys(nsh_core::KeyCapture::keys(
            [Key::Enter, Key::Up, Key::Down].map(|key| Keystroke {
                key,
                modifiers: Default::default(),
            }),
        ))
        .on_key_down(move |e: &KeyEvent| match e.key.as_str() {
            "Escape" => close(),
            "Enter" if open.get_untracked() => pick(index.get_untracked()),
            "Enter" if enabled && count > 0 => open.set(true),
            "ArrowUp" | "ArrowDown" if count > 0 => {
                open.set(true);
                let next = if e.key == "ArrowUp" {
                    index.get_untracked().saturating_sub(1)
                } else {
                    (index.get_untracked() + 1).min(count - 1)
                };
                index.set(next);
                list_ref.scroll_to_index(next as u32, Percentage(0.5), px(0.), false);
            }
            _ => {}
        });
    trigger.child(when(
        move || open.get(),
        move || {
            let height = move || ctx.get().controls().sheet_row_height;
            let menu = view()
                .w(px(246.))
                .h(move || {
                    px((height() * count as f32 + 8.)
                        .min(340.)
                        .min(room.get().unwrap_or(340.)))
                })
                .child(
                    choice_list(
                        ctx,
                        labels,
                        selected,
                        index,
                        move || enabled,
                        pick,
                        |_, row| row,
                    )
                    .element_ref(&list_ref),
                );
            sheet::anchored_popover(anchor, menu, || px(8.), room, |_| {}, close)
        },
    ))
}

#[derive(Clone, PartialEq)]
pub enum Progress {
    Download(f64),
    Busy,
}

#[derive(Clone, PartialEq)]
pub struct Update {
    pub version: &'static str,
    pub status: String,
    pub failed: bool,
    pub action: Option<&'static str>,
    pub cancel: Option<&'static str>,
    pub notes: bool,
    pub progress: Option<Progress>,
}

impl Update {
    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        name: &'static str,
        send: impl Fn(usize) + Copy + 'static,
    ) -> View {
        let action = move |label: &'static str, variant, index| {
            button(
                ctx,
                None,
                label,
                variant,
                || false,
                || false,
                || true,
                move || send(index),
            )
            .max_h(px(22.))
            .px(px(6.))
            .focusable(true)
        };
        let title = view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(
                view()
                    .size(px(23.))
                    .rounded(px(5.))
                    .bg(rgb(0xf5f6f7))
                    .items_center()
                    .justify_center()
                    .child(icons::icon(icons::BRAND_MARK, 16., || rgb(0x202429))),
            )
            .child(
                text(name)
                    .text_color(tokens::INK)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                view()
                    .px(px(5.))
                    .py(px(2.))
                    .bg(tokens::BG)
                    .rounded(px(4.))
                    .child(
                        text(format!("v{}", self.version))
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::MUTED),
                    ),
            )
            .children(
                self.notes
                    .then(|| action("更新日志", ButtonVariant::Ghost, 2)),
            );
        let progress = self.progress.as_ref().and_then(|p| match p {
            Progress::Download(value) if value.is_finite() => Some(value.clamp(0., 100.) as f32),
            _ => None,
        });
        let status = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                text(self.status)
                    .text_size(px(13.))
                    .text_color(if self.failed {
                        tokens::status::DANGER
                    } else {
                        tokens::MUTED
                    }),
            )
            .children(progress.map(|v| {
                text(format!("{}%", v.floor()))
                    .text_size(px(12.))
                    .text_color(tokens::MUTED)
            }))
            .children(
                self.cancel
                    .map(|label| action(label, ButtonVariant::Outlined, 1)),
            )
            .children(self.action.map(|label| {
                action(
                    label,
                    if matches!(label, "下载更新" | "重启并安装" | "重启应用") {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outlined
                    },
                    0,
                )
            }));
        view()
            .w_full()
            .px(px(16.))
            .py(px(6.))
            .min_h(px(44.))
            .justify_center()
            .gap(px(6.))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(title)
                    .child(status),
            )
            .children(self.progress.map(|_| {
                view()
                    .w_full()
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(tokens::HOVER)
                    .label(if progress.is_some() {
                        "更新下载进度"
                    } else {
                        "正在处理更新"
                    })
                    .child(
                        view()
                            .w(relative(progress.unwrap_or(100.) / 100.))
                            .h_full()
                            .rounded(px(2.))
                            .bg(tokens::ACCENT),
                    )
            }))
    }
}
