use super::*;
use actions::Button;

impl Details {
    pub(super) fn tablet_upload(self) -> bool {
        self.shell.policy().is_tablet() && self.data.get().is_upload()
    }

    pub(super) fn split_recommendations(self) -> bool {
        !self.shell.tv
            && self.inline.get().two_pane
            && !self.tablet_upload()
            && self.data.get().local().is_none()
    }

    pub(super) fn observe_episode(self) {
        let playing = computed(move || {
            if self.lower && !self.dual() {
                return None;
            }
            let tab = self.tab.get();
            (self.inline.get().two_pane && matches!(tab, Tab::Parts | Tab::Collection))
                .then(|| self.active_row(tab).map(|index| (tab, index)))
                .flatten()
        });
        let previous = stored(None);
        effect(move || {
            let current = playing.get();
            let prior = previous.replace(current);
            if let Some((tab, index)) = current {
                spawn(async move {
                    next_frame().await;
                    if self.tab.get_untracked() == tab
                        && (prior.is_some() || self.scroll.get().offset.y.0 <= 1.)
                    {
                        self.panel
                            .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
                    }
                });
            }
        });
    }

    pub(super) fn observe_workspace(self) {
        self.observe_episode();
        effect(move || {
            let wide = self.inline.get().two_pane;
            let visible = !self.player_fills_window();
            untracked(|| {
                if wide
                    && visible
                    && !self.tablet_upload()
                    && self.comments_enabled()
                    && !self.data.get().is_course()
                {
                    self.discussion.show();
                }
                let focus = self.focus.get_untracked();
                if (!visible || !wide) && matches!(focus, Focus::Rail { .. }) {
                    if let Some(browser) = self.browser {
                        browser.detail_nav_key("back");
                    }
                    self.focus.set(Focus::Player);
                }
                if self.tablet_upload() {
                    if !wide {
                        if matches!(
                            focus,
                            Focus::Back | Focus::Forward | Focus::Refresh | Focus::Search
                        ) {
                            self.focus.set(Focus::Player);
                        }
                        if self.discussion.in_replies() && self.tab.get_untracked() != Tab::Comments
                        {
                            self.discussion.close_replies();
                        }
                    }
                    return;
                }
                if wide && self.tab.get_untracked() == Tab::Comments {
                    self.focus.set(match focus {
                        Focus::Row(i) => Focus::MainComment(i),
                        Focus::CommentTool(_) => focus,
                        _ => Focus::CommentHeading,
                    });
                } else if !wide {
                    self.read_comments.set(false);
                    match focus {
                        Focus::MainComment(_)
                        | Focus::CommentAction(_, _)
                        | Focus::Editor
                        | Focus::CommentHeading
                        | Focus::CommentTool(_) => {
                            self.switch(Tab::Comments);
                            let i = self
                                .tabs
                                .get_untracked()
                                .iter()
                                .position(|t| *t == Tab::Comments)
                                .unwrap_or_default();
                            self.focus.set(match focus {
                                Focus::MainComment(i) | Focus::CommentAction(i, _) => Focus::Row(i),
                                Focus::Editor | Focus::CommentHeading => Focus::Tab(i),
                                _ => focus,
                            });
                        }
                        Focus::Recommendation(i) => {
                            self.switch(Tab::Related);
                            self.focus.set(Focus::Row(i));
                            spawn(async move {
                                next_frame().await;
                                self.panel.scroll_to_index(
                                    i as u32,
                                    Percentage(0.4),
                                    px(0.),
                                    false,
                                );
                            });
                        }
                        Focus::Back
                        | Focus::Forward
                        | Focus::Refresh
                        | Focus::Search
                        | Focus::Action(_)
                        | Focus::Notes
                        | Focus::Description => self.focus.set(Focus::Player),
                        _ => {}
                    }
                }
            });
        });
    }

    pub(super) fn refresh_workspace(self) {
        if self.discussion.in_replies() {
            self.discussion.close_replies();
        }
        self.player.reload_video();
        self.focus.set(Focus::Refresh);
        if self.comments_enabled()
            && (!self.data.get().is_course() || self.course_comments_opened.get_untracked())
        {
            self.discussion
                .activate(CommentTool::Refresh, self.main_comments);
        }
        if let Some(panel) = self.workspace.actions() {
            panel.refresh(self);
        }
        if self.data.get().local().is_none() {
            self.load_online_viewers();
            self.load_related();
        }
    }

