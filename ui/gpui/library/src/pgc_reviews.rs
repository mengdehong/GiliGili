use ui_core::network::{Priority, ReadExecutor};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    rc::Rc,
};

use app_core::{
    RequestError,
    accounts::Purpose,
    pgc::Rating,
    pgc_reviews::{
        OwnShortReview, Review, ReviewCursor, ReviewId, ReviewKind, ReviewPage, ReviewScore, ReviewSort,
        SHORT_REVIEW_LIMIT, ShortReviewAction,
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, ListAlignment, ListState, Subscription, Task, Window,
    base::{
        Button as RowButton,
        input::{InputEvent, TextareaState},
    },
    component::{WindowExt, input::Textarea},
    div,
    prelude::*,
    rgb,
};
use crate::relations_view::host;
use ui_nsh_widgets::{
    relations::{Reviews, ReviewEditor, ReviewRow, ReviewAction},
    status::Notice,
};
use ui_core::accounts::VideoIdentity;
use ui_core::{
    actions::{OpenContentLink, OpenSettings},
    navigation::SettingsSection as Section,
};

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
    rating: Option<Rating>,
    kind: ReviewKind,
    sort: ReviewSort,
    totals: HashMap<ReviewKind, u64>,
    draft: Option<(Draft, String)>,
    snapshot: Option<ReviewSnapshot>,
}

impl Draft {
    fn is_edit(&self) -> bool {
        matches!(self.action, ShortReviewAction::Edit(_))
    }
}

#[derive(Clone)]
struct ReviewSnapshot {
    account_revision: u64,
    feed: Rc<ReviewFeed>,
    scroll: ListState,
}

#[derive(Clone, Default)]
enum Pagination {
    #[default]
    Automatic,
    Manual,
    Failed(RequestError),
}

#[derive(Clone, Default)]
struct ReviewFeed {
    items: Vec<Review>,
    ids: HashSet<ReviewId>,
    next: Option<ReviewCursor>,
    pagination: Pagination,
}

impl ReviewFeed {
    fn append(&mut self, page: ReviewPage) {
        let before = self.items.len();
        self.items.extend(
            page.items
                .into_iter()
                .filter(|row| row.id.is_none_or(|id| self.ids.insert(id))),
        );
        self.next = page.next;
        self.pagination = if self.items.len() == before {
            Pagination::Manual
        } else {
            Pagination::Automatic
        };
    }
}

pub struct PgcReviews {
    events: async_channel::Sender<ReviewAction>,
    media_id: NonZeroU64,
    title: String,
    rating: Option<Rating>,
    kind: ReviewKind,
    sort: ReviewSort,
    totals: HashMap<ReviewKind, u64>,
    list: Load<Rc<ReviewFeed>>,
    list_request: Option<Task<()>>,
    viewer: Result<Option<VideoIdentity>, RequestError>,
    account_revision: u64,
    own: Load<Option<OwnShortReview>>,
    own_request: Option<Task<()>>,
    draft: Option<Draft>,
    input: Entity<TextareaState>,
    write: Option<Task<()>>,
    notice: Option<String>,
    scroll: ListState,
    palette: Palette,
    _input_events: Subscription,
}

impl PgcReviews {
    pub fn new(
        media_id: NonZeroU64,
        title: String,
        rating: Option<Rating>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::restore(
            ReviewsVisit {
                media_id,
                title,
                rating,
                kind: ReviewKind::default(),
                sort: ReviewSort::default(),
                totals: HashMap::new(),
                draft: None,
                snapshot: None,
            },
            window,
            cx,
        )
    }

