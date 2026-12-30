use super::*;
use crate::library::CreatorChange;
use nsh_client::blocks::Scope;
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Local,
    Search,
    Platform,
}

pub(super) const GROUPS: &[Group] = {
    use Kind::*;
    use Setting::{AddBlock, Blocked};
    &[
        ("本机屏蔽", &[Blocked(Local), AddBlock(Local)]),
        ("仅搜索屏蔽", &[Blocked(Search), AddBlock(Search)]),
        ("哔哩哔哩主账号", &[Blocked(Platform), AddBlock(Platform)]),
    ]
};

impl Kind {
    pub(super) fn info(self, add: bool) -> (&'static str, &'static str) {
        match (self, add) {
            (Self::Local, false) => ("settings-hidden", "本机屏蔽名单"),
            (Self::Local, true) => ("settings-hide-add", "添加到本机屏蔽"),
            (Self::Search, false) => ("settings-search-blocks", "搜索屏蔽名单"),
            (Self::Search, true) => ("settings-search-block-add", "仅在搜索中屏蔽"),
            (Self::Platform, false) => ("settings-platform-blocks", "平台黑名单"),
            (Self::Platform, true) => ("settings-platform-block-add", "加入平台黑名单"),
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Local => "在本机的推荐、搜索、动态和评论中隐藏该用户。",
            Self::Search => "只在本机的搜索结果中隐藏该用户。",
            Self::Platform => "使用哔哩哔哩主账号，修改会同步到其他设备。",
        }
    }

    fn scope(self, editor: Editor) -> Option<Scope> {
        match self {
            Self::Local => Some(Scope::Local),
            Self::Search => Some(Scope::Search),
            Self::Platform => editor.accounts.main().map(Scope::Platform),
        }
    }
}

pub(super) fn kind(scope: Scope) -> Kind {
    match scope {
        Scope::Local => Kind::Local,
        Scope::Search => Kind::Search,
        Scope::Platform(_) => Kind::Platform,
    }
}

impl Editor {
    pub(super) fn block_item(self, kind: Kind, add: bool) {
        let Some(scope) = kind.scope(self) else {
            self.open_overlay(Overlay::Account(account::Entry::Directory));
            return;
        };
        if add {
            self.edit_text(Setting::AddBlock(kind));
        } else {
            self.close_overlay();
            self.feed.show_hidden(scope);
            self.open_overlay(Overlay::Feed);
        }
    }

    pub(super) fn add_block(self, kind: Kind, text: &str) {
        let Some(uid) = app_core::accounts::numeric_uid(text.trim()) else {
            self.text.error.set("请输入有效的数字 UID。".into());
            return;
        };
        let Some(scope) = kind.scope(self) else {
            self.text.error.set("主账号已变化，请重新打开。".into());
            return;
        };
        if matches!(scope,Scope::Platform(actor) if uid==actor) {
            self.text.error.set("不能将自己加入黑名单。".into());
            return;
        }
        self.close_text();
        self.confirm_block(scope, uid);
    }

    pub(super) fn confirm_block(self, scope: Scope, uid: NonZeroU64) {
        self.busy.set(true);
        self.message.set(String::new());
        self.shell.change_block(
            self.save.owner,
            CreatorChange {
                scope,
                uid,
                hidden: true,
            },
            None,
            move |result| {
                self.busy.set(false);
                self.message.set(match result {
                    Ok(()) => "已加入名单".into(),
                    Err(_) => "未能加入名单，请重试".into(),
                });
            },
        );
    }
}
