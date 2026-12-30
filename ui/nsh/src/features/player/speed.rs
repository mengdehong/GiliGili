use super::*;
use crate::layouts::detail::Layout;
use media_core::playback::HoldRate;
use nsh_client::preferences::{HOLD_RATES, format_rate, rate_number};
use ui_model::settings::{nearest_numeric, numeric_value};
use ui_nsh_widgets::settings::{THUMB_SIZE, numeric_readout};

const PANEL_HEIGHT: f32 = 128.;
const MAX_WIDTH: f32 = 520.;

fn nearest(rates: &[u16], target: f64) -> Option<u16> {
    nearest_numeric(target, rates.iter().map(|&r| (r, f64::from(r) / 100.)))
}

impl Player {
    fn speed_room(self, top: f32) -> f32 {
        let ctx = self.shell.policy();
        let bottom = ctx.overscan_padding().bottom.max(keyboard_height().0);
        (ctx.viewport.height.0 - top - bottom).max(1.)
    }

    pub(in crate::features) fn reserve_speed_panel(self, frame: &mut Layout) {
        if self.shell.tv || self.shell.in_pip.get() || self.active_menu() != Some(Menu::Speed) {
            return;
        }
        let room = self.speed_room(frame.y);
        frame.player_h = frame.player_h.min((room - PANEL_HEIGHT).max(room * 0.35));
    }

    fn current_rate(self, hold: bool) -> u16 {
        let rate = (self.speed.get() * 100.).round() as u16;
        if hold {
            self.shell.preferences.with(|p| p.held_rate(rate))
        } else {
            rate
        }
    }

    fn speed_steps(self) -> Vec<u16> {
        let Some((current, _)) = self.triggers.hold_source.get_untracked() else {
            return self.rates.get();
        };
        let mut rates = HOLD_RATES.to_vec();
        if let Err(i) = rates.binary_search(&current) {
            rates.insert(i, current);
        }
        rates
    }

    fn save_rate(self, hold: bool, rate: u16) {
        let t = self.triggers;
        if t.saving.get_untracked() {
            return;
        }
        self.levels.flush_volume();
        let expected = self.shell.preferences.get_untracked();
        let mut next = expected.clone();
        if hold {
            next.hold_rate = match t.hold_source.get_untracked() {
                Some((saved, mode)) if rate == saved && !HOLD_RATES.contains(&rate) => mode,
                _ => HoldRate::Fixed(rate),
            };
        } else {
            next.rate_percent = rate;
        }
        if next == expected {
            return;
        }
        let client = self.shell.client.get();
        t.saving.set(true);
        t.save.start(async move {
            let saved = client.update_preferences(expected, next).await;
            self.shell.preferences.set(client.preferences());
            t.saving.set(false);
            if let Err(error) = saved {
                self.message(describe(&error));
            }
        });
    }

    fn select_rate(self, hold: bool, rate: u16) {
        if self.active_menu_untracked() != Some(Menu::Speed) {
            return;
        }
        self.triggers.pin();
        if hold {
            self.save_rate(true, rate);
        } else if untracked(|| self.current_rate(false)) != rate {
            self.apply_rate(rate);
        }
        let index = if hold {
            self.speed_steps().binary_search(&rate)
        } else {
            self.rates.with(|steps| steps.binary_search(&rate))
        };
        if let Ok(index) = index {
            self.item.set(index);
        }
    }

    pub(super) fn switch_speed(self, hold: bool) {
        self.triggers.pin();
        self.triggers.hold_source.set(hold.then(|| {
            let rate = untracked(|| self.current_rate(false));
            self.shell
                .preferences
                .with_untracked(|p| (p.held_rate(rate), p.hold_rate))
        }));
        let index = self
            .speed_steps()
            .binary_search(&self.current_rate(hold))
            .unwrap_or(0);
        self.item.set(index);
    }

    pub(super) fn speed_key(self, key: &str) {
        let hold = self.triggers.hold_source.get_untracked().is_some();
        let rates = self.speed_steps();
        let at = self.item.get_untracked();
        match key {
            "left" | "up" | "shiftTab" => self.item.set(at.saturating_sub(1)),
            "right" | "down" | "tab" => self.item.set((at + 1).min(rates.len().saturating_sub(1))),
            "ok" => {
                if let Some(&rate) = rates.get(at) {
                    self.select_rate(hold, rate);
                }
            }
            "back" | "menu" | "escape" => self.menu_back(Menu::Speed),
            _ => {}
        }
    }

