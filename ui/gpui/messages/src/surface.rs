use crate::interactive::Controls;
use std::num::NonZeroU64;

use app_core::messages::{ConversationId, MessageTarget, NoticeKind, SessionGroup, SystemNoticeSegment};
use gpui_kit::{Context, Window};
use ui_kit::ui::nsh_host::{self, Surface, Widget};
use ui_nsh_widgets::{
    messages as m,
    dynamics::{self, Tool},
    rich_text::Run,
    emote_picker as emoji,
};
use crate::{MessageEvent, MessageTab, MessagesView};

#[derive(Clone, PartialEq)]
pub(crate) enum Command {
    Tab(usize),
    Open(MessageTarget),
    Url(String),
    Inbox,
    Contacts,
    Refresh,
    Settings,
    Peer(ConversationId, String, Option<String>),
    Group(SessionGroup, String),
    Session(ConversationId, m::SessionAction),
    Chat(ConversationId, ChatCommand),
    Contact(ContactCommand),
    Notice(NoticeKind, usize, Option<u64>, NoticeCommand),
    CloseLikes,
}
#[derive(Clone, PartialEq)]
pub(crate) enum ChatCommand {
    Back,
    Settings,
    History,
    Send,
    Picture,
    Remove,
    Emotes,
    RetryEmotes,
    Insert(String),
    Details(NonZeroU64),
    Delete(NonZeroU64),
    Recall(NonZeroU64),
    Report(Option<NonZeroU64>),
    Push(bool),
    Block(bool),
    Reason(usize),
    SubmitReport,
}
#[derive(Clone, PartialEq)]
pub(crate) enum ContactCommand {
    Fans,
    Following,
    Search,
    Pick(NonZeroU64, String, Option<String>),
    Share,
}
#[derive(Clone, PartialEq)]
pub(crate) enum NoticeCommand {
    Likes,
    Mute,
    Delete,
}

