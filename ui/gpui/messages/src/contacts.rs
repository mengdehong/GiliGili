use std::num::NonZeroU64;

use app_core::{
    RequestError,
    messages::{Outgoing, ShareCard},
    space::relations::{FollowOrder, RelationList, RelationUser},
};
use gpui_kit::{
    Context, Div, Entity, Subscription, Window,
    base::input::{InputEvent, InputState},
    component::{WindowExt, input::Input},
    div,
    prelude::*,
};

use ui_kit::ui;
use crate::{Command, Content, surface::ContactCommand as Action};
use ui_nsh_widgets::{dynamics::Tool, messages as m};

use super::{MessageTab, MessagesView, Paged, Screen, inbox::Peer, input};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContactList {
    Following,
    Fans,
}

struct ShareDraft {
    card: ShareCard,
    recipient: Option<Peer>,
}

pub(super) struct Contacts {
    pub(super) from_tab: MessageTab,
    tab: ContactList,
    query: String,
    search: Entity<InputState>,
    _search_events: Subscription,
    pub(super) people: Paged<RelationUser, NonZeroU64>,
    share: Option<ShareDraft>,
}

impl Contacts {
    pub(super) fn share_card(&self) -> Option<&ShareCard> {
        self.share.as_ref().map(|draft| &draft.card)
    }
}

impl MessagesView {
    pub fn share(&mut self, card: ShareCard, window: &mut Window, cx: &mut Context<Self>) {
        self.open_contacts(Some(card), self.screen.tab(), window, cx);
    }

