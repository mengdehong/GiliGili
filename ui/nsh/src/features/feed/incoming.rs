use nsh_base::alert_dialog;
use nsh_client::incoming::{Incoming, Preview, ShortLink, parse};
use nsh_core::element::{DialogCloser, next_open_text, next_url_scheme_open};

use super::*;

mod card;
mod glass;

#[derive(Clone)]
enum Prompt {
    Confirm(Incoming),
    Resolved(Target, Option<Preview>),
    Resolving,
    Unsupported,
    Failed(ShortLink),
}

#[derive(Clone, Copy)]
struct Inbox {
    browser: Browser,
    pending: Signal<Option<Prompt>>,
    compact: Signal<bool>,
    request: Task,
}

pub(super) fn listen(browser: Browser) -> impl IntoElement {
    let inbox = Inbox {
        browser,
        pending: signal_with(None, SignalEquals::Never),
        compact: signal(false),
        request: Task::new(),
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
    if browser.shell.supports_clipboard_links() {
        let enabled = computed(move || browser.shell.preferences.with(|p| p.clipboard_links));
        crate::host::on_event(crate::host::CLIPBOARD_SUGGESTION, move |value| {
            if enabled.get_untracked()
                && available.get_untracked()
                && inbox.pending.with_untracked(Option::is_none)
                && let Some(link) = value.as_str().and_then(parse)
            {
                inbox.offer(Some(link), true);
            }
        });
        effect(move || crate::host::post(crate::host::CLIPBOARD_LINKS, Value::Bool(enabled.get())));
    }
    effect(move || {
        if let Some(link) = browser.pasted_link.get() {
            browser.pasted_link.set(None);
            inbox.offer(Some(link), false);
        }
    });
    effect(move || {
        if browser.shell.identity_epoch.get() > 0 {
            inbox.dismiss();
        }
    });
    spawn(async move {
        loop {
            let share = next_open_text().await;
            inbox.offer(parse(&share.text), false);
        }
    });
    spawn(async move {
        loop {
            inbox.offer(parse(&next_url_scheme_open().await), false);
        }
    });
    if browser.shell.tv {
        let task = Task::new();
        let closer = stored(None::<DialogCloser>);
        effect(move || {
            let prompt = available.get().then(|| inbox.pending.get()).flatten();
            task.cancel();
            if let Some(old) = closer.replace(None) {
                old.close();
            }
            if let Some(prompt) = prompt {
                inbox.show_tv(prompt, task, closer);
            }
        });
    }
    when(
        move || !browser.shell.tv && available.get() && inbox.pending.with(Option::is_some),
        move || {
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::BoxNone)
                .child(when(move || inbox.compact.get(), move || inbox.capsule()))
                .child(when(move || !inbox.compact.get(), move || inbox.surface()))
        },
    )
}

fn supported_on_tv(target: &Target) -> bool {
    !matches!(
        target,
        Target::Reading(_) | Target::Note(_) | Target::Social(nsh_client::social::Link::Topic(_))
    )
}

impl Inbox {
    fn dismiss(self) {
        self.request.cancel();
        self.pending.set(None);
    }

    fn offer(self, link: Option<Incoming>, compact: bool) {
        self.request.cancel();
        let next = match link {
            Some(Incoming::Content(ref target))
                if self.browser.shell.tv && !supported_on_tv(target) =>
            {
                Prompt::Unsupported
            }
            Some(link) => Prompt::Confirm(link),
            None => Prompt::Unsupported,
        };
        self.compact.set(compact);
        self.pending.set(Some(next));
    }

    fn show_tv(self, prompt: Prompt, task: Task, closer: Stored<Option<DialogCloser>>) {
        let base = alert_dialog()
            .close_on_escape(true)
            .close_on_backdrop_press(true);
        let dialog = match prompt {
            Prompt::Confirm(Incoming::Short(link)) => base
                .title("解析分享链接？")
                .description(Incoming::Short(link).description())
                .cancel("cancel", "取消")
                .action("accept", "解析"),
            Prompt::Confirm(Incoming::Content(target)) | Prompt::Resolved(target, _) => base
                .title("打开分享的内容？")
                .description(Incoming::Content(target).description())
                .cancel("cancel", "取消")
                .action("accept", "打开"),
            Prompt::Resolving => base.title("正在解析短链接…").cancel("cancel", "取消"),
            Prompt::Failed(_) => base
                .title("暂时无法打开分享")
                .cancel("cancel", "关闭")
                .action("accept", "重试"),
            Prompt::Unsupported => base
                .title("未识别到支持的链接")
                .description("请分享哔哩哔哩的视频、剧集、直播或空间链接。")
                .cancel("cancel", "关闭"),
        };
        let answer = dialog.show();
        closer.replace(answer.closer());
        task.start(async move {
            let accepted = answer
                .await
                .is_ok_and(|r| r.action.as_deref() == Some("accept"));
            closer.replace(None);
            if accepted {
                self.accept(false);
            } else {
                self.dismiss();
            }
        });
    }

    fn accept(self, listen: bool) {
        match self.pending.get_untracked() {
            Some(Prompt::Confirm(Incoming::Short(link)) | Prompt::Failed(link)) => {
                self.resolve(link)
            }
            Some(Prompt::Confirm(Incoming::Content(target)) | Prompt::Resolved(target, _)) => {
                self.dismiss();
                self.open(target, listen);
            }
            _ => {}
        }
    }

    fn resolve(self, link: ShortLink) {
        self.pending.set(Some(Prompt::Resolving));
        let tv = self.browser.shell.tv;
        let retry = link.clone();
        self.browser.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let target = link.resolve(app)?;
                let preview = if tv {
                    None
                } else {
                    nsh_client::incoming::preview(app, &target)
                };
                Ok((target, preview))
            },
            move |result| {
                self.pending.set(Some(match result {
                    Ok((target, _)) if tv && !supported_on_tv(&target) => Prompt::Unsupported,
                    Ok((target, preview)) => Prompt::Resolved(target, preview),
                    Err(RequestError::Unavailable(_)) => Prompt::Unsupported,
                    Err(_) => Prompt::Failed(retry),
                }));
            },
        );
    }

    fn open(self, target: Target, listen: bool) {
        let b = self.browser;
        dismiss_keyboard();
        b.search.set(false);
        b.sheet.set(None);
        b.history.back();
        if b.detail.is_open_untracked() {
            b.detail
                .follow_incoming(target, listen, move |route, path| b.open_grid(route, path));
        } else if listen {
            b.detail.listen(target, None);
        } else {
            b.open(target);
        }
    }
}
