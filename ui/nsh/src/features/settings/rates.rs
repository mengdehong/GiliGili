use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, speed_chip_grid},
    sheet::{SheetConfig, adaptive_sheet_with_height, bottom_sheet_chrome},
};
use media_core::playback::{NORMAL_RATE, parse_rate};
use nsh_client::preferences::{RATE_PRESETS, default_rates, rate_number};

impl Editor {
    fn rate_options(self) -> Vec<u16> {
        let mut options = RATE_PRESETS.to_vec();
        self.rates
            .with(|rates| options.extend(rates.iter().filter(|v| !RATE_PRESETS.contains(v))));
        options.sort_unstable();
        options
    }

    fn toggle_rate(self, rate: u16) {
        self.text.error.set(String::new());
        if rate == NORMAL_RATE {
            self.text.error.set("始终保留原速".into());
            return;
        }
        self.rates.update(|rates| match rates.binary_search(&rate) {
            Ok(i) => {
                rates.remove(i);
            }
            Err(i) => rates.insert(i, rate),
        });
    }

    fn add_rate(self, value: &str) {
        if self.busy.get_untracked() {
            return;
        }
        let rate = match parse_rate(value) {
            Ok(rate) => rate,
            Err(error) => return self.text.error.set(error.into()),
        };
        if self.rates.with_untracked(|v| v.contains(&rate)) {
            return self.text.error.set(format!("已包含 {}", rate_number(rate)));
        }
        self.toggle_rate(rate);
        self.text.draft.set(String::new());
        self.text.input.blur();
        dismiss_keyboard();
        if let Ok(index) = self.rate_options().binary_search(&rate) {
            self.choice.set(index);
        }
    }

    fn reset_rates(self) {
        self.rates.set(default_rates(self.shell.tv).to_vec());
        self.text.reset();
        self.choice.set(0);
    }

    fn save_rates(self) {
        if self.busy.get_untracked() {
            return;
        }
        let value = self.text.draft.get_untracked();
        if !value.trim().is_empty() {
            self.add_rate(&value);
            if !self.text.error.get_untracked().is_empty() {
                return;
            }
        }
        let rates = self.rates.get_untracked();
        if rates.len() < 2 {
            return self.text.error.set("请至少保留一个原速以外的倍速".into());
        }
        let mut prefs = self.shell.preferences.get_untracked();
        if !rates.contains(&prefs.rate_percent) {
            prefs.rate_percent = NORMAL_RATE;
        }
        prefs.rates = (rates != default_rates(self.shell.tv)).then_some(rates);
        self.persist_then(prefs.normalized(), move || self.close_text());
    }

    pub(super) fn rates_key(self, key: &str) {
        let options = self.rate_options();
        let n = options.len();
        let i = self.choice.get_untracked().min(n + 3);
        match key {
            "back" => self.close_text(),
            "left" => self.choice.set(i.saturating_sub(1)),
            "right" => self.choice.set((i + 1).min(n + 3)),
            "up" => self.choice.set(if i >= n + 2 {
                i - 2
            } else if i >= n {
                n - 1
            } else {
                i.saturating_sub(4)
            }),
            "down" => self.choice.set(if i >= n {
                (i + 2).min(n + 3)
            } else {
                (i + 4).min(n)
            }),
            "ok" if i < n => self.toggle_rate(options[i]),
            "ok" if i == n => self.text.input.focus(),
            "ok" if i == n + 1 => self.add_rate(&self.text.draft.get_untracked()),
            "ok" if i == n + 2 => self.reset_rates(),
            "ok" => self.save_rates(),
            _ => {}
        }
    }

    pub(super) fn rates_dialog(self) -> View {
        let ctx = self.shell.ui_ctx;
        let options = computed(move || self.rate_options());
        let count = move || options.with(Vec::len);
        let focused = move |i| self.shell.keys.get() && self.choice.get() == i;
        let enabled = move || !self.busy.get();
        let grid = dynamic(move || {
            let values = stored(options.get());
            let labels = values.with(|v| v.iter().copied().map(rate_number).collect());
            let rate = move |i: usize| values.with(|v| v[i]);
            speed_chip_grid(
                ctx,
                "rate-option",
                labels,
                move |i| self.rates.with(|v| v.contains(&rate(i))),
                focused,
                enabled,
                move |i| {
                    self.shell.note_touch_input();
                    self.toggle_rate(rate(i))
                },
            )
        });
        let input = nsh_core::element::input()
            .element_ref(&self.text.input)
            .test_id("settings-rates-input")
            .placeholder("自定义倍速，如 1.35")
            .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
            .keyboard_type(nsh_core::KeyboardType::Decimal)
            .max_length(8)
            .value(move || self.text.draft.get())
            .on_change(move |value: &str| {
                self.text.draft.set(value.to_owned());
                self.text.error.set(String::new());
            })
            .on_submit(move |value: &str| self.add_rate(value))
            .flex_1()
            .min_w_0()
            .h(px(40.))
            .px(px(tokens::space::MD))
            .rounded(px(tokens::radius::SM))
            .border_1()
            .border_color(move || {
                if focused(count()) {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::BORDER.rgba()
                }
            })
            .bg(tokens::CHROME)
            .text_color(tokens::INK)
            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body));
        let body = view()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(tokens::space::MD))
            .gap(px(tokens::space::SM))
            .child(
                text(move || {
                    let error = self.text.error.get();
                    if !error.is_empty() {
                        error
                    } else if self.rates.with(Vec::len) < 2 {
                        "请至少保留一个原速以外的倍速".into()
                    } else if self.shell.tv {
                        format!("已选 {} 档 · 按确认键切换", self.rates.with(Vec::len))
                    } else {
                        format!(
                            "已选 {} 档 · 点按切换，原速始终保留",
                            self.rates.with(Vec::len)
                        )
                    }
                })
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(move || {
                    if self.text.error.with(String::is_empty) {
                        tokens::MUTED.rgba()
                    } else {
                        tokens::status::DANGER.rgba()
                    }
                }),
            )
            .child(scroll().flex_1().min_h_0().child(grid))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(input)
                    .child(
                        button(
                            ctx,
                            None,
                            "添加",
                            ButtonVariant::Outlined,
                            move || focused(count() + 1),
                            || false,
                            enabled,
                            move || self.add_rate(&self.text.draft.get_untracked()),
                        )
                        .test_id("rates-add"),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        button(
                            ctx,
                            None,
                            "恢复默认",
                            ButtonVariant::Ghost,
                            move || focused(count() + 2),
                            || false,
                            enabled,
                            move || self.reset_rates(),
                        )
                        .test_id("rates-reset"),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "保存",
                            ButtonVariant::Primary,
                            move || focused(count() + 3),
                            || false,
                            enabled,
                            move || self.save_rates(),
                        )
                        .test_id("rates-save"),
                    ),
            );
        adaptive_sheet_with_height(
            ctx,
            SheetConfig::new("settings-rates-sheet", Setting::Rates.title()),
            move || {
                Some(
                    bottom_sheet_chrome(false)
                        + 158.
                        + count().div_ceil(4) as f32 * (34. + tokens::space::SM),
                )
            },
            move || self.close_text(),
            body,
        )
    }
}
