use super::*;
use actions::Button;

impl Details {
    pub(super) fn split_recommendations(self) -> bool {
        self.inline.get().two_pane
            && self.data.get().is_upload()
            && matches!(
                self.tab.get(),
                Tab::Parts | Tab::Queue | Tab::Collection | Tab::Chapters
            )
    }

    pub(super) fn observe_workspace(self) {
        effect(move || {
            let wide = self.inline.get().two_pane;
            let visible = !self.player.fills_window();
            untracked(|| {
                if wide && visible {
                    self.discussion.show();
                }
                let focus = self.focus.get_untracked();
                if wide && self.tab.get_untracked() == Tab::Comments {
                    self.focus.set(match focus {
                        Focus::Row(i) => Focus::MainComment(i),
                        Focus::CommentTool(_) => focus,
                        _ => Focus::CommentHeading,
                    });
                } else if !wide {
                    self.read_comments.set(false);
                    match focus {
                        Focus::MainComment(_) | Focus::CommentHeading | Focus::CommentTool(_) => {
                            self.switch(Tab::Comments);
                            let i = self
                                .tabs
                                .get_untracked()
                                .iter()
                                .position(|t| *t == Tab::Comments)
                                .unwrap_or_default();
                            self.focus.set(match focus {
                                Focus::MainComment(i) => Focus::Row(i),
                                Focus::CommentHeading => Focus::Tab(i),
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
                        Focus::Action(_) | Focus::Description => self.focus.set(Focus::Player),
                        _ => {}
                    }
                }
            });
        });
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
        if self.workspace.actions().is_some() {
            actions.extend([Button::Like, Button::Coin, Button::Favorite].map(Focus::Action));
            actions.push(Focus::Save);
        }
        if self.can_download() {
            actions.push(Focus::Download);
        }
        if !self.shell.tv {
            actions.push(Focus::Action(Button::Share));
        }
        actions.push(Focus::Description);
        actions
    }
    pub(super) fn submit_workspace(self, focus: Focus) {
        match focus {
            Focus::Author => self.open_author(),
            Focus::Action(Button::Share) => self.player.share_video(),
            Focus::Action(button) => {
                if let Some(panel) = self.workspace.actions() {
                    panel.tap(self, button)
                }
            }
            Focus::Save => self.saved.activate(self),
            Focus::Download => self.player.request_download(),
            Focus::Description => {
                if let Some(i) = self
                    .tabs
                    .get_untracked()
                    .iter()
                    .position(|t| *t == Tab::About)
                {
                    self.select_tab(i);
                }
            }
            _ => {}
        }
    }
    pub(super) fn workspace_key(self, key: &str) -> bool {
        let focus = self.focus.get_untracked();
        let key = step_key(key, false);
        let tab = self.tab.get_untracked();
        let active = self
            .tabs
            .get_untracked()
            .iter()
            .position(|t| *t == tab)
            .unwrap_or(0);
        let side = Focus::Tab(active);
        let actions = self.workspace_actions();
        let first = actions[0];
        let comments = self.discussion.len();
        let related = self.count_for(Tab::Related);
        let next = match (focus, key) {
            (Focus::Player, "down") => first,
            (Focus::Player, "right") => side,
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
            (Focus::CommentTool(_), "down" | "pageDown") if comments > 0 => Focus::MainComment(0),
            (Focus::MainComment(0), "up") => Focus::CommentTool(self.discussion.selected()),
            (Focus::MainComment(_), "right") => side,
            (Focus::MainComment(_), "left") => Focus::Player,
            (Focus::MainComment(i), "ok") => {
                self.discussion.open(i);
                return true;
            }
            (Focus::MainComment(i), "down" | "up" | "pageDown" | "pageUp") => {
                Focus::MainComment(step(i, comments, key))
            }
            (Focus::Row(i), "down" | "pageDown")
                if self.split_recommendations() && i + 1 >= self.count() && related > 0 =>
            {
                Focus::Recommendation(0)
            }
            (Focus::Recommendation(0), "up") => Focus::Row(self.count().saturating_sub(1)),
            (Focus::Recommendation(i), "down" | "up" | "pageDown" | "pageUp") => {
                Focus::Recommendation(step(i, related, key))
            }
            (Focus::Recommendation(i), "ok") => {
                self.choose_in(Tab::Related, i);
                return true;
            }
            (Focus::Recommendation(_), "left") => Focus::CommentHeading,
            (Focus::Recommendation(i), "menu") | (Focus::Row(i), "menu")
                if tab == Tab::Related || matches!(focus, Focus::Recommendation(_)) =>
            {
                self.more_related(i);
                return true;
            }
            _ => {
                let Some(i) = actions.iter().position(|item| *item == focus) else {
                    return false;
                };
                match key {
                    "left" if i > 0 => actions[i - 1],
                    "left" | "up" => Focus::Player,
                    "right" => actions.get(i + 1).copied().unwrap_or(side),
                    "down" => Focus::CommentTool(self.discussion.selected()),
                    "ok" => {
                        self.submit_workspace(focus);
                        return true;
                    }
                    _ => return false,
                }
            }
        };
        self.focus.set(next);
        self.read_comments
            .set(matches!(next, Focus::MainComment(_)));
        match next {
            Focus::MainComment(i) => {
                self.main_comments
                    .scroll_to_index(i as u32, Percentage(0.35), px(0.), false)
            }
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

fn step(i: usize, count: usize, key: &str) -> usize {
    let delta = if key.starts_with("page") { 5 } else { 1 };
    if matches!(key, "up" | "pageUp") {
        i.saturating_sub(delta)
    } else {
        (i + delta).min(count.saturating_sub(1))
    }
}
