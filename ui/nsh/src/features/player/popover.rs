use super::*;
use crate::kit::{
    controls::switch_row,
    sheet::{Popover, percent_slider, sheet_row},
};

#[derive(Clone, Copy)]
pub(super) struct Triggers {
    anchors: [ElementRef; 6],
    pub(super) more: ElementRef,
    pub(super) hover: Stored<Option<Tool>>,
    pub(super) parent: Stored<usize>,
    leave: Task,
}

impl Triggers {
    pub(super) fn new() -> Self {
        Self {
            anchors: std::array::from_fn(|_| element_ref()),
            more: element_ref(),
            hover: stored(None),
            parent: stored(0),
            leave: Task::new(),
        }
    }

    fn anchor(self, tool: Tool) -> ElementRef {
        self.anchors[match tool {
            Tool::Video => 0,
            Tool::Rate => 1,
            Tool::Subtitles => 2,
            Tool::Sound => 3,
            Tool::Danmaku => 4,
            Tool::DanmakuSettings => 5,
            _ => unreachable!(),
        }]
    }

    pub(super) fn pin(self) {
        self.leave.cancel();
        self.hover.replace(None);
    }
}

impl Player {
    pub(super) fn use_popover(self) -> bool {
        (self.shell.tv || !self.full.get()) && self.can_anchor()
    }

    fn can_anchor(self) -> bool {
        self.shell.family == UiFamily::LargeScreen
            && self.width.get() >= COMPACT_WIDTH
            && (!self.shell.tv || self.full.get())
    }

    pub(super) fn popover_tool(self, menu: Menu) -> Option<Tool> {
        let tool = match menu {
            Menu::Video | Menu::Audio => Tool::Video,
            Menu::Speed => Tool::Rate,
            Menu::Caption(_) => Tool::Subtitles,
            Menu::Sound => Tool::Sound,
            Menu::Comments(_) if self.toolbar().visible(Tool::DanmakuSettings) => {
                Tool::DanmakuSettings
            }
            Menu::Comments(_) => Tool::Danmaku,
            _ => return None,
        };
        let anchor = if matches!(menu, Menu::Speed | Menu::Sound) {
            self.can_anchor()
        } else {
            self.use_popover()
        };
        if !anchor || !self.toolbar().visible(tool) {
            return None;
        }
        Some(tool)
    }

    pub(super) fn menu_trigger(self, target: View, tool: Tool, menu: Menu) -> View {
        if self.shell.family != UiFamily::LargeScreen {
            return target;
        }
        target
            .element_ref(&self.triggers.anchor(tool))
            .on_mouse_enter(move |_: &MouseEvent| {
                if self.shell.tv
                    || self.popover_tool(menu) != Some(tool)
                    || self.shell.in_pip.get_untracked()
                {
                    return;
                }
                self.triggers.leave.cancel();
                if let Some(active) = self.menu.get_untracked() {
                    if self.popover_tool(active) == Some(tool)
                        || self.triggers.hover.get().is_none()
                    {
                        return;
                    }
                } else if self.selecting() {
                    return;
                }
                self.triggers.hover.replace(Some(tool));
                if tool == Tool::Subtitles {
                    self.subtitle_menu();
                } else {
                    self.show_menu(menu);
                }
                if self.menu.get_untracked().is_none() {
                    self.triggers.pin();
                }
            })
            .on_mouse_leave(move |_: &MouseEvent| self.hover_menu(tool, false))
    }

    fn hover_menu(self, tool: Tool, inside: bool) {
        if self.triggers.hover.get() != Some(tool) {
            return;
        }
        self.triggers.leave.cancel();
        if !inside {
            self.triggers.leave.start(async move {
                timer(Duration::from_millis(260)).await;
                if self.triggers.hover.get() == Some(tool)
                    && self.menu.get_untracked().and_then(|m| self.popover_tool(m)) == Some(tool)
                {
                    self.triggers.hover.replace(None);
                    self.menu.set(None);
                    self.reveal();
                }
            });
        }
    }

