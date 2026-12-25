use super::*;

#[derive(Clone, PartialEq)]
pub enum FieldKind {
    Text,
    Action(&'static str),
    Regex,
    Number(&'static str),
    Keywords(Vec<String>),
}

#[derive(Clone, PartialEq)]
pub struct Editor {
    pub title: &'static str,
    pub help: &'static str,
    pub placeholder: &'static str,
    pub enabled: bool,
    pub kind: FieldKind,
    pub error: Option<String>,
}

pub enum Edit {
    Submit(String),
    Remove(String),
}

impl Editor {
    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        initial: String,
        changed: impl Fn(&str) + 'static,
        send: impl Fn(Edit) + Copy + 'static,
    ) -> View {
        let Self {
            title,
            help,
            placeholder,
            enabled,
            kind,
            error,
        } = self;
        let input = element_ref();
        let draft = signal(initial);
        let focused = signal(false);
        let dirty = signal(false);
        let keywords = matches!(kind, FieldKind::Keywords(_));
        let action = if let FieldKind::Action(label) = kind {
            Some(label)
        } else {
            None
        };
        let commit = move |s: &str| {
            if enabled && (!keywords || !s.trim().is_empty()) {
                dirty.set(false);
                send(Edit::Submit(s.to_owned()));
            }
        };
        let edit = field(
            ctx,
            title,
            placeholder,
            u32::MAX,
            input,
            draft,
            move || focused.get(),
            move || enabled,
        )
        .h(px(34.))
        .auto_correct(false)
        .auto_capitalize(nsh_core::AutoCapitalize::None)
        .keyboard_type(if matches!(kind, FieldKind::Number(_)) {
            nsh_core::KeyboardType::Number
        } else {
            nsh_core::KeyboardType::Default
        })
        .submit_behavior(nsh_core::SubmitBehavior::Submit)
        .on_focus(move || focused.set(true))
        .on_change(move |s: &str| {
            draft.set(s.to_owned());
            dirty.set(true);
            changed(s)
        })
        .on_submit(move |s: &str| commit(s))
        .on_blur(move || {
            focused.set(false);
            if action.is_none() && !keywords && dirty.get_untracked() {
                commit(&draft.get_untracked());
            }
        });
        let note = if help.is_empty() {
            controls::RowNote::Subtitle(None)
        } else {
            controls::RowNote::Help(title, help)
        };
        let number = matches!(kind, FieldKind::Number(_));
        let content = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .when(number, |v| v.w(px(136.)))
            .when(!number, |v| v.flex_1())
            .child(edit)
            .children(action.map(|label| {
                button(
                    ctx,
                    None,
                    label,
                    ButtonVariant::Outlined,
                    || false,
                    || false,
                    move || enabled,
                    move || commit(&draft.get_untracked()),
                )
                .h(px(32.))
            }))
            .children(if let FieldKind::Number(unit) = kind {
                Some(text(unit).text_color(tokens::MUTED).text_size(px(13.)))
            } else {
                None
            });
        let mut row = view().w_full().child(controls::control_row(
            ctx,
            None,
            title,
            note,
            content,
            move || focused.get(),
            !number,
        ));
        if let Some(message) = error {
            row = row.child(when(
                move || !dirty.get(),
                move || {
                    text(message.clone())
                        .text_size(px(12.))
                        .text_color(tokens::status::DANGER)
                        .px(px(16.))
                },
            ));
        }
        if let FieldKind::Keywords(words) = kind
            && !words.is_empty()
        {
            let count = words.len();
            let words = stored(words);
            row = row.child(
                list(count, move |pos| {
                    view()
                        .h(px(34.))
                        .px(px(16.))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            text(move || {
                                words.with(|values| {
                                    values.get(pos.index()).cloned().unwrap_or_default()
                                })
                            })
                            .flex_1()
                            .min_w_0()
                            .number_of_lines(1)
                            .text_color(tokens::INK)
                            .text_size(px(13.)),
                        )
                        .child(
                            button(
                                ctx,
                                None,
                                "移除",
                                ButtonVariant::Ghost,
                                || false,
                                || false,
                                move || enabled,
                                move || {
                                    if let Some(word) =
                                        words.with(|values| values.get(pos.index()).cloned())
                                    {
                                        send(Edit::Remove(word));
                                    }
                                },
                            )
                            .h(px(30.))
                            .label(move || {
                                words.with(|values| {
                                    format!(
                                        "移除关键词 {}",
                                        values.get(pos.index()).map_or("", String::as_str)
                                    )
                                })
                            }),
                        )
                })
                .w_full()
                .h(px(34. * count.min(6) as f32))
                .estimated_item_size(px(34.)),
            );
        }
        row
    }
}
