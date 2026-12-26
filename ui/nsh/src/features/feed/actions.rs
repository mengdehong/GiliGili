use super::*;
use crate::picker::{Choice, Picker};
use app_core::VideoCard;
use mobile_client::catalog::engagement;
use nsh_core::element::{ClipboardWrite, set_clipboard_text};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Author,
    Hide,
    Queue,
    WithoutProgress,
    Listen,
    CopyLink,
    CopyBvid,
    Retry,
    Later(NonZeroU64),
    Login,
    Cancel,
    Confirm,
}

#[derive(Clone, Copy)]
struct Menu {
    owner: Owner,
    browser: Browser,
    picker: Picker,
    card: Stored<VideoCard>,
    source: Stored<Rc<Card>>,
    request: Task,
    options: Stored<Vec<Action>>,
    confirm: Stored<Option<usize>>,
    busy: Stored<bool>,
    later: Stored<Option<Action>>,
    epoch: u64,
}

impl Browser {
    pub(super) fn options(self, i: usize) {
        if self.favorites.toggle(self, i) {
            return;
        }
        if self
            .route
            .with_untracked(|r| matches!(r, Browse::History(_)))
        {
            self.ask_remove(i);
        } else if self.rows.with(|r| {
            r.items
                .get(i)
                .is_some_and(|c| matches!(c.target, Target::Online(_)))
        }) {
            self.focus.set(Focus::Card(i));
            self.sheet.set(Some(Sheet::Card(i)));
        }
    }

    pub(super) fn copy(self, value: String) {
        let result = set_clipboard_text(value);
        self.shell.owner.run(|| {
            spawn(async move {
                self.notify(match result.await {
                    ClipboardWrite::Written => "已复制",
                    ClipboardWrite::Requested => "已请求复制",
                    ClipboardWrite::Failed => "无法复制",
                });
            });
        });
    }

    pub(super) fn notify(self, message: impl Into<String>) {
        self.banner.set(Some(message.into()));
        self.banner_timeout.start(async move {
            timer(std::time::Duration::from_secs(2)).await;
            self.banner.set(None);
        });
    }
}

pub(super) fn page(b: Browser, index: usize) -> View {
    let item = b.rows.with(|r| r.items.get(index).cloned());
    let Some((source, card)) = item.and_then(|c| Some((c.clone(), c.preview()?))) else {
        return playlist::page(b, Some(index));
    };
    card_menu(b, source, card)
}

pub(super) fn card_menu(b: Browser, source: Rc<Card>, card: VideoCard) -> View {
    let panel = Menu {
        owner: Owner::current(),
        browser: b,
        picker: Picker::for_shell(b.shell),
        card: stored(card),
        source: stored(source),
        options: stored(Vec::new()),
        confirm: stored(None),
        request: Task::new(),
        busy: stored(false),
        later: stored(None),
        epoch: b.shell.identity_epoch.get_untracked(),
    };
    panel.load(0);
    on_back_press(move || {
        panel.back();
        true
    });
    on_host_event("giligili.key", move |e| {
        if let Some(key) = e.as_str() {
            b.shell.note_key_event(key);
            panel.picker.key(key, || panel.back(), |i| panel.select(i));
        }
    });
    panel
        .picker
        .view(move || panel.back(), move |i| panel.select(i))
        .test_id("card-actions")
}

impl Menu {
    fn set(self, title: impl Into<String>, rows: Vec<(Action, Choice)>, focus: usize) {
        let (actions, entries) = rows.into_iter().unzip();
        self.options.replace(actions);
        self.picker.set(title, entries, Some(focus));
    }

    fn load(self, focus: usize) {
        let shell = self.browser.shell;
        let offer = shell.family == UiFamily::LargeScreen
            && shell.secure_storage
            && !self.browser.route.with_untracked(|r| {
                matches!(
                    r,
                    Browse::Library(mobile_client::library::Query::WatchLater { .. }, _)
                )
            });
        if !offer {
            return self.show(focus);
        }
        self.busy.replace(true);
        self.picker.set(
            "视频操作",
            vec![Choice::new("正在读取账号…", "", false)],
            None,
        );
        shell.load(
            self.request,
            Priority::Interactive,
            engagement::interaction_account,
            move |result| {
                self.later.replace(Some(match result {
                    Ok(uid) => Action::Later(uid),
                    Err(RequestError::SignIn(_)) => Action::Login,
                    Err(_) => Action::Retry,
                }));
                self.busy.replace(false);
                self.show(focus);
            },
        );
    }

