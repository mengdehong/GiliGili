use crate::interactive::Controls;
use gpui_kit::component::WindowExt;
use nsh_core::element::ParentElement as _;
use std::{num::NonZeroU64, sync::Arc};
use app_core::{
    comments::Picture,
    dynamics::{Access, DetailTarget, DynamicAction, DynamicId, MediaKind, ReservationControl, Topic},
};
use gpui_kit::{AnyElement, Context, Div, Stateful, Window, div, prelude::*};
use ui_kit::{
    gallery::pictures,
    ui::{
        self, Palette,
        nsh_host::{self, Surface, Widget},
    },
};
use ui_nsh_widgets::{
    dynamics::{self as feed, Tool},
    rich_text::{self, Run},
};
use url::Url;
use crate::{
    Body, DynamicsEvent, DynamicsView, PostSnapshot, Screen, Panel, Load,
    compose::ComposeMode,
    snapshot::{BodyPlan, CardContent, SpanKind, TextAction},
};

#[derive(Clone, PartialEq)]
pub(super) enum Command {
    Discuss(crate::DiscussionTab),
    Sort(i32),
    TopicLike(Topic, bool),
    TopicFavorite(Topic, bool),
    TopicReport(Topic),
    TopicCopy(Topic),
    Expand(DynamicId),
    User(NonZeroU64),
    Topic(Topic),
    Query(String),
    Link(Url),
    Photos(Arc<[Picture]>, usize),
    Open(DynamicId),
    Action(DynamicId, Op),
    Follow(Option<NonZeroU64>),
    Mine,
    Vote(DynamicId, NonZeroU64),
    Reserve(DynamicId, DynamicId, NonZeroU64),
    Choice(NonZeroU64),
    SubmitVote,
    Reason(u32),
    Report,
    Block,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Op {
    Like(bool),
    Repost,
    Comments(bool),
    Copy,
    Share,
    Export,
    Edit,
    Pin(bool),
    Privacy(bool),
    Check,
    Delete,
    Report,
    Block,
    Folded,
}

impl DynamicsView {
    pub(super) fn dispatch(&mut self, event: Command, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Command::Discuss(tab) => self.select_discussion(tab, cx),
            Command::Sort(sort) => self.choose_sort(sort, cx),
            Command::TopicLike(t, v) => {
                self.topic_action(t, app_core::dynamics::TopicAction::Like(v), window, cx)
            }
            Command::TopicFavorite(t, v) => {
                self.topic_action(t, app_core::dynamics::TopicAction::Favorite(v), window, cx)
            }
            Command::TopicReport(t) => cx.open_url(app_core::dynamics::topic_report_url(&t).as_str()),
            Command::TopicCopy(t) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(t.url().to_string()));
                window.push_notification("已复制链接", cx);
            }
            Command::Expand(id) => {
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id);
                }
                cx.notify();
            }
            Command::User(id) => cx.emit(DynamicsEvent::User(id)),
            Command::Topic(t) => cx.emit(DynamicsEvent::Open(Screen::Topic(t))),
            Command::Query(q) => cx.emit(DynamicsEvent::Search(q)),
            Command::Link(url) => cx.emit(DynamicsEvent::Link(url)),
            Command::Photos(photos, i) => pictures::open(photos, i, window, cx),
            Command::Open(id) => cx.emit(DynamicsEvent::Open(Screen::Post(DetailTarget::Dynamic(id)))),
            Command::Follow(id) => self.choose_followed_author(id, cx),
            Command::Mine => self.own_posts(cx),
            Command::Choice(id) => self.toggle_choice(id, cx),
            Command::SubmitVote => self.submit_vote(window, cx),
            Command::Reason(code) => {
                if let Some(Panel::Report { reason, .. }) = &mut self.panel {
                    *reason = Some(code);
                    cx.notify();
                }
            }
            Command::Report => self.submit_report(window, cx),
            Command::Block => self.block_report_author(window, cx),
            Command::Vote(id, vote) => self.open_vote(id, vote, cx),
            Command::Reserve(root, id, key) => {
                if let Some(post) = self.current_post(root)
                    && let Some(r) =
                        std::iter::successors(Some(post.as_ref()), |p| p.original.as_deref())
                            .find(|p| p.id == id)
                            .and_then(|p| p.reservation.as_ref())
                            .filter(|r| r.id == key)
                {
                    self.click_reservation(id, r.clone(), window, cx)
                }
            }
            Command::Action(id, op) => {
                let Some(post) = self.current_post(id) else {
                    return;
                };
                match op {
                    Op::Like(value) => self.post_action(id, DynamicAction::Like(value), window, cx),
                    Op::Repost => {
                        self.open_editor(ComposeMode::Repost(post.as_ref().into()), window, cx)
                    }
                    Op::Comments(true) => self.show_discussion_comments(window, cx),
                    Op::Comments(false) => self.toggle_comments(&post, window, cx),
                    Op::Copy => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.url().to_string()));
                        window.push_notification("已复制链接", cx);
                    }
                    Op::Share => self.share_post(&post, cx),
                    Op::Export => self.export_post(post.as_ref().clone(), window, cx),
                    Op::Edit => self.open_edit(&post, window, cx),
                    Op::Pin(value) => self.post_action(id, DynamicAction::Pin(value), window, cx),
                    Op::Privacy(private) => self.post_action(
                        id,
                        DynamicAction::Access(if private { Access::Private } else { Access::Public }),
                        window,
                        cx,
                    ),
                    Op::Check => self.manual_check(id, cx),
                    Op::Delete => self.confirm_delete(id, window, cx),
                    Op::Report => {
                        if let Some(author) = &post.author {
                            self.open_report(id, author.clone(), window, cx)
                        }
                    }
                    Op::Block => {
                        if let Some(author) = &post.author {
                            self.confirm_block(author.id, &author.name, window, cx)
                        }
                    }
                    Op::Folded => self.open_folded(post.folded_ids.clone(), cx),
                }
            }
        }
    }

    fn current_post(&self, id: DynamicId) -> Option<std::rc::Rc<app_core::dynamics::Post>> {
        let post = if let Some(Panel::Folded(Load::Ready(posts))) = &self.panel {
            posts.iter().find(|p| p.id == id)?
        } else if let Body::Post(_, Load::Ready(post), _) = &self.body {
            post
        } else {
            let rows = &self.body.listing()?.posts.rows;
            let crate::FeedRow::Post(post) = rows.get(*rows.positions.get(&id)?)? else {
                return None;
            };
            post
        };
        (post.id == id).then(|| post.handle())
    }
}

