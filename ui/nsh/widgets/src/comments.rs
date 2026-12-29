use crate::{
    controls::{
        SegmentedControl, SegmentedItem, pill_button, render_icon_button, segment_thumb_layer,
        selection,
    },
    focus,
    icons::*,
    status::Notice,
    tokens::*,
};
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::rc::Rc;

const DOWN: &str = include_str!("../../../../assets/icons/iconoir/thumbs-down.svg");
const DISLIKED: &str = include_str!("../../../../assets/icons/iconoir/thumbs-down-solid.svg");

fn label(s: impl IntoReactive<SharedString>, size: f32, color: Tone) -> Text {
    text(s).text_size(px(size)).text_color(color)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Hot,
    Latest,
    Mine,
    Refresh,
}

pub fn sort_button(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    if ctx.get_untracked().controls().layout == ControlLayout::Tv {
        return pill_button(ctx, None, title, focused, active, press);
    }
    let desktop = ctx.get_untracked().controls().layout == ControlLayout::Desktop;
    let scale = move || ctx.get().controls().typography.body / 14.;
    let is_focused = move || focus::shows_focus(ctx.get(), focused());
    view()
        .relative()
        .h(move || px(if desktop { 22. * scale() } else { 26. }))
        .px(move || px(if desktop { 10. * scale() } else { 8. }))
        .items_center()
        .justify_center()
        .rounded(px(radius::SM))
        .border(move || {
            px(if is_focused() {
                focus::focus_border_width(ctx.get())
            } else {
                0.
            })
        })
        .border_color(move || {
            if is_focused() {
                FOCUS_RING.rgba()
            } else {
                transparent()
            }
        })
        .bg(move || {
            if is_focused() && !active() {
                FOCUS_SURFACE.rgba()
            } else {
                transparent()
            }
        })
        .hover(move |s| {
            s.bg(move || {
                if active() {
                    transparent()
                } else {
                    INK.rgba().opacity(0.04)
                }
            })
        })
        .hit_slop(move || {
            if ctx.get().controls().layout == ControlLayout::Phone {
                EdgeInsets {
                    top: px(9.),
                    bottom: px(9.),
                    left: px(2.),
                    right: px(2.),
                }
            } else {
                EdgeInsets::default()
            }
        })
        .role(AccessibilityRole::Button)
        .label(title)
        .on_press(press)
        .active(|v| v.opacity(0.75))
        .child(when(active, || segment_thumb_layer(radius::SM)))
        .child(dynamic(move || {
            let is_active = active();
            text(title)
                .text_size(move || px(if desktop { 12.5 * scale() } else { 12.5 }))
                .font_weight(if is_active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if is_active {
                        ACCENT.rgba()
                    } else if is_focused() {
                        INK.rgba()
                    } else {
                        MUTED.rgba()
                    }
                })
        }))
}

pub enum Toolbar {
    Full(Reactive<SharedString>),
    Inline,
    SortOnly,
}

