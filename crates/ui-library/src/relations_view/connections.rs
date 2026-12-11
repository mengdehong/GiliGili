use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::space::relations::{ConnectionEdit, FollowState, GroupId, RelationUser, RelationshipChange};
use gpui_kit::{Context, Task, Window};
use ui_kit::ui::{self, ConfirmAction, Palette, grid::CardGrid, page::library_body_width};

use super::{
    Following, Panel, RelationsView,
    feed::{FeedLoad, FeedRequest, UnfollowedCard},
};

const UNFOLLOW_GRACE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Connections {
    pub(super) grid: Option<CardGrid>,
    pub(super) mutual_only: bool,
    pub(super) selecting: bool,
    pub(super) selected: BTreeSet<NonZeroU64>,
    pub(super) menu: Option<NonZeroU64>,
    confirmation: Option<Task<()>>,
    staged_unfollows: BTreeMap<NonZeroU64, Instant>,
    refresh_after_menu: bool,
}

impl Connections {
    pub(super) fn reset_selection(&mut self) {
        self.selected.clear();
    }

    pub(super) fn clear_menu(&mut self) {
        self.menu = None;
        self.refresh_after_menu = false;
    }

    pub(super) fn staged(&self, uid: NonZeroU64) -> Option<bool> {
        self.staged_unfollows
            .get(&uid)
            .map(|deadline| Instant::now() >= *deadline)
    }
}

impl RelationsView {
    pub fn can_refresh_connections(&self) -> bool {
        !self.editing
    }

    pub fn refreshing_connections(&self) -> bool {
        self.feed.as_ref().is_some_and(|feed| {
            matches!(feed.load, FeedLoad::Loading { request: FeedRequest::Refresh(_), .. })
        })
    }

    pub fn refresh_connections(&mut self, cx: &mut Context<Self>) {
        if !self.can_refresh_connections()
            || self.refreshing_connections()
            || self.connections.confirmation.is_some()
        {
            return;
        }
        self.notice = None;
        self.load_counts(cx);
        self.load_groups(cx);
        self.refresh_relation_feed(cx);
    }

    pub fn set_connections_layout(
        &mut self,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        const TWO_COLUMNS: f32 = 43.;
        const THREE_COLUMNS: f32 = 72.;
        let width = library_body_width(width, window);
        let width_in_rems = width / f32::from(window.rem_size());
        let columns = if width_in_rems >= THREE_COLUMNS {
            3
        } else if width_in_rems >= TWO_COLUMNS {
            2
        } else {
            1
        };
        self.set_palette(palette, cx);
        let gap = window.pixel_snap(ui::rem(8.).to_pixels(window.rem_size()));
        let grid = CardGrid::fit(width, f32::from(gap), columns);
        if self.connections.grid != Some(grid) {
            self.connections.grid = Some(grid);
            cx.notify();
        }
    }

    pub(super) fn set_mutual_filter(&mut self, mutual: bool, cx: &mut Context<Self>) {
        if !self.editing && self.connections.mutual_only != mutual {
            self.connections.mutual_only = mutual;
            self.go_to_page(NonZeroU64::MIN, cx);
        }
    }

    pub(super) fn set_connection_menu(&mut self, menu: Option<NonZeroU64>, cx: &mut Context<Self>) {
        if self.connections.menu == menu {
            return;
        }
        self.close_editor(cx);
        self.connections.menu = menu;
        if menu.is_none() && !self.editing && self.connections.refresh_after_menu {
            self.connections.refresh_after_menu = false;
            self.refresh_relation_feed(cx);
        }
        cx.notify();
    }

    pub(super) fn select_connection(&mut self, uid: NonZeroU64, selected: bool, cx: &mut Context<Self>) {
        if selected {
            self.connections.selected.insert(uid);
        } else {
            self.connections.selected.remove(&uid);
        }
        cx.notify();
    }

    pub(super) fn connection_selectable(&self, panel: Panel, user: &RelationUser) -> bool {
        self.connections.staged(user.uid).is_none()
            && match panel {
                Panel::Following => user.relationship.follows(),
                Panel::Fans => true,
                _ => false,
            }
    }