fn runs(plan: &BodyPlan) -> Vec<Run<Command>> {
    let mut out = vec![];
    let mut offset = 0;
    for span in &plan.spans {
        if span.range.start < offset {
            continue;
        }
        if offset < span.range.start {
            out.push(Run::Plain(plan.text[offset..span.range.start].to_owned()));
        }
        let label = plan.text[span.range.clone()].to_owned();
        out.push(match &span.kind {
            SpanKind::Accent(None) => Run::Highlight(label),
            SpanKind::Accent(Some(a)) => Run::link(
                label,
                match a {
                    TextAction::Link(url) => Command::Link(url.clone()),
                    TextAction::Topic(topic) => Command::Topic(topic.clone()),
                    TextAction::Search(query) => Command::Query(query.clone()),
                    TextAction::User(uid) => Command::User(*uid),
                },
            ),
            SpanKind::Emoji { token, url } => Run::Emote {
                source: url.clone().unwrap_or_default(),
                label: token.clone(),
                large: false,
            },
        });
        offset = span.range.end;
    }
    if offset < plan.text.len() {
        out.push(Run::Plain(plan.text[offset..].to_owned()));
    }
    out
}
#[derive(PartialEq)]
struct Upload(Vec<Run<Command>>);
impl Widget for Upload {
    fn render(&self) -> nsh_core::element::View {
        nsh_core::prelude::view().child(rich_text::paragraph(
            self.0.clone(),
            16. * nsh_host::desktop_scale(),
            false,
            |_| {},
        ))
    }
}
pub fn upload_title(
    title: &str,
    emotes: Option<&std::collections::HashMap<String, String>>,
    palette: Palette,
) -> AnyElement {
    Surface {
        id: "upload-title".into(),
        model: Upload(runs(&BodyPlan::upload(title, emotes))),
        palette,
        slots: vec![],
    }
    .into_any_element()
}

