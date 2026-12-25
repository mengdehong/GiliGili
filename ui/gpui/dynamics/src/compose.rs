mod attachments;
mod content;
mod pickers;
mod submit;

use std::num::NonZeroU64;

use app_core::{
    Application,
    accounts::Session,
    comments::Subject,
    dynamics::{Access, CommentMode, DynamicId, Person, Post, SCHEDULE_DELAY, TITLE_LIMIT, Topic},
};
use chrono::{DateTime, Local, NaiveDateTime, TimeDelta, TimeZone};
use gpui_kit::{
    App, AppContext, Context, Div, DragMoveEvent, ElementId, Entity, EventEmitter, ExternalPaths,
    FontWeight, KeyDownEvent, ObjectFit, PlatformInput, ScrollHandle, Task, Window,
    assets::IconName,
    base::input::{InputState, Paste},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, Textarea},
    },
    div,
    prelude::*,
    px, rgb,
};
use http::HeaderValue;

use self::{
    attachments::{Card, PictureDraft},
    content::RichText,
    pickers::Picker,
};
use ui_kit::ui::nsh_host::{self, Widget, Surface};
use ui_nsh_widgets::{
    dynamics::{self as feed, Tool},
    emote_picker as emoji,
};
use ui_kit::ui::{self, Palette};

const ACCESS_OPTIONS: [(Access, &str); 2] =
    [(Access::Public, "所有人可见"), (Access::Private, "仅自己可见")];
const COMMENT_OPTIONS: [(CommentMode, &str); 3] = [
    (CommentMode::Open, "允许评论"),
    (CommentMode::Closed, "关闭评论"),
    (CommentMode::Selected, "精选评论"),
];

const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";

pub struct ComposerChrome<'a> {
    pub title_in_chrome: bool,
    pub avatar: Option<&'a String>,
}

pub type ResolveComposerChrome = for<'a> fn(NonZeroU64, &Window, &'a App) -> ComposerChrome<'a>;

pub enum ComposeMode {
    New(Option<Topic>),
    Edit(Box<Post>),
    Repost(RepostTarget),
}

pub struct RepostTarget {
    pub id: DynamicId,
    pub author: Option<Person>,
    pub title: String,
    pub cover: Option<String>,
    pub comment_subject: Option<Subject>,
}

impl From<&Post> for RepostTarget {
    fn from(post: &Post) -> Self {
        let summary = content::plain_text(&post.body);
        let title = [post.title.as_str(), summary.trim()]
            .into_iter()
            .find(|text| !text.is_empty())
            .or_else(|| post.media.as_ref().map(|media| media.label.as_str()))
            .unwrap_or_default();
        let cover = post
            .pictures
            .first()
            .map(|picture| &picture.url)
            .or_else(|| post.media.as_ref().and_then(|media| media.cover.as_ref()));
        Self {
            id: post.id,
            author: post.author.clone(),
            title: title.to_owned(),
            cover: cover.cloned(),
            comment_subject: post.comment_subject.filter(|_| !post.comments_closed),
        }
    }
}

pub enum ComposerEvent {
    Cancel,
    Published {
        id: Option<DynamicId>,
        check_public: bool,
        warning: Option<String>,
    },
    Edited,
}

pub struct ComposerView {
    mode: ComposeMode,
    api: Application,
    session: Session,
    cookie: HeaderValue,
    title: Entity<InputState>,
    body: RichText,
    topic: Option<Topic>,
    access: Access,
    comments: CommentMode,
    schedule: Option<Entity<InputState>>,
    options_expanded: bool,
    comment_original: bool,
    check_public: Option<bool>,
    pictures: Vec<PictureDraft>,
    preview: Option<PictureDraft>,
    cards: Vec<Card>,
    picker: Option<Picker>,
    events: async_channel::Sender<Command>,
    files: Option<Task<()>>,
    submit: Option<Task<()>>,
    message: Option<String>,
    scroll: ScrollHandle,
    editor_width: gpui::Pixels,
    palette: Palette,
    chrome: ResolveComposerChrome,
}