pub fn toolbar(
    ctx: Memo<impl ControlContext>,
    selected: impl Fn() -> Tool + Copy + 'static,
    mine: impl Fn() -> bool + Copy + 'static,
    toolbar: Toolbar,
    focus: impl Fn() -> Option<Tool> + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    tap: impl Fn(Tool) + Copy + 'static,
) -> View {
    let style = ctx.get().controls();
    let desktop = style.layout == ControlLayout::Desktop;
    let compact = style.layout != ControlLayout::Tv;
    let scale = style.typography.body / 14.;
    let inline = !matches!(toolbar, Toolbar::Full(_)) && compact;
    let sort_control = dynamic(move || {
        let mut items = vec![
            (
                Tool::Hot,
                if inline { "最热" } else { "热门" },
                "comment-sort-hot",
            ),
            (Tool::Latest, "最新", "comment-sort-new"),
        ];
        if mine() {
            items.push((Tool::Mine, "我的", "comment-mine"));
        }
        if desktop && !inline {
            return view()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .children(items.into_iter().map(|(tool, title, id)| {
                    let is_selected = move || selected() == tool;
                    let button = view()
                        .test_id(id)
                        .h(px(24. * scale))
                        .px(px(8. * scale))
                        .rounded(px(radius::SM))
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Tab)
                        .label(title)
                        .accessibility_state(move || AccessibilityState {
                            disabled: busy(),
                            ..selection(is_selected())
                        })
                        .bg(move || {
                            if is_selected() {
                                SELECTION.rgba()
                            } else {
                                transparent()
                            }
                        })
                        .hover(move |v| {
                            v.bg(move || {
                                if is_selected() {
                                    SELECTION.rgba()
                                } else {
                                    HOVER.rgba()
                                }
                            })
                        })
                        .active(|v| v.opacity(0.76))
                        .on_press(move || {
                            if !busy() {
                                tap(tool);
                            }
                        })
                        .child(
                            text(title)
                                .text_size(px(12. * scale))
                                .font_weight(if is_selected() {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(move || {
                                    if is_selected() {
                                        ACCENT.rgba()
                                    } else {
                                        MUTED.rgba()
                                    }
                                })
                                .number_of_lines(1),
                        );
                    focus::focus_ring_only(button, ctx, move || focus() == Some(tool), radius::SM)
                }))
                .into_element();
        }
        let seg_items = items
            .into_iter()
            .map(|(_, title, id)| SegmentedItem::new(title).with_test_id(id))
            .collect();
        let tool_for = |index| match index {
            0 => Tool::Hot,
            1 => Tool::Latest,
            _ => Tool::Mine,
        };
        SegmentedControl::new()
            .compact(true)
            .view(
                ctx,
                seg_items,
                move || match selected() {
                    Tool::Hot => Some(0),
                    Tool::Latest => Some(1),
                    Tool::Mine => Some(2),
                    Tool::Refresh => None,
                },
                move |index| focus() == Some(tool_for(index)),
                move || !busy(),
                move |index| tap(tool_for(index)),
            )
            .into_element()
    });
    let count = match toolbar {
        Toolbar::Full(count) => Some(count),
        Toolbar::Inline => None,
        Toolbar::SortOnly => return view().flex_none().child(sort_control),
    };
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .px(px(if desktop || inline { 0. } else { 12. }))
        .when(desktop && !inline, |v| v.justify_end().py(px(space::XS)))
        .when(compact && !desktop && !inline, |v| {
            v.py(px(7.))
                .border_b(move || px(1. / pixel_ratio().max(1.)))
                .border_color(BORDER)
        })
        .gap(px(space::XS))
        .child(sort_control)
        .child(count.map(|count| {
            let has_count = count.clone();
            when(
                move || compact || !has_count.get().is_empty(),
                move || {
                    label(
                        count.clone(),
                        if desktop {
                            style.typography.meta
                        } else if compact {
                            12.
                        } else {
                            16.
                        },
                        MUTED,
                    )
                    .min_w_0()
                    .when(!desktop, |v| v.flex_1())
                },
            )
        }))
        .child((desktop && !inline).then(|| view().w(px(1.)).h(px(14. * scale)).bg(BORDER)))
        .child(
            render_icon_button(
                ctx,
                REFRESH,
                "刷新评论",
                if desktop {
                    Some(23. * scale)
                } else {
                    compact.then_some(30.)
                },
                move || focus() == Some(Tool::Refresh),
                || false,
                move || !busy(),
                move || tap(Tool::Refresh),
            )
            .test_id("comment-refresh"),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Author,
    Like,
    Dislike,
    Reply,
    More,
    Thread,
}

impl Action {
    fn button(self, selected: bool) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Like if selected => ("like", LIKED, "取消点赞"),
            Self::Like => ("like", THUMB, "点赞"),
            Self::Dislike if selected => ("dislike", DISLIKED, "取消点踩"),
            Self::Dislike => ("dislike", DOWN, "点踩"),
            Self::Reply => ("reply", UNDO, "回复"),
            Self::More => ("more", MORE_HORIZ, "更多操作"),
            Self::Thread => ("thread", COMMENT, "查看回复"),
            Self::Author => ("author", PROFILE, "作者主页"),
            Self::Open => ("open", CHEVRON_RIGHT, "打开"),
        }
    }
}

pub struct Card {
    pub id: String,
    pub author: String,
    pub avatar: Option<String>,
    pub badges: Vec<String>,
    pub level: Option<crate::space::Level>,
    pub medal: Option<(String, u32)>,
    pub author_liked: bool,
    pub meta: String,
    pub quote: Option<View>,
    pub media: Option<View>,
    pub previews: Option<View>,
    pub thread_label: Option<String>,
    pub reply: bool,
    pub replying: Option<Memo<bool>>,
    pub accessible_label: Option<String>,
    body: AnyElement,
    actions: Vec<(Action, String, bool)>,
}