    pub(super) fn workspace_nav_key(self, key: &str) -> bool {
        if !self.inline.get_untracked().two_pane
            || untracked(|| self.player_fills_window())
            || self.player.showing_story()
        {
            return false;
        }
        if self.player.selecting()
            || self.discussion.in_replies()
            || self.links.visible()
            || self.locator.visible()
            || self.workspace.actions().is_some_and(|p| p.visible())
        {
            return false;
        }
        let focus = self.focus.get_untracked();
        if let Focus::Rail { from_back } = focus {
            if let Some(browser) = self.browser {
                browser.detail_nav_key(key);
            }
            if matches!(key, "back" | "right") {
                self.focus.set(if from_back {
                    Focus::Back
                } else {
                    Focus::Player
                });
            }
            return true;
        }
        let forward = self.browser.is_some_and(|b| b.detail_can_forward());
        let next = match (focus, step_key(key, false)) {
            (Focus::Player, "up") => Focus::Back,
            (Focus::Player | Focus::Back, "left")
                if self.browser.is_some_and(|b| b.detail_nav_key("rail")) =>
            {
                Focus::Rail {
                    from_back: focus == Focus::Back,
                }
            }
            (Focus::Back, "right") if forward => Focus::Forward,
            (Focus::Back | Focus::Forward, "right") if self.browser.is_some() => Focus::Search,
            (Focus::Back | Focus::Search, "right") => Focus::Refresh,
            (Focus::Refresh, "left") if self.browser.is_some() => Focus::Search,
            (Focus::Search, "left") if forward => Focus::Forward,
            (Focus::Search | Focus::Forward | Focus::Refresh, "left") => Focus::Back,
            (Focus::Back | Focus::Forward | Focus::Search | Focus::Refresh, "down") => {
                Focus::Player
            }
            (Focus::Refresh, "ok") => {
                self.refresh_workspace();
                return true;
            }
            (Focus::Back, "ok") => {
                self.back();
                return true;
            }
            (Focus::Forward, "ok") => return self.browser.is_some_and(|b| b.detail_forward()),
            (Focus::Search, "ok") => {
                if let Some(browser) = self.browser {
                    browser.detail_search();
                }
                return true;
            }
            _ => return false,
        };
        self.focus.set(next);
        true
    }

    pub(super) fn stacked_actions(self) -> bool {
        self.shell.policy().is_tablet()
            && !self.tablet_upload()
            && self.inline.get().stacked_actions()
            && self.data.get().local().is_none()
    }

