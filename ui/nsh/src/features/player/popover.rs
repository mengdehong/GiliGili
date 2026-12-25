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
    pub(super) feedback: Signal<&'static str>,
    pub(super) saving: Signal<bool>,
    pub(super) save: Task,
    leave: Task,
}

impl Triggers {
    pub(super) fn new() -> Self {
        Self {
            anchors: std::array::from_fn(|_| element_ref()),
            more: element_ref(),
            hover: stored(None),
            parent: stored(0),
            feedback: signal(""),
            saving: signal(false),
            save: Task::new(),
            leave: Task::new(),
        }
    }

    fn anchor(self, tool: Tool) -> ElementRef {
        self.anchors[match tool {
            Tool::More => return self.more,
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
        (self.shell.tv || !self.is_fullscreen()) && self.can_anchor()
    }

    fn can_anchor(self) -> bool {
        self.shell.family == UiFamily::LargeScreen
            && self.width.get() >= COMPACT_WIDTH
            && (!self.shell.tv || self.is_fullscreen())
    }

    pub(super) fn popover_tool(self, menu: Menu) -> Option<Tool> {
        if !self.shell.tv && self.use_popover() && self.menu_parent_untracked().is_some() {
            return Some(Tool::More);
        }
        let tool = self.menu_tool(menu)?;
        let anchor = if self.shell.tv && matches!(menu, Menu::Speed | Menu::Sound) {
            self.can_anchor()
        } else {
            self.use_popover()
        };
        (anchor && self.toolbar().visible(tool)).then_some(tool)
    }

    pub(super) fn menu_tool(self, menu: Menu) -> Option<Tool> {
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
                if let Some(active) = self.active_menu_untracked() {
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
                if self.active_menu_untracked().is_none() {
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
                    && self
                        .active_menu_untracked()
                        .and_then(|m| self.popover_tool(m))
                        == Some(tool)
                {
                    self.triggers.hover.replace(None);
                    self.set_surface(PlayerSurface::None);
                    self.reveal();
                }
            });
        }
    }

    pub(super) fn option_rows(self, menu: Menu) -> usize {
        match menu {
            Menu::Sound if self.shell.tv => 2,
            Menu::Sound => 1 + usize::from(self.light_available()),
            Menu::Comments(None) if !self.shell.tv => {
                9 + usize::from(!self.danmaku.get_untracked().enabled())
            }
            _ => self.menu_labels.with(|v| v.len()),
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
            Menu::Sound if tv => 300.,
            _ if tv => 352.,
            Menu::Comments(_) => 332.,
            _ if tool == Tool::More => 276.,
            Menu::Speed => 128.,
            Menu::Sound => 256.,
            Menu::Video | Menu::Audio => 252.,
            _ => 264.,
        };
        let rows = self.option_rows(menu);
        let back = self.parent_title(menu).is_some();
        let title = if tv {
            title
        } else {
            self.parent_title(menu).unwrap_or(title)
        };
        let body = if tv && sound {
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
            (!tv).then_some(if matches!(menu, Menu::Sound | Menu::Comments(None)) {
                36.5
            } else {
                36.
            }),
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