#[derive(PartialEq)]
pub(super) enum Content {
    Post(Box<feed::Card<Command>>, feed::Layout),
    Author(feed::Author, Command),
    Tools(Vec<Tool<Command>>),
    Reaction(Box<feed::Card<Command>>),
    Topic(String, Vec<Tool<Command>>),
    Vote(String, String, Vec<(Tool<Command>, Option<String>)>),
}
pub(super) struct Model {
    content: Content,
    revision: u64,
    send: async_channel::Sender<(u64, Command)>,
}
impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        self.send.same_channel(&other.send)
            && self.revision == other.revision
            && self.content == other.content
    }
}
impl Widget for Model {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::{prelude::*, element::ImageSrc};
        use ui_nsh_widgets::tokens::*;
        let sender = stored(self.send.clone());
        let rev = self.revision;
        let send = move |cmd| {
            sender.with(|s| {
                let _ = s.try_send((rev, cmd));
            })
        };
        match &self.content {
            Content::Post(card, layout) => card.render("post", *layout, send),
            Content::Author(author, action) => {
                let action = action.clone();
                author.chip(nsh_host::desktop_scale(), move || send(action.clone()))
            }
            Content::Tools(items) => feed::tools(items, send),
            Content::Topic(description, actions) => view()
                .gap(px(8.))
                .child((!description.is_empty()).then(|| text(description.clone()).text_color(INK)))
                .child(feed::tools(actions, send)),
            Content::Reaction(card) => card.render("reaction", feed::Layout::default(), send),
            Content::Vote(title, meta, choices) => view()
                .w_full()
                .gap(px(8.))
                .child(text(title.clone()).text_color(INK).font_weight(FontWeight::SEMIBOLD))
                .child(text(meta.clone()).text_color(MUTED).text_size(px(13.)))
                .children(choices.iter().map(|(choice, photo)| {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(feed::tools(std::slice::from_ref(choice), send))
                        .child(photo.clone().map(|url| {
                            image(ImageSrc::from(url))
                                .size(px(104.))
                                .object_fit(ResizeMode::Contain)
                        }))
                })),
        }
    }
}

