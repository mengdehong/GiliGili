use super::*;
use crate::picker::{Choice, Picker};
use app_core::accounts::{Identity, Purpose};
use mobile_client::{account::AccountSnapshot, library::Folder};
use std::num::NonZeroU64;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    picker: Picker,
    profile: Signal<Option<Result<AccountSnapshot, RequestError>>>,
    choices: Signal<Vec<Folder>>,
    folders: Task,
    loading: Signal<bool>,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            picker: Picker::for_shell(shell).searchable("搜索收藏夹"),
            profile: signal_with(None, SignalEquals::Never),
            choices: signal_with(vec![], SignalEquals::Never),
            folders: Task::new(),
            loading: signal(false),
        }
    }

    pub(super) fn main(self) -> Option<NonZeroU64> {
        self.profile.with(|state| {
            let profile = state.as_ref()?.as_ref().ok()?;
            match profile.selected[Purpose::Main.index()].1 {
                Identity::Saved(id) => Some(id),
                _ => None,
            }
        })
    }

    pub(super) fn reset(self) {
        self.folders.cancel();
        self.loading.set(false);
        self.picker.set("", Vec::new(), None);
    }

    pub(super) fn name(self) -> String {
        self.profile.with(|state| match state {
            None => "正在读取".to_owned(),
            Some(Err(_)) => "读取失败".to_owned(),
            Some(Ok(snapshot)) => {
                let main = snapshot.selected[Purpose::Main.index()].1;
                let name = snapshot
                    .accounts
                    .iter()
                    .find(|a| main == Identity::Saved(a.mid))
                    .map_or("游客", |a| a.name.as_str());
                if snapshot.accounts.len() > 1 {
                    format!("{name} · {} 个账号", snapshot.accounts.len())
                } else {
                    name.to_owned()
                }
            }
        })
    }

    pub(super) fn folder(self, p: &Preferences) -> String {
        let Some(main) = self.main() else {
            return "未登录".into();
        };
        let Some(&selected) = p.video.default_folders.get(&main) else {
            return "每次选择".into();
        };
        self.choices.with(|folders| {
            folders
                .iter()
                .find(|f| f.key.account == main && f.key.id == selected)
                .map_or_else(|| "已设置".to_owned(), |f| f.title.clone())
        })
    }
}

impl Editor {
    pub(super) fn observe_accounts(self) {
        if !self.shell.secure_storage {
            return;
        }
        let request = Task::new();
        effect(move || {
            let epoch = self.shell.identity_epoch.get();
            self.cloud.reset();
            let dropped_feed = self.feed.drop_platform();
            match self.overlay.get_untracked() {
                Some(Overlay::Cloud | Overlay::Folders) => self.close_overlay(),
                Some(Overlay::Feed) if dropped_feed => self.close_overlay(),
                Some(Overlay::Text(Setting::AddBlock(blocks::Kind::Platform))) => {
                    self.close_overlay();
                }
                Some(Overlay::Confirm(Confirm::Block(
                    mobile_client::blocks::Scope::Platform(_),
                    _,
                ))) => {
                    self.close_overlay();
                }
                Some(
                    Overlay::Picker(_)
                    | Overlay::Navigation
                    | Overlay::Confirm(_)
                    | Overlay::Messages(_)
                    | Overlay::Keyboard(_)
                    | Overlay::Shortcuts
                    | Overlay::Account
                    | Overlay::Text(_)
                    | Overlay::Search
                    | Overlay::Rules
                    | Overlay::Feed,
                )
                | None => {}
            }
            self.accounts.profile.set(None);
            self.accounts.choices.set(vec![]);
            self.accounts.reset();
            self.shell.load(
                request,
                Priority::Interactive,
                |app| {
                    mobile_client::account::snapshot(app)
                        .map_err(|_| RequestError::Retryable("无法读取账号".into()))
                },
                move |result| {
                    if self.shell.identity_epoch.get_untracked() == epoch {
                        self.accounts.profile.set(Some(result));
                    }
                },
            );
        })
    }

    pub(super) fn open_folders(self) {
        let panel = self.accounts;
        let Some(main) = panel.main() else {
            self.focus.set(FocusArea::Item(Setting::FavoriteFolder));
            self.open_overlay(Overlay::Account);
            return;
        };
        let selected = self
            .shell
            .preferences
            .with_untracked(|p| p.video.default_folders.get(&main).copied());
        self.close_overlay();
        panel.loading.set(true);
        panel.choices.set(vec![]);
        panel.picker.set(
            "默认收藏夹",
            vec![Choice::new("正在读取收藏夹…", "", false)],
            Some(0),
        );
        self.open_overlay(Overlay::Folders);
        self.shell.load(
            panel.folders,
            Priority::Interactive,
            mobile_client::library::folders,
            move |result| {
                if self.overlay.get_untracked() != Some(Overlay::Folders)
                    || panel.main() != Some(main)
                {
                    return;
                }
                panel.loading.set(false);
                let mut entries = vec![Choice::new("每次选择", "", selected.is_none())];
                match result {
                    Ok(folders) if folders.iter().all(|f| f.key.account == main) => {
                        entries.extend(folders.iter().map(|f| {
                            Choice::new(
                                &f.title,
                                format!("{} 个视频", f.count),
                                Some(f.key.id) == selected,
                            )
                        }));
                        panel.choices.set(folders);
                        entries.push(Choice::new("刷新收藏夹", "", false));
                    }
                    _ => entries.push(Choice::new("无法读取收藏夹", "重试", false)),
                }
                panel.picker.set("默认收藏夹", entries, None);
            },
        )
    }

    pub(super) fn close_folders(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.close_overlay();
    }

    fn choose_folder(self, index: usize) {
        let panel = self.accounts;
        if panel.loading.get_untracked() || self.busy.get_untracked() {
            return;
        }
        let Some(main) = panel.main() else {
            return self.close_folders();
        };
        let mut prefs = self.shell.preferences.get_untracked();
        if index == 0 {
            prefs.video.default_folders.remove(&main);
        } else if let Some(key) = panel
            .choices
            .with_untracked(|v| v.get(index - 1).map(|f| f.key))
            .filter(|k| k.account == main)
        {
            prefs.video.default_folders.insert(main, key.id);
        } else {
            return self.open_folders();
        }
        self.persist_then(prefs, move || self.close_folders())
    }

    pub(super) fn folder_key(self, key: &str) {
        self.accounts
            .picker
            .key(key, || self.close_folders(), |i| self.choose_folder(i))
    }

    pub(super) fn folder_view(self) -> View {
        self.accounts
            .picker
            .view(move || self.close_folders(), move |i| self.choose_folder(i))
            .test_id("settings-folders")
    }
}