    fn show(self, focus: usize) {
        let mut rows = Vec::new();
        let card = self.card.get();
        if card.owner_id.is_some() {
            rows.push((
                Action::Author,
                Choice::new("进入 UP 主空间", card.owner, false),
            ));
        }
        if !matches!(
            self.browser.sheet.get_untracked(),
            Some(Sheet::MineCard(..))
        ) {
            rows.push((Action::Queue, Choice::new("播放列表", "", false)));
        }
        if card.owner_id.is_some() && self.browser.route.with_untracked(Browse::filters_creators) {
            rows.push((Action::Hide, Choice::new("屏蔽这位 UP 主", "仅本机", false)));
        }
        if self
            .browser
            .shell
            .preferences
            .with_untracked(|p| p.remember())
        {
            rows.push((
                Action::WithoutProgress,
                Choice::new("不记进度播放", "本次不读写本机进度", false),
            ));
        }
        if self.browser.shell.online_audio {
            rows.push((Action::Listen, Choice::new("仅听音频", "", false)));
        }
        if let Some(action) = self.later.get() {
            let detail = match action {
                Action::Login => "请先登录主账号",
                Action::Retry => "重试读取账号",
                _ => "",
            };
            rows.push((action, Choice::new("加入稍后再看", detail, false)));
        }
        let shell = self.browser.shell;
        if shell.clipboard && shell.policy_untracked().is_tablet() {
            rows.push((Action::CopyLink, Choice::new("复制链接", "", false)));
            rows.push((Action::CopyBvid, Choice::new("复制 BV 号", "", false)));
        }
        self.set(card.title, rows, focus);
    }

    fn back(self) {
        if let Some(i) = self.confirm.replace(None)
            && !self.busy.get()
        {
            self.show(i);
        } else {
            self.browser.sheet.set(None);
        }
    }

    fn select(self, i: usize) {
        if self.busy.get() {
            return;
        }
        let Some(action) = self.options.with(|v| v.get(i).copied()) else {
            return;
        };
        let b = self.browser;
        let card = self.card.get();
        match action {
            Action::Cancel => self.back(),
            Action::Retry => self.load(i),
            Action::Confirm => {
                if self.confirm.replace(None).is_some() {
                    self.hide();
                }
            }
            Action::Hide => {
                self.confirm.replace(Some(i));
                self.set(
                    format!("在本机屏蔽 {}？", card.owner),
                    vec![
                        (Action::Cancel, Choice::new("取消", "", false)),
                        (
                            Action::Confirm,
                            Choice::new("屏蔽", "首页、搜索及相关视频", false),
                        ),
                    ],
                    0,
                );
            }
            Action::Login => b.sheet.set(Some(Sheet::Account)),
            Action::Later(uid) => self.later(uid),
            Action::CopyLink => {
                if let Target::Online(link) = self.source.with(|c| c.target.clone()) {
                    b.sheet.set(None);
                    b.copy(link.to_url().into());
                }
            }
            Action::CopyBvid => {
                b.sheet.set(None);
                b.copy(card.bvid.to_string());
            }
            Action::Listen => {
                let target = self.source.with(|c| c.target.clone());
                b.sheet.set(None);
                b.detail.listen(target);
            }
            Action::WithoutProgress => {
                let target = self.source.with(|c| c.target.clone());
                b.sheet.set(None);
                b.detail.without_progress(target);
            }
            Action::Author => {
                if let Some(uid) = card.owner_id {
                    b.sheet.set(None);
                    b.open(Target::Creator(uid.into()));
                }
            }
            Action::Queue => {
                let source = self.source.get();
                let index = b
                    .rows
                    .with(|rows| rows.items.iter().position(|item| Rc::ptr_eq(item, &source)));
                if let Some(index) = index {
                    b.offer_queue(Some(index));
                } else {
                    b.sheet.set(None);
                    b.notify("列表已更新，请重新选择");
                }
            }
        }
    }

    fn later(self, uid: NonZeroU64) {
        let shell = self.browser.shell;
        if shell.identity_epoch.get_untracked() != self.epoch {
            self.finish(Err(RequestError::Unavailable(
                "账号已切换，请重新选择".into(),
            )));
            return;
        }
        let Target::Online(link) = self.source.with(|card| card.target.clone()) else {
            return;
        };
        self.busy.replace(true);
        let client = shell.client.get();
        self.request.start(async move {
            let result = client
                .write(move |app| engagement::add_watch_later(app, &link.id, uid))
                .await;
            if shell.identity_epoch.get_untracked() != self.epoch {
                return;
            }
            self.finish(result.map(|()| "已加入稍后再看"));
        });
    }
    fn hide(self) {
        let b = self.browser;
        let card = self.card.get();
        self.busy.replace(true);
        match card.owner_id {
            Some(uid) => {
                b.shell
                    .set_hidden(self.owner, uid, Some(card.owner), move |result| {
                        let message = if b.shell.family == crate::UiFamily::LargeScreen {
                            "已屏蔽，可在设置的用户黑名单中恢复"
                        } else {
                            "已屏蔽，可在首页推荐与过滤中恢复"
                        };
                        self.finish(result.map(|()| message));
                    });
            }
            _ => self.finish(Err(RequestError::Unavailable("请重新选择".into()))),
        }
    }

