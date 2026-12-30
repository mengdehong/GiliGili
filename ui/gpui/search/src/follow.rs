use std::{
    collections::{BTreeSet, HashMap},
    num::NonZeroU64,
};
use ui_core::snapshot::Read;
use ui_core::network::{Priority, ReadExecutor};
use app_core::{
    accounts::Purpose,
    search::{SearchItem, SearchKind},
};
use gpui_kit::{
    App, Context, Div,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_core::accounts::{AccountChanges, VideoIdentity};
use ui_core::card_follow::{CardFollows, FollowTarget, FollowState};
use ui_kit::ui::rem;

use super::{LiveFollowing, SearchAccount, SearchView};

fn user_followed(state: Option<&FollowState>, initial: Option<bool>) -> Option<bool> {
    state.map(FollowState::followed).or(initial)
}

#[derive(Default)]
pub(super) struct UserFollowing {
    revision: u64,
    checked: usize,
    states: HashMap<NonZeroU64, bool>,
    request: Read<()>,
}

impl UserFollowing {
    fn pending(&mut self, items: &[SearchItem]) -> Option<Vec<NonZeroU64>> {
        if matches!(self.request, Read::Loading { .. } | Read::Failed(_)) {
            return None;
        }
        let targets: Vec<_> = items
            .iter()
            .skip(self.checked)
            .filter(|item| matches!(item.kind, SearchKind::User(_)))
            .filter_map(|item| item.uid)
            .collect();
        if targets.is_empty() {
            self.checked = items.len();
            return None;
        }
        Some(targets)
    }

    fn accept(&mut self, end: usize, targets: Vec<NonZeroU64>, followed: BTreeSet<NonZeroU64>) {
        self.states
            .extend(targets.into_iter().map(|uid| (uid, followed.contains(&uid))));
        self.checked = end;
        self.request = Read::Ready(());
    }
}

impl LiveFollowing {
    pub(super) fn contains(&self, item: &SearchItem, cx: &App) -> bool {
        if self.revision != AccountChanges::revision(cx, Purpose::Main) {
            return false;
        }
        if let Some(uid) = item.uid
            && let Some(FollowState::Confirmed(followed)) =
                CardFollows::state(FollowTarget::User(uid), cx)
        {
            return *followed;
        }
        matches!(&item.kind, SearchKind::Live(live) if self.rooms.contains(&live.room))
    }
}

impl SearchView {
    pub(super) fn load_user_following(&mut self, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else { return };
        if results.key.account == SearchAccount::Incognito {
            return;
        }
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let users = &mut results.ready.users;
        if users.revision != revision {
            *users = UserFollowing { revision, ..Default::default() };
            cx.notify();
        }
        let Some(targets) = users.pending(&results.ready.items) else {
            return;
        };
        let end = results.ready.items.len();
        let api = ui_core::services::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let client = api.space_client()?;
                    let followed = match client.uid() {
                        Some(owner) => client.followed_users(owner, &targets)?,
                        None => Default::default(),
                    };
                    Ok::<_, app_core::RequestError>((targets, followed))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, Purpose::Main) {
                    return;
                }
                let Some(results) = &mut view.results else { return };
                let users = &mut results.ready.users;
                match result {
                    Ok((targets, followed)) => {
                        users.accept(end, targets, followed);
                        view.load_user_following(cx);
                    }
                    Err(error) => {
                        eprintln!("Search user relationships: {}", error.diagnostic());
                        users.request = Read::Failed(error);
                    }
                }
                cx.notify();
            });
        });
        users.request = Read::Loading { _task: task };
        cx.notify();
    }

    fn retry_user_following(&mut self, cx: &mut Context<Self>) {
        if let Some(results) = &mut self.results
            && matches!(results.ready.users.request, Read::Failed(_))
        {
            results.ready.users.request = Read::Idle;
            self.load_user_following(cx);
        }
    }

    pub(super) fn load_live_following(&mut self, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else { return };
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if results.key.account == SearchAccount::Incognito
            || results
                .ready
                .following
                .as_ref()
                .is_some_and(|state| state.revision == revision)
            || !results.has_live_preview()
        {
            return;
        }
        let api = ui_core::services::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let identity = cx
                .background_executor()
                .spawn(async move { VideoIdentity::selected(&api).map(|identity| (api, identity)) })
                .await;
            let Ok((api, Some(identity))) = identity else {
                return;
            };
            let mut rooms = std::collections::HashSet::new();
            let mut page = std::num::NonZeroU32::MIN;
            loop {
                let api = api.clone();
                let cookie = identity.account().cookie.clone();
                let result = cx
                    .background_executor()
                    .spawn_read(Priority::Background, async move {
                        api.live_directory().live_following(page, &cookie)
                    })
                    .await;
                let Ok(batch) = result else {
                    eprintln!("Search live following: failed to load page {page}");
                    break;
                };
                let previous = rooms.len();
                rooms.extend(batch.rooms.into_iter().map(|room| room.room));
                if !batch.has_next || rooms.len() == previous {
                    break;
                }
                let Some(next) = page.checked_add(1) else { break };
                page = next;
            }
            let _ = view.update(cx, |view, cx| {
                if revision == AccountChanges::revision(cx, Purpose::Main)
                    && let Some(state) = view.results.as_mut().and_then(|r| r.ready.following.as_mut())
                {
                    state.rooms = rooms;
                    cx.notify();
                }
            });
        });
        results.ready.following =
            Some(LiveFollowing { revision, rooms: Default::default(), _task: task });
        cx.notify();
    }

    pub(super) fn follow_control(&self, uid: NonZeroU64, cx: &Context<Self>) -> Div {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let target = FollowTarget::User(uid);
        let state = CardFollows::state(target, cx);
        let results = self.results.as_ref();
        let users = results
            .map(|r| &r.ready.users)
            .filter(|users| users.revision == revision);
        let initial = if results.is_some_and(|r| r.key.account == SearchAccount::Incognito) {
            Some(false)
        } else {
            users.and_then(|users| users.states.get(&uid).copied())
        };
        let control = div().w(rem(76.));
        let button = Button::new("follow-search-result").small().w_full().h(rem(26.));
        let Some(followed) = user_followed(state, initial) else {
            let button = button.ghost();
            let button = if let Some(Read::Failed(error)) = users.map(|users| &users.request) {
                button
                    .label("重试")
                    .tooltip(error.to_string())
                    .on_click(cx.listener(|view, _, _, cx| view.retry_user_following(cx)))
            } else {
                button.label("查询中").disabled(true)
            };
            return control.child(button);
        };
        let saving = matches!(state, Some(FollowState::Saving(_)));
        let ink = if saving || followed {
            self.palette.muted
        } else {
            self.palette.ink
        };
        let colors = ButtonCustomVariant::new(cx)
            .color(self.palette.subtle_fill().into())
            .foreground(rgb(ink).into())
            .hover(self.palette.pressed_fill().into())
            .active(self.palette.pressed_fill().into());

        let error = match state {
            Some(FollowState::Failed { error, .. }) => Some(error.to_string()),
            _ => None,
        };
        let button = button
            .custom(colors)
            .px_2p5()
            .rounded(px(6.))
            .disabled(saving)
            .when(!saving && !followed, |button| button.label(ui_core::space::FOLLOW_LABEL))
            .when(saving, |button| button.label("处理中"))
            .when(!saving && followed, |button| {
                button
                    .icon(IconName::Check)
                    .label("已关注")
                    .tooltip("取消关注")
                    .accessibility_label("已关注，点击取消关注")
            })
            .when_some(error.clone(), |button, error| button.tooltip(error))
            .on_click(move |_, _, cx| {
                if revision == AccountChanges::revision(cx, Purpose::Main) {
                    CardFollows::toggle(target, None, followed, cx).detach();
                }
            });
        control.flex().flex_col().gap_1().items_start().child(button).when_some(
            error,
            |control, error| {
                control.child(
                    div()
                        .text_xs()
                        .max_w_full()
                        .truncate()
                        .text_color(rgb(self.palette.danger.ink))
                        .child(error),
                )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_checks_only_new_user_cards_and_keeps_previous_relationships() {
        let user = |uid: NonZeroU64| SearchItem {
            target: app_core::links::LinkTarget::Page(app_core::links::LinkTarget::user_home(uid)),
            title: uid.to_string(),
            kind: SearchKind::User(app_core::search::SearchUser {
                followers: None,
                videos: None,
                bio: None,
            }),
            cover: None,
            uid: Some(uid),
        };
        let first = NonZeroU64::MIN;
        let second = NonZeroU64::MAX;
        let mut users = UserFollowing::default();
        let mut items = vec![user(first)];
        let pending = users.pending(&items).unwrap();
        assert_eq!(pending, [first]);
        items.push(user(second));
        users.accept(1, pending, BTreeSet::from([first]));
        users.request = Read::Failed(app_core::RequestError::PermissionDenied);
        assert!(users.pending(&items).is_none());
        assert_eq!(users.states.get(&second), None);
        users.request = Read::Idle;
        let pending = users.pending(&items).unwrap();
        assert_eq!(pending, [second]);
        users.accept(2, pending, BTreeSet::new());
        assert_eq!(users.states.get(&first), Some(&true));
        assert_eq!(users.states.get(&second), Some(&false));
        assert!(users.pending(&items).is_none());
    }

    #[test]
    fn first_search_uses_account_relationship_until_a_user_action_overrides_it() {
        assert_eq!(user_followed(None, Some(true)), Some(true));
        assert_eq!(user_followed(None, Some(false)), Some(false));
        assert_eq!(user_followed(None, None), None);
        assert_eq!(user_followed(Some(&FollowState::Confirmed(false)), Some(true)), Some(false));
    }
}
