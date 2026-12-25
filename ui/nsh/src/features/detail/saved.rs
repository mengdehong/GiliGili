use super::*;
use crate::picker::{Choice, Picker};
use mobile_client::saved::{self, State};

#[derive(Clone, Copy)]
pub(super) struct Button {
    owner: Owner,
    state: Signal<Option<State>>,
    busy: Signal<bool>,
    confirm: Signal<bool>,
    menu: Picker,
    request: Task,
}

impl Button {
    pub(super) fn new(shell: Shell, data: Stored<Arc<Detail>>) -> Self {
        let b = Self {
            owner: Owner::current(),
            state: signal(None),
            busy: signal(false),
            confirm: signal(false),
            menu: Picker::for_shell(shell),
            request: Task::new(),
        };
        if data.get().is_upload() {
            b.read(shell, data, false);
        }
        b
    }

    fn read(self, shell: Shell, data: Stored<Arc<Detail>>, pressed: bool) {
        self.busy.set(true);
        let id = data.get().video.bvid.clone();
        shell.load(
            self.request,
            Priority::Interactive,
            move |_| saved::state(&id),
            move |result| {
                self.busy.set(false);
                self.state.set(result.ok());
                if pressed && self.state.get_untracked().is_some() {
                    self.ask();
                }
            },
        );
    }

    fn ask(self) {
        let saving = self.state.get_untracked().is_some_and(|s| !s.present);
        let (title, label) = if saving {
            ("加入本机片单？", "加入")
        } else {
            ("从本机片单移除？", "移除")
        };
        self.menu.set(
            title,
            vec![
                Choice::new("取消", "", false),
                Choice::new(label, "仅影响本机", false),
            ],
            Some(0),
        );
        self.confirm.set(true);
    }

    pub(super) fn activate(self, d: Details) {
        if self.busy.get_untracked() {
            return;
        }
        match self.state.get_untracked() {
            None => {
                self.read(d.shell, d.data, true);
                d.player.message("正在重试读取本机片单");
            }
            Some(state) if state.present => self.ask(),
            Some(_) => self.commit(d),
        }
    }

    fn commit(self, d: Details) {
        self.confirm.set(false);
        if self.busy.get_untracked() {
            return;
        }
        let Some(state) = self.state.get_untracked() else {
            return;
        };
        let card = saved::preview(&d.data.get().video);
        self.busy.set(true);
        d.shell
            .toggle_saved(self.owner, card, state, move |result| {
                self.busy.set(false);
                match result {
                    Ok(updated) => {
                        self.state.set(Some(updated));
                        d.player.message(updated.message());
                    }
                    Err(error) => {
                        self.state.set(None);
                        d.player.message(error.to_string());
                    }
                }
            });
    }

    pub(super) fn confirming(self) -> bool {
        self.confirm.get_untracked()
    }

    pub(super) fn dismiss(self) -> bool {
        if !self.confirm.get_untracked() {
            return false;
        }
        self.confirm.set(false);
        true
    }

    fn choose(self, d: Details, index: usize) {
        if index == 1 {
            self.commit(d);
        } else {
            self.dismiss();
        }
    }

    pub(super) fn key(self, d: Details, key: &str) -> bool {
        if !self.confirm.get_untracked() {
            return false;
        }
        self.menu.key(
            key,
            move || {
                self.dismiss();
            },
            move |i| self.choose(d, i),
        );
        true
    }

    pub(super) fn confirmation(self, d: Details) -> impl IntoElement {
        when(self.confirm, move || {
            self.menu.view(
                move || {
                    self.dismiss();
                },
                move |i| self.choose(d, i),
            )
        })
    }

    pub(super) fn view(self, d: Details) -> View {
        let ctx = d.shell.ui_ctx;
        let saved = move || self.state.get().is_some_and(|s| s.present);
        let focused = move || d.focus.get() == Focus::Save;
        kit::controls::action_pill(
            ctx,
            SAVE,
            move || {
                SharedString::from(if saved() {
                    "已在本机片单"
                } else {
                    "本机片单"
                })
            },
            saved,
            focused,
            move || {
                d.shell.note_touch_input();
                self.activate(d);
            },
        )
        .label(move || {
            if saved() {
                "从本机片单移除"
            } else {
                "加入本机片单"
            }
        })
        .test_id("save-video")
        .accessibility_state(move || selection(saved()))
        .opacity(move || if self.busy.get() { 0.45_f32 } else { 1. })
    }
}

impl Button {
    pub(super) fn compact(self, d: Details) -> View {
        let saved = move || self.state.get().is_some_and(|s| s.present);
        let ctx = d.shell.ui_ctx;
        let button = kit::controls::icon_button_base(
            ctx,
            SAVE,
            "本机片单",
            None,
            || false,
            saved,
            || true,
            move || {
                d.shell.note_touch_input();
                self.activate(d)
            },
        );
        kit::focus::focus_chrome(
            button,
            ctx,
            move || d.focus.get() == Focus::Save,
            || false,
            tokens::radius::MD,
        )
        .test_id("save-video")
        .accessibility_state(move || selection(saved()))
        .opacity(move || if self.busy.get() { 0.45_f32 } else { 1. })
    }
}