    fn finish(self, result: Result<&'static str, RequestError>) {
        let b = self.browser;
        b.sheet.set(None);
        match result {
            Ok(message) => b.notify(message),
            Err(e) => b.notify(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{EventKind, EventPayload, PayloadValue, ROOT_ID, platform::Os};
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    const LINK: &str = "https://www.bilibili.com/video/av170001?p=2&t=30.25";

    #[allow(clippy::unwrap_used)]
    #[component]
    fn Cards() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let mut rows = super::super::tests::sample_page(1);
            rows.next = None;
            rows.items[0].title = "多分集视频的长标题".repeat(20);
            rows.items[0].target = Target::Online(catalog::direct(LINK).unwrap());
            b.display(rows.into(), Load::Open);
            on_host_event("giligili.key", move |key| {
                if b.sheet.get_untracked().is_none() {
                    b.key(key.as_str().unwrap());
                }
            });
            view()
                .size_full()
                .child(b.grid(false, false))
                .child(text(move || b.banner.get().unwrap_or_default()))
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::Card(i) => Some(untracked(|| page(b, i))),
                    _ => None,
                }))
        })
    }

    fn open_cards(
        tv: bool,
        width: u16,
        clipboard: bool,
        confirms: bool,
    ) -> Result<Headless, String> {
        let root = windowed_root::<Cards>()
            .app_id("io.github.giligili.cards")
            .capabilities_json(r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.environment.clipboard_write_result = confirms;
        cfg.viewport = Size {
            width: px(1024.),
            height: px(640.),
        };
        let dir = crate::fixture_storage();
        cfg.support_dir = Some(dir.join("cards-runtime"));
        cfg.data_dir = Some(dir.join("cards-state"));
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv":tv,"smallest_width_dp":width,"clipboard":clipboard,"secure_storage":false,
                "files":dir.join("files"),"cache":dir.join("cache")
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|err| err.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:video-card-0")?;
        ui.long_press("id:video-card-0")?;
        ui.wait_for("text:播放列表")?;
        Ok(ui)
    }

    #[test]
    fn tablet_copy_preserves_position_and_receives_results_after_closing() -> Result<(), String> {
        let mut ui = open_cards(false, 800, true, true)?;
        ui.set_viewport(Size {
            width: px(390.),
            height: px(780.),
        })?;
        ui.press("text:复制链接")?;
        assert_eq!(ui.screen().clipboard(), Some(LINK));
        assert!(ui.screen().id("id:card-actions").is_err());
        let answer = |ui: &Headless, written| {
            ui.engine().control().dispatch_event(
                ROOT_ID,
                EventKind::ClipboardWrite,
                EventPayload::Map(vec![("written", PayloadValue::Bool(written))]),
            );
        };
        answer(&ui, true);
        ui.wait_for("text:已复制")?;
        ui.send_host_event("giligili.key", json!("menu"))?;
        ui.wait_for("id:card-actions")?;
        ui.set_viewport(Size {
            width: px(1024.),
            height: px(324.),
        })?;
        for key in ["pageDown", "ok"] {
            ui.send_host_event("giligili.key", json!(key))?;
        }
        assert_eq!(ui.screen().clipboard(), Some("BV17x411w7KC"));
        assert!(ui.screen().accessibility_state("id:video-card-0")?.selected);
        answer(&ui, false);
        ui.wait_for("text:无法复制")?;
        Ok(())
    }

    #[test]
    fn copy_requires_a_tablet_clipboard_and_reports_unconfirmed_requests() -> Result<(), String> {
        for (tv, width, clipboard) in [(true, 800, true), (false, 390, true), (false, 800, false)] {
            let ui = open_cards(tv, width, clipboard, false)?;
            assert!(!ui.shows("复制链接") && !ui.shows("复制 BV 号"));
        }
        let mut ui = open_cards(false, 800, true, false)?;
        ui.press("text:复制 BV 号")?;
        ui.wait_for("text:已请求复制")?;
        assert_eq!(ui.screen().clipboard(), Some("BV17x411w7KC"));
        Ok(())
    }
}
