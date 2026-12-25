use ui_dynamics::interactive::Controls;
use ui_core::network::{Priority, ReadExecutor};
use std::{num::NonZeroU64, sync::Arc};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    article::{ArticleUpdate as Update, Article, ArticleBlock, ArticleSource, TextKind},
    comments::Picture,
    dynamics::DynamicId,
    links::{CommentAnchor, SpaceLink},
    space::relations::{RelationEdit, RelationshipChange},
};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, EventEmitter, ListState, ListOffset, ListAlignment,
    Subscription, Task, Window, component::WindowExt, div, prelude::*, px, rgb,
};
use ui_kit::ui::nsh_host::{self, Surface, Widget};
use ui_nsh_widgets::{
    article as reader,
    dynamics::{self, Tool},
    rich_text::Run,
};
use ui_core::preferences::{CommentPrefs, InteractionPrefs};
use ui_core::snapshot::Read;
use ui_core::accounts::AccountChanges;
use crate::{
    OpenContentLink, OpenSpace, ShareMessage,
    comments::{CommentCountChanged, CommentsView},
    dynamics_view::{
        DynamicsView, Reader, Writer,
        compose::{ComposeMode, ComposerEvent, ComposerView, RepostTarget},
    },
    gallery::{pictures},
    ui::{self, Palette},
};

const COLUMN: f32 = 700.;
const GUTTER: f32 = 24.;

pub(crate) enum ArticleEvent {
    Loaded,
    Dynamic(DynamicId),
    SignIn,
}

struct Reading {
    article: Article,
    photos: Arc<[Picture]>,
    image_blocks: Vec<usize>,
    rows: ListState,
}

impl Reading {
    fn comments_row(&self) -> usize {
        self.article.blocks.len() + 2
    }

    fn scroll_to_comments(&self) {
        self.rows.scroll_to(ListOffset {
            item_ix: self.comments_row(),
            offset_in_item: px(0.),
        });
    }
}

pub(crate) struct ArticleView {
    events: Option<async_channel::Sender<(u64, Command)>>,
    api: Application,
    source: ArticleSource,
    opening: Option<CommentAnchor>,
    account_revision: u64,
    reader: Result<Reader, RequestError>,
    page: Read<Reading>,
    following: Read<bool>,
    comments: Option<(Entity<CommentsView>, Subscription)>,
    work: Option<Task<()>>,
    editor: Option<(Entity<ComposerView>, Subscription)>,
    notice: Option<String>,
    palette: Palette,
    width: f32,
    scale: f32,
}

impl EventEmitter<ArticleEvent> for ArticleView {}