    pub(super) fn open_contacts(
        &mut self,
        card: Option<ShareCard>,
        from_tab: MessageTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = input("搜索关注用户或输入 UID", window, cx);
        let search_events = cx.subscribe(&search, |view, _, event, cx| match event {
            InputEvent::PressEnter { .. } => view.search_contacts(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        self.change_screen(
            Screen::Contacts(Contacts {
                from_tab,
                tab: ContactList::Following,
                query: String::new(),
                search,
                _search_events: search_events,
                people: Paged::default(),
                share: card.map(|card| ShareDraft { card, recipient: None }),
            }),
            cx,
        );
        self.load_contacts(true, cx);
    }

    fn contact_tab(&mut self, tab: ContactList, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Contacts(contacts) = &mut self.screen else {
            return;
        };
        if contacts.tab != tab {
            contacts.tab = tab;
            contacts.query.clear();
            contacts.search.update(cx, |input, cx| input.set_value("", window, cx));
            self.load_contacts(true, cx);
        }
    }

    fn search_contacts(&mut self, cx: &mut Context<Self>) {
        let Screen::Contacts(contacts) = &mut self.screen else {
            return;
        };
        contacts.query = contacts.search.read(cx).value().trim().to_owned();
        self.load_contacts(true, cx);
    }

    pub(super) fn load_contacts(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Screen::Contacts(contacts), Ok(Some(client))) =
            (&mut self.screen, self.client.as_ref().cloned())
        else {
            return;
        };
        let owner = client.owner();
        let target = match contacts.tab {
            ContactList::Fans => RelationList::Fans(owner),
            ContactList::Following if contacts.query.is_empty() => {
                RelationList::Following { uid: owner, order: FollowOrder::Recent }
            }
            ContactList::Following => {
                RelationList::SearchFollowing { owner, name: contacts.query.clone() }
            }
        };
        let api = ui_core::services::application(cx);
        contacts.people.load(reset, |cursor| {
            let page = cursor.unwrap_or(NonZeroU64::MIN);
            Self::fetch(
                cx,
                client,
                move |_| {
                    let space = api.space_client()?;
                    if space.uid() != Some(owner) {
                        return Err(RequestError::Unavailable("主账号已切换。".into()));
                    }
                    space.relation_list(&target, page)
                },
                move |view, result, cx| {
                    if let Screen::Contacts(contacts) = &mut view.screen {
                        contacts.people.complete(
                            result.map(|people| {
                                let next = people.has_more.then(|| page.checked_add(1)).flatten();
                                (people.users, next)
                            }),
                            false,
                        );
                        cx.notify();
                    }
                },
            )
        });
        cx.notify();
    }

    fn pick_contact(&mut self, peer: Peer, window: &mut Window, cx: &mut Context<Self>) {
        if let Screen::Contacts(contacts) = &mut self.screen
            && let Some(draft) = &mut contacts.share
        {
            draft.recipient = Some(peer);
            cx.notify();
        } else {
            self.open_chat(peer, window, cx);
        }
    }

    fn send_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Contacts(Contacts { share: Some(draft), .. }) = &self.screen else {
            return;
        };
        let Some(recipient) = draft.recipient.clone() else {
            return;
        };
        let id = recipient.id();
        let card = draft.card.clone();
        let original = card.clone();
        self.run(
            window,
            cx,
            move |client| client.send(id, Outgoing::Share(card)),
            move |view, window, cx| {
                if let Screen::Contacts(contacts) = &view.screen
                    && contacts.share_card() == Some(&original)
                {
                    view.open_chat(recipient, window, cx);
                }
                window.push_notification("已分享到私信", cx);
                view.load_inbox(true, cx);
            },
        );
    }

    pub(super) fn contact_command(&mut self, cmd: Action, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Contacts(_)) {
            return;
        }
        match cmd {
            Action::Following => self.contact_tab(ContactList::Following, window, cx),
            Action::Fans => self.contact_tab(ContactList::Fans, window, cx),
            Action::Search => self.search_contacts(cx),
            Action::Pick(uid, name, avatar) => {
                self.pick_contact(Peer::direct(uid, name, avatar), window, cx)
            }
            Action::Share => self.send_share(window, cx),
        }
    }
    pub(super) fn contacts_view(&self, contacts: &Contacts, cx: &Context<Self>) -> Div {
        let sharing = contacts.share.as_ref();
        let recipient = sharing.and_then(|draft| draft.recipient.as_ref());
        let uid = contacts
            .search
            .read(cx)
            .value()
            .trim()
            .parse::<NonZeroU64>()
            .ok()
            .filter(|uid| matches!(&self.client, Ok(Some(client)) if client.owner() != *uid));
        let mut tools = vec![
            Tool {
                label: "关注".into(),
                glyph: None,
                active: contacts.tab == ContactList::Following,
                action: Some(Command::Contact(Action::Following)),
            },
            Tool {
                label: "粉丝".into(),
                glyph: None,
                active: contacts.tab == ContactList::Fans,
                action: Some(Command::Contact(Action::Fans)),
            },
        ];
        if contacts.tab == ContactList::Following {
            tools.push(Tool::new("搜索", Command::Contact(Action::Search)));
            if let Some(uid) = uid {
                tools.push(Tool::new(
                    format!("{} UID {uid}", if sharing.is_some() { "选择" } else { "私信" }),
                    Command::Contact(Action::Pick(uid, format!("UID {uid}"), None)),
                ));
            }
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(sharing.map(|draft| {
                let mut actions = vec![Tool::new("取消分享", Command::Inbox)];
                if recipient.is_some() {
                    actions.push(
                        Tool::new("确认发送", Command::Contact(Action::Share))
                            .enabled(self.work.is_none()),
                    );
                }
                self.surface(
                    "share-draft",
                    Content::Header(
                        format!(
                            "分享到私信 · {} {}",
                            draft.card.title,
                            recipient.map_or("", Peer::name)
                        ),
                        draft.card.cover.clone(),
                        None,
                        actions,
                    ),
                )
            }))
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(contacts.tab == ContactList::Following, |v| {
                        v.child(Input::new(&contacts.search))
                    })
                    .child(self.surface("contact-tools", Content::Tools(tools))),
            )
            .child(self.divider())
            .child(ui::virtual_list(
                "contacts-list",
                &contacts.people.rows,
                cx,
                |view, index, cx| {
                    let Screen::Contacts(contacts) = &view.screen else {
                        return None;
                    };
                    let row = if let Some(person) = contacts.people.items.get(index) {
                        let sharing = contacts.share.as_ref();
                        let recipient = sharing.and_then(|draft| draft.recipient.as_ref());
                        let uid = person.uid;
                        let peer = Peer::direct(uid, person.name.clone(), person.avatar.clone());
                        let chosen = recipient.is_some_and(|recipient| recipient.id() == peer.id());
                        let target = Command::Contact(Action::Pick(
                            uid,
                            person.name.clone(),
                            person.avatar.clone(),
                        ));
                        let label = match (sharing.is_some(), chosen) {
                            (true, true) => "已选择",
                            (true, false) => "选择",
                            _ => "发私信",
                        };
                        let row = m::Conversation {
                            name: person.name.clone(),
                            avatar: person.avatar.clone(),
                            selected: chosen,
                            preview: format!(
                                "{} · {label}",
                                person.signature.as_deref().unwrap_or_default()
                            ),
                            ..Default::default()
                        };
                        view.surface(
                            ("contact", uid.get()),
                            Content::Conversation(row, view.work.is_none().then_some(target), vec![]),
                        )
                        .into_any_element()
                    } else {
                        view.list_status(
                            &contacts.people,
                            "没有找到用户",
                            "加载更多用户",
                            "more-contacts",
                            Self::load_contacts,
                            cx,
                        )
                        .into_any_element()
                    };
                    Some(
                        div()
                            .px_3()
                            .pb_2()
                            .when(index == 0, |row| row.pt_3())
                            .child(row)
                            .into_any_element(),
                    )
                },
            ))
    }
}
