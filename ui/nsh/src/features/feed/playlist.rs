use super::*;
use crate::{
    picker::{Choice, Picker},
    tokens,
};
use mobile_client::playlist::{Entries, Start};

impl Browser {
    pub(super) fn offer_queue(self, index: Option<usize>) {
        if self.history.queuing(index) {
            return;
        }
        if let Some(index) = index {
            if !self.rows.with(|rows| {
                rows.items
                    .get(index)
                    .is_some_and(|c| matches!(c.target, Target::Online(_)))
            }) {
                return;
            }
            self.focus.set(Focus::Card(index));
        }
        self.sheet.set(Some(Sheet::Playlist(index)));
    }
}

pub(super) fn button(b: Browser, index: usize) -> View {
    let ctx = b.shell.ui_ctx;
    let focused = move || b.focused(Focus::Filter(index));
    crate::kit::controls::pill_button(
        ctx,
        Some(PLAY),
        "连播",
        focused,
        || true,
        move || {
            b.shell.note_touch_input();
            b.offer_queue(None);
        },
    )
    .px(move || {
        px(if ctx.get().is_tv() {
            tokens::space::MD
        } else {
            tokens::space::SM
        })
    })
    .label("播放列表")
    .test_id("play-list")
}

pub(super) fn page(b: Browser, anchor: Option<usize>) -> View {
    let picker = Picker::for_shell(b.shell);
    let entries = b
        .rows
        .with(|rows| Entries::capture(rows.items.iter().map(Rc::as_ref), anchor));
    let remember = b.shell.preferences.with_untracked(|p| p.remember());
    let sync = b.shell.preferences.with_untracked(|p| p.watch_sync);
    let count = entries.items().len();
    let mut options = vec![];
    if let Some(i) = entries.anchor() {
        options.push((
            Start::Here,
            Choice::new("从这里连播", format!("第 {} 条", i + 1), false),
        ));
    }
    options.push((Start::First, Choice::new("顺序播放", "从第一条开始", false)));
    if remember {
        options.push((
            Start::Continue,
            Choice::new("继续播放", "从上次观看处继续", false),
        ));
    }
    options.push((
        Start::Reverse,
        Choice::new("倒序播放", "从最后一条开始", false),
    ));
    options.push((
        Start::Shuffle,
        Choice::new("随机连播", "当前条目之后打乱", false),
    ));
    if b.shell.online_audio {
        options.push((Start::Audio, Choice::new("仅听音频", "从第一条开始", false)));
    }
    let title = format!(
        "{}  ·  {} 条投稿",
        if entries.truncated {
            "列表已截取"
        } else {
            "已加载"
        },
        count
    );
    let (actions, choices): (Vec<_>, _) = options.into_iter().unzip();
    let actions = stored(actions);
    picker.set(title, choices, None);
    let data = stored(Some(entries));
    let job = Task::new();
    let error = signal((count == 0).then(|| "当前列表还没有可连播的投稿。".to_owned()));
    let busy = signal(false);
    let close = move || b.sheet.set(None);
    let choose = move |index| {
        let Some(action) = actions.with(|v| v.get(index).copied()) else {
            return;
        };
        let Some(entries) = data.replace(None) else {
            return;
        };
        busy.set(true);
        b.shell.load(
            job,
            Priority::Interactive,
            move |app| entries.start(app, action, remember, sync),
            move |result| match result {
                Ok(queue) => {
                    close();
                    b.detail.start_queue(queue);
                }
                Err(e) => {
                    error.set(Some(describe(&e)));
                    busy.set(false);
                }
            },
        );
    };
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |e| {
        let Some(key) = e.as_str() else { return };
        if error.get_untracked().is_some() || busy.get_untracked() {
            if matches!(key, "back" | "left" | "ok") {
                close();
            }
        } else {
            picker.key(key, close, choose);
        }
    });
    view().absolute().inset_0().child(
        when(
            move || error.get().is_none() && !busy.get(),
            move || picker.view(close, choose),
        )
        .otherwise(move || {
            crate::kit::status::pending_choices(
                b.shell,
                "播放列表",
                "正在准备列表…",
                move || error.get(),
                close,
                ("返回", close),
            )
        }),
    )
}