    pub(super) fn option_popover(
        self,
        menu: Menu,
        title: &'static str,
        tool: Tool,
        body: impl IntoElement + 'static,
    ) -> View {
        let sound = menu == Menu::Sound;
        let tv = self.shell.tv;
        let width = match menu {
            Menu::Speed if tv => 194.,
            Menu::Speed => 312.,
            Menu::Video | Menu::Audio if !tv => 220.,
            Menu::Sound => {
                if tv {
                    300.
                } else {
                    248.
                }
            }
            _ => {
                if tv {
                    352.
                } else {
                    304.
                }
            }
        };
        let speed = menu == Menu::Speed && !tv;
        let rows = if speed {
            2
        } else if sound {
            2 + usize::from(self.can_reset_light())
        } else {
            self.menu_labels.with(|rows| rows.len())
        };
        let back = self.more_parent.get().is_some()
            || matches!(menu, Menu::Comments(Some(_)) | Menu::Audio)
            || matches!(menu,Menu::Caption(c) if c!=captions::Panel::Tracks);
        let body = if speed {
            self.speed_controls().into_element()
        } else if sound {
            self.volume_controls().into_element()
        } else {
            body.into_element()
        };
        Popover {
            id: "player-options",
            anchor: self.triggers.anchor(tool),
            title: title.into(),
            back,
            width,
            rows: rows + 1,
        }
        .view_with_row_height(
            self.shell.ui_ctx,
            (!tv && !speed && !sound).then_some(40.),
            body,
            move |inside| self.hover_menu(tool, inside),
            move || self.menu_back(menu),
        )
    }

    pub(super) fn rate_index(self) -> usize {
        let rate = (self.speed.get() * 100.).round() as u16;
        self.rates.with(|rates| {
            rates
                .iter()
                .enumerate()
                .min_by_key(|(_, r)| r.abs_diff(rate))
                .map_or(0, |(i, _)| i)
        })
    }

    fn speed_controls(self) -> View {
        use crate::kit::{ScrollableTabs, TabItem, sheet::step_slider};
        let ctx = self.shell.ui_ctx;
        let current = move || self.rate_index();
        let choose = move |index| {
            self.shell.note_touch_input();
            if current() != index {
                self.choose(Menu::Speed, index);
            } else {
                self.item.set(index);
            }
        };
        view()
            .flex_1()
            .min_h_0()
            .child(
                step_slider(
                    ctx,
                    "播放倍速",
                    (self.rates.with(|rates| rates.len()) - 1) as u16,
                    move || current() as u16,
                    move || format!("{}×", self.speed.get()),
                    || false,
                    move |index| choose(usize::from(index)),
                )
                .test_id("player-speed-slider"),
            )
            .child(ScrollableTabs::new().view(
                ctx,
                move || {
                    self.menu_labels.with(|labels| {
                        labels
                            .iter()
                            .enumerate()
                            .map(|(i, label)| {
                                TabItem::new(label.clone())
                                    .with_test_id(format!("player-choice-{i}"))
                            })
                            .collect()
                    })
                },
                current,
                move || self.shell.keys.get().then(|| self.item.get()),
                choose,
            ))
    }

    fn can_reset_light(self) -> bool {
        self.levels.light.get_untracked().is_some() && !self.audio_only() && !self.shell.tv
    }

    pub(super) fn volume_row(self) -> usize {
        1 + usize::from(self.can_reset_light())
    }

    fn volume_controls(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .px(px(4.))
            .child(
                switch_row(
                    ctx,
                    None,
                    "静音",
                    None,
                    move || self.item.get() == 0,
                    move || self.silent(),
                    || true,
                    move || {
                        self.shell.note_touch_input();
                        self.toggle_mute();
                    },
                )
                .test_id("player-choice-0"),
            )
            .child(self.can_reset_light().then(|| {
                sheet_row(
                    ctx,
                    None,
                    "亮度恢复跟随系统",
                    None,
                    move || self.item.get() == 1,
                    || false,
                    false,
                    true,
                    move || self.choose(Menu::Sound, 1),
                )
            }))
            .child(
                percent_slider(
                    ctx,
                    "播放器音量",
                    move || self.levels.volume.get().level,
                    move || self.item.get() == self.volume_row(),
                    move |v| {
                        self.shell.note_touch_input();
                        self.set_level(v);
                    },
                )
                .test_id("player-volume"),
            )
    }

    pub(super) fn volume_key(self, key: &str) {
        let at = self.item.get_untracked();
        match key {
            "up" | "shiftTab" => self.item.set(at.saturating_sub(1)),
            "pageUp" => self.item.set(0),
            "down" | "tab" | "pageDown" => self.item.set((at + 1).min(self.volume_row())),
            "left" | "right" if at == self.volume_row() => {
                let level = self.levels.volume.get_untracked().level;
                self.set_level(if key == "left" {
                    level.saturating_sub(5)
                } else {
                    (level + 5).min(100)
                });
            }
            "ok" if at == 0 => self.toggle_mute(),
            "ok" if at == 1 && self.can_reset_light() => self.choose(Menu::Sound, 1),
            "back" | "menu" | "ok" | "left" => self.menu_back(Menu::Sound),
            _ => {}
        }
    }
}