impl Card {
    pub fn new(id: impl ToString, author: impl Into<String>, body: impl IntoElement) -> Self {
        Self {
            id: id.to_string(),
            author: author.into(),
            body: body.into_element(),
            avatar: None,
            badges: vec![],
            level: None,
            medal: None,
            author_liked: false,
            meta: String::new(),
            quote: None,
            media: None,
            previews: None,
            thread_label: None,
            reply: false,
            replying: None,
            accessible_label: None,
            actions: vec![],
        }
    }
    pub fn action(mut self, kind: Action, caption: impl Into<String>, selected: bool) -> Self {
        self.actions.push((kind, caption.into(), selected));
        self
    }
    pub fn render(
        self,
        ctx: Memo<impl ControlContext>,
        focused: impl Fn() -> bool + Copy + 'static,
        action_focus: impl Fn(Action) -> bool + Copy + 'static,
        activate: impl Fn(Action) + 'static,
    ) -> View {
        let style = ctx.get_untracked().controls();
        let desktop = style.layout == ControlLayout::Desktop;
        let phone = style.layout == ControlLayout::Phone;
        let tv = style.layout == ControlLayout::Tv;
        let scale = style.typography;
        let size = if self.reply {
            24.
        } else if phone {
            34.
        } else {
            32.
        } * if tv { 1.24 } else { 1. };
        let act = Rc::new(activate);
        let on = {
            let act = act.clone();
            move |kind| {
                let act = act.clone();
                move || act(kind)
            }
        };
        let has_more = self.actions.iter().any(|a| a.0 == Action::More);
        let action_size = if phone || tv {
            Some(40.)
        } else {
            has_more.then_some(style.scale.button)
        };
        let avatar = view()
            .size(px(size))
            .flex_none()
            .rounded(px(size / 2.))
            .overflow_hidden()
            .items_center()
            .justify_center()
            .bg(CHROME)
            .on_press(on(Action::Author))
            .child(icon(PROFILE, size * 0.8, || MUTED.rgba()))
            .child(self.avatar.map(|src| {
                image(ImageSrc::from(src))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
            }));
        if desktop || phone {
            let replying = move || self.replying.is_some_and(|r| r.get());
            let mut row_actions = Vec::new();
            let mut more_action = false;
            let mut thread_action: Option<String> = None;
            for (kind, caption, selected) in self.actions {
                match kind {
                    Action::More => more_action = true,
                    Action::Thread => thread_action = Some(caption),
                    _ => row_actions.push((kind, caption, selected)),
                }
            }
            let has_thread = thread_action.is_some();
            let has_previews = self.previews.is_some();
            let author_badges = view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(if phone { 5. } else { 6. }))
                .child(
                    label(self.author.clone(), if phone { 14. } else { 13.5 }, INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .min_w_0()
                        .flex_shrink(1.)
                        .number_of_lines(1)
                        .on_press(on(Action::Author)),
                )
                .children(self.badges.into_iter().map(|badge| {
                    let prominent =
                        matches!(badge.as_str(), "UP" | "置顶" | "指定评论" | "指定回复");
                    view()
                        .rounded(px(radius::XS))
                        .when(prominent, |v| v.px(px(4.)).py(px(1.)).bg(SELECTION))
                        .child(label(
                            badge,
                            if phone { 11. } else { 11.5 },
                            if prominent { ACCENT } else { MUTED },
                        ))
                }))
                .child(self.level.map(|level| level.view(10.5)))
                .child(self.medal.map(|(name, level)| {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(3.))
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(radius::XS))
                        .bg(SURFACE)
                        .border(move || px(1. / pixel_ratio().max(1.)))
                        .border_color(BORDER)
                        .child(label(name, 10.5, MUTED).number_of_lines(1))
                        .child(
                            label(level.to_string(), 10.5, INK)
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1),
                        )
                }));
            let more_size = if phone { 32. } else { style.scale.button };
            let more_button = more_action.then(|| {
                let button = view()
                    .test_id(&format!("comment-more-{}", self.id))
                    .absolute()
                    .right(px(-6.))
                    .top(px((20. - more_size) / 2.))
                    .size(px(more_size))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::SM))
                    .when(phone, |v| {
                        v.hit_slop(EdgeInsets {
                            top: px(6.),
                            bottom: px(6.),
                            left: px(6.),
                            right: px(6.),
                        })
                    })
                    .role(AccessibilityRole::Button)
                    .label("更多操作")
                    .tooltip(crate::controls::icon_hint("更多操作"))
                    .on_press(on(Action::More))
                    .child(icon(MORE_HORIZ, if phone { 16. } else { 15. }, || {
                        MUTED.rgba()
                    }));
                focus::focus_chrome(
                    button,
                    ctx,
                    move || action_focus(Action::More),
                    || false,
                    radius::SM,
                )
            });
            let author_row = view()
                .relative()
                .w_full()
                .min_h(px(20.))
                .flex_row()
                .items_center()
                .when(more_action, |v| v.pr(px(more_size - 6.)))
                .child(author_badges)
                .child((!self.meta.is_empty()).then(|| {
                    label(self.meta, if phone { 12. } else { 11.5 }, MUTED)
                        .ml(px(5.))
                        .max_w(relative(0.43))
                        .number_of_lines(1)
                }))
                .child(more_button);
            let avatar_gap = px(if phone { 10. } else { 12. });
            let mut content = view()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(author_row.mb(px(1.)))
                .child(self.quote)
                .child(self.body)
                .child(self.media);
            let inline_author_liked = desktop && self.author_liked;
            if !row_actions.is_empty() || inline_author_liked {
                let author_name = self.author.clone();
                let ops = view()
                    .w_full()
                    .pt(px(1.))
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(if phone { 4. } else { 2. }))
                    .children(row_actions.into_iter().map(|(kind, caption, selected)| {
                        let (key, glyph, title) = kind.button(selected);
                        let title = match kind {
                            Action::Reply => format!("回复 {author_name}"),
                            _ => title.to_owned(),
                        };
                        let highlighted = move || selected || (kind == Action::Reply && replying());
                        let tint = move || {
                            if highlighted() {
                                ACCENT.rgba()
                            } else {
                                MUTED.rgba()
                            }
                        };
                        let caption = if kind == Action::Reply {
                            "回复".to_owned()
                        } else {
                            caption
                        };
                        let first_like = kind == Action::Like;
                        let button = view()
                            .test_id(&format!("comment-{key}-{}", self.id))
                            .role(AccessibilityRole::Button)
                            .tooltip(crate::controls::icon_hint(title.clone()))
                            .label(title)
                            .accessibility_state(move || selection(highlighted()))
                            .flex_row()
                            .items_center()
                            .when(phone && first_like, |v| {
                                v.justify_start()
                                    .min_w(px(40.))
                                    .h(px(24.))
                                    .ml(-avatar_gap)
                                    .pl(avatar_gap - px(style.scale.focus_border))
                                    .pr(px(6.))
                            })
                            .when(phone && !first_like, |v| {
                                v.justify_center().min_w(px(30.)).h(px(24.)).px(px(4.))
                            })
                            .when(desktop && first_like, |v| {
                                v.justify_start().pl_0().pr(px(6.)).h(px(24.))
                            })
                            .when(desktop && !first_like, |v| {
                                v.justify_center().min_w(px(26.)).px_0().h(px(24.))
                            })
                            .gap(px(4.))
                            .hit_slop(EdgeInsets {
                                top: px(if phone { 8. } else { 5. }),
                                bottom: px(if phone { 8. } else { 5. }),
                                left: px(if first_like { 4. } else { 2. }),
                                right: px(2.),
                            })
                            .on_press(on(kind))
                            .child(icon(glyph, if phone { 15.5 } else { 14.5 }, tint))
                            .child((!caption.is_empty()).then(|| {
                                text(caption)
                                    .text_size(px(if phone { 12.5 } else { 12. }))
                                    .text_color(tint)
                            }));
                        focus::focus_chrome(
                            button,
                            ctx,
                            move || action_focus(kind),
                            || false,
                            radius::SM,
                        )
                    }))
                    .child(inline_author_liked.then(|| {
                        view()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(radius::XS))
                            .bg(HOVER)
                            .child(label("UP 主点赞", 11., MUTED))
                    }));
                content = content.child(ops);
            }
            if phone && self.author_liked {
                content = content.child(
                    view().flex_row().child(
                        view()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(radius::XS))
                            .bg(HOVER)
                            .child(label("UP 主觉得很赞", 11., MUTED)),
                    ),
                );
            }
            if let Some(caption) = thread_action {
                let text_label = self.thread_label.unwrap_or_else(|| {
                    if caption.is_empty() {
                        "查看回复".to_owned()
                    } else {
                        format!("查看 {caption} 条回复")
                    }
                });
                let thread_btn = view()
                    .test_id(&format!("comment-thread-{}", self.id))
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .h(px(if phone { 26. } else { 22. }))
                    .hit_slop(EdgeInsets {
                        top: px(4.),
                        bottom: px(4.),
                        left: px(4.),
                        right: px(6.),
                    })
                    .pl_0()
                    .pr(px(6.))
                    .rounded(px(radius::SM))
                    .role(AccessibilityRole::Button)
                    .label(text_label.clone())
                    .on_press(on(Action::Thread))
                    .child(label(text_label, 12.5, ACCENT).number_of_lines(1))
                    .child(icon(
                        if has_previews || phone {
                            CHEVRON_RIGHT
                        } else {
                            CHEVRON_DOWN
                        },
                        12.,
                        || ACCENT.rgba(),
                    ));
                let thread_entry = focus::focus_chrome(
                    thread_btn,
                    ctx,
                    move || action_focus(Action::Thread),
                    || false,
                    radius::SM,
                );
                if let Some(previews) = self.previews {
                    content = content.child(
                        view()
                            .test_id(&format!("comment-previews-{}", self.id))
                            .w_full()
                            .border_l(px(2.))
                            .border_color(BORDER)
                            .pl(px(10.))
                            .py(px(2.))
                            .gap(px(4.))
                            .on_press(on(Action::Thread))
                            .child(previews)
                            .child(view().flex_row().items_center().child(thread_entry)),
                    );
                } else {
                    content = content.child(view().flex_row().items_center().child(thread_entry));
                }
            }
            let item = view()
                .w_full()
                .px(px(if phone { 12. } else { 14. }))
                .pt(px(if self.reply { 8. } else { 12. }))
                .pb(px(if self.reply {
                    8.
                } else if has_thread {
                    10.
                } else {
                    11.
                }))
                .flex_row()
                .gap(avatar_gap)
                .role(AccessibilityRole::Button)
                .label(self.accessible_label.unwrap_or(self.author))
                .on_press(on(Action::Open))
                .accessibility_state(move || selection(focused()))
                .when(more_action, |v| {
                    v.on_context_menu(move |_: &ContextMenuEvent| act(Action::More))
                })
                .child(avatar)
                .child(content);
            return focus::focus_chrome(item, ctx, focused, replying, radius::SM);
        }
        let author = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .child(
                label(self.author.clone(), scale.label, INK)
                    .font_weight(FontWeight::MEDIUM)
                    .min_w_0()
                    .flex_shrink(1.)
                    .number_of_lines(1)
                    .on_press(on(Action::Author)),
            )
            .children(self.badges.into_iter().map(|badge| {
                let prominent = matches!(badge.as_str(), "UP" | "置顶" | "指定评论" | "指定回复");
                view()
                    .rounded(px(3.))
                    .when(prominent, |v| v.px(px(3.)).bg(active_fill_rgba))
                    .child(label(
                        badge,
                        scale.badge,
                        if prominent { ACCENT } else { MUTED },
                    ))
            }))
            .child(self.level.map(|level| level.view(scale.badge)))
            .child((phone && !self.meta.is_empty()).then(|| view().flex_1().min_w_0()))
            .child((!self.meta.is_empty()).then(|| label(self.meta, scale.meta, MUTED)));
        let head = view()
            .gap(px(5.))
            .min_w_0()
            .child(author)
            .child(self.quote)
            .child(self.body);
        let mut content = view()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(head)
            .child(self.media);
        let avatar_gap = px(10.);
        if !self.actions.is_empty() {
            content = content.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(3.))
                    .children(self.actions.into_iter().map(|(kind, caption, selected)| {
                        let (key, glyph, title) = kind.button(selected);
                        let title = match kind {
                            Action::Thread if !caption.is_empty() => {
                                format!("查看 {caption} 条回复")
                            }
                            Action::Reply => format!("回复 {}", self.author),
                            _ => title.to_owned(),
                        };
                        let tint = if selected { ACCENT } else { MUTED };
                        let button = view()
                            .test_id(&format!("comment-{key}-{}", self.id))
                            .role(AccessibilityRole::Button)
                            .tooltip(crate::controls::icon_hint(title.clone()))
                            .label(title)
                            .accessibility_state(move || selection(selected))
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .min_w(px(action_size.unwrap_or(28.)))
                            .h(px(action_size.unwrap_or(22.)))
                            .justify_center()
                            .px(px(3.))
                            .when(phone && kind == Action::Like, |v| {
                                v.justify_start()
                                    .ml(-avatar_gap)
                                    .pl(avatar_gap - px(style.scale.focus_border))
                            })
                            .on_press(on(kind))
                            .child(icon(
                                glyph,
                                if phone || tv {
                                    scale.body.max(16.)
                                } else {
                                    scale.body
                                },
                                move || tint.rgba(),
                            ))
                            .child((!caption.is_empty()).then(|| label(caption, scale.meta, tint)));
                        focus::focus_chrome(
                            button,
                            ctx,
                            move || action_focus(kind),
                            || false,
                            radius::SM,
                        )
                    })),
            );
        }
        let item = view()
            .w_full()
            .px(px(if phone { 12. } else { 2. }))
            .pt(px(if self.reply { 7. } else { 11. }))
            .pb(px(if phone && has_more {
                4.
            } else if self.reply {
                7.
            } else {
                11.
            }))
            .flex_row()
            .gap(avatar_gap)
            .role(AccessibilityRole::Button)
            .label(self.accessible_label.unwrap_or(self.author))
            .on_press(on(Action::Open))
            .accessibility_state(move || selection(focused()))
            .when(has_more, |v| {
                v.on_context_menu(move |_: &ContextMenuEvent| act(Action::More))
            })
            .child(avatar)
            .child(content);
        focus::focus_chrome(item, ctx, focused, || false, radius::SM)
    }
}