    pub(super) fn workspace_actions(self) -> Vec<Focus> {
        let mut actions = Vec::new();
        if self.author().is_some() {
            actions.push(Focus::Author);
            if self
                .workspace
                .actions()
                .is_some_and(|p| p.following().is_some())
            {
                actions.push(Focus::Action(Button::Follow));
            }
        }
        let course = self.data.get().is_course();
        if let Some(series) = self.data.get().series()
            && !course
            && self.workspace.actions().is_some()
        {
            actions.push(Focus::Action(Button::Subscribe));
            if !self.shell.tv && series.info.media_id.is_some() {
                actions.push(Focus::Action(Button::Reviews));
            }
        }
        if !course && self.workspace.actions().is_some() && self.data.get().video.target().is_some()
        {
            actions.extend([Button::Like, Button::Coin, Button::Favorite].map(Focus::Action));
        }
        if self.can_download() {
            actions.push(Focus::Download);
        }
        if !self.shell.tv {
            actions.push(Focus::Action(Button::Share));
            if self.data.get().is_upload() {
                actions.push(Focus::Action(Button::More));
            }
        }
        if self.shell.tv && self.supporter_info().is_some() {
            actions.push(Focus::Supporter);
        }
        if self.inline.get().two_pane {
            if self.shell.tv && self.workspace.notes().is_some() {
                actions.push(Focus::Notes);
            }
            actions.push(Focus::Description);
        }
        actions
    }
    pub(super) fn submit_workspace(self, focus: Focus) {
        match focus {
            Focus::Author => self.open_author(),
            Focus::Action(Button::Share) if self.shell.policy_untracked().is_tablet() => {
                if let Some(panel) = self.workspace.actions() {
                    panel.share(self);
                }
            }
            Focus::Action(Button::Share) => self.player.share_video(),
            Focus::Action(button) => {
                if let Some(panel) = self.workspace.actions() {
                    panel.tap(self, button)
                }
            }
            Focus::Download => self.player.request_download(),
            Focus::Supporter => self.show_supporter(),
            Focus::Notes => self.toggle_notes(),
            Focus::Description => {
                self.about_expanded.update(|open| *open = !*open);
                self.focus.set(focus);
            }
            _ => {}
        }
    }
    pub(super) fn toggle_notes(self) {
        if self.tab.get_untracked() == Tab::Notes {
            let tabs = self.tabs.get_untracked();
            let prev = self.before_notes.get();
            self.switch(if tabs.contains(&prev) {
                prev
            } else {
                tabs.first().copied().unwrap_or(Tab::Related)
            });
            self.focus.set(Focus::Notes);
        } else {
            self.before_notes.replace(self.tab.get_untracked());
            self.switch(Tab::Notes);
            self.focus.set(Focus::Tab(0));
        }
    }

