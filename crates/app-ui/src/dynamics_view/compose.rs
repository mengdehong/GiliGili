mod attachments;
mod content;
mod pickers;
mod submit;

use std::num::NonZeroU64;

use chrono::{DateTime, Local, NaiveDateTime, TimeDelta, TimeZone};
use app_core::{
    Application,
    accounts::Session,
    comments::Subject,
    dynamics::{Access, CommentMode, DynamicId, Person, Post, SCHEDULE_DELAY, TITLE_LIMIT, Topic},
};
use gpui_kit::{
    AppContext, Context, Div, DragMoveEvent, Entity, EventEmitter, ExternalPaths, FontWeight,
    KeyDownEvent, ObjectFit, PlatformInput, ScrollHandle, Task, Window,
    base::input::{InputState, Paste},
    component::{
        Disableable, Selectable,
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
use crate::{ui, ui::Palette};

const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";

pub(crate) enum ComposeMode {
    New(Option<Topic>),
    Edit(Box<Post>),
    Repost(RepostTarget),
}

pub(crate) struct RepostTarget {
    pub(crate) id: DynamicId,
    pub(crate) author: Option<Person>,
    pub(crate) title: String,
    pub(crate) cover: Option<String>,
    pub(crate) comment_subject: Option<Subject>,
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

pub(crate) enum ComposerEvent {
    Cancel,
    Published {
        id: Option<DynamicId>,
        check_public: bool,
        warning: Option<String>,
    },
    Edited,
}

pub(crate) struct ComposerView {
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
    comment_original: bool,
    check_public: Option<bool>,
    pictures: Vec<PictureDraft>,
    preview: Option<PictureDraft>,
    cards: Vec<Card>,
    picker: Option<Picker>,
    files: Option<Task<()>>,
    submit: Option<Task<()>>,
    message: Option<String>,
    scroll: ScrollHandle,
    palette: Palette,
}

impl EventEmitter<ComposerEvent> for ComposerView {}

impl ComposerView {
    pub(crate) fn new(
        mode: ComposeMode,
        api: Application,
        session: Session,
        cookie: HeaderValue,
        check_public: Option<bool>,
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
                post.pictures
                    .iter()
                    .cloned()
                    .map(PictureDraft::remote)
                    .collect(),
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
                .placeholder(format!("选填，最多 {TITLE_LIMIT} 字"))
        });
        let body = RichText::new(segments, matches!(mode, ComposeMode::Repost(_)), window, cx);
        if !matches!(mode, ComposeMode::Repost(_)) {
            body.input().update(cx, |input, cx| input.focus(window, cx));
        }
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
            comment_original: false,
            check_public,
            pictures,
            preview: None,
            cards,
            picker: None,
            files: None,
            submit: None,
            message: None,
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
        }
    }

    pub(crate) fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    pub(crate) fn is_submitting(&self) -> bool {
        self.submit.is_some()
    }

    pub(crate) fn owner(&self) -> NonZeroU64 {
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

    fn heading(&self) -> &'static str {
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
            ComposeMode::Edit(_) => "保存修改",
            ComposeMode::Repost(_) => "转发",
        }
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let busy = self.is_submitting();
        let repost = self.repost().is_some();
        flow()
            .child(self.picker_button(pickers::Kind::Emotes, cx))
            .child(self.picker_button(pickers::Kind::People, cx))
            .when(!repost, |bar| {
                bar.child(self.add_pictures_button(cx))
                    .child(self.picker_button(pickers::Kind::Topics, cx))
            })
            .when(matches!(self.mode, ComposeMode::New(_)), |bar| {
                bar.when(!self.cards.iter().any(Card::is_vote), |bar| {
                    bar.child(
                        Button::new("dynamic-add-vote")
                            .secondary()
                            .label("添加投票")
                            .disabled(busy || self.files.is_some())
                            .on_click(cx.listener(|view, _, window, cx| view.add_vote(window, cx))),
                    )
                })
                .when(!self.cards.iter().any(|card| !card.is_vote()), |bar| {
                    bar.child(
                        Button::new("dynamic-add-reservation")
                            .secondary()
                            .label("添加直播预约")
                            .disabled(busy || self.files.is_some())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.add_reservation(window, cx);
                            })),
                    )
                })
            })
            .when_some(self.topic.as_ref(), |bar, topic| {
                bar.child(
                    div()
                        .text_color(rgb(self.palette.accent))
                        .child(format!("#{}#", topic.name)),
                )
                .child(
                    Button::new("dynamic-remove-topic")
                        .ghost()
                        .label("移除话题")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.topic = None;
                            cx.notify();
                        })),
                )
            })
    }

    fn settings(&self, cx: &Context<Self>) -> Div {
        let busy = self.is_submitting();
        let mut panel = div().flex().flex_col().gap_3();
        if self.repost().is_none() {
            let access = flow().child(caption("可见范围", self.palette)).children(
                [
                    (Access::Public, "所有人可见"),
                    (Access::Private, "仅自己可见"),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (access, label))| {
                    Button::new(("dynamic-access", index))
                        .secondary()
                        .label(label)
                        .selected(self.access == access)
                        .disabled(busy || (access == Access::Private && self.schedule.is_some()))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.access = access;
                            cx.notify();
                        }))
                }),
            );
            let comments = flow().child(caption("评论", self.palette)).children(
                [
                    (CommentMode::Open, "允许评论"),
                    (CommentMode::Closed, "关闭评论"),
                    (CommentMode::Selected, "精选评论"),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (mode, label))| {
                    Button::new(("dynamic-comment-mode", index))
                        .secondary()
                        .label(label)
                        .selected(self.comments == mode)
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.comments = mode;
                            cx.notify();
                        }))
                }),
            );
            panel = panel.child(access).child(comments);
        }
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
            .border_color(rgb(self.palette.border))
            .p_3()
            .child(caption("原动态", self.palette))
            .when_some(post.author.as_ref(), |card, person| {
                card.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(person.name.clone()),
                )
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
            .when(
                post.comment_subject.is_some(),
                |card| {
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
                },
            )
    }
}