impl DynamicsView {
    pub(super) fn surface(&self, id: impl Into<gpui::ElementId>, content: Content) -> Controls<Model> {
        Controls(Surface {
            id: id.into(),
            model: Model {
                content,
                revision: self.account_revision,
                send: self.events.clone(),
            },
            palette: self.palette,
            slots: vec![],
        })
    }
    fn card_content(&self, root: DynamicId, c: CardContent<'_>) -> feed::Card<Command> {
        let post = c.post;
        let id = post.id;
        let byline = [
            Some(post.published.as_str()),
            post.published_action.as_deref(),
            post.pinned.then_some("置顶"),
            post.private.then_some("仅自己可见"),
            post.commercial.then_some("推广"),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let mut body = runs(c.body());
        let topic = post.topic.as_ref().map(|t| (t.name.clone(), Command::Topic(t.clone())));
        let pictures = c
            .pictures()
            .iter()
            .enumerate()
            .map(|(i, p)| feed::Photo {
                url: p.url.clone(),
                size: Some((p.width, p.height)),
                action: Command::Photos(c.pictures().clone(), i),
            })
            .collect();
        let mut media = vec![];
        if let Some(m) = self.prefs.filters.visible_media(post) {
            let (kind, badge, meta) = match &m.kind {
                MediaKind::Video { duration, views, danmaku } => (
                    feed::Kind::Video,
                    duration.map(ui::page::duration_label),
                    video_stats(views.as_deref(), danmaku.as_deref()),
                ),
                _ if m.target.as_ref().and_then(Url::host_str) == Some("live.bilibili.com") => {
                    (feed::Kind::Live, Some("直播".into()), String::new())
                }
                _ => (feed::Kind::Article, None, String::new()),
            };
            media.push(feed::Media {
                kind,
                title: m.label.clone(),
                summary: post.caption.clone().unwrap_or_default(),
                cover: m.cover.clone(),
                badge,
                meta,
                action: m.target.clone().map(Command::Link),
            });
        }
        if let Some(r) = &post.reservation {
            let (label, action) = match &r.control {
                ReservationControl::Link { label, url } => (label, Some(Command::Link(url.clone()))),
                ReservationControl::Toggle(t) => (
                    if t.reserved() {
                        &t.check_label
                    } else {
                        &t.uncheck_label
                    },
                    self.work.is_none().then_some(Command::Reserve(root, id, r.id)),
                ),
                ReservationControl::Unavailable(label) => (label, None),
            };
            media.push(feed::Media {
                kind: feed::Kind::Reserve,
                title: r.title.clone(),
                summary: [r.time.clone(), r.participation.clone()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · "),
                cover: None,
                badge: None,
                meta: label.clone(),
                action,
            });
        }
        let mut actions = vec![];
        if let Some(vote) = post.vote {
            actions.push(Tool::new("查看投票", Command::Vote(id, vote)));
        }
        if post.full_text_in_opus {
            actions.push(Tool::new("查看全文", Command::Open(id)));
        }
        if !post.folded_ids.is_empty() {
            actions.push(Tool::new(
                post.folded
                    .clone()
                    .unwrap_or_else(|| format!("展开 {} 条折叠动态", post.folded_ids.len())),
                Command::Action(id, Op::Folded),
            ));
        } else if let Some(reason) = &post.folded {
            body.push(Run::Plain(reason.clone()));
        }
        feed::Card {
            author: post
                .author
                .as_ref()
                .map(|a| (a.name.clone(), a.avatar.clone(), Command::User(a.id))),
            byline,
            topic,
            title: post.title.clone(),
            runs: body,
            pictures,
            media,
            expand: (!post.full_text_in_opus && root == id).then_some((
                self.expanded.contains(&id),
                c.body().long,
                Command::Expand(id),
            )),
            open: Some(Command::Open(id)),
            original: None,
            actions,
            menu: vec![],
        }
    }

    pub(super) fn post_card(
        &self,
        post: &PostSnapshot,
        detail: bool,
        _: &Context<Self>,
    ) -> Stateful<Div> {
        let id = post.id;
        let mut card = self.card_content(id, post.content());
        card.original = post.quoted_content().map(|c| Box::new(self.card_content(id, c)));
        if detail {
            card.open = None;
        }
        let ready = self.work.is_none();
        let action = |label: &str, op| Tool::new(label, Command::Action(id, op)).enabled(ready);
        let stats = &post.stats;
        card.actions.extend(feed::reactions(
            action(&ui::reaction_count(stats.likes), Op::Like(!stats.liked)),
            stats.liked,
            action(&ui::reaction_count(stats.forwards), Op::Repost),
            Tool::new(ui::reaction_count(stats.comments), Command::Action(id, Op::Comments(detail)))
                .enabled(detail || post.comment_subject.is_some()),
            self.comments.as_ref().is_some_and(|c| c.post == id),
        ));
        card.menu = vec![
            Tool::new("复制动态链接", Command::Action(id, Op::Copy)),
            action("分享至私信", Op::Share),
            action("保存为 PNG", Op::Export),
        ];
        if let Some(author) = &post.author {
            if self.signed_in().is_some_and(|w| w.uid() == author.id) {
                card.menu.extend([
                    action("编辑", Op::Edit),
                    action(if post.pinned { "取消置顶" } else { "置顶" }, Op::Pin(!post.pinned))
                        .enabled(!post.private || post.pinned),
                    action(
                        if post.private {
                            "设为所有人可见"
                        } else {
                            "设为仅自己可见"
                        },
                        Op::Privacy(!post.private),
                    ),
                    action("检查可见性", Op::Check).enabled(self.visibility_check.is_none()),
                    action("删除", Op::Delete),
                ]);
            } else {
                card.menu
                    .extend([action("举报动态", Op::Report), action("屏蔽作者", Op::Block)]);
            }
        }
        let width = self.post_body_width(detail);
        let layout = feed::Layout {
            mode: if self.feed_grid().is_some() {
                feed::Mode::Grid
            } else {
                feed::Mode::Feed
            },
            width,
            detail,
            horizontal: width >= 420. * self.scale,
            font: 15. * self.scale,
            selectable: true,
        };
        self.section()
            .id(format!("dynamic-{}", id.0))
            .child(self.surface(("dynamic-card", id.0.get()), Content::Post(Box::new(card), layout)))
            .children(self.comments.as_ref().filter(|c| !detail && c.post == id).map(|c| {
                div()
                    .w_full()
                    .min_w_0()
                    .p(ui::rem(crate::host::INLINE_COMMENTS_PADDING))
                    .child(c.view.clone())
            }))
    }
}

fn video_stats(views: Option<&str>, danmaku: Option<&str>) -> String {
    [("播放", views), ("弹幕", danmaku)]
        .into_iter()
        .filter_map(|(label, value)| {
            let value = value?.trim();
            if value.is_empty() {
                return None;
            }
            if value.contains(label) {
                return Some(value.to_owned());
            }
            let count = value.parse().map_or_else(|_| value.to_owned(), ui::abbreviated_count);
            Some(format!("{label} {count}"))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, point, px};

    #[test]
    fn video_counts_keep_their_units() {
        assert_eq!(video_stats(Some("6374"), Some("3")), "播放 6374 · 弹幕 3");
        assert_eq!(video_stats(None, Some("弹幕 5")), "弹幕 5");
        assert_eq!(video_stats(Some(""), None), "");
    }

    #[derive(PartialEq)]
    struct Menu;

    impl Widget for Menu {
        fn render(&self) -> nsh_core::element::View {
            use nsh_core::prelude::*;
            feed::menu(view().h(px(32.)), &[Tool::new("复制动态链接", ())], |_| {})
        }
    }

    struct MenuFixture(usize);

    impl Render for MenuFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(340.))
                .on_action(cx.listener(|view, _: &ui_core::actions::Dismiss, _, _| view.0 += 1))
                .child(Controls(Surface {
                    id: "test-menu".into(),
                    model: Menu,
                    slots: vec![],
                    palette: Palette::DARK,
                }))
        }
    }