    pub(super) fn workspace_key(self, key: &str) -> bool {
        let focus = self.focus.get_untracked();
        let key = step_key(key, false);
        let tab = self.tab.get_untracked();
        let tabs = self.tabs.get_untracked();
        let active = tabs.iter().position(|t| *t == tab).unwrap_or(0);
        let related = self.count_for(Tab::Related);
        let side = if !tabs.is_empty() {
            Focus::Tab(active)
        } else if related > 0 {
            Focus::Recommendation(0)
        } else {
            Focus::Player
        };
        let actions = self.workspace_actions();
        let Some(&first) = actions.first() else {
            return false;
        };
        if self.tablet_upload()
            && matches!(focus, Focus::CommentTool(_) | Focus::Row(_) | Focus::Tab(_))
        {
            return false;
        }
        let bottom = if self.split_recommendations() && self.comments_enabled() {
            Focus::CommentTool(self.discussion.selected())
        } else {
            side
        };
        let stacked = !self.inline.get_untracked().two_pane;
        if stacked && !actions.contains(&focus) {
            match (focus, key) {
                (Focus::Player, "down") => self.focus.set(first),
                (Focus::Tab(_), "up") => self.focus.set(*actions.last().unwrap_or(&first)),
                _ => return false,
            }
            return true;
        }
        let comments = self.discussion.len();
        let next = match (focus, key) {
            (Focus::Player, "down") => first,
            (Focus::Player, "right") => side,
            (Focus::Tab(_), "ok" | "left" | "right") if tab == Tab::Notes => {
                self.toggle_notes();
                return true;
            }
            (Focus::Tab(_), "up") => Focus::Player,
            (Focus::CommentHeading, "up") => first,
            (Focus::CommentHeading, "down" | "right" | "ok") => {
                Focus::CommentTool(self.discussion.selected())
            }
            (Focus::CommentTool(_), "up") => first,
            (Focus::CommentTool(tool), "right")
                if self.discussion.adjacent(tool, "right") == tool =>
            {
                side
            }
            (Focus::CommentTool(tool), "left")
                if self.discussion.adjacent(tool, "left") == tool =>
            {
                Focus::CommentHeading
            }
            (Focus::CommentTool(_), "down") if self.workspace.actions().is_some() => Focus::Editor,
            (Focus::Editor, "ok") => {
                self.discussion.focus_editor(false);
                return true;
            }
            (Focus::Editor, "up") => Focus::CommentTool(self.discussion.selected()),
            (Focus::Editor, "right") => side,
            (Focus::Editor | Focus::CommentTool(_), "down" | "pageDown") if comments > 0 => {
                Focus::MainComment(0)
            }
            (Focus::MainComment(0), "up") if self.workspace.actions().is_some() => Focus::Editor,
            (Focus::MainComment(0), "up") => Focus::CommentTool(self.discussion.selected()),
            (Focus::MainComment(i), "menu" | "right") if self.workspace.actions().is_some() => {
                Focus::CommentAction(i, Interaction::Like)
            }
            (Focus::CommentAction(i, action), key)
                if let Some(next) = comment_action_nav(i, action, key, comments, related, side) =>
            {
                next
            }
            (Focus::CommentAction(i, action), "ok") => {
                self.discussion
                    .interact(i, action, move || self.action_login());
                return true;
            }
            (Focus::MainComment(_), "right") if related > 0 => Focus::Recommendation(0),
            (Focus::MainComment(_), "right") => side,
            (Focus::Row(_), "right") | (Focus::Tab(_), "pageDown")
                if self.split_recommendations() && related > 0 =>
            {
                Focus::Recommendation(0)
            }
            (Focus::MainComment(_), "left") => Focus::Player,
            (Focus::MainComment(i), "ok") => {
                self.discussion.open(i);
                return true;
            }
            (Focus::MainComment(i), "down" | "up" | "pageDown" | "pageUp") => {
                Focus::MainComment(step(i, comments, key))
            }
            (Focus::Tab(_), "down" | "pageDown")
                if self.count() == 0 && self.split_recommendations() && related > 0 =>
            {
                Focus::Recommendation(0)
            }
            (Focus::Recommendation(0), "up") if self.count() == 0 => side,
            (Focus::Row(i), "down" | "pageDown")
                if self.split_recommendations() && i + 1 >= self.count() && related > 0 =>
            {
                Focus::Recommendation(0)
            }
            (Focus::Recommendation(0), "up") => Focus::Row(
                self.active_row(tab)
                    .unwrap_or_else(|| self.count().saturating_sub(1)),
            ),
            (Focus::Recommendation(i), "down" | "up" | "pageDown" | "pageUp") => {
                Focus::Recommendation(step(i, related, key))
            }
            (Focus::Recommendation(i), "ok") => {
                self.choose_in(Tab::Related, i);
                return true;
            }
            (Focus::Recommendation(_), "left") => {
                if self.comments_enabled() {
                    Focus::CommentHeading
                } else {
                    first
                }
            }
            (Focus::Recommendation(i), "menu") | (Focus::Row(i), "menu")
                if tab == Tab::Related || matches!(focus, Focus::Recommendation(_)) =>
            {
                self.more_related(i);
                return true;
            }
            (Focus::Description, "down" | "up" | "pageUp" | "pageDown")
                if self.about_expanded.get_untracked() =>
            {
                let offset = self.main_offset.get().max(0.);
                let height = self.inline.get_untracked().summary_h;
                let end = (self.byline_height.get() - height * 0.7).max(0.);
                let delta = height * if key.starts_with("page") { 0.8 } else { 0.4 };
                let forward = matches!(key, "down" | "pageDown");
                if forward && offset >= end - 1. {
                    bottom
                } else if !forward && offset <= 1. {
                    Focus::Player
                } else {
                    self.main_comments.scroll_to_offset(
                        px((offset + if forward { delta } else { -delta }).clamp(0., end)),
                        false,
                    );
                    return true;
                }
            }
            _ => {
                let Some(i) = actions.iter().position(|item| *item == focus) else {
                    return false;
                };
                match key {
                    "left" if i > 0 => actions[i - 1],
                    "left" | "up" => Focus::Player,
                    "right" => actions.get(i + 1).copied().unwrap_or(side),
                    "down" if stacked => side,
                    "down" => bottom,
                    "menu" if focus == Focus::Action(Button::Favorite) => {
                        if let Some(panel) = self.workspace.actions() {
                            panel.manage_folders(self);
                        }
                        return true;
                    }
                    "menu" if focus == Focus::Description => {
                        self.about_links();
                        return true;
                    }
                    "ok" => {
                        self.submit_workspace(focus);
                        return true;
                    }
                    _ => return false,
                }
            }
        };
        self.focus.set(next);
        self.read_comments.set(matches!(
            next,
            Focus::MainComment(_) | Focus::CommentAction(_, _) | Focus::Editor
        ));
        match next {
            Focus::Editor | Focus::CommentTool(_) | Focus::CommentHeading
                if self.about_expanded.get_untracked() =>
            {
                self.main_comments
                    .scroll_to_offset(px(self.byline_height.get()), false);
            }
            Focus::Player
            | Focus::Editor
            | Focus::CommentTool(_)
            | Focus::CommentHeading
            | Focus::Author
            | Focus::Action(_)
            | Focus::Notes
            | Focus::Supporter
            | Focus::Description => {
                self.main_comments.scroll_to_offset(px(0.), false);
            }
            Focus::MainComment(i) | Focus::CommentAction(i, _) => self
                .main_comments
                .scroll_to_index(i as u32, Percentage(0.35), px(0.), false),
            Focus::Recommendation(i) => {
                self.recommendations
                    .scroll_to_index(i as u32, Percentage(0.4), px(0.), false)
            }
            Focus::Row(i) => self
                .panel
                .scroll_to_index(i as u32, Percentage(0.5), px(0.), false),
            _ => {}
        }
        true
    }
    pub(super) fn more_related(self, i: usize) {
        if let Some(panel) = self.workspace.actions()
            && let Some(card) = self.related.with_untracked(|v| v.get(i).cloned())
        {
            panel.more(&card);
        }
    }
}