impl EventEmitter<ComposerEvent> for ComposerView {}

impl ComposerView {
    pub fn new(
        mode: ComposeMode,
        api: Application,
        super::Writer { session, cookie }: super::Writer,
        check_public: Option<bool>,
        chrome: ResolveComposerChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title, segments, topic, access, comments, pictures, cards) = match &mode {
            ComposeMode::Edit(post) => (
                post.title.as_str(),
                post.body.as_slice(),
                post.topic.clone(),
                if post.private {
                    Access::Private
                } else {
                    Access::Public
                },
                if post.comments_closed {
                    CommentMode::Closed
                } else if post.comments_selected {
                    CommentMode::Selected
                } else {
                    CommentMode::Open
                },
                post.pictures.iter().cloned().map(PictureDraft::remote).collect(),
                Card::from_post(post),
            ),
            ComposeMode::New(topic) => (
                "",
                &[][..],
                topic.clone(),
                Access::Public,
                CommentMode::default(),
                Vec::new(),
                Vec::new(),
            ),
            ComposeMode::Repost(_) => (
                "",
                &[][..],
                None,
                Access::Public,
                CommentMode::default(),
                Vec::new(),
                Vec::new(),
            ),
        };
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(title.to_owned())
                .placeholder(format!("添加标题（选填，最多 {TITLE_LIMIT} 字）"))
        });
        let body = RichText::new(segments, matches!(mode, ComposeMode::Repost(_)), window, cx);
        if !matches!(mode, ComposeMode::Repost(_)) {
            body.input().update(cx, |input, cx| input.focus(window, cx));
        }
        let (events, rx) = async_channel::bounded(32);
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(cmd) = rx.recv().await {
                if view.update_in(cx, |v, w, cx| v.dispatch(cmd, w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            mode,
            api,
            session,
            cookie,
            title,
            body,
            topic,
            access,
            comments,
            schedule: None,
            options_expanded: false,
            comment_original: false,
            check_public,
            pictures,
            preview: None,
            cards,
            picker: None,
            events,
            files: None,
            submit: None,
            message: None,
            scroll: ScrollHandle::new(),
            editor_width: px(698.),
            palette: Palette::LIGHT,
            chrome,
        }
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn is_submitting(&self) -> bool {
        self.submit.is_some()
    }

    pub fn owner(&self) -> NonZeroU64 {
        self.session.account().mid
    }

    fn repost(&self) -> Option<&RepostTarget> {
        match &self.mode {
            ComposeMode::Repost(post) => Some(post),
            _ => None,
        }
    }

    fn check_available(&self) -> bool {
        self.check_public.is_some()
            && !matches!(self.mode, ComposeMode::Edit(_))
            && self.access == Access::Public
            && self.schedule.is_none()
    }

    fn toggle_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.schedule.take().is_none() {
            self.schedule = Some(new_date(Local::now() + TimeDelta::minutes(10), window, cx));
        }
        cx.notify();
    }

    fn set_message(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.message = Some(message.into());
        cx.notify();
    }

    pub(super) fn heading(&self) -> &'static str {
        match self.mode {
            ComposeMode::New(_) => "发布动态",
            ComposeMode::Edit(_) => "编辑动态",
            ComposeMode::Repost(_) => "转发动态",
        }
    }

    fn submit_label(&self) -> &'static str {
        if self.is_submitting() {
            return "正在提交…";
        }
        match self.mode {
            ComposeMode::New(_) if self.schedule.is_some() => "定时发布",
            ComposeMode::New(_) => "发布",
            ComposeMode::Edit(_) => "保存",
            ComposeMode::Repost(_) => "转发",
        }
    }

    fn dispatch(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_submitting() {
            return;
        }
        match cmd {
            Command::Picker(kind) => self.toggle_picker(kind, window, cx),
            Command::Emote(token, url) => self.insert_segment(
                app_core::dynamics::Segment::Emoji { token, url: Some(url) },
                window,
                cx,
            ),
            Command::Images => self.pick_images(cx),
            Command::Paste => {
                if !self.paste_pictures(cx) {
                    self.set_message("剪贴板中没有图片。", cx)
                }
            }
            Command::Vote => self.add_vote(window, cx),
            Command::Reserve => self.add_reservation(window, cx),
            Command::Access(a) => {
                if a != Access::Private || self.schedule.is_none() {
                    self.access = a
                }
            }
            Command::Comments(c) => self.comments = c,
            Command::Cancel => cx.emit(ComposerEvent::Cancel),
            Command::Publish => self.submit(window, cx),
        }
        cx.notify();
    }
    fn editor_surface(&self, id: &'static str, controls: Controls) -> Surface<Editor> {
        Surface {
            id: id.into(),
            model: Editor { controls, events: self.events.clone() },
            palette: self.palette,
            slots: vec![],
        }
    }
    fn identity(&self, avatar: Option<&String>) -> crate::interactive::Controls<Editor> {
        let account = self.session.account();
        let mut options = vec![];
        if self.repost().is_none() {
            options.extend(ACCESS_OPTIONS.map(|(value, label)| {
                Tool {
                    label: label.into(),
                    active: value == self.access,
                    glyph: None,
                    action: (!self.is_submitting()
                        && (value != Access::Private || self.schedule.is_none()))
                    .then_some(Command::Access(value)),
                }
            }));
            options.extend(COMMENT_OPTIONS.map(|(value, label)| Tool {
                label: label.into(),
                active: value == self.comments,
                glyph: None,
                action: (!self.is_submitting()).then_some(Command::Comments(value)),
            }));
        }
        crate::interactive::Controls(self.editor_surface(
            "dynamic-account",
            Controls::Identity(
                account.name.clone(),
                avatar.cloned(),
                format!("UID {}", account.mid),
                options,
            ),
        ))
    }
    fn composer(&self, cx: &Context<Self>) -> Surface<Editor> {
        use pickers::Kind;
        let ready = !self.is_submitting() && self.files.is_none();
        let mut options = vec![
            Tool::new("表情", Command::Picker(Kind::Emotes)),
            Tool::new("@ 用户", Command::Picker(Kind::People)),
        ];
        if self.repost().is_none() {
            let can_add = self.pictures.len() < app_core::dynamics::PICTURE_LIMIT;
            options.extend([
                Tool::new("添加图片", Command::Images).enabled(can_add),
                Tool::new("粘贴图片", Command::Paste).enabled(can_add),
                Tool::new("选择话题", Command::Picker(Kind::Topics)),
            ]);
        }
        if matches!(self.mode, ComposeMode::New(_)) {
            if !self.cards.iter().any(Card::is_vote) {
                options.push(Tool::new("添加投票", Command::Vote));
            }
            if self.cards.iter().all(Card::is_vote) {
                options.push(Tool::new("添加直播预约", Command::Reserve));
            }
        }
        options.push(Tool::new("取消", Command::Cancel));
        let options = options.into_iter().map(|t| t.enabled(ready)).collect();
        let width = (self.editor_width - px(16.)).max(px(1.));
        let mut surface = self.editor_surface("dynamic-composer", Controls::Composer(width, [0.; 3]));
        surface.slots = vec![
            self.canvas().into_any_element(),
            self.attachments(cx).into_any_element(),
            crate::interactive::Controls(self.editor_surface(
                "publish",
                Controls::Publish(
                    options,
                    Tool::new(self.submit_label(), Command::Publish).enabled(ready),
                ),
            ))
            .into_any_element(),
        ];
        surface
    }

    fn options(&self, cx: &Context<Self>) -> Option<Div> {
        if !matches!(self.mode, ComposeMode::New(_)) && !self.check_available() {
            return None;
        }
        let mut summary = Vec::new();
        if let Some(schedule) = &self.schedule {
            let value = schedule.read(cx).value();
            summary.push(if value.trim().is_empty() {
                "定时发布".into()
            } else {
                format!("定时：{}", value.trim())
            });
        }
        if self.check_available() && self.check_public == Some(true) {
            summary.push("检查可见性".into());
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    flow()
                        .gap_1()
                        .child(
                            Button::new("dynamic-editor-more-options")
                                .ghost()
                                .small()
                                .icon(if self.options_expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .label("更多发布选项")
                                .aria_expanded(self.options_expanded)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.options_expanded = !view.options_expanded;
                                    cx.notify();
                                })),
                        )
                        .when(!self.options_expanded && !summary.is_empty(), |row| {
                            row.child(caption(&summary.join(" · "), self.palette).text_xs())
                        }),
                )
                .when(self.options_expanded, |section| section.child(self.settings(cx))),
        )
    }

    fn settings(&self, cx: &Context<Self>) -> Div {
        let busy = self.is_submitting();
        let mut panel = div().flex().flex_col().gap_2().px_3().pb_2();
        if matches!(self.mode, ComposeMode::New(_)) {
            let scheduled = self.schedule.is_some();
            panel = panel
                .child(
                    flow()
                        .child(
                            Checkbox::new("dynamic-schedule")
                                .label("定时发布")
                                .checked(scheduled)
                                .disabled(busy || self.access == Access::Private)
                                .on_click(cx.listener(|view, _: &bool, window, cx| {
                                    view.toggle_schedule(window, cx);
                                })),
                        )
                        .when_some(self.schedule.as_ref(), |row, field| {
                            row.child(date_input(field, "发布时间", busy))
                        }),
                )
                .when(scheduled, |panel| {
                    panel.child(caption(
                        &format!(
                            "按本地时间设置，至少晚于当前时间 {} 分钟且在 {} 天内。",
                            SCHEDULE_DELAY.start() / 60,
                            SCHEDULE_DELAY.end() / 86_400
                        ),
                        self.palette,
                    ))
                });
        }
        if let Some(check_public) = self.check_public.filter(|_| self.check_available()) {
            panel = panel.child(
                Checkbox::new("dynamic-check-public")
                    .label(if self.repost().is_some() {
                        "转发后检查公开可见性"
                    } else {
                        "发布后检查公开可见性"
                    })
                    .checked(check_public)
                    .disabled(busy)
                    .on_click(cx.listener(|view, checked: &bool, _, cx| {
                        view.check_public = Some(*checked);
                        cx.notify();
                    })),
            );
        }
        panel
    }

    fn original_preview(&self, post: &RepostTarget, cx: &Context<Self>) -> Div {
        let busy = self.is_submitting();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(self.palette.panel_border())
            .p_3()
            .child(caption("原动态", self.palette))
            .when_some(post.author.as_ref(), |card, person| {
                card.child(div().font_weight(FontWeight::SEMIBOLD).child(person.name.clone()))
            })
            .when(!post.title.is_empty(), |card| {
                card.child(div().line_clamp(2).child(post.title.clone()))
            })
            .when_some(post.cover.as_ref(), |card, cover| {
                card.child(
                    div()
                        .w(px(112.))
                        .h(px(72.))
                        .rounded_md()
                        .overflow_hidden()
                        .child(ui::cover(Some(cover), ObjectFit::Cover)),
                )
            })
            .when(post.comment_subject.is_some(), |card| {
                card.child(
                    Checkbox::new("dynamic-comment-original")
                        .label("同时评论原动态")
                        .checked(self.comment_original)
                        .disabled(busy)
                        .on_click(cx.listener(|view, checked: &bool, _, cx| {
                            view.comment_original = *checked;
                            cx.notify();
                        })),
                )
            })
    }
}