impl ArticleView {
    pub(crate) fn new(
        source: ArticleSource,
        opening: Option<CommentAnchor>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            events: None,
            api: crate::application(cx),
            source,
            opening,
            account_revision: AccountChanges::revision(cx, Purpose::Main),
            reader: Reader::selected(&crate::application(cx)),
            page: Read::Idle,
            following: Read::Idle,
            comments: None,
            work: None,
            editor: None,
            notice: None,
            palette: Palette::LIGHT,
            width: 680.,
            scale: 1.,
        };
        view.load(cx);
        view
    }

    pub(crate) fn location(&self) -> (ArticleSource, Option<CommentAnchor>) {
        (self.source, self.opening)
    }

    pub(crate) fn activate(&mut self, cx: &mut Context<Self>) {
        self.account_changed(cx);
        if let Some((comments, _)) = &self.comments {
            comments.update(cx, |comments, cx| comments.activate(cx));
        }
    }

    pub(crate) fn title(&self) -> String {
        self.article().map_or_else(
            || match self.source {
                ArticleSource::Opus(_) => "动态详情".into(),
                ArticleSource::Read(_) => "专栏".into(),
            },
            Article::display_title,
        )
    }

    fn init_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Read::Ready(reading) = &self.page else { return };
        let Some(content) = reading.article.comment_content() else {
            return;
        };
        let url = reading.article.source.url();
        let anchor = self.opening.take();
        if anchor.is_some() {
            reading.scroll_to_comments();
        }
        let url = anchor.map_or_else(|| url.clone(), |anchor| anchor.url(&url));
        let comments =
            cx.new(|cx| CommentsView::inline_in_list(content, url, reading.rows.clone(), window, cx));
        let events = cx.subscribe(&comments, |view, _, event: &CommentCountChanged, cx| {
            if let Read::Ready(reading) = &mut view.page
                && reading.article.subject == Some(event.subject)
                && let Some(count) = &mut reading.article.comments
            {
                *count = event.change.apply(*count);
                cx.notify();
            }
        });
        self.comments = Some((comments, events));
        cx.notify();
    }

    pub(crate) fn account_changed(&mut self, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.account_revision != revision {
            self.account_revision = revision;
            self.reader = Reader::selected(&crate::application(cx));
            self.work.take();
            self.notice = None;
            let current = self
                .reader
                .as_ref()
                .ok()
                .and_then(|reader| reader.writer.as_ref())
                .map(|writer| writer.session.account().mid);
            if self.editor.as_ref().is_some_and(|(editor, _)| {
                let editor = editor.read(cx);
                Some(editor.owner()) != current && !editor.is_submitting()
            }) {
                self.editor.take();
            }
            self.load(cx);
        }
    }

    pub(crate) fn set_layout(
        &mut self,
        width: f32,
        palette: Palette,
        prefs: &CommentPrefs,
        interactions: InteractionPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scale = ui::scale(window);
        if self.comments.is_none() && self.article().is_some_and(|a| a.subject.is_some()) {
            self.init_comments(window, cx);
        }
        if let Some((comments, _)) = &self.comments {
            comments.update(cx, |comments, cx| {
                comments.set_layout(column_width(width, scale), palette, prefs, interactions, cx)
            });
        }
        if self.scale != scale
            && let Read::Ready(reading) = &self.page
        {
            reading.rows.remeasure();
        }
        if self.width != width || self.palette != palette || self.scale != scale {
            self.scale = scale;
            self.width = width;
            self.palette = palette;
            if let Some((editor, _)) = &self.editor {
                editor.update(cx, |editor, cx| editor.set_palette(palette, cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn has_overlay(&self, cx: &gpui_kit::App) -> bool {
        self.editor.is_some()
            || self
                .comments
                .as_ref()
                .is_some_and(|(view, _)| view.read(cx).has_panel())
    }

    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((editor, _)) = &self.editor else {
            return self.comments.as_ref().is_some_and(|(view, _)| {
                view.update(cx, |comments, cx| comments.dismiss_panel(window, cx))
            });
        };
        if !editor.read(cx).is_submitting() {
            self.editor.take();
            cx.notify();
        }
        true
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.comments = None;
        self.following = Read::Idle;
        let api = self.api.clone();
        let source = self.source;
        let cookie = self.reader.as_ref().ok().and_then(Reader::cookie).cloned();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    api.articles().article(source, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.page = result
                    .map(|article| {
                        let (image_blocks, photos): (Vec<_>, Vec<_>) = article
                            .blocks
                            .iter()
                            .enumerate()
                            .filter_map(|(index, block)| match block {
                                ArticleBlock::Image(image) => Some((
                                    index,
                                    Picture {
                                        url: image.still.clone(),
                                        width: image.size.map_or(0, |size| size.0),
                                        height: image.size.map_or(0, |size| size.1),
                                        motion: image.motion.clone(),
                                    },
                                )),
                                _ => None,
                            })
                            .unzip();
                        let rows = ListState::new(
                            article.blocks.len() + 2 + usize::from(article.subject.is_some()),
                            ListAlignment::Top,
                            px(480.),
                        );
                        Reading { article, photos: photos.into(), image_blocks, rows }
                    })
                    .into();
                view.load_following(cx);
                cx.emit(ArticleEvent::Loaded);
                cx.notify();
            });
        });
        self.page = Read::Loading { _task: task };
        cx.notify();
    }

    fn article(&self) -> Option<&Article> {
        match &self.page {
            Read::Ready(reading) => Some(&reading.article),
            _ => None,
        }
    }

    fn writer(&mut self, cx: &mut Context<Self>) -> Option<Writer> {
        match self.reader.as_ref() {
            Ok(reader) if let Some(writer) = &reader.writer => Some(writer.clone()),
            Ok(_) => {
                cx.emit(ArticleEvent::SignIn);
                None
            }
            Err(error) => {
                self.notice = Some(error.to_string());
                cx.notify();
                None
            }
        }
    }

    fn update_article(&mut self, update: Update, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let Some(writer) = self.writer(cx) else {
            return;
        };
        self.notice = None;
        let api = self.api.clone();
        self.work = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { update.submit(&api, &writer.session, &writer.cookie) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.work.take();
                match result {
                    Ok(()) => {
                        if let Read::Ready(reading) = &mut view.page {
                            let stat = match update {
                                Update::Like(..) => &mut reading.article.likes,
                                Update::Favorite(..) => &mut reading.article.favorites,
                            };
                            if let Some(stat) = stat {
                                stat.toggle();
                            }
                        }
                        if matches!(update, Update::Like(..)) {
                            DynamicsView::note_change(cx);
                        }
                    }
                    Err(error) => view.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn repost(&mut self, id: DynamicId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(article) = self.article() else {
            return;
        };
        let target = RepostTarget {
            id,
            author: article.author.clone(),
            title: article.title.as_ref().unwrap_or(&article.summary).clone(),
            cover: article.cover.clone(),
            comment_subject: article.subject.filter(|_| !article.comments_closed),
        };
        let Some(writer) = self.writer(cx) else {
            return;
        };
        let editor = cx.new(|cx| {
            ComposerView::new(
                ComposeMode::Repost(target),
                self.api.clone(),
                writer,
                None,
                crate::composer_chrome,
                window,
                cx,
            )
        });
        editor.update(cx, |editor, cx| editor.set_palette(self.palette, cx));
        let events = cx.subscribe_in(&editor, window, |view, _, event: &ComposerEvent, window, cx| {
            view.editor.take();
            if let ComposerEvent::Published { warning, .. } = event {
                view.notice = warning.clone();
                if warning.is_none() {
                    window.push_notification("已转发到动态", cx);
                }
                if let Read::Ready(reading) = &mut view.page {
                    reading.article.forwards =
                        reading.article.forwards.map(|count| count.saturating_add(1));
                }
                DynamicsView::note_change(cx);
            }
            cx.notify();
        });
        self.editor = Some((editor, events));
        cx.notify();
    }

    fn load_following(&mut self, cx: &mut Context<Self>) {
        let Some(uid) = self.article().and_then(|a| a.author.as_ref()).map(|a| a.id) else {
            return;
        };
        let Ok(reader) = &self.reader else {
            return;
        };
        let Some(writer) = &reader.writer else {
            self.following = Read::Ready(false);
            return;
        };
        let account = writer.session.account().mid;
        if account == uid {
            return;
        }
        let api = self.api.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    api.space_client()?.relationship(account, uid)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.following = match result {
                    Ok(relation) if relation.blocked() => Read::Idle,
                    Ok(relation) => Read::Ready(relation.follows()),
                    Err(error) => Read::Failed(error),
                };
                cx.notify();
            });
        });
        self.following = Read::Loading { _task: task };
        cx.notify();
    }

    fn toggle_follow(&mut self, uid: NonZeroU64, cx: &mut Context<Self>) {
        let Read::Ready(follows) = self.following else {
            return;
        };
        let Some(writer) = self.writer(cx) else { return };
        let account = writer.session.account().mid;
        let api = self.api.clone();
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let change = if follows {
            RelationshipChange::Unfollow
        } else {
            RelationshipChange::Follow
        };
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let client = api.space_client()?;
                    if client.uid() != Some(account) {
                        return Err(RequestError::Unavailable("主账号已切换，请重试。".into()));
                    }
                    client.edit_relations(account, RelationEdit::Relationship(uid, change))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.following = result.map(|()| !follows).into();
                if matches!(view.following, Read::Ready(_)) {
                    ui_core::card_follow::CardFollows::apply_user_change(revision, uid, change, cx);
                    DynamicsView::note_change(cx);
                }
                cx.notify();
            });
        });
        self.following = Read::Loading { _task: task };
        cx.notify();
    }

    fn dispatch(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.article().map_or(self.source, |a| a.source);
        match command {
            Command::Retry => self.load(cx),
            Command::Web => crate::browser::open(source.url().as_str(), cx),
            Command::Copy => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(source.url().to_string()));
                window.push_notification("已复制链接", cx);
            }
            Command::Author(uid) => {
                window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(uid))), cx)
            }
            Command::Follow(uid) => {
                if matches!(self.following, Read::Failed(_)) {
                    self.load_following(cx)
                } else {
                    self.toggle_follow(uid, cx)
                }
            }
            Command::Share => {
                if let Some(card) = self.article().and_then(Article::share_card) {
                    window.dispatch_action(Box::new(ShareMessage(card)), cx)
                }
            }
            Command::Post(id) => cx.emit(ArticleEvent::Dynamic(id)),
            Command::Like(id, value) => self.update_article(Update::Like(value, id), cx),
            Command::Favorite(value) => self.update_article(Update::Favorite(value, source), cx),
            Command::Repost(id) => self.repost(id, window, cx),
            Command::Comments => {
                if let Read::Ready(r) = &self.page {
                    r.scroll_to_comments();
                    cx.notify()
                }
            }
            Command::Image(i) => {
                if let Read::Ready(r) = &self.page {
                    pictures::open(r.photos.clone(), i, window, cx)
                }
            }
            Command::Link(row, i) => {
                if let Some(ArticleBlock::Text { spans, .. }) =
                    self.article().and_then(|a| a.blocks.get(row))
                    && let Some(link) = spans.get(i).and_then(|s| s.link.clone())
                {
                    window.dispatch_action(Box::new(OpenContentLink(link)), cx)
                }
            }
        }
    }
    fn surface(&self, row: usize, content: Content) -> AnyElement {
        Controls(Surface {
            id: ("article-block", row).into(),
            model: Block {
                content,
                revision: self.account_revision,
                send: self.events.clone(),
            },
            palette: self.palette,
            slots: vec![],
        })
        .into_any_element()
    }
    fn menu(&self) -> Vec<Tool<Command>> {
        let mut items = vec![
            Tool::new("复制链接", Command::Copy),
            Tool::new("网页打开", Command::Web),
        ];
        if self.article().and_then(Article::share_card).is_some() {
            items.push(Tool::new("分享至私信", Command::Share));
        }
        if let ArticleSource::Opus(id) = self.source
            && self.article().and_then(Article::column_id).is_none()
        {
            items.push(Tool::new("查看动态", Command::Post(DynamicId(id))));
        }
        items
    }
    fn header(&self, a: &Article) -> Content {
        let author = a.author.as_ref().map(|p| p.id);
        let follow = author.and_then(|uid| {
            let (label, active, enabled) = match &self.following {
                Read::Idle => return None,
                Read::Ready(true) => ("已关注", false, true),
                Read::Ready(false) => ("＋ 关注", true, true),
                Read::Loading { .. } => ("处理中…", false, false),
                Read::Failed(_) => ("重查关注状态", false, true),
            };
            let mut tool = Tool::new(label, Command::Follow(uid)).enabled(enabled);
            tool.active = active;
            Some(tool)
        });
        let meta = [
            a.published.clone(),
            a.comments.map(|n| format!("{n} 评论")),
            a.likes.and_then(|l| l.count).map(|n| format!("{n} 赞")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("  ·  ");
        Content::Header(
            reader::Header {
                title: a.title.clone().unwrap_or_default(),
                cover: a.cover.clone().filter(
                    |url| !matches!(a.blocks.first(),Some(ArticleBlock::Image(i)) if &i.still==url),
                ),
                author: a.author.as_ref().map(|p| (p.name.clone(), p.avatar.clone())),
                meta,
            },
            author,
            follow,
            self.menu(),
        )
    }
    fn footer(&self, a: &Article) -> Content {
        let mut items = vec![];
        let ready = self.work.is_none();
        use reader::Action;
        let number = |n: u64| n.to_string();
        if let Some((id, likes)) = a.dynamic.zip(a.likes) {
            items.push(
                Action::Like
                    .tool(likes.count.map(number), likes.active, Command::Like(id, !likes.active))
                    .enabled(ready),
            );
        }
        if let Some((id, n)) = a.dynamic.zip(a.forwards) {
            items.push(Action::Repost.tool(Some(number(n)), false, Command::Repost(id)));
        }
        if a.subject.is_some() {
            items.push(Action::Comments.tool(a.comments.map(number), false, Command::Comments));
        }
        if let Some(f) = a.favorites {
            items.push(
                Action::Favorite
                    .tool(f.count.map(number), f.active, Command::Favorite(!f.active))
                    .enabled(ready),
            );
        }
        items.push(Action::Share.tool(None, false, Command::Copy));
        Content::Actions(items, self.notice.clone())
    }
    fn document_row(&self, row: usize, _: &Context<Self>) -> Option<AnyElement> {
        let Read::Ready(r) = &self.page else {
            return None;
        };
        let content = if row == r.comments_row() {
            self.comments.as_ref()?.0.clone().into_any_element()
        } else {
            let block = if row == 0 {
                self.header(&r.article)
            } else if row + 1 == r.comments_row() {
                self.footer(&r.article)
            } else {
                let index = row - 1;
                match r.article.blocks.get(index)? {
                    ArticleBlock::Text { kind, spans } => {
                        let kind = match kind {
                            TextKind::Paragraph => reader::Kind::Paragraph,
                            TextKind::Heading => reader::Kind::Heading,
                            TextKind::Quote => reader::Kind::Quote,
                            TextKind::Code => reader::Kind::Code,
                        };
                        Content::Text(
                            kind,
                            spans
                                .iter()
                                .enumerate()
                                .map(|(i, s)| {
                                    let run = if let Some(source) = &s.emoji {
                                        Run::Emote {
                                            source: source.clone(),
                                            label: s.text.clone(),
                                            large: false,
                                        }
                                    } else if s.link.is_some() {
                                        Run::link(s.text.clone(), Command::Link(index, i))
                                    } else {
                                        Run::Plain(s.text.clone())
                                    };
                                    reader::Span {
                                        run,
                                        bold: s.bold,
                                        italic: s.italic,
                                        strike: s.strike,
                                    }
                                })
                                .collect(),
                        )
                    }
                    ArticleBlock::Image(image) => Content::Image(
                        r.image_blocks.binary_search(&index).ok()?,
                        image.still.clone(),
                        image.size,
                    ),
                    ArticleBlock::Rule => Content::Rule,
                }
            };
            self.surface(row, block)
        };
        Some(
            div()
                .w_full()
                .max_w(ui::rem(COLUMN + 2. * GUTTER))
                .mx_auto()
                .px(ui::rem(GUTTER))
                .when(row == 0, |row| row.pt(ui::rem(28.)))
                .pb(ui::rem(if row == r.comments_row() { 28. } else { 18. }))
                .child(content)
                .into_any_element(),
        )
    }
}

#[derive(Clone, PartialEq)]
enum Command {
    Author(NonZeroU64),
    Follow(NonZeroU64),
    Retry,
    Web,
    Copy,
    Share,
    Post(DynamicId),
    Like(DynamicId, bool),
    Repost(DynamicId),
    Favorite(bool),
    Comments,
    Image(usize),
    Link(usize, usize),
}
#[derive(PartialEq)]
enum Content {
    Header(reader::Header, Option<NonZeroU64>, Option<Tool<Command>>, Vec<Tool<Command>>),
    Text(reader::Kind, Vec<reader::Span<Command>>),
    Image(usize, String, Option<(u32, u32)>),
    Rule,
    Actions(Vec<Tool<Command>>, Option<String>),
    Status(String, Vec<Tool<Command>>),
}
struct Block {
    content: Content,
    revision: u64,
    send: Option<async_channel::Sender<(u64, Command)>>,
}
impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.content == other.content
            && matches!((&self.send,&other.send),(Some(a),Some(b)) if a.same_channel(b))
    }
}
impl Widget for Block {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::tokens::*;
        let sender = stored(self.send.clone());
        let revision = self.revision;
        let send = move |a| {
            sender.with(|tx| {
                if let Some(tx) = tx {
                    let _ = tx.try_send((revision, a));
                }
            })
        };
        let scale = nsh_host::desktop_scale();
        match &self.content {
            Content::Header(h, uid, follow, more) => {
                let uid = *uid;
                let follow = follow.as_ref().map(|t| dynamics::tools(std::slice::from_ref(t), send));
                dynamics::menu(
                    h.render(
                        false,
                        scale,
                        move || {
                            if let Some(uid) = uid {
                                send(Command::Author(uid))
                            }
                        },
                        follow,
                    ),
                    more,
                    send,
                )
            }
            Content::Text(kind, spans) => {
                reader::paragraph(*kind, spans.clone(), move || 16. * scale, send)
            }
            Content::Image(i, url, size) => {
                let i = *i;
                reader::picture(i, url.clone(), *size, || false, move || send(Command::Image(i)))
            }
            Content::Rule => reader::rule(),
            Content::Actions(items, notice) => view()
                .w_full()
                .child(reader::actions(items, send))
                .child(notice.clone().map(|s| text(s).text_color(ACCENT))),
            Content::Status(label, items) => {
                use ui_nsh_widgets::status::Notice;
                let status = if items.is_empty() {
                    Notice::Loading
                } else {
                    Notice::Error
                };
                view()
                    .gap(px(10.))
                    .child(status.inline(computed(ControlStyle::default), label.clone()))
                    .child(dynamics::tools(items, send))
            }
        }
    }
}