fn comment_action_nav(
    i: usize,
    action: Interaction,
    key: &str,
    comments: usize,
    related: usize,
    side: Focus,
) -> Option<Focus> {
    Some(match (action, key) {
        (Interaction::Like, "right") => Focus::CommentAction(i, Interaction::Reply),
        (Interaction::Reply, "right") => Focus::CommentAction(i, Interaction::Dislike),
        (Interaction::Reply, "left") => Focus::CommentAction(i, Interaction::Like),
        (Interaction::Dislike, "left") => Focus::CommentAction(i, Interaction::Reply),
        (Interaction::Dislike, "right") if related > 0 => Focus::Recommendation(0),
        (Interaction::Dislike, "right") => side,
        (_, "left" | "menu") => Focus::MainComment(i),
        (_, "up" | "down") => Focus::MainComment(step(i, comments, key)),
        _ => return None,
    })
}

fn step(i: usize, count: usize, key: &str) -> usize {
    let delta = if key.starts_with("page") { 5 } else { 1 };
    if matches!(key, "up" | "pageUp") {
        i.saturating_sub(delta)
    } else {
        (i + delta).min(count.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_action_keyboard_navigation_steps_through_like_reply_and_dislike() {
        let side = Focus::Tab(0);
        assert!(
            comment_action_nav(0, Interaction::Like, "right", 3, 2, side)
                == Some(Focus::CommentAction(0, Interaction::Reply))
        );
        assert!(
            comment_action_nav(0, Interaction::Reply, "right", 3, 2, side)
                == Some(Focus::CommentAction(0, Interaction::Dislike))
        );
        assert!(
            comment_action_nav(0, Interaction::Dislike, "right", 3, 2, side)
                == Some(Focus::Recommendation(0))
        );
        assert!(comment_action_nav(0, Interaction::Dislike, "right", 3, 0, side) == Some(side));
        assert!(
            comment_action_nav(0, Interaction::Dislike, "left", 3, 2, side)
                == Some(Focus::CommentAction(0, Interaction::Reply))
        );
        assert!(
            comment_action_nav(0, Interaction::Reply, "left", 3, 2, side)
                == Some(Focus::CommentAction(0, Interaction::Like))
        );
        assert!(
            comment_action_nav(0, Interaction::Like, "left", 3, 2, side)
                == Some(Focus::MainComment(0))
        );
        assert!(
            comment_action_nav(1, Interaction::Reply, "menu", 3, 2, side)
                == Some(Focus::MainComment(1))
        );
        assert!(
            comment_action_nav(1, Interaction::Reply, "down", 3, 2, side)
                == Some(Focus::MainComment(2))
        );
        assert!(
            comment_action_nav(1, Interaction::Reply, "up", 3, 2, side)
                == Some(Focus::MainComment(0))
        );
    }
}