pub fn thumbnail_size(single: bool, size: Option<(u32, u32)>, side: f32) -> (f32, f32) {
    if !single {
        return (side, side);
    }
    let Some((width, height)) = size.filter(|&(w, h)| w > 0 && h > 0) else {
        return (180., 180.);
    };
    let ratio = height as f32 / width as f32;
    if ratio > 2.2 {
        (148., 220.)
    } else if ratio < 0.36 {
        (256., 92.)
    } else {
        let w = 256_f32.min(220. / ratio).max(96.);
        (w, w * ratio)
    }
}

pub fn pictures(
    images: impl IntoIterator<Item = (String, (f32, f32), Option<&'static str>)>,
    open: impl Fn(usize) + 'static,
) -> View {
    let open = Rc::new(open);
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(6.))
        .children(
            images
                .into_iter()
                .enumerate()
                .map(|(index, (src, (w, h), badge))| {
                    let open = open.clone();
                    let failed = signal(false);
                    view()
                        .w(px(w))
                        .h(px(h))
                        .max_w_full()
                        .rounded(px(8.))
                        .bg(RAISED)
                        .overflow_hidden()
                        .role(AccessibilityRole::Button)
                        .label(format!("查看第 {} 张图片", index + 1))
                        .test_id(&format!("reply-picture-{index}"))
                        .items_center()
                        .justify_center()
                        .on_press(move || open(index))
                        .child(
                            image(ImageSrc::from(src))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ResizeMode::Cover)
                                .on_error(move |_: &str| failed.set(true)),
                        )
                        .child(badge.map(|tag| {
                            view()
                                .absolute()
                                .right(px(5.))
                                .bottom(px(5.))
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(radius::XS))
                                .bg(move || BG.rgba().opacity(0.72))
                                .child(label(tag, 10.5, INK))
                        }))
                        .child(when(failed, || label("查看原图", 14., ACCENT)))
                }),
        )
}