impl Render for ComposerView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.is_submitting();
        let choose = self.files.is_some();
        let palette = self.palette;
        div()
            .id("dynamic-editor")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.ink))
            .when(self.repost().is_none(), |editor| {
                editor
                    .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
                        if window.last_input_was_keyboard()
                            && event.bounds.contains(&event.event.position)
                        {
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
                    .capture_action(cx.listener(|view, _: &Paste, _, cx| {
                        if view.paste_pictures(cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                        let key = &event.keystroke;
                        if key.key == "v"
                            && key.modifiers.secondary(cx)
                            && key.modifiers.number_of_modifiers() == 1
                            && view.paste_pictures(cx)
                        {
                            cx.stop_propagation();
                        }
                    }))
            })
            .child(
                flow()
                    .justify_between()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(div().flex().flex_col().gap_1()
                        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.heading()))
                        .child(div().text_sm().text_color(rgb(palette.muted)).child(
                            crate::account_view::composer_account(Some(self.session.account())),
                        )))
                    .child(
                        flow()
                            .child(
                                Button::new("dynamic-editor-cancel")
                                    .secondary()
                                    .label("取消")
                                    .disabled(busy || choose)
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Cancel)),
                                    ),
                            )
                            .child(
                                Button::new("dynamic-editor-submit")
                                    .primary()
                                    .label(self.submit_label())
                                    .disabled(busy || choose)
                                    .on_click(cx.listener(|view, _, window, cx| view.submit(window, cx))),
                            ),
                    ),
            )
            .when_some(self.message.as_ref(), |panel, message| {
                panel.child(
                    div()
                        .id("dynamic-editor-status")
                        .text_sm()
                        .text_color(rgb(palette.accent))
                        .px_4()
                        .pt_3()
                        .child(message.clone()),
                )
            })
            .child(
                div()
                    .id("dynamic-editor-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .mx_auto()
                            .p_4()
                            .max_w(px(780.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .when(self.repost().is_none(), |form| {
                                form.child(field(
                                    "标题",
                                    Input::new(&self.title)
                                        .disabled(busy)
                                        .accessibility_id("dynamic-editor-title"),
                                    palette,
                                ))
                            })
                            .child(field(
                                if self.repost().is_some() {
                                    "转发留言"
                                } else {
                                    "正文"
                                },
                                Textarea::new(self.body.input())
                                    .disabled(busy)
                                    .accessibility_id("dynamic-editor-body"),
                                palette,
                            ))
                            .child(self.toolbar(cx))
                            .children(self.picker.as_ref().map(|picker| picker.render(self, cx)))
                            .children(self.repost().map(|post| self.original_preview(post, cx)))
                            .when(self.repost().is_none(), |form| {
                                form.child(self.picture_tools(cx))
                                    .when(!self.pictures.is_empty(), |form| {
                                        form.child(self.picture_list(cx))
                                    })
                            })
                            .children(
                                self.preview
                                    .as_ref()
                                    .map(|preview| self.image_preview(preview, cx)),
                            )
                            .children(
                                self.cards
                                    .iter()
                                    .enumerate()
                                    .map(|(index, card)| self.card_form(index, card, cx)),
                            )
                            .child(self.settings(cx)),
                    ),
            )
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn caption(label: &str, palette: Palette) -> Div {
    div()
        .text_sm()
        .text_color(rgb(palette.muted))
        .child(label.to_owned())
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
    Input::new(input)
        .w(px(175.))
        .disabled(busy)
        .accessibility_id(label)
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
