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
    Swatches {
        labels: Vec<String>,
        colors: Vec<(u32, u32, u32)>,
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
        let stacked = stacked || matches!(control, Control::Swatches { .. });
        let row = match control {
            Control::Update(info) => return info.view(ctx, title, send),
            Control::Toggle(checked) => controls::switch_row(
                ctx,
                None,
                title,
                note,
                focus,
                move || checked,
                allowed,
                move || send(usize::from(!checked)),
            ),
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
            .on_press(move || send(0)),
            control => {
                let group = view().flex_row().items_center().flex_wrap().gap(px(5.));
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
                    .h(px(30.))
                };
                let trailing = match control {
                    Control::Swatches {
                        labels,
                        colors,
                        selected,
                    } => segments(
                        title,
                        labels,
                        move || selected.unwrap_or(usize::MAX),
                        true,
                        true,
                        |i| {
                            let color = colors.get(i).copied().unwrap_or_default();
                            swatch(move || color)
                        },
                        allowed,
                        move |i, current| {
                            if !current {
                                send(i)
                            }
                        },
                    ),
                    Control::Choice { labels, selected } => segments(
                        title,
                        labels,
                        move || selected.unwrap_or(usize::MAX),
                        stacked,
                        false,
                        |_| view(),
                        allowed,
                        move |i, current| {
                            if !current {
                                send(i)
                            }
                        },
                    ),
                    Control::Picker {
                        labels,
                        selected,
                        value,
                        action: extra,
                    } => {
                        let index = labels.len();
                        let select = picker(ctx, title, value, labels, selected, enabled, send);
                        if let Some(label) = extra {
                            group.child(select).child(action(label, index))
                        } else {
                            select
                        }
                    }
                    Control::Pickers(fields) => {
                        let mut offset = 0;
                        group.children(fields.into_iter().map(move |field| {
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
                                .child(picker(
                                    ctx,
                                    field.label,
                                    field.value,
                                    field.labels,
                                    field.selected,
                                    enabled,
                                    move |i| send(start + i),
                                ))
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
                            .size(px(30.))
                        };
                        group
                            .rounded(px(6.))
                            .bg(tokens::INPUT)
                            .children(reset.map(|label| action(label, 2)))
                            .child(step(false, decrease))
                            .child(
                                view()
                                    .min_w(px(58.))
                                    .items_center()
                                    .child(text(value).text_size(px(13.)).text_color(tokens::INK)),
                            )
                            .child(step(true, increase))
                    }
                    Control::Value(value) => {
                        group.child(text(value).text_color(tokens::MUTED).text_size(px(13.)))
                    }
                    Control::Checks(checks) => group.children(checks.into_iter().enumerate().map(
                        move |(i, (label, checked))| {
                            controls::check_button(
                                ctx,
                                label,
                                || false,
                                move || checked,
                                allowed,
                                move || send(i),
                            )
                        },
                    )),
                    Control::Actions(actions) => group.children(
                        actions
                            .into_iter()
                            .enumerate()
                            .map(move |(i, label)| action(label, i)),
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
                    Control::Toggle(_) | Control::Entry { .. } | Control::Update(_) => view(),
                };
                controls::control_row(ctx, None, title, note, trailing, focus, stacked)
            }
        };
        view()
            .w_full()
            .when(nested, |v| v.pl(px(20.)))
            .child(
                row.test_id(title)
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
    footer: Option<&'static str>,
    change: impl Fn(usize, usize) + Copy + 'static,
) -> View {
    let stacked = ctx.get_untracked().controls().safe_width < 540.;
    let count = rows.len();
    let entries = rows.into_iter().enumerate().map(move |(i, item)| {
        let content = item.view(ctx, stacked, move |value| change(i, value));
        content.children((i + 1 < count).then(divider))
    });
    if title.is_some() {
        section(ctx, title, entries, footer, || false).pt(px(0.))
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
    let trigger = button(
        ctx,
        Some(icons::CHEVRON_DOWN),
        value,
        ButtonVariant::Outlined,
        || false,
        move || open.get(),
        move || enabled && count > 0,
        move || open.set(!open.get_untracked()),
    )
    .focusable(true)
    .label(title)
    .element_ref(&anchor)
    .h(px(32.))
    .on_key_down(move |e: &KeyEvent| match e.key.as_str() {
        "Escape" => close(),
        "Enter" if open.get_untracked() => pick(index.get_untracked()),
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
            .h(px(30.))
        };
        let title = view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(icons::icon(icons::BRAND_MARK, 32., || {
                tokens::ACCENT.rgba()
            }))
            .child(
                text(name)
                    .text_color(tokens::INK)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                text(format!("v{}", self.version))
                    .text_size(px(12.))
                    .text_color(tokens::MUTED),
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
            .p(px(12.))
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