#[derive(PartialEq)]
pub(crate) enum Content {
    Tabs(Option<usize>, [u64; 5]),
    Conversation(m::Conversation, Option<Command>, Vec<Tool<Command>>),
    Bubble(Box<m::Bubble<Command>>, Vec<Tool<Command>>, f32),
    Notice(Box<m::Notice<Command>>, Option<Command>),
    Tools(Vec<Tool<Command>>),
    Composer(f32, [f32; 2]),
    Emotes(ConversationId, Vec<(String, String)>),
    Header(String, Option<String>, Option<Command>, Vec<Tool<Command>>),
}
pub(crate) struct Model {
    content: Content,
    revision: u64,
    events: Option<async_channel::Sender<(u64, Command)>>,
}
impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.content == other.content
            && matches!((&self.events,&other.events),(Some(a),Some(b)) if a.same_channel(b))
    }
}
impl Widget for Model {
    fn measure_slots(
        &mut self,
        items: &mut [gpui::AnyElement],
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if let Content::Composer(width, heights) = &mut self.content {
            let size = gpui::size(
                gpui::AvailableSpace::Definite(gpui::px(*width)),
                gpui::AvailableSpace::MaxContent,
            );
            for (i, (height, field)) in heights.iter_mut().zip(items).enumerate() {
                *height = window
                    .with_element_namespace(("desktop-slot", i), |w| field.layout_as_root(size, w, cx))
                    .height
                    .into();
            }
        }
    }
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::{UserCard, tokens::*, tabs::ScrollableTabs};
        let events = stored(self.events.clone());
        let revision = self.revision;
        let send = move |cmd| {
            events.with(|tx| {
                if let Some(tx) = tx {
                    let _ = tx.try_send((revision, cmd));
                }
            })
        };
        let scale = nsh_host::desktop_scale();
        let clickable = |row: View, target: Option<Command>| {
            row.when_some(target, move |v, a| {
                v.role(AccessibilityRole::Button).on_press(move || send(a.clone()))
            })
        };
        match &self.content {
            Content::Tabs(active, counts) => {
                let active = *active;
                let counts = *counts;
                let ctx = computed(ControlStyle::default);
                ScrollableTabs::new().view(
                    ctx,
                    move || {
                        m::tabs(
                            Some(counts[0]),
                            NoticeKind::ALL
                                .into_iter()
                                .enumerate()
                                .map(|(i, k)| (k.label(), counts[i + 1])),
                        )
                    },
                    move || active,
                    || None,
                    move |i| send(Command::Tab(i)),
                )
            }
            Content::Conversation(row, target, actions) => {
                dynamics::menu(clickable(row.render(scale), target.clone()), actions, send)
            }
            Content::Bubble(row, actions, width) => {
                let width = *width;
                dynamics::menu(row.render(move || width, 14. * scale, send), actions, send)
            }
            Content::Notice(row, target) => {
                clickable(row.render(14. * scale, 72. * scale, send), target.clone())
            }
            Content::Tools(items) => dynamics::tools(items, send),
            Content::Composer(_, heights) => m::chat_composer(
                nsh_host::slot(0).w_full().h(px(heights[0].max(38.))),
                nsh_host::slot(1).w_full().h(px(heights[1].max(32.))),
                true,
            ),
            Content::Header(name, avatar, target, items) => {
                let size = 30. * scale;
                let user = UserCard::new(size, 14. * scale, 12. * scale).identity(
                    UserCard::avatar(avatar.clone(), size),
                    name.clone(),
                    None,
                    None,
                    None::<View>,
                );
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(clickable(user, target.clone()).flex_1())
                    .child(dynamics::tools(items, send))
            }
            Content::Emotes(id, choices) => {
                let id = *id;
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
                    false,
                    move |s| {
                        if let emoji::Selection::Item(i) = s
                            && let Some((token, _)) = choices.get(i)
                        {
                            send(Command::Chat(id, ChatCommand::Insert(token.clone())))
                        }
                    },
                )
            }
        }
    }
}
impl MessagesView {
    pub(crate) fn surface(&self, id: impl Into<gpui::ElementId>, content: Content) -> Controls<Model> {
        Controls(Surface {
            id: id.into(),
            model: Model {
                content,
                revision: self.revision,
                events: self.events.clone(),
            },
            palette: self.palette,
            slots: vec![],
        })
    }
    pub(crate) fn bind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.events.get_or_insert_with(|| {
            let (send, rx) = async_channel::bounded(32);
            cx.spawn_in(window, async move |view, cx| {
                while let Ok((revision, cmd)) = rx.recv().await {
                    if view
                        .update_in(cx, |v, w, cx| {
                            if revision == v.revision {
                                v.dispatch(cmd, w, cx)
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
    }
    fn dispatch(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Command::Tab(0) => cx.emit(MessageEvent::SelectTab(MessageTab::Inbox)),
            Command::Tab(i) => {
                if let Some(kind) = NoticeKind::ALL.get(i - 1) {
                    cx.emit(MessageEvent::SelectTab(MessageTab::Notices(*kind)))
                }
            }
            Command::Open(t) => self.open_target(&t, window, cx),
            Command::Url(url) => cx.emit(MessageEvent::Open(url)),
            Command::Inbox => self.open_inbox(cx),
            Command::Refresh => self.refresh(cx),
            Command::Contacts => self.open_contacts(None, self.screen.tab(), window, cx),
            Command::Settings => window.dispatch_action(
                Box::new(ui_core::actions::OpenSettings::Section(
                    ui_core::navigation::SettingsSection::Accounts,
                )),
                cx,
            ),
            Command::Contact(action) => self.contact_command(action, window, cx),
            Command::Notice(kind, index, id, action) => {
                self.notice_command(kind, index, id, action, window, cx)
            }
            Command::CloseLikes => self.close_likes(cx),
            other => self.inbox_command(other, window, cx),
        }
    }
}
pub(crate) fn system_runs(parts: &[SystemNoticeSegment]) -> Vec<Run<Command>> {
    parts
        .iter()
        .map(|part| match part {
            SystemNoticeSegment::Text(s) => Run::Plain(s.clone()),
            SystemNoticeSegment::Unavailable(s) => Run::Plain(format!("{s}（链接不可用）")),
            SystemNoticeSegment::Link { label, target } => Run::link(
                if matches!(target, MessageTarget::Web(_)) {
                    format!("{label} ↗")
                } else {
                    label.clone()
                },
                Command::Open(target.clone()),
            ),
        })
        .collect()
}