impl ComposerView {
    fn canvas(&self) -> Div {
        let busy = self.is_submitting();
        let palette = self.palette;
        div()
            .flex()
            .flex_col()
            .when(self.repost().is_none(), |canvas| {
                canvas.child(
                    div()
                        .mx_4()
                        .border_b_1()
                        .border_color(palette.panel_border().opacity(0.65))
                        .py_1()
                        .child(
                            Input::new(&self.title)
                                .appearance(false)
                                .focus_bordered(false)
                                .px_0()
                                .font_weight(FontWeight::MEDIUM)
                                .disabled(busy)
                                .accessibility_id("dynamic-editor-title")
                                .aria_label("标题"),
                        ),
                )
            })
            .child(
                div().px_4().py_2().child(
                    Textarea::new(self.body.input())
                        .appearance(false)
                        .px_0()
                        .disabled(busy)
                        .accessibility_id("dynamic-editor-body")
                        .aria_label(if self.repost().is_some() {
                            "转发留言"
                        } else {
                            "正文"
                        }),
                ),
            )
    }
    fn attachments(&self, cx: &Context<Self>) -> Div {
        let busy = self.is_submitting();
        let palette = self.palette;
        div().flex().flex_col().when(
            self.topic.is_some()
                || self.repost().is_some()
                || !self.pictures.is_empty()
                || !self.cards.is_empty(),
            |canvas| {
                canvas.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_4()
                        .pb_3()
                        .when_some(self.topic.as_ref(), |attachments, topic| {
                            attachments.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .self_start()
                                    .max_w_full()
                                    .gap_1()
                                    .rounded_full()
                                    .bg(palette.accent_fill(0.12))
                                    .text_color(rgb(palette.accent))
                                    .pl_2()
                                    .pr_1()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_sm()
                                            .child(format!("#{}", topic.name)),
                                    )
                                    .child(
                                        icon_button("dynamic-remove-topic", IconName::X, "移除话题")
                                            .xsmall()
                                            .disabled(busy)
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.topic = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                        })
                        .children(self.repost().map(|post| self.original_preview(post, cx)))
                        .when(!self.pictures.is_empty(), |attachments| {
                            attachments.child(self.picture_list(cx))
                        })
                        .children(self.preview.as_ref().map(|preview| self.image_preview(preview, cx)))
                        .children(
                            self.cards
                                .iter()
                                .enumerate()
                                .map(|(index, card)| self.card_form(index, card, cx)),
                        ),
                )
            },
        )
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        let composing = self.body.input().read(cx).is_composing()
            || self.title.read(cx).is_composing()
            || self.picker.as_ref().is_some_and(|picker| picker.is_composing(cx));
        if !composing && modifiers.number_of_modifiers() == 0 && key.key == "escape" {
            if self.dismiss_picker(window, cx) {
                cx.stop_propagation();
            }
        } else if !composing
            && modifiers.number_of_modifiers() == 1
            && (modifiers.control || (cx.platform_info().is_mac() && modifiers.platform))
            && key.key == "enter"
        {
            cx.stop_propagation();
            if !event.is_held {
                self.submit(window, cx);
            }
        } else if self.repost().is_none()
            && modifiers.number_of_modifiers() == 1
            && modifiers.secondary(cx)
            && key.key == "v"
            && self.paste_pictures(cx)
        {
            cx.stop_propagation();
        }
    }

    fn card(&self, avatar: Option<&String>, cx: &Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        div()
            .id("dynamic-editor-card")
            .flex()
            .flex_col()
            .bg(palette.surface_fill())
            .border_1()
            .border_color(palette.panel_border())
            .rounded(px(8.))
            .when(self.repost().is_none(), |card| {
                card.drag_over::<ExternalPaths>(move |style, _, _, _| {
                    style.border_color(rgb(palette.accent))
                })
                .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
                    if window.last_input_was_keyboard() && event.bounds.contains(&event.event.position) {
                        let motion = event.event.clone();
                        window.defer(cx, move |window, cx| {
                            if cx.has_active_drag() && window.last_input_was_keyboard() {
                                window.dispatch_event(PlatformInput::MouseMove(motion), cx);
                            }
                        });
                    }
                })
                .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                    view.drop_pictures(paths, cx);
                }))
            })
            .child(self.identity(avatar))
            .child({
                let owner = cx.weak_entity();
                let previous = self.editor_width;
                div()
                    .w_full()
                    .on_children_prepainted(move |bounds, window, cx| {
                        let Some(width) = bounds.first().map(|b| b.size.width) else {
                            return;
                        };
                        if width > px(0.) && width != previous {
                            let owner = owner.clone();
                            window.defer(cx, move |_, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.editor_width = width;
                                    cx.notify();
                                });
                            });
                        }
                    })
                    .child(self.composer(cx))
            })
            .when_some(self.message.as_ref(), |card, message| {
                card.child(
                    div()
                        .id("dynamic-editor-status")
                        .mx_3()
                        .mb_2()
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .bg(palette.accent_fill(0.08))
                        .text_sm()
                        .text_color(rgb(palette.accent))
                        .child(message.clone()),
                )
            })
            .when_some(self.picker.as_ref(), |card, picker| {
                card.child(
                    div()
                        .border_t_1()
                        .border_color(palette.panel_border())
                        .p_2()
                        .child(picker.render(self, cx)),
                )
            })
    }
}

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let ComposerChrome { title_in_chrome, avatar } = (self.chrome)(self.owner(), window, cx);
        div()
            .id("dynamic-editor")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .when(!palette.has_wallpaper(), |editor| editor.bg(rgb(palette.background)))
            .text_color(rgb(palette.ink))
            .capture_key_down(cx.listener(Self::handle_key))
            .when(self.repost().is_none(), |editor| {
                editor.capture_action(cx.listener(|view, _: &Paste, _, cx| {
                    if view.paste_pictures(cx) {
                        cx.stop_propagation();
                    }
                }))
            })
            .child(ui::scroll_area_without_scrollbar(
                &self.scroll,
                div().id("dynamic-editor-scroll").child(
                    div().px_4().py_5().child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(700.))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(!title_in_chrome, |column| {
                                column.child(
                                    div()
                                        .px_1()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(self.heading()),
                                )
                            })
                            .child(self.card(avatar, cx))
                            .children(self.options(cx)),
                    ),
                ),
            ))
    }
}

