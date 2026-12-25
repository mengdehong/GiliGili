use crate::{
    controls::{pill_button, render_icon_button, selection},
    focus,
    icons::*,
    status::Notice,
    tokens::*,
};
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::rc::Rc;

const DOWN: &str = include_str!("../../../../assets/icons/iconoir/thumbs-down.svg");
const LIKED: &str = include_str!("../../../../assets/icons/iconoir/thumbs-up-solid.svg");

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
    focus::focus_ring_only(
        view()
            .h(move || px(if desktop { 18. * scale() } else { 26. }))
            .px(move || px(if desktop { 10. * scale() } else { 8. }))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(title)
            .on_press(press)
            .child(
                text(title)
                    .text_size(move || px(if desktop { 12.5 * scale() } else { 12.5 }))
                    .text_color(move || {
                        if !active() {
                            MUTED.rgba()
                        } else if desktop {
                            ACCENT.rgba()
                        } else {
                            INK.rgba()
                        }
                    }),
            ),
        ctx,
        focused,
        5.,
    )
    .bg(move || {
        if active() && desktop {
            active_fill_rgba()
        } else if active() {
            INK.rgba().opacity(0.12)
        } else {
            transparent()
        }
    })
    .active(|v| v.opacity(0.75))
}

pub fn toolbar(
    ctx: Memo<impl ControlContext>,
    selected: impl Fn() -> Tool + Copy + 'static,
    mine: impl Fn() -> bool + Copy + 'static,
    count: impl IntoReactive<SharedString>,
    focus: impl Fn() -> Option<Tool> + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    tap: impl Fn(Tool) + Copy + 'static,
) -> View {
    let style = ctx.get().controls();
    let desktop = style.layout == ControlLayout::Desktop;
    let compact = style.layout != ControlLayout::Tv;
    let scale = style.typography.body / 14.;
    let filter = move |tool, title: &'static str, id: &'static str| {
        let active = move || selected() == tool;
        sort_button(
            ctx,
            title,
            move || focus() == Some(tool),
            active,
            move || tap(tool),
        )
        .disabled(busy)
        .test_id(id)
        .accessibility_state(move || selection(active()))
    };
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .px(px(if desktop { 0. } else { 12. }))
        .when(desktop, |v| v.justify_end())
        .when(compact && !desktop, |v| {
            v.py(px(7.))
                .border_b(move || px(1. / pixel_ratio().max(1.)))
                .border_color(BORDER)
        })
        .gap(px(space::XS))
        .child(
            view()
                .flex_row()
                .items_center()
                .when(compact, |group| {
                    group
                        .p(px(2.))
                        .rounded(px(if desktop { 4. } else { 7. }))
                        .bg(hairline)
                })
                .when(!compact, |group| group.gap(px(space::XS)))
                .child(filter(Tool::Hot, "热门", "comment-sort-hot"))
                .child(filter(Tool::Latest, "最新", "comment-sort-new"))
                .child(when(mine, move || {
                    filter(Tool::Mine, "我的", "comment-mine")
                })),
        )
        .child(
            label(
                count,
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
            .when(!desktop, |v| v.flex_1()),
        )
        .child(desktop.then(|| view().w(px(1.)).h(px(14. * scale)).bg(BORDER)))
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
    Copy,
    Report,
    Delete,
    Branch,
    Attachment(usize),
}

impl Action {
    fn button(self, selected: bool) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Like => (
                "like",
                if selected { LIKED } else { THUMB },
                if selected { "取消点赞" } else { "点赞" },
            ),
            Self::Dislike => ("dislike", DOWN, if selected { "取消点踩" } else { "点踩" }),
            Self::Reply => ("reply", CHAT, "回复"),
            Self::More => ("more", MORE_HORIZ, "更多操作"),
            Self::Copy => ("copy", COPY, "复制"),
            Self::Report => ("report", SHIELD, "举报"),
            Self::Delete => ("delete", ERASE, "删除"),
            Self::Branch => (
                "branch",
                if selected { CHEVRON_UP } else { CHEVRON_DOWN },
                "子线程",
            ),
            Self::Thread => ("thread", CHAT, "查看回复"),
            Self::Author => ("author", PROFILE, "作者主页"),
            Self::Open | Self::Attachment(_) => ("open", CHEVRON_RIGHT, "打开"),
        }
    }
}

pub struct Card {
    pub id: String,
    pub author: String,
    pub avatar: Option<String>,
    pub badges: Vec<String>,
    pub meta: String,
    pub quote: Option<View>,
    pub media: Option<View>,
    pub attachments: Vec<(String, String)>,
    pub selected: bool,
    pub reply: bool,
    pub interactive: bool,
    pub disabled: bool,
    pub votes_disabled: bool,
    pub accessible_label: Option<String>,
    pub scale: f32,
    pub menu_inset: f32,
    body: AnyElement,
    actions: Vec<(Action, String, bool)>,
    preview: Option<(String, Vec<Text>)>,
}