    pub(super) fn stage_unfollow(&mut self, uid: NonZeroU64, cx: &mut Context<Self>) {
        if self.editing || self.connections.staged(uid).is_some() {
            return;
        }
        let deadline = Instant::now() + UNFOLLOW_GRACE;
        self.connections.staged_unfollows.insert(uid, deadline);
        self.connections.selected.remove(&uid);
        self.set_connection_menu(None, cx);
        self.notice = None;
        let view = cx.entity();
        let timer = cx.background_executor().timer(UNFOLLOW_GRACE);
        cx.spawn(async move |_, cx| {
            timer.await;
            let _ = view.update(cx, |view, cx| {
                if view.connections.staged_unfollows.get(&uid) == Some(&deadline) {
                    view.submit_due_unfollows(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn undo_unfollow(&mut self, uid: NonZeroU64, cx: &mut Context<Self>) {
        if self.connections.staged(uid) == Some(false) {
            self.connections.staged_unfollows.remove(&uid);
            cx.notify();
        }
    }

    pub(super) fn submit_due_unfollows(&mut self, cx: &mut Context<Self>) {
        if !self.editing && self.connections.confirmation.is_none() {
            let now = Instant::now();
            let targets = self
                .connections
                .staged_unfollows
                .iter()
                .filter_map(|(&uid, &deadline)| (now >= deadline).then_some(uid))
                .collect();
            self.edit_connections(
                targets,
                ConnectionEdit::Relationship(RelationshipChange::Unfollow),
                cx,
            );
        }
    }

    pub(super) fn confirm_connection_change(
        &mut self,
        label: &'static str,
        detail: String,
        targets: BTreeSet<NonZeroU64>,
        change: RelationshipChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() || self.editing || self.connections.confirmation.is_some() {
            return;
        }
        let scope = self.relation_list();
        let response = ui::confirm(
            window,
            cx,
            format!("{label}？"),
            Some(detail.into()),
            ConfirmAction::Danger(label),
        );
        self.connections.confirmation = Some(cx.spawn(async move |view, cx| {
            let confirmed = response.recv().await == Ok(true);
            let _ = view.update(cx, |view, cx| {
                view.connections.confirmation = None;
                if confirmed && view.relation_list() == scope {
                    view.edit_connections(targets, ConnectionEdit::Relationship(change), cx);
                }
                view.submit_due_unfollows(cx);
            });
        }));
    }

    pub(super) fn edit_connections(
        &mut self,
        targets: BTreeSet<NonZeroU64>,
        edit: ConnectionEdit,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.viewer else { return };
        if targets.is_empty() || self.editing {
            return;
        }
        self.notice = None;
        let request_edit = edit.clone();
        let request_targets = targets.clone();
        let scope = self.relation_list();
        let staged: BTreeSet<_> = targets
            .iter()
            .copied()
            .filter(|uid| self.connections.staged_unfollows.contains_key(uid))
            .collect();
        let interrupted_refresh = self.feed.as_mut().is_some_and(|feed| {
            if let FeedLoad::Loading { request, .. } = feed.load {
                feed.load = FeedLoad::Idle;
                matches!(request, FeedRequest::Refresh(_))
            } else {
                false
            }
        });
        self.editing = true;
        self.request(
            cx,
            move |client| Ok(request_edit.apply(client.as_ref(), owner, request_targets)),
            move |view, result, cx| {
                view.editing = false;
                if matches!(edit, ConnectionEdit::Relationship(RelationshipChange::Unfollow)) {
                    for uid in &targets {
                        view.connections.staged_unfollows.remove(uid);
                    }
                }
                match result {
                    Ok(results) => {
                        let mut succeeded = BTreeSet::new();
                        let mut errors = Vec::new();
                        for (uid, result) in results {
                            match result {
                                Ok(()) => {
                                    succeeded.insert(uid);
                                }
                                Err(error) => errors.push(error),
                            }
                        }
                        for uid in &succeeded {
                            view.connections.selected.remove(uid);
                        }
                        if view.relation_list() == scope {
                            view.apply_connection_changes(&succeeded, &staged, &edit, cx);
                        } else if !succeeded.is_empty() {
                            view.refresh_relation_feed(cx);
                        }
                        if !succeeded.is_empty() && matches!(edit, ConnectionEdit::Relationship(_)) {
                            view.load_counts(cx);
                        }
                        view.notice = match errors.first() {
                            Some(error) if targets.len() == 1 => Some(error.to_string()),
                            Some(error) => Some(format!(
                                "已完成 {} 项，{} 项失败：{error}",
                                succeeded.len(),
                                errors.len()
                            )),
                            None if targets.len() > 1 => Some(format!("已完成 {} 项", succeeded.len())),
                            None => None,
                        };
                    }
                    Err(error) => view.notice = Some(error.to_string()),
                }
                if interrupted_refresh
                    && view
                        .feed
                        .as_ref()
                        .is_some_and(|feed| matches!(feed.load, FeedLoad::Idle))
                {
                    view.refresh_relation_feed(cx);
                }
                view.submit_due_unfollows(cx);
                cx.notify();
            },
        )
        .detach();
        cx.notify();
    }

    fn apply_connection_changes(
        &mut self,
        targets: &BTreeSet<NonZeroU64>,
        staged: &BTreeSet<NonZeroU64>,
        edit: &ConnectionEdit,
        cx: &mut Context<Self>,
    ) {
        use RelationshipChange::{Block, Follow, RemoveFan, Unfollow};
        if targets.is_empty() {
            return;
        }

        let following = self.panel == Some(Panel::Following);
        let fans = self.panel == Some(Panel::Fans);
        let remove = matches!(edit, ConnectionEdit::Relationship(Block))
            || (fans && matches!(edit, ConnectionEdit::Relationship(RemoveFan)))
            || ((following || self.connections.mutual_only)
                && matches!(edit, ConnectionEdit::Relationship(Unfollow)));
        let mut refresh = remove;
        if let Some(feed) = &mut self.feed {
            if matches!(edit, ConnectionEdit::Relationship(Follow | Block)) {
                let before = feed.unfollowed.len();
                feed.unfollowed.retain(|card| !targets.contains(&card.user.uid));
                refresh |= before != feed.unfollowed.len();
            }
            if following && matches!(edit, ConnectionEdit::Relationship(Unfollow)) {
                let unfollowed: Vec<_> = feed
                    .cards()
                    .into_iter()
                    .enumerate()
                    .filter(|(_, user)| targets.contains(&user.uid) && staged.contains(&user.uid))
                    .map(|(position, user)| {
                        let mut user = user.clone();
                        user.relationship = Default::default();
                        UnfollowedCard { position, user }
                    })
                    .collect();
                feed.unfollowed.extend(unfollowed);
                feed.unfollowed.sort_by_key(|card| card.position);
            }
            feed.users.retain_mut(|user| {
                if !targets.contains(&user.uid) {
                    return true;
                }
                if remove {
                    return false;
                }
                let relation = &mut user.relationship;
                match edit {
                    ConnectionEdit::Relationship(Follow) => {
                        relation.state = if fans {
                            FollowState::Mutual
                        } else {
                            FollowState::Following
                        };
                    }
                    ConnectionEdit::Relationship(Unfollow) => *relation = Default::default(),
                    ConnectionEdit::Special(enabled) => {
                        relation.special = *enabled;
                        refresh |= following
                            && !enabled
                            && matches!(self.following, Following::Group(GroupId::SPECIAL));
                    }
                    ConnectionEdit::AssignGroups(groups) => {
                        relation.groups = groups.iter().copied().collect();
                        refresh |= following
                            && matches!(self.following, Following::Group(group)
                            if (group == GroupId::DEFAULT && !groups.is_empty())
                                || (group.is_custom() && !groups.contains(&group)));
                    }
                    _ => {}
                }
                true
            });
        }

        if self
            .connections
            .menu
            .is_some_and(|uid| remove && targets.contains(&uid))
        {
            self.connections.clear_menu();
        }
        if (refresh || self.connections.refresh_after_menu) && self.connections.menu.is_none() {
            self.connections.refresh_after_menu = false;
            self.refresh_relation_feed(cx);
        } else {
            self.connections.refresh_after_menu |= refresh;
        }
    }
}
