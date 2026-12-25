//! NSH buffers text and URL events before the first render. One preview
//! at a time, with a native dialog so the focused control in the covered
//! page cannot also receive a remote key or an Android back gesture.

use mobile_client::incoming::{Incoming, ShortLink, parse};
use nsh_base::alert_dialog;
use nsh_core::element::{DialogCloser, next_open_text, next_url_scheme_open};

use super::*;

#[derive(Clone)]
enum Prompt {
    Preview(Incoming),
    Resolving,
    Unsupported,
    Failed,
}

#[derive(Clone, Copy)]
struct Inbox {
    browser: Browser,
    pending: Signal<Option<Prompt>>,
    prompt: Task,
    request: Task,
    closer: Stored<Option<DialogCloser>>,
}

pub(super) fn listen(browser: Browser) {
    let inbox = Inbox {
        browser,
        pending: signal_with(None, SignalEquals::Never),
        prompt: Task::new(),
        request: Task::new(),
        closer: stored(None),
    };
    let available = computed(move || {
        lifecycle() != Lifecycle::Background
            && !browser.shell.in_pip.get()
            && !matches!(
                browser.sheet.get(),
                Some(Sheet::Account | Sheet::AccountFor(_))
            )
            && !browser.history.confirming()
    });
    effect(move || {
        let prompt = if available.get() {
            inbox.pending.get()
        } else {
            None
        };
        untracked(move || inbox.show(prompt));
    });
    spawn(async move {
        loop {
            let share = next_open_text().await;
            inbox.receive(share.text);
        }
    });
    spawn(async move {
        loop {
            inbox.receive(next_url_scheme_open().await);
        }
    });
}

impl Inbox {
    fn receive(self, text: String) {
        self.pending.set(None);
        self.browser.shell.load(
            self.request,
            Priority::Interactive,
            move |_| Ok(parse(&text)),
            move |result| {
                self.pending.set(Some(match result {
                    Ok(Some(share)) => Prompt::Preview(share),
                    Ok(None) => Prompt::Unsupported,
                    Err(_) => Prompt::Failed,
                }));
            },
        );
    }

    fn show(self, prompt: Option<Prompt>) {
        self.prompt.cancel();
        if let Some(dialog) = self.closer.replace(None) {
            dialog.close();
        }
        let Some(prompt) = prompt else { return };
        let base = alert_dialog()
            .close_on_escape(true)
            .close_on_backdrop_press(true);
        let dialog = match &prompt {
            Prompt::Preview(incoming) => {
                let (title, label) = match incoming {
                    Incoming::Short(_) => ("解析分享链接？", "解析"),
                    Incoming::Content(_) => ("打开分享的内容？", "打开"),
                };
                base.title(title)
                    .description(incoming.description())
                    .cancel("cancel", "取消")
                    .action("accept", label)
            }
            Prompt::Resolving => base.title("正在解析短链接…").cancel("cancel", "取消"),
            Prompt::Failed => base
                .title("暂时无法打开分享")
                .description("请检查网络后重新分享。")
                .cancel("cancel", "关闭"),
            Prompt::Unsupported => base
                .title("未识别到支持的链接")
                .description("请分享哔哩哔哩的视频、剧集、直播、空间、话题或图文链接。")
                .cancel("cancel", "关闭"),
        };
        let answer = dialog.show();
        self.closer.replace(answer.closer());
        self.prompt.start(async move {
            let accepted = answer
                .await
                .is_ok_and(|r| r.action.as_deref() == Some("accept"));
            self.closer.replace(None);
            self.request.cancel();
            self.pending.set(None);
            if !accepted {
                return;
            }
            match prompt {
                Prompt::Preview(Incoming::Short(link)) => self.resolve(link),
                Prompt::Preview(Incoming::Content(target)) => self.open(target),
                _ => {}
            }
        });
    }

    fn resolve(self, link: ShortLink) {
        self.pending.set(Some(Prompt::Resolving));
        self.browser.shell.load(
            self.request,
            Priority::Interactive,
            move |app| link.resolve(app),
            move |result| {
                self.pending.set(Some(match result {
                    Ok(target) => Prompt::Preview(Incoming::Content(target)),
                    Err(RequestError::Unavailable(_)) => Prompt::Unsupported,
                    Err(_) => Prompt::Failed,
                }));
            },
        );
    }

    fn open(self, target: Target) {
        let b = self.browser;
        dismiss_keyboard();
        b.search.set(false);
        b.sheet.set(None);
        b.history.back();
        if b.detail.current.get_untracked().is_some() {
            b.detail
                .follow_incoming(target, move |route, path| b.open_grid(route, path));
        } else {
            b.open(target);
        }
    }
}