    fn menu_dismissal(app: &mut TestAppContext) {
        app.update(|cx| {
            cx.bind_keys([gpui::KeyBinding::new("escape", ui_core::actions::Dismiss, None)])
        });
        let (view, cx) = app.add_window_view(|_, _| MenuFixture(0));
        cx.run_until_parked();
        cx.simulate_click(point(px(327.), px(16.)), Default::default());
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.update(cx, |view, _| assert_eq!(view.0, 0));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.update(cx, |view, _| assert_eq!(view.0, 1));
    }

    struct Fixture(async_channel::Sender<(u64, Command)>);

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(340.)).child(Controls(Surface {
                id: "test-follow".into(),
                model: Model {
                    content: Content::Tools(vec![Tool::new("我的动态", Command::Mine)]),
                    revision: 12,
                    send: self.0.clone(),
                },
                slots: vec![],
                palette: Palette::DARK,
            }))
        }
    }

    #[test]
    fn hosted_actions_reach_the_current_account_and_native_editor() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (tx, rx) = async_channel::bounded(4);
        let (_view, cx) = app.add_window_view(|_, _| Fixture(tx));
        cx.run_until_parked();
        cx.simulate_click(point(px(20.), px(16.)), Default::default());
        cx.run_until_parked();
        assert!(matches!(rx.try_recv(), Ok((12, Command::Mine))));
        crate::compose::tests::native_editor_slots_preserve_toolbar_input(&mut app);
        menu_dismissal(&mut app);
    }
}