impl Card {
    pub fn new(id: impl ToString, author: impl Into<String>, body: impl IntoElement) -> Self {
        Self {
            id: id.to_string(),
            author: author.into(),
            body: body.into_element(),
            avatar: None,
            badges: vec![],
            meta: String::new(),
            quote: None,
            media: None,
            attachments: vec![],
            selected: false,
            reply: false,
            interactive: true,
            disabled: false,
            votes_disabled: false,
            accessible_label: None,
            scale: 1.,
            menu_inset: 0.,
            actions: vec![],
            preview: None,
        }
    }
    pub fn action(mut self, kind: Action, caption: impl Into<String>, selected: bool) -> Self {
        self.actions.push((kind, caption.into(), selected));
        self
    }
    pub fn replies(mut self, title: impl Into<String>, previews: Vec<Text>) -> Self {
        self.preview = Some((title.into(), previews));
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
        let phone = style.layout == ControlLayout::Phone;
        let tv = style.layout == ControlLayout::Tv;
        let scale = style.typography;
        let size = if self.reply { 24. } else { 32. } * self.scale * if tv { 1.24 } else { 1. };
        let act = Rc::new(activate);
        let on = {
            let act = act.clone();
            move |kind| {
                let act = act.clone();
                move || act(kind)
            }
        };
        let more = self.actions.iter().any(|a| a.0 == Action::More);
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
        let author = view()
            .pr(px(self.menu_inset))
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
        for (i, (title, detail)) in self.attachments.into_iter().enumerate() {
            content = content.child(
                view()
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(CHROME)
                    .hover(|s| s.bg(HOVER))
                    .role(AccessibilityRole::Button)
                    .label(title.clone())
                    .on_press(on(Action::Attachment(i)))
                    .child(label(title, scale.label, ACCENT))
                    .child(label(detail, scale.meta, MUTED).number_of_lines(2)),
            );
        }
        if !self.actions.is_empty() {
            content = content.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(3.))
                    .children(self.actions.into_iter().map(|(kind, caption, selected)| {
                        let (key, glyph, title) = kind.button(selected);
                        let tint = if selected { ACCENT } else { MUTED };
                        let disabled = self.disabled
                            || self.votes_disabled
                                && matches!(kind, Action::Like | Action::Dislike);
                        let button = view()
                            .test_id(&format!("comment-{key}-{}", self.id))
                            .role(AccessibilityRole::Button)
                            .label(title)
                            .disabled(disabled)
                            .accessibility_state(move || selection(selected))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .min_w(px(if phone || tv { 40. } else { 28. }))
                            .h(px(if phone || tv { 40. } else { 22. * self.scale }))
                            .px(px(3.))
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
                            move || selected,
                            radius::SM,
                        )
                    })),
            );
        }
        if let Some((title, previews)) = self.preview {
            content = content.child(
                view()
                    .test_id(&format!("comment-thread-{}", self.id))
                    .role(AccessibilityRole::Button)
                    .label("查看回复")
                    .rounded(px(7.))
                    .p(px(8.))
                    .gap(px(4.))
                    .bg(hairline)
                    .on_press(on(Action::Thread))
                    .children(previews.into_iter().take(2).map(|p| p.number_of_lines(2)))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .child(label(title, scale.label, ACCENT))
                            .child(icon(CHEVRON_RIGHT, 14., || ACCENT.rgba())),
                    ),
            );
        }
        let item = view()
            .w_full()
            .px(px(if phone { 12. } else { 2. }))
            .py(px(if self.reply { 7. } else { 11. }))
            .flex_row()
            .gap(px(10. * self.scale))
            .when(self.interactive, |v| {
                v.role(AccessibilityRole::Button)
                    .label(self.accessible_label.unwrap_or(self.author))
                    .on_press(on(Action::Open))
                    .accessibility_state(move || selection(focused()))
            })
            .when(more, |v| {
                v.on_context_menu(move |_: &ContextMenuEvent| act(Action::More))
            })
            .child(avatar)
            .child(content);
        focus::focus_chrome(item, ctx, focused, move || self.selected, radius::SM)
    }
}

pub fn thumbnail_size(single: bool, size: Option<(u32, u32)>, side: f32) -> (f32, f32) {
    if !single {
        return (side, side);
    }
    let ratio = size
        .filter(|&(w, h)| w > 0 && h > 0)
        .map_or(1., |(w, h)| w as f32 / h as f32)
        .clamp(0.72, 1.8);
    let w = (156. * ratio).min(192.);
    (w, w / ratio)
}

pub fn pictures(
    images: impl IntoIterator<Item = (String, (f32, f32))>,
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
                .map(|(index, (src, (w, h)))| {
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
    Disabled(String),
    SignIn,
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
        Status::Disabled(message) => Notice::Empty.inline(ctx, message),
        Status::SignIn => Notice::SignIn.action(ctx, "登录后查看评论", "登录", focused, retry),
        Status::Error(message) => Notice::Error.action(ctx, message, "重试", focused, retry),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThreadAction {
    Toggle,
    Hot,
    Time,
}

pub fn thread_header(
    ctx: Memo<impl ControlContext>,
    title: String,
    expanded: bool,
    latest: Option<bool>,
    busy: bool,
    act: impl Fn(ThreadAction) + Copy + 'static,
) -> View {
    let header = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(4.))
        .child(
            view()
                .role(AccessibilityRole::Button)
                .label(title.clone())
                .accessibility_state(move || AccessibilityState {
                    expanded: Some(expanded),
                    ..Default::default()
                })
                .disabled(!expanded && busy)
                .on_press(move || act(ThreadAction::Toggle))
                .h(px(32.))
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(label(title, 13., ACCENT))
                .child(icon(
                    if expanded { CHEVRON_UP } else { CHEVRON_DOWN },
                    14.,
                    || ACCENT.rgba(),
                )),
        );
    header.child(latest.map(|latest| {
        view()
            .flex_row()
            .p(px(2.))
            .rounded(px(7.))
            .bg(hairline)
            .children(
                [(ThreadAction::Hot, "热度"), (ThreadAction::Time, "时间")].map(|(kind, name)| {
                    let selected = latest == (kind == ThreadAction::Time);
                    sort_button(ctx, name, || false, move || selected, move || act(kind))
                        .disabled(busy)
                        .accessibility_state(move || selection(selected))
                }),
            )
    }))
}