fn icon_button(id: impl Into<ElementId>, icon: IconName, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(icon)
        .accessibility_label(label)
        .tooltip(label)
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn caption(label: &str, palette: Palette) -> Div {
    div().text_sm().text_color(rgb(palette.muted)).child(label.to_owned())
}

fn field(label: &str, input: impl IntoElement, palette: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(caption(label, palette))
        .child(input)
}

fn new_date(
    default: DateTime<Local>,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(default.format(DATE_FORMAT).to_string())
            .placeholder("YYYY-MM-DD HH:MM")
    })
}

fn date_input(input: &Entity<InputState>, label: &'static str, busy: bool) -> Input {
    Input::new(input).w(px(175.)).disabled(busy).accessibility_id(label)
}

fn date_value(
    input: &Entity<InputState>,
    label: &str,
    cx: &Context<ComposerView>,
) -> Result<i64, String> {
    NaiveDateTime::parse_from_str(input.read(cx).value().trim(), DATE_FORMAT)
        .ok()
        .and_then(|date| Local.from_local_datetime(&date).single())
        .map(|date| date.timestamp())
        .ok_or_else(|| format!("请输入有效的本地{label}，格式为 YYYY-MM-DD HH:MM。"))
}

fn schedule_value(input: &Entity<InputState>, cx: &Context<ComposerView>) -> Result<i64, String> {
    let time = date_value(input, "发布时间", cx)?;
    if SCHEDULE_DELAY.contains(&time.saturating_sub(Local::now().timestamp())) {
        Ok(time)
    } else {
        Err(format!(
            "定时时间需比当前时间至少晚 {} 分钟且在 {} 天内。",
            SCHEDULE_DELAY.start() / 60,
            SCHEDULE_DELAY.end() / 86_400
        ))
    }
}

