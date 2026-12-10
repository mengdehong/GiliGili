use std::{collections::HashSet, num::NonZeroU64};

use app_core::{
    RequestError,
    accounts::Purpose,
    pgc_reviews::{
        OwnShortReview, Review, ReviewKind, ReviewPage, ReviewScore, ReviewSort, SHORT_REVIEW_LIMIT,
        ShortReviewAction,
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, FontWeight, ScrollHandle, Subscription, Task,
    Window,
    base::{
        SelectableText,
        input::{InputEvent, TextareaState},
    },
    component::{
        Disableable, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::Textarea,
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_core::accounts::VideoIdentity;
use ui_core::{actions::OpenSettings, navigation::SettingsSection as Section};

use ui_core::snapshot::Load;
use ui_core::accounts::AccountChanges;
use ui_kit::ui::{self, Palette};

#[derive(Clone)]
struct Draft {
    owner: NonZeroU64,
    action: ShortReviewAction,
    score: Option<ReviewScore>,
}

#[derive(Clone)]
pub struct ReviewsVisit {
    media_id: NonZeroU64,
    title: String,
    kind: ReviewKind,
    sort: ReviewSort,
    draft: Option<(Draft, String)>,
}

impl Draft {
    fn is_edit(&self) -> bool {
        matches!(self.action, ShortReviewAction::Edit(_))
    }
}

pub struct PgcReviews {
    media_id: NonZeroU64,
    title: String,
    kind: ReviewKind,
    sort: ReviewSort,
    list: Load<ReviewPage>,
    list_request: Option<Task<()>>,
    list_error: Option<RequestError>,
    viewer: Result<Option<VideoIdentity>, RequestError>,
    account_revision: u64,
    own: Load<Option<OwnShortReview>>,
    own_request: Option<Task<()>>,
    draft: Option<Draft>,
    input: Entity<TextareaState>,
    write: Option<Task<()>>,
    notice: Option<String>,
    scroll: ScrollHandle,
    palette: Palette,
    _input_events: Subscription,
}

impl PgcReviews {
    pub fn new(
        media_id: NonZeroU64,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::restore(
            ReviewsVisit {
                media_id,
                title,
                kind: ReviewKind::default(),
                sort: ReviewSort::default(),
                draft: None,
            },
            window,
            cx,
        )
    }

    pub fn visit(&self, cx: &App) -> ReviewsVisit {
        ReviewsVisit {
            media_id: self.media_id,
            title: self.title.clone(),
            kind: self.kind,
            sort: self.sort,
            draft: self
                .draft
                .clone()
                .filter(|_| self.write.is_none())
                .map(|draft| (draft, self.input.read(cx).value().to_string())),
        }
    }

    pub fn restore(visit: ReviewsVisit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let viewer = VideoIdentity::selected(&ui_core::services::application(cx));
        let draft = visit.draft.filter(|(draft, _)| {
            viewer
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .is_some_and(|viewer| draft.owner == viewer.mid())
        });
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .placeholder("写下你的观感")
        });
        if let Some((_, text)) = &draft {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        let input_events = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut view = Self {
            media_id: visit.media_id,
            title: visit.title,
            kind: visit.kind,
            sort: visit.sort,
            list: Load::Loading,
            list_request: None,
            list_error: None,
            viewer,
            account_revision: AccountChanges::revision(cx, Purpose::Main),
            own: Load::Loading,
            own_request: None,
            draft: draft.map(|(draft, _)| draft),
            input,
            write: None,
            notice: None,
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            _input_events: input_events,
        };
        view.load_list(false, cx);
        view.load_own(cx);
        view
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        if AccountChanges::revision(cx, Purpose::Main) != self.account_revision {
            self.reload_account(cx);
        }
    }

    fn reload_account(&mut self, cx: &mut Context<Self>) {
        self.account_revision = AccountChanges::revision(cx, Purpose::Main);
        self.viewer = VideoIdentity::selected(&ui_core::services::application(cx));
        self.notice = None;
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| Some(draft.owner) != self.viewer_id())
        {
            self.draft = None;
        }
        self.load_list(false, cx);
        self.load_own(cx);
    }

    fn viewer_id(&self) -> Option<NonZeroU64> {
        self.viewer.as_ref().ok()?.as_ref().map(VideoIdentity::mid)
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.list_request.is_none() && self.write.is_none() {
            self.load_list(false, cx);
            self.load_own(cx);
        }
    }

    fn load_list(&mut self, more: bool, cx: &mut Context<Self>) {
        let cursor = if more {
            if self.list_request.is_some() {
                return;
            }
            match &self.list {
                Load::Ready(page) if page.next.is_some() => page.next.clone(),
                _ => return,
            }
        } else {
            self.list = Load::Loading;
            None
        };
        self.list_error = None;
        let api = ui_core::services::application(cx);
        let (media_id, kind, sort) = (self.media_id, self.kind, self.sort);
        let cookie = self
            .viewer
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|viewer| viewer.account().cookie.clone());
        self.list_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.reviews()
                        .pgc_reviews(media_id, kind, sort, cursor.as_ref(), cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.list_request.take();
                match (&mut view.list, result) {
                    (Load::Ready(current), Ok(page)) if more => {
                        let mut seen: HashSet<_> =
                            current.items.iter().filter_map(|row| row.id).collect();
                        current.items.extend(
                            page.items
                                .into_iter()
                                .filter(|row| row.id.is_none_or(|id| seen.insert(id))),
                        );
                        current.next = page.next;
                        current.total = page.total.or(current.total);
                    }
                    (Load::Ready(_), Err(error)) if more => view.list_error = Some(error),
                    (_, result) => view.list = result.into(),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_own(&mut self, cx: &mut Context<Self>) {
        self.own_request.take();
        self.own = Load::Loading;
        let Ok(Some(viewer)) = &self.viewer else {
            return;
        };
        let cookie = viewer.account().cookie.clone();
        let api = ui_core::services::application(cx);
        let media_id = self.media_id;
        self.own_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.reviews().own_pgc_short_review(media_id, &cookie) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.own_request.take();
                view.own = result.into();
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn own_review(&self) -> Option<OwnShortReview> {
        let owner = self.viewer_id()?;
        if let Load::Ready(Some(review)) = &self.own {
            return Some(review.clone());
        }
        if self.kind == ReviewKind::Short
            && let Load::Ready(page) = &self.list
        {
            return page.items.iter().find_map(|row| {
                if row.author_id != Some(owner) {
                    return None;
                }
                Some(OwnShortReview {
                    id: row.id?,
                    score: row.score,
                    content: row.content.clone(),
                })
            });
        }
        None
    }

    fn select_kind(&mut self, kind: ReviewKind, cx: &mut Context<Self>) {
        if self.kind != kind {
            self.kind = kind;
            self.scroll.set_offset(Default::default());
            self.load_list(false, cx);
        }
    }

    fn start_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(cx);
        if self.write.is_some() {
            return;
        }
        self.notice = None;
        let own = self.own_review();
        self.select_kind(ReviewKind::Short, cx);
        self.scroll.set_offset(Default::default());
        match &self.viewer {
            Err(_) => self.reload_account(cx),
            Ok(None) => window.dispatch_action(Box::new(OpenSettings::Section(Section::Accounts)), cx),
            Ok(Some(viewer)) => {
                if self.draft.is_none() {
                    self.draft = match own {
                        Some(review) => {
                            self.input
                                .update(cx, |input, cx| input.set_value(&review.content, window, cx));
                            Some(Draft {
                                owner: viewer.mid(),
                                action: ShortReviewAction::Edit(review.id),
                                score: review.score,
                            })
                        }
                        None if matches!(self.own, Load::Ready(None)) => {
                            self.input.update(cx, |input, cx| input.set_value("", window, cx));
                            Some(Draft {
                                owner: viewer.mid(),
                                action: ShortReviewAction::Publish { share_to_dynamics: false },
                                score: None,
                            })
                        }
                        None => {
                            if self.own_request.is_none() {
                                self.load_own(cx);
                            }
                            None
                        }
                    };
                }
                if self.draft.is_some() {
                    self.input.update(cx, |input, cx| input.focus(window, cx));
                }
            }
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(cx);
        if self.write.is_some() {
            return;
        }
        let Some(Draft { owner, action, score: Some(score) }) = self.draft else {
            return;
        };
        let content = self.input.read(cx).value().to_string();
        if content.chars().count() > SHORT_REVIEW_LIMIT {
            return;
        }
        let viewer = match VideoIdentity::required(&ui_core::services::application(cx)) {
            Ok(viewer) if viewer.mid() == owner => viewer,
            Ok(_) => {
                self.reload_account(cx);
                self.notice = Some("主账号已切换，请重新打开短评。".into());
                cx.notify();
                return;
            }
            Err(error) => {
                self.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let api = ui_core::services::application(cx);
        let media_id = self.media_id;
        let edited = matches!(action, ShortReviewAction::Edit(_));
        self.notice = None;
        self.write = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let account = viewer.account();
                    api.reviews().submit_pgc_short_review(
                        media_id,
                        action,
                        score,
                        content,
                        account.cookie,
                        account.csrf.unwrap_or_default(),
                    )
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.write.take();
                view.activate(cx);
                if view.viewer_id() == Some(owner) {
                    match result {
                        Ok(review) => {
                            view.draft = None;
                            if let Some(review) = review {
                                view.own_request.take();
                                view.own = Load::Ready(Some(review));
                            } else {
                                view.load_own(cx);
                            }
                            window.push_notification(
                                if edited {
                                    "短评已更新"
                                } else {
                                    "短评已发布"
                                },
                                cx,
                            );
                            view.load_list(false, cx);
                        }
                        Err(error) => view.notice = Some(error.to_string()),
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn own_label(&self, own: Option<&OwnShortReview>) -> &'static str {
        if let Some(draft) = &self.draft {
            return if draft.is_edit() {
                "继续编辑短评"
            } else {
                "继续写短评"
            };
        }
        match (&self.viewer, &self.own, own) {
            (Ok(Some(_)), _, Some(_)) => "编辑我的短评",
            (Ok(None), _, _) => "登录后写短评",
            (Err(_), _, _) | (_, Load::Failed(_), _) => "重新读取我的短评",
            (_, Load::Loading, _) => "正在读取我的短评…",
            (_, Load::Ready(_), _) => "写短评",
        }
    }
}

impl Render for PgcReviews {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let own = self.own_review();
        let write_disabled = self.write.is_some()
            || (self.own_request.is_some() && own.is_none() && self.draft.is_none());
        let review_tabs = [(ReviewKind::Long, "长评"), (ReviewKind::Short, "短评")];
        let sorts = [(ReviewSort::Default, "默认排序"), (ReviewSort::Newest, "最新发布")];
        div()
            .id("pgc-reviews")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(rgb(palette.background))
            .text_color(rgb(palette.ink))
            .child(
                div()
                    .w_full()
                    .max_w(px(1060.))
                    .mx_auto()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        flow()
                            .justify_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.title.clone()),
                            )
                            .child(
                                Button::new("pgc-short-editor-open")
                                    .primary()
                                    .label(self.own_label(own.as_ref()))
                                    .disabled(write_disabled)
                                    .on_click(
                                        cx.listener(|view, _, window, cx| view.start_editor(window, cx)),
                                    ),
                            ),
                    )
                    .child(
                        flow()
                            .justify_between()
                            .child(flow().children(review_tabs.into_iter().enumerate().map(
                                |(i, (kind, label))| {
                                    Button::new(("pgc-review-kind", i))
                                        .secondary()
                                        .label(label)
                                        .selected(self.kind == kind)
                                        .on_click(
                                            cx.listener(move |view, _, _, cx| {
                                                view.select_kind(kind, cx)
                                            }),
                                        )
                                },
                            )))
                            .child(
                                flow()
                                    .children(sorts.into_iter().enumerate().map(|(i, (sort, label))| {
                                        Button::new(("pgc-review-sort", i))
                                            .secondary()
                                            .label(label)
                                            .selected(self.sort == sort)
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if view.sort != sort {
                                                    view.sort = sort;
                                                    view.scroll.set_offset(Default::default());
                                                    view.load_list(false, cx);
                                                }
                                            }))
                                    }))
                                    .child(
                                        Button::new("pgc-review-refresh")
                                            .secondary()
                                            .label("刷新")
                                            .disabled(
                                                self.list_request.is_some() || self.write.is_some(),
                                            )
                                            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                                    ),
                            ),
                    )
                    .children(self.notice.as_ref().map(|notice| {
                        div().text_sm().text_color(rgb(palette.muted)).child(notice.clone())
                    }))
                    .when(self.kind == ReviewKind::Short, |page| {
                        page.children(self.draft.as_ref().map(|draft| self.editor(draft, cx)))
                            .children(own.as_ref().map(|review| {
                                card(palette)
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child("我的短评"))
                                    .children(review.score.map(|score| score_text(palette, score)))
                                    .when(!review.content.is_empty(), |card| {
                                        card.child(SelectableText::new(
                                            "pgc-own-short-review",
                                            review.content.clone(),
                                        ))
                                    })
                            }))
                            .when(own.is_none(), |page| {
                                let error = match (&self.viewer, &self.own) {
                                    (Err(error), _) | (_, Load::Failed(error)) => Some(error),
                                    _ => None,
                                };
                                page.children(error.map(|error| {
                                    ui::notice(palette, "无法读取我的短评", Some(&error.to_string()))
                                }))
                            })
                    })
                    .child(self.review_list(own.as_ref(), cx)),
            )
    }
}