    pub fn visit(&self, cx: &App) -> ReviewsVisit {
        ReviewsVisit {
            media_id: self.media_id,
            title: self.title.clone(),
            rating: self.rating,
            kind: self.kind,
            sort: self.sort,
            totals: self.totals.clone(),
            snapshot: match &self.list {
                Load::Ready(feed) if self.kind == ReviewKind::Long => Some(ReviewSnapshot {
                    account_revision: self.account_revision,
                    feed: feed.clone(),
                    scroll: self.scroll.clone(),
                }),
                _ => None,
            },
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
            events: host::events(window, cx, Self::action),
            media_id: visit.media_id,
            title: visit.title,
            rating: visit.rating,
            kind: visit.kind,
            sort: visit.sort,
            totals: visit.totals,
            list: Load::Loading,
            list_request: None,
            viewer,
            account_revision: AccountChanges::revision(cx, Purpose::Main),
            own: Load::Loading,
            own_request: None,
            draft: draft.map(|(draft, _)| draft),
            input,
            write: None,
            notice: None,
            scroll: ListState::new(2, ListAlignment::Top, window.viewport_size().height),
            palette: Palette::LIGHT,
            _input_events: input_events,
        };
        if let Some(snapshot) = visit.snapshot.filter(|s| s.account_revision == view.account_revision) {
            view.list = Load::Ready(snapshot.feed);
            view.scroll = snapshot.scroll;
        } else {
            view.load_list(false, cx);
        }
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
        self.totals.clear();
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

    fn prefetch_cursor(&self) -> Option<&ReviewCursor> {
        let Load::Ready(feed) = &self.list else {
            return None;
        };
        if self.list_request.is_some()
            || self.write.is_some()
            || !matches!(feed.pagination, Pagination::Automatic)
        {
            return None;
        }
        feed.next.as_ref()
    }

    fn load_list(&mut self, more: bool, cx: &mut Context<Self>) {
        let cursor = if more {
            let Load::Ready(feed) = &mut self.list else { return };
            if self.list_request.is_some() || feed.next.is_none() {
                return;
            }
            Rc::make_mut(feed).pagination = Pagination::Automatic;
            feed.next.clone()
        } else {
            self.list = Load::Loading;
            self.scroll.reset(2);
            None
        };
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
                .spawn_read(Priority::Interactive, async move {
                    api.reviews()
                        .pgc_reviews(media_id, kind, sort, cursor.as_ref(), cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.list_request.take();
                if let Ok(page) = &result {
                    if let Some(total) = page.total {
                        view.totals.insert(kind, total);
                    } else if !page.items.is_empty() && view.totals.get(&kind) == Some(&0) {
                        view.totals.remove(&kind);
                    }
                }
                match result {
                    Ok(page) => {
                        if !more {
                            view.list = Load::Ready(Rc::default());
                        }
                        if let Load::Ready(feed) = &mut view.list {
                            let start = feed.items.len();
                            Rc::make_mut(feed).append(page);
                            view.scroll.splice(start + 1..start + 2, feed.items.len() - start + 1);
                        }
                    }
                    Err(error) => match &mut view.list {
                        Load::Ready(feed) => Rc::make_mut(feed).pagination = Pagination::Failed(error),
                        _ => view.list = Load::Failed(error),
                    },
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
                .spawn_read(Priority::Interactive, async move {
                    api.reviews().own_pgc_short_review(media_id, &cookie)
                })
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
        self.scroll.scroll_to(Default::default());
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
        let rows = ui::virtual_list_with_window("pgc-reviews", &self.scroll, cx, Self::row)
            .when(!self.palette.has_wallpaper(), |rows| rows.bg(rgb(self.palette.background)))
            .text_color(rgb(self.palette.ink));
        let Some(cursor) = self.prefetch_cursor().cloned() else {
            return rows;
        };
        let owner = cx.weak_entity();
        let (kind, sort) = (self.kind, self.sort);
        ui::page::on_virtual_list_near_bottom(
            rows,
            &self.scroll,
            ui::page::PaginationTrigger::HalfViewportBeforeBottom,
            move |cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.kind == kind && view.sort == sort && view.prefetch_cursor() == Some(&cursor)
                    {
                        view.load_list(true, cx);
                    }
                });
            },
        )
    }
}

impl PgcReviews {
    fn row(&self, index: usize, _: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = div().w_full().max_w(ui::rem(1060.)).mx_auto().px_5();
        let Some(index) = index.checked_sub(1) else {
            return Some(row.pt_5().pb_4().child(self.header(cx)).into_any_element());
        };
        if let Load::Ready(feed) = &self.list
            && let Some(review) = feed.items.get(index)
        {
            if self.kind == ReviewKind::Short
                && self.viewer_id().is_some_and(|owner| {
                    (review.author_id == Some(owner) && review.id.is_some())
                        || matches!(&self.own, Load::Ready(Some(own)) if review.id == Some(own.id))
                })
            {
                return None;
            }
            return Some(row.pb_3().child(self.review(index, review)).into_any_element());
        }
        Some(row.pb_5().child(self.status()).into_any_element())
    }

    fn action(&mut self, action: ReviewAction, window: &mut Window, cx: &mut Context<Self>) {
        use ReviewAction as A;
        match action {
            A::Short(short) => self.select_kind(
                if short {
                    ReviewKind::Short
                } else {
                    ReviewKind::Long
                },
                cx,
            ),
            A::Newest(newest) => {
                let sort = if newest {
                    ReviewSort::Newest
                } else {
                    ReviewSort::Default
                };
                if self.sort != sort {
                    self.sort = sort;
                    self.load_list(false, cx);
                }
            }
            A::Refresh => self.refresh(cx),
            A::Write => self.start_editor(window, cx),
            A::Load(more) => self.load_list(more, cx),
            _ if self.write.is_some() => (),
            A::Score(n) => {
                if let Some(draft) = &mut self.draft {
                    draft.score = ReviewScore::ALL.into_iter().find(|s| s.stars() == n);
                    cx.notify();
                }
            }
            A::Share => {
                if let Some(Draft {
                    action: ShortReviewAction::Publish { share_to_dynamics },
                    ..
                }) = &mut self.draft
                {
                    *share_to_dynamics = !*share_to_dynamics;
                    cx.notify();
                }
            }
            A::Cancel => {
                self.draft = None;
                self.notice = None;
                cx.notify();
            }
            A::Save => self.save(window, cx),
        }
    }

    fn header(&self, cx: &Context<Self>) -> AnyElement {
        let own = self.own_review();
        let short = self.kind == ReviewKind::Short;
        let busy = self.write.is_some();
        let editor = self.draft.as_ref().filter(|_| short).map(|draft| ReviewEditor {
            score: draft.score.map(ReviewScore::stars),
            count: self.input.read(cx).value().chars().count(),
            limit: SHORT_REVIEW_LIMIT,
            share: match draft.action {
                ShortReviewAction::Publish { share_to_dynamics } => Some(share_to_dynamics),
                _ => None,
            },
            busy,
        });
        let slots = editor
            .as_ref()
            .map(|_| {
                Textarea::new(&self.input)
                    .disabled(busy)
                    .accessibility_id("pgc-short-content")
                    .into_any_element()
            })
            .into_iter()
            .collect();
        let data = Reviews {
            title: self.title.clone(),
            rating: self.rating.map(|r| (r.score, r.count)),
            short,
            total: self.totals.get(&self.kind).copied(),
            newest: self.sort == ReviewSort::Newest,
            refresh: self.list_request.is_none() && !busy,
            write: (
                self.own_label(own.as_ref()),
                !busy && (self.own_request.is_none() || own.is_some() || self.draft.is_some()),
            ),
            notice: self.notice.clone(),
            editor,
            own_error: match (&self.viewer, &self.own) {
                (Err(error), _) | (_, Load::Failed(error)) if short && own.is_none() => {
                    Some(format!("无法读取我的短评 · {error}"))
                }
                _ => None,
            },
            own: own.filter(|_| short).map(|r| ReviewRow {
                author: "我的短评".into(),
                stars: r.score.map(ReviewScore::stars),
                content: r.content.trim().into(),
                ..Default::default()
            }),
        };
        host::panel(
            "reviews-header",
            self.palette,
            data,
            &self.events,
            slots,
            |data, ctx, s, tx| {
                use nsh_core::prelude::*;
                data.render(ctx, s, ui::nsh_host::slot(0).w_full().h(px(100. * s)), move |action| {
                    tx.send(action)
                })
            },
        )
    }

    fn status(&self) -> AnyElement {
        let (notice, message, load) = match &self.list {
            Load::Loading => (Notice::Loading, "正在加载评价…".to_owned(), None),
            Load::Failed(error) => (Notice::Error, format!("评价加载失败 · {error}"), Some(false)),
            Load::Ready(feed) if feed.next.is_none() && feed.items.is_empty() => {
                (Notice::Empty, "暂无评价".into(), None)
            }
            Load::Ready(feed) if feed.next.is_some() => match &feed.pagination {
                Pagination::Failed(error) => {
                    (Notice::Error, format!("未能加载更多评价 · {error}"), Some(true))
                }
                Pagination::Manual => (Notice::Empty, String::new(), Some(true)),
                Pagination::Automatic if self.list_request.is_some() => {
                    (Notice::Loading, "正在加载更多评价…".into(), None)
                }
                _ => return div().into_any_element(),
            },
            _ => return div().into_any_element(),
        };
        host::panel(
            "reviews-status",
            self.palette,
            (notice, message, load),
            &self.events,
            vec![],
            |(notice, message, load), ctx, _, tx| {
                use nsh_core::prelude::*;
                view()
                    .items_center()
                    .child((!message.is_empty()).then(|| notice.inline(ctx, message.clone())))
                    .child(load.map(|more| {
                        ui_nsh_widgets::controls::pill_button(
                            ctx,
                            None,
                            if message.is_empty() {
                                "加载更多"
                            } else {
                                "重试"
                            },
                            || false,
                            || false,
                            move || tx.send(ReviewAction::Load(more)),
                        )
                    }))
            },
        )
    }

    fn review(&self, index: usize, review: &Review) -> AnyElement {
        let article = review.article.filter(|_| self.kind == ReviewKind::Long);
        let (content, images) = if article.is_some() {
            preview(&review.content)
        } else {
            (review.content.trim().into(), false)
        };
        let row = ReviewRow {
            author: review.author.clone(),
            avatar: review.avatar.clone(),
            date: review.date.clone(),
            stars: review.score.map(ReviewScore::stars),
            title: review.title.clone(),
            content,
            article: article.is_some(),
            images,
            likes: review.likes,
        };
        let Some(article) = article else {
            return host::panel(
                ("review", index),
                self.palette,
                row,
                &self.events,
                vec![],
                |row, _, s, _| row.render(s),
            );
        };
        let card = ui::nsh_host::Surface {
            id: ("review", index).into(),
            palette: self.palette,
            slots: vec![],
            model: Article(row),
        };
        let palette = self.palette;
        RowButton::new(("pgc-review-article", index))
            .w_full()
            .items_stretch()
            .cursor_pointer()
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(move |row| row.border_color(rgb(palette.accent)))
            .on_click(move |_, window, cx| {
                window.dispatch_action(Box::new(OpenContentLink(article.url())), cx)
            })
            .child(card)
            .into_any_element()
    }
}

#[derive(PartialEq)]
struct Article(ReviewRow);
impl ui::nsh_host::Widget for Article {
    fn render(&self) -> nsh_core::element::View {
        self.0.render(ui::nsh_host::desktop_scale())
    }
}

fn preview(content: &str) -> (String, bool) {
    let images = content.contains("[图片]");
    let text = content
        .replace("[图片]", "")
        .trim()
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n");
    (text, images)
}

#[cfg(test)]
mod tests {
    use super::{Pagination, Review, ReviewCursor, ReviewFeed, ReviewId, ReviewPage, preview};

    #[test]
    fn empty_or_duplicate_pages_pause_until_a_manual_append_adds_rows() {
        let mut feed = ReviewFeed::default();
        let page = |ids: &[u64], next: &str| ReviewPage {
            items: ids
                .iter()
                .map(|&id| Review {
                    id: ReviewId::new(id),
                    author_id: None,
                    author: String::new(),
                    avatar: None,
                    likes: None,
                    title: None,
                    content: String::new(),
                    date: None,
                    score: None,
                    article: None,
                })
                .collect(),
            next: Some(ReviewCursor(next.into())),
            total: None,
        };
        feed.append(page(&[1, 2], "a"));
        assert!(matches!(feed.pagination, Pagination::Automatic));
        for rows in [&[1, 2][..], &[]] {
            feed.append(page(rows, "b"));
            assert!(matches!(feed.pagination, Pagination::Manual));
            assert_eq!(feed.items.len(), 2);
            assert_eq!(feed.next, Some(ReviewCursor("b".into())));
        }
        feed.append(page(&[2, 3], "c"));
        assert_eq!(feed.items.len(), 3);
        assert!(matches!(feed.pagination, Pagination::Automatic));
    }

    #[test]
    fn preview_trims_paragraph_indents_and_separates_image_markers() {
        assert_eq!(preview("　 好看 "), ("好看".into(), false));
        assert_eq!(preview("　第一段\n\n  第二段 [图片]"), ("第一段\n\n第二段".into(), true));
        assert_eq!(preview("[图片]"), (String::new(), true));
    }
}
