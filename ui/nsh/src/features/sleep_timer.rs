//! One sleep deadline per running app. Changing streams does not extend it.
//! A page owns its callback and optional end-of-episode stop, never the clock.
use super::*;
use crate::picker::{Choice, Picker, Prompt, filter_dialog};
use std::time::{Duration, Instant};
use ui_model::shutdown::{Action, MINUTE_STOPS, State, custom_duration, remaining};

type Receiver = Stored<Box<dyn Fn(bool)>>;

#[derive(Clone, Copy)]
pub(crate) struct Clock {
    state: Signal<State>,
    wait: Stored<bool>,
    alarm: Task,
    receiver: Stored<Option<Receiver>>,
}

impl Clock {
    pub fn new() -> Self {
        Self {
            state: signal(State::Idle),
            wait: stored(false),
            alarm: Task::new(),
            receiver: stored(None),
        }
    }

    pub fn bind(self, expire: impl Fn(bool) + 'static) {
        self.cancel_waiting();
        self.receiver.replace(Some(stored(Box::new(expire))));
    }

    pub fn active(self) -> bool {
        !matches!(self.state.get(), State::Idle)
    }

    pub fn deadline(self) -> Option<Instant> {
        match self.state.get_untracked() {
            State::Counting { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    fn start(self, duration: Duration, vod: bool, wait: bool) {
        let deadline = Instant::now() + duration;
        self.wait.replace(vod && wait);
        self.state.set(State::Counting {
            deadline,
            vod,
            task: (),
        });
        self.alarm.start(async move {
            loop {
                let now = Instant::now();
                if now < deadline {
                    timer(deadline - now).await;
                }
                let mut state = self.state.get_untracked();
                if !matches!(state, State::Counting { deadline: active, .. } if active == deadline)
                {
                    return;
                }
                if let Some(expired) = state.expire(Action::Pause, self.wait.get()) {
                    self.state.set(state);
                    if let Some(receiver) = self.receiver.get() {
                        // The previous view may have left the navigation tree.
                        receiver.try_with(|on_alarm| on_alarm(expired.wait));
                    }
                    return;
                }
            }
        });
    }

    fn cancel(self) {
        self.alarm.cancel();
        self.state.set(State::Idle);
    }

    pub fn wait_for_end(self) {
        if matches!(self.state.get_untracked(), State::Counting { .. }) {
            self.alarm.cancel();
        }
        self.state.set(State::Waiting(Action::Pause));
    }

    pub fn cancel_waiting(self) {
        if matches!(self.state.get_untracked(), State::Waiting(_)) {
            self.cancel();
        }
    }

    /// A native end notification may beat the pending timer callback in
    /// the same event loop. Consume the deadline before advancing a queue.
    pub fn stop_at_end(self) -> bool {
        let stop = match self.state.get_untracked() {
            State::Waiting(_) => true,
            State::Counting { deadline, .. } => Instant::now() >= deadline,
            State::Idle => false,
        };
        if stop {
            self.cancel();
        }
        stop
    }

    pub fn summary(self) -> Option<String> {
        match self.state.get() {
            State::Idle => None,
            State::Waiting(_) => Some("本集后".into()),
            State::Counting { deadline, .. } => Some(remaining(deadline)),
        }
    }

    // This task belongs to the visible button. The app-level alarm above
    // sleeps straight to the deadline when the controls are hidden.
    pub fn badge(self, ctx: Memo<policy::UiContext>) -> impl IntoElement {
        dynamic(move || {
            let text = match self.state.get() {
                State::Idle => return None,
                State::Waiting(_) => signal("本集后".into()),
                State::Counting { deadline, .. } => {
                    let text = signal(remaining(deadline));
                    spawn(async move {
                        while Instant::now() < deadline {
                            timer(Duration::from_secs(1)).await;
                            text.set(remaining(deadline));
                        }
                    });
                    text
                }
            };
            Some(
                view()
                    .test_id("sleep-badge")
                    .px(px(tokens::space::SM))
                    .py(px(2.))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .bg(tokens::player::floating_btn_bg())
                    .border_1()
                    .border_color(tokens::hairline_strong())
                    .pointer_events(PointerEvents::None)
                    .child(
                        nsh_core::prelude::text(move || text.get())
                            .text_size(move || {
                                px(tokens::TypeScale::for_distance(ctx.get().distance).badge)
                            })
                            .text_color(rgb(tokens::ACCENT))
                            .number_of_lines(1),
                    ),
            )
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Closed,
    Choices,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionRow {
    Cancel,
    Current,
    ToggleWait,
    Custom,
    Minutes(u16),
}

#[derive(Clone, Copy)]
pub(super) struct Menu {
    shell: Shell,
    vod: bool,
    picker: Picker,
    visible: Signal<Mode>,
    rows: Stored<Vec<OptionRow>>,
    wait: Stored<bool>,
    input: Signal<String>,
    field: ElementRef,
    error: Signal<bool>,
}

impl Menu {
    pub fn new(shell: Shell, vod: bool) -> Self {
        let menu = Self {
            shell,
            vod,
            picker: Picker::for_shell(shell),
            visible: signal(Mode::Closed),
            rows: stored(vec![]),
            wait: stored(false),
            input: signal(String::new()),
            field: element_ref(),
            error: signal(false),
        };
        effect(move || {
            if lifecycle() == Lifecycle::Background || shell.in_pip.get() {
                menu.dismiss();
            }
        });
        menu
    }

    pub fn showing(self) -> bool {
        self.visible.get() != Mode::Closed
    }
    pub fn active(self) -> bool {
        self.visible.get_untracked() != Mode::Closed
    }
    pub fn dismiss(self) {
        self.visible.set(Mode::Closed);
    }

    pub fn show(self) {
        let clock = self.shell.sleep;
        self.wait.replace(
            matches!(
                clock.state.get_untracked(),
                State::Counting { vod: true, .. }
            ) && clock.wait.get(),
        );
        self.input.set(String::new());
        self.options(None);
    }

    fn options(self, focus: Option<OptionRow>) {
        let mut rows = vec![];
        let mut choices = vec![];
        let mut add = |key, title: String, hint: String, checked| {
            rows.push(key);
            choices.push(Choice::new(title, hint, checked));
        };
        match self.shell.sleep.state.get_untracked() {
            State::Idle => {}
            State::Counting { deadline, .. } => add(
                OptionRow::Cancel,
                "取消定时".into(),
                format!("剩余 {}", remaining(deadline)),
                false,
            ),
            State::Waiting(_) => add(
                OptionRow::Cancel,
                "取消定时".into(),
                "本集结束后暂停".into(),
                false,
            ),
        }
        if self.vod {
            add(
                OptionRow::Current,
                "播完本集暂停".into(),
                "仅此一次".into(),
                false,
            );
            add(
                OptionRow::ToggleWait,
                "倒计时结束后".into(),
                if self.wait.get() {
                    "播完当集"
                } else {
                    "立即暂停"
                }
                .into(),
                self.wait.get(),
            );
        }
        add(
            OptionRow::Custom,
            "自定义时长".into(),
            "分钟或时:分:秒".into(),
            false,
        );
        for &m in MINUTE_STOPS {
            add(
                OptionRow::Minutes(m),
                format!("{m} 分钟"),
                String::new(),
                false,
            );
        }
        let index = rows.iter().position(|r| Some(*r) == focus).unwrap_or(0);
        self.rows.replace(rows);
        self.picker.set("定时暂停", choices, Some(index));
        self.visible.set(Mode::Choices);
    }

    fn schedule(self, duration: Duration, done: impl FnOnce(Option<String>)) {
        let wait = self.vod && self.wait.get();
        self.shell.sleep.start(duration, self.vod, wait);
        self.dismiss();
        let time = remaining(Instant::now() + duration);
        let action = if wait {
            "后播完当集暂停"
        } else {
            "后暂停"
        };
        done(Some(format!("{time} {action}")));
    }

    fn choose(self, index: usize, done: impl FnOnce(Option<String>)) {
        let Some(row) = self.rows.with(|rows| rows.get(index).copied()) else {
            return;
        };
        match row {
            OptionRow::Cancel => {
                self.shell.sleep.cancel();
                self.dismiss();
                done(Some("已取消定时".into()));
            }
            OptionRow::Current => {
                self.shell.sleep.wait_for_end();
                self.dismiss();
                done(Some("播完本集暂停".into()));
            }
            OptionRow::ToggleWait => {
                let wait = !self.wait.get();
                self.wait.replace(wait);
                let clock = self.shell.sleep;
                if matches!(
                    clock.state.get_untracked(),
                    State::Counting { vod: true, .. }
                ) {
                    clock.wait.replace(wait);
                }
                self.options(Some(row));
            }
            OptionRow::Custom => {
                self.error.set(false);
                self.visible.set(Mode::Custom);
            }
            OptionRow::Minutes(m) => self.schedule(Duration::from_mins(m.into()), done),
        }
    }

    fn submit(self, value: &str, done: impl FnOnce(Option<String>)) {
        if let Some(duration) = custom_duration(value.trim()) {
            self.schedule(duration, done);
        } else {
            self.error.set(true);
        }
    }

    pub fn back(self, done: impl FnOnce(Option<String>)) {
        if self.visible.get_untracked() == Mode::Custom {
            self.options(Some(OptionRow::Custom));
        } else {
            self.dismiss();
            done(None);
        }
    }

    pub fn key(self, key: &str, done: impl Fn(Option<String>) + Copy) {
        match self.visible.get_untracked() {
            Mode::Choices => self
                .picker
                .key(key, || self.back(done), |i| self.choose(i, done)),
            Mode::Custom if key == "back" => self.back(done),
            Mode::Custom if key == "ok" && self.shell.fullscreen_input => self.field.focus(),
            Mode::Custom if key == "ok" => self.submit(&self.input.get_untracked(), done),
            _ => {}
        }
    }

    pub fn layer(self, done: impl Fn(Option<String>) + Copy + 'static) -> impl IntoElement {
        dynamic(move || match self.visible.get() {
            Mode::Closed => None,
            Mode::Choices => Some(
                self.picker
                    .view(move || self.back(done), move |i| self.choose(i, done)),
            ),
            Mode::Custom => Some(filter_dialog(
                self.shell,
                self.input,
                "sleep-duration",
                Prompt::Duration(self.field),
                move || {
                    if self.error.get() {
                        "时长无效，请输入 1 秒到 24 小时之间的时长"
                    } else {
                        "输入分钟数或时:分:秒，最长 24 小时"
                    }
                },
                move || self.back(done),
                move |s| self.submit(s, done),
            )),
        })
    }
}