impl PgcReviews {
    fn editor(&self, draft: &Draft, cx: &Context<Self>) -> Div {
        let palette = self.palette;
        let busy = self.write.is_some();
        let count = self.input.read(cx).value().chars().count();
        let title = if draft.is_edit() {
            "编辑短评"
        } else {
            "写短评"
        };
        card(palette)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(flow().children(ReviewScore::ALL.into_iter().map(|score| {
                Button::new(("pgc-short-score", usize::from(score.stars())))
                    .secondary()
                    .label(format!("{} 星", score.stars()))
                    .selected(draft.score == Some(score))
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(draft) = &mut view.draft {
                            draft.score = Some(score);
                            cx.notify();
                        }
                    }))
            })))
            .child(
                Textarea::new(&self.input)
                    .disabled(busy)
                    .accessibility_id("pgc-short-content"),
            )
            .child(
                flow()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if count > SHORT_REVIEW_LIMIT {
                                palette.accent
                            } else {
                                palette.muted
                            }))
                            .child(format!("{count} / {SHORT_REVIEW_LIMIT}")),
                    )
                    .when_some(
                        match draft.action {
                            ShortReviewAction::Publish { share_to_dynamics } => Some(share_to_dynamics),
                            ShortReviewAction::Edit(_) => None,
                        },
                        |row, checked| {
                            row.child(
                                Checkbox::new("pgc-short-share")
                                    .label("分享到动态")
                                    .checked(checked)
                                    .disabled(busy)
                                    .on_click(cx.listener(|view, checked: &bool, _, cx| {
                                        if let Some(Draft {
                                            action: ShortReviewAction::Publish { share_to_dynamics },
                                            ..
                                        }) = &mut view.draft
                                        {
                                            *share_to_dynamics = *checked;
                                            cx.notify();
                                        }
                                    })),
                            )
                        },
                    ),
            )
            .child(
                flow()
                    .justify_end()
                    .child(
                        Button::new("pgc-short-cancel")
                            .secondary()
                            .label("取消")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.draft = None;
                                view.notice = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("pgc-short-submit")
                            .primary()
                            .label(if busy {
                                "正在提交…"
                            } else if draft.is_edit() {
                                "保存修改"
                            } else {
                                "发布短评"
                            })
                            .disabled(busy || count > SHORT_REVIEW_LIMIT || draft.score.is_none())
                            .on_click(cx.listener(|view, _, window, cx| view.save(window, cx))),
                    ),
            )
    }

    fn review_list(&self, own: Option<&OwnShortReview>, cx: &Context<Self>) -> AnyElement {
        let palette = self.palette;
        let Load::Ready(page) = &self.list else {
            return match &self.list {
                Load::Loading => ui::notice(palette, "正在加载评价…", None).into_any_element(),
                Load::Failed(error) => ui::notice(palette, "评价加载失败", Some(&error.to_string()))
                    .child(
                        Button::new("pgc-review-retry")
                            .secondary()
                            .label("重试")
                            .on_click(cx.listener(|view, _, _, cx| view.load_list(false, cx))),
                    )
                    .into_any_element(),
                Load::Ready(_) => unreachable!(),
            };
        };
        let kind = self.kind;
        let owner = self.viewer_id();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(page.total.map(|total| {
                let label = match kind {
                    ReviewKind::Long => "长评",
                    ReviewKind::Short => "短评",
                };
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(format!("{total} 条{label}"))
            }))
            .when(page.items.is_empty(), |list| {
                list.child(ui::notice(palette, "暂无评价", None))
            })
            .children(
                page.items
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        kind == ReviewKind::Long
                            || own
                                .is_none_or(|review| row.id != Some(review.id) && row.author_id != owner)
                    })
                    .map(|(index, row)| self.review(index, row)),
            )
            .children(
                self.list_error
                    .as_ref()
                    .map(|error| ui::notice(palette, "未能加载更多评价", Some(&error.to_string()))),
            )
            .when(page.next.is_some(), |list| {
                list.child(
                    flow().justify_center().child(
                        Button::new("pgc-review-more")
                            .secondary()
                            .label(if self.list_request.is_some() {
                                "正在加载…"
                            } else if self.list_error.is_some() {
                                "重试加载更多"
                            } else {
                                "加载更多"
                            })
                            .disabled(self.list_request.is_some())
                            .on_click(cx.listener(|view, _, _, cx| view.load_list(true, cx))),
                    ),
                )
            })
            .into_any_element()
    }

    fn review(&self, index: usize, review: &Review) -> Div {
        let palette = self.palette;
        card(palette)
            .child(
                flow()
                    .gap_3()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(review.author.clone())
                    .children(review.date.clone())
                    .children(review.score.map(|score| score_text(palette, score))),
            )
            .children(
                review
                    .title
                    .as_ref()
                    .map(|title| div().font_weight(FontWeight::SEMIBOLD).child(title.clone())),
            )
            .when(!review.content.is_empty(), |card| {
                card.child(SelectableText::new(("pgc-review-content", index), review.content.clone()))
            })
            .children(review.article.clone().map(|url| {
                flow().child(
                    Button::new(("pgc-review-article", index))
                        .secondary()
                        .label("阅读全文")
                        .on_click(move |_, _, cx| ui_core::browser::open(url.as_str(), cx)),
                )
            }))
    }
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn card(palette: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_3()
        .rounded_lg()
        .p_4()
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.border))
}

fn score_text(palette: Palette, score: ReviewScore) -> Div {
    div()
        .text_sm()
        .text_color(rgb(palette.accent))
        .child(format!("{} / 5 星", score.stars()))
}
