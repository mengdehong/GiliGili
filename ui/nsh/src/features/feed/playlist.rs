use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, shows_focus},
    },
    picker::{Choice, Picker},
    tokens::{self, ControlScale, TypeScale},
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
    let base = view()
        .test_id("play-list")
        .flex_row()
        .flex_none()
        .items_center()
        .justify_center()
        .px(move || {
            px(if ctx.get().is_tv() {
                tokens::space::MD
            } else {
                tokens::space::SM
            })
        })
        .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
        .gap(px(tokens::space::XS))
        .role(AccessibilityRole::Button)
        .label("播放列表")
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(move || {
            b.shell.note_touch_input();
            b.offer_queue(None);
        })
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.82;
            icon(PLAY, size, || rgb(tokens::ACCENT))
        }))
        .child(
            text("连播")
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(rgb(tokens::ACCENT))
                .number_of_lines(1),
        );
    focus_chrome(base, ctx, focused, || true, tokens::radius::MD)
}

pub(super) fn page(b: Browser, anchor: Option<usize>) -> View {
    let ctx = b.shell.ui_ctx;
    let picker = Picker::for_shell(b.shell);
    let entries = b
        .rows
        .with(|rows| Entries::capture(rows.items.iter().map(Rc::as_ref), anchor));
    let remember = b.shell.preferences.with_untracked(|p| p.remember());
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
            Choice::new("继续播放", "最近的本机进度", false),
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
            move |app| entries.start(app, action, remember),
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
            view()
                .absolute()
                .inset_0()
                .bg(rgb(tokens::BG).opacity(0.96))
                .pt(move || px(ctx.get().overscan_padding().top))
                .pl(move || px(ctx.get().overscan_padding().left))
                .pr(move || px(ctx.get().overscan_padding().right))
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .child(icon_button(ctx, BACK, "返回", || false, || false, close))
                .child(dynamic(move || match error.get() {
                    Some(e) => notice(e, Some(("返回", close))).into_element(),
                    None => waiting("正在准备列表…").into_element(),
                }))
        }),
    )
}