impl Render for ArticleView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((editor, _)) = &self.editor {
            return editor.clone().into_any_element();
        }
        self.events.get_or_insert_with(|| {
            let (send, rx) = async_channel::bounded(32);
            cx.spawn_in(window, async move |view, cx| {
                while let Ok((revision, command)) = rx.recv().await {
                    if view
                        .update_in(cx, |v, w, cx| {
                            if revision == v.account_revision {
                                v.dispatch(command, w, cx)
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            send
        });
        let body = match &self.page {
            Read::Ready(r) => ui::virtual_list("article-scroll", &r.rows, cx, Self::document_row),
            state => {
                let (label, items) = if let Read::Failed(error) = state {
                    let mut items = self.menu();
                    items.insert(0, Tool::new("重新加载", Command::Retry));
                    (error.to_string(), items)
                } else {
                    ("正在加载正文…".into(), vec![])
                };
                div()
                    .w_full()
                    .max_w(ui::rem(COLUMN + 2. * GUTTER))
                    .mx_auto()
                    .px(ui::rem(GUTTER))
                    .py_6()
                    .child(self.surface(0, Content::Status(label, items)))
            }
        };
        div()
            .id("article-reader")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(self
                .palette
                .reading_surface()
                .unwrap_or_else(|| rgb(self.palette.surface)))
            .child(body)
            .into_any_element()
    }
}

fn column_width(width: f32, scale: f32) -> f32 {
    (width - 2. * GUTTER * scale).clamp(1., COLUMN * scale)
}