    pub(super) fn speed_panel(self, layout: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let left = move || layout.get().x.max(ctx.get().safe_area.left);
        let width = move || {
            let frame = layout.get();
            let policy = ctx.get();
            let edge = policy.viewport.width.0 - policy.safe_area.right;
            ((frame.x + frame.player_w).min(edge) - left()).max(1.)
        };
        let top = move || layout.get().y + layout.get().player_h;
        let panel = view()
            .test_id("player-options")
            .absolute()
            .top(move || px(top()))
            .left(move || px(left()))
            .w(move || px(width()))
            .h(move || px(self.speed_room(top()).min(PANEL_HEIGHT)))
            .bg(tokens::POPOVER)
            .border_b(tokens::hairline_width)
            .border_color(tokens::hairline)
            .items_center()
            .on_press(|| {})
            .on_mouse_enter(move |_: &MouseEvent| self.hover_menu(Tool::Rate, true))
            .on_mouse_leave(move |_: &MouseEvent| self.hover_menu(Tool::Rate, false))
            .child(
                scroll()
                    .w_full()
                    .max_w(px(MAX_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .child(dynamic(move || {
                        let hold = self.triggers.hold_source.get().is_some();
                        untracked(|| self.speed_controls(hold, width))
                    })),
            );
        ui_nsh_widgets::sheet::modal_backdrop(tokens::transparent(), move || {
            self.shell.note_touch_input();
            self.menu_back(Menu::Speed);
        })
        .child(panel)
    }

    fn speed_controls(self, hold: bool, width: impl Fn() -> f32 + Copy + 'static) -> View {
        let ctx = self.shell.ui_ctx;
        let rates = stored(self.speed_steps());
        let count = rates.with(|r| r.len());
        let preview = signal(None::<u16>);
        let current = move || preview.get().unwrap_or_else(|| self.current_rate(hold));
        let changed = move || current() != self.shell.preferences.with(|p| p.rate_percent);
        let enabled = move || !self.triggers.saving.get();
        let select = move |rate| {
            self.shell.note_touch_input();
            self.select_rate(hold, rate);
        };
        let title = if hold { "长按倍速" } else { "倍速" };
        let header = view()
            .flex_row()
            .items_center()
            .h(px(44.))
            .children((!hold && self.menu_parent_untracked().is_some()).then(|| {
                kit::controls::icon_button(
                    ctx,
                    tokens::icons::BACK,
                    "返回播放工具",
                    || false,
                    || false,
                    move || self.menu_back(Menu::Speed),
                )
                .test_id("player-options-back")
            }))
            .child(
                text(title)
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::INK),
            )
            .child(
                numeric_readout(
                    "player-speed",
                    title,
                    move || format_rate(current()),
                    move || rate_number(current()),
                    enabled,
                    move |text| {
                        if let Some(rate) =
                            numeric_value(text).and_then(|v| rates.with(|r| nearest(r, v)))
                        {
                            select(rate);
                        }
                    },
                )
                .w(px(52.)),
            )
            .child(view().flex_1())
            .children((!hold).then(|| {
                kit::controls::button(
                    ctx,
                    None,
                    move || if changed() { "设为默认" } else { "默认" },
                    kit::controls::ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || enabled() && changed(),
                    move || {
                        self.shell.note_touch_input();
                        self.triggers.pin();
                        self.save_rate(false, current());
                    },
                )
                .test_id("player-speed-default")
                .px(px(4.))
                .h(px(44.))
            }))
            .child(
                kit::controls::icon_button(
                    ctx,
                    if hold {
                        tokens::icons::BACK
                    } else {
                        tokens::icons::SETTINGS
                    },
                    if hold {
                        "返回播放倍速"
                    } else {
                        "设置长按倍速"
                    },
                    || false,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.switch_speed(!hold);
                    },
                )
                .test_id("player-speed-hold"),
            );
        let marks = count.min(9);
        let last = count.saturating_sub(1);
        let mark = move |i: usize| (i * last + (marks - 1) / 2) / (marks - 1).max(1);
        let inset = move || {
            let step = (width().min(MAX_WIDTH) - 2. * tokens::space::MD) / marks as f32;
            px(((step - THUMB_SIZE) * 0.5).max(0.))
        };
        let track = kit::sheet::slider_track(
            title,
            last as u16,
            move || rates.with(|r| r.binary_search(&current()).unwrap_or_default() as u16),
            move |i| {
                let rate = rates.with(|r| r[usize::from(i)]);
                if hold {
                    preview.set(Some(rate));
                } else {
                    select(rate);
                }
            },
            move |i| {
                if hold {
                    preview.set(None);
                    select(rates.with(|r| r[usize::from(i)]));
                }
            },
        );
        view()
            .w_full()
            .px(px(tokens::space::MD))
            .child(header)
            .child(view().h(px(44.)).px(inset).child(track))
            .child(view().flex_row().children((0..marks).map(move |i| {
                let index = mark(i);
                let rate = rates.with(|r| r[index]);
                let selected = move || current() == rate;
                let focused = move || self.shell.keys.get() && self.item.get() == index;
                let color = move || {
                    if selected() || focused() {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::MUTED.rgba()
                    }
                };
                view()
                    .test_id(&format!("player-choice-{index}"))
                    .role(AccessibilityRole::Button)
                    .label(format!("切换到 {}", format_rate(rate)))
                    .accessibility_state(move || AccessibilityState {
                        selected: selected(),
                        ..Default::default()
                    })
                    .flex_1()
                    .min_w_0()
                    .h(px(38.))
                    .items_center()
                    .gap(px(4.))
                    .on_press(move || select(rate))
                    .child(
                        view()
                            .w(move || px(if selected() { 2. } else { 1. }))
                            .h(px(5.))
                            .bg(color),
                    )
                    .children(
                        (marks <= 4 || i == 0 || i + 1 == marks || matches!(rate, 100 | 200)).then(
                            || {
                                text(format_rate(rate))
                                    .text_size(px(12.))
                                    .tabular_nums()
                                    .number_of_lines(1)
                                    .text_color(color)
                            },
                        ),
                    )
            })))
    }
}