#[derive(Clone, PartialEq)]
enum Command {
    Picker(pickers::Kind),
    Emote(String, String),
    Images,
    Paste,
    Vote,
    Reserve,
    Access(Access),
    Comments(CommentMode),
    Cancel,
    Publish,
}
#[derive(PartialEq)]
enum Controls {
    Identity(String, Option<String>, String, Vec<Tool<Command>>),
    Composer(gpui::Pixels, [f32; 3]),
    Publish(Vec<Tool<Command>>, Tool<Command>),
    Emotes(Vec<(String, String)>, bool),
}
struct Editor {
    controls: Controls,
    events: async_channel::Sender<Command>,
}
impl PartialEq for Editor {
    fn eq(&self, other: &Self) -> bool {
        self.events.same_channel(&other.events) && self.controls == other.controls
    }
}
impl Widget for Editor {
    fn measure_slots(&mut self, items: &mut [gpui::AnyElement], window: &mut Window, cx: &mut App) {
        if let Controls::Composer(width, sizes) = &mut self.controls {
            let available =
                gpui::size(gpui::AvailableSpace::Definite(*width), gpui::AvailableSpace::MaxContent);
            for (i, (height, item)) in sizes.iter_mut().zip(items).enumerate() {
                *height = window
                    .with_element_namespace(("desktop-slot", i), |w| {
                        item.layout_as_root(available, w, cx)
                    })
                    .height
                    .into();
            }
        }
    }
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::UserCard;
        let tx = stored(self.events.clone());
        let send = move |cmd| {
            tx.with(|s| {
                let _ = s.try_send(cmd);
            })
        };
        match &self.controls {
            Controls::Identity(name, avatar, uid, tools) => view()
                .w_full()
                .p(px(10.))
                .gap(px(6.))
                .flex_row()
                .flex_wrap()
                .items_center()
                .child(UserCard::new(32., 14., 11.).identity(
                    UserCard::avatar(avatar.clone(), 32.),
                    name.clone(),
                    Some(text(uid.clone())),
                    None,
                    None::<View>,
                ))
                .child(feed::tools(tools, send)),
            Controls::Publish(options, publish) => {
                feed::publish_bar(crate::interactive::control_style(), options, publish.clone(), send)
            }
            Controls::Composer(_, heights) => {
                let native =
                    |index: usize| nsh_host::slot(index).w_full().h(px(heights[index])).flex_none();
                feed::composer_layout(native(0), native(1), native(2)).p(px(8.))
            }
            Controls::Emotes(choices, busy) => {
                let items = choices
                    .iter()
                    .map(|(token, url)| emoji::Choice::Image {
                        source: url.clone(),
                        label: token.clone(),
                        large: false,
                    })
                    .collect();
                let choices = choices.clone();
                emoji::picker(
                    &[emoji::Pack { name: "表情".into(), cover: None }],
                    0,
                    items,
                    *busy,
                    move |choice| {
                        if let emoji::Selection::Item(i) = choice
                            && let Some((token, url)) = choices.get(i)
                        {
                            send(Command::Emote(token.clone(), url.clone()))
                        }
                    },
                )
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, point};

    struct EditorFixture(async_channel::Sender<Command>);
    impl Render for EditorFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let panel = |id: &'static str, controls| Surface {
                id: id.into(),
                model: Editor { controls, events: self.0.clone() },
                palette: Palette::LIGHT,
                slots: vec![],
            };
            let tools = crate::interactive::Controls(panel(
                "tools",
                Controls::Publish(
                    vec![Tool::new("添加图片", Command::Images)],
                    Tool::new("发布", Command::Publish),
                ),
            ));
            let mut composer = panel("composer", Controls::Composer(px(324.), [0.; 3]));
            composer.slots = vec![
                div().h(px(48.)).into_any_element(),
                div().h(px(32.)).into_any_element(),
                tools.into_any_element(),
            ];
            div().w(px(340.)).child(composer)
        }
    }

    pub(crate) fn native_editor_slots_preserve_toolbar_input(app: &mut TestAppContext) {
        let (tx, rx) = async_channel::bounded(4);
        let (_entity, cx) = app.add_window_view(|_, _| EditorFixture(tx));
        cx.run_until_parked();
        cx.simulate_click(point(px(26.), px(120.)), Default::default());
        cx.run_until_parked();
        assert!(matches!(rx.try_recv(), Ok(Command::Images)));
    }
}