pub fn feed<K: std::hash::Hash>(
    count: impl IntoReactive<usize>,
    key: impl Fn(usize) -> K + 'static,
    render: impl Fn(usize) -> Option<View> + 'static,
) -> List {
    let render = Rc::new(render);
    list(count, move |at| {
        let render = render.clone();
        view().w_full().child(dynamic(move || render(at.index())))
    })
    .key_at(key)
    .min_h_0()
    .flex_1()
    .estimated_item_size(px(154.))
}

pub fn drawer(
    header: View,
    rows: List,
    editor: impl IntoElement,
    overlay: impl IntoElement,
) -> View {
    view()
        .absolute()
        .inset_0()
        .bg(BG)
        .overflow_hidden()
        .test_id("comment-detail")
        .child(header)
        .child(rows)
        .child(editor)
        .child(overlay)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Empty,
    Error(String),
}

pub fn status(
    ctx: Memo<impl ControlContext>,
    state: Status,
    focused: impl Fn() -> bool + Copy + 'static,
    retry: impl Fn() + 'static,
) -> View {
    match state {
        Status::Loading => Notice::Loading.inline(ctx, "正在加载评论…"),
        Status::Empty => Notice::Empty.inline(ctx, "暂无评论"),
        Status::Error(message) => Notice::Error.action(ctx, message, "重试", focused, retry),
    }
}
