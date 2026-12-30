use super::*;
use ui_model::settings::{nearest_numeric, numeric_value};

impl Setting {
    fn raw_number(self, label: &str) -> Option<f64> {
        numeric_value(label).or_else(|| {
            matches!(
                self,
                Self::CaptionOutline
                    | Self::MentionLimit
                    | Self::AudioDelay
                    | Self::Comment(Control::Weight)
            )
            .then_some(0.)
        })
    }

    fn number_choice(self, labels: &[String], target: f64) -> Option<usize> {
        nearest_numeric(
            target,
            labels
                .iter()
                .enumerate()
                .filter_map(|(i, label)| Some((u16::try_from(i).ok()?, self.raw_number(label)?))),
        )
        .map(usize::from)
    }

    fn comment_range(self) -> Option<Control> {
        match self {
            Self::Comment(control) if control != Control::Weight && self.slider() => Some(control),
            _ => None,
        }
    }
}

impl Editor {
    fn change_number(self, item: Setting, value: usize) {
        if self.busy.get_untracked() {
            return;
        }
        self.shell.note_touch_input();
        self.focus_item(item);
        if let Some(control) = item.comment_range() {
            let Ok(value) = u16::try_from(value) else {
                return;
            };
            let mut next = self.shell.preferences.get_untracked();
            if control.slider_value(&next.danmaku) != value {
                control.set_slider(&mut next.danmaku, value);
                self.persist(next);
            }
        } else if self
            .shell
            .preferences
            .with_untracked(|p| item.field(p).selected())
            != value
        {
            self.choose_option(item, value);
        }
    }

    fn number_input(self, item: Setting, value: impl Fn() -> String + Copy + 'static) -> View {
        settings::numeric_readout(
            item.id(),
            item.title(),
            value,
            move || {
                item.raw_number(&value())
                    .map(|n| n.to_string())
                    .unwrap_or_default()
            },
            move || !self.busy.get(),
            move |text| {
                let Some(target) = numeric_value(text) else {
                    return;
                };
                if let Some(control) = item.comment_range() {
                    self.change_number(item, usize::from(control.slider_from_display(target)));
                    return;
                }
                let field = self.shell.preferences.with_untracked(|p| item.field(p));
                if let Field::Menu { labels, .. } = field
                    && let Some(i) = item.number_choice(&labels, target)
                {
                    self.change_number(item, i);
                }
            },
        )
    }

    fn number_reset(self, item: Setting) -> impl IntoElement {
        let initial = self.defaults.with(|p| item.field(p).selected());
        when(
            move || {
                self.shell
                    .preferences
                    .with(|p| item.field(p).selected() != initial)
            },
            move || {
                settings::numeric_reset(
                    item.id(),
                    item.title(),
                    move || !self.busy.get(),
                    move || self.change_number(item, initial),
                )
            },
        )
    }

    pub(super) fn group_reset(self, items: &[Setting]) -> Option<View> {
        if self.shell.tv {
            return None;
        }
        let group = NumericGroup::for_items(items)?;
        let (id, label) = group.info();
        let changed = move || {
            self.shell
                .preferences
                .with(|p| self.defaults.with(|d| group.changed(p, d)))
        };
        Some(view().child(when(changed, move || {
            view()
                .test_id(id)
                .role(AccessibilityRole::Button)
                .label(label)
                .rounded(px(tokens::radius::XS))
                .hit_slop(EdgeInsets::all(px(8.)))
                .hover(|v| v.bg(tokens::HOVER))
                .active(|v| v.bg(tokens::PRESSED))
                .focus_visible(|v| v.border_1().border_color(tokens::FOCUS_RING))
                .disabled(move || self.busy.get())
                .on_press(move || {
                    if self.busy.get_untracked() {
                        return;
                    }
                    let mut next = self.shell.preferences.get_untracked();
                    self.defaults.with(|d| group.restore(&mut next, d));
                    self.shell.note_touch_input();
                    self.persist(next);
                })
                .child(
                    text("恢复默认")
                        .text_color(tokens::MUTED)
                        .text_size(px(12.))
                        .number_of_lines(1),
                )
        })))
    }

    pub(super) fn range(
        self,
        setting: Setting,
        field: Field,
        stacked: bool,
        compact: bool,
    ) -> View {
        let Field::Menu { mut labels, .. } = field else {
            return view();
        };
        let stops = setting.comment_range().map(|control| {
            let (min, max) = control.slider_range();
            let mut values = (min..=max)
                .step_by(usize::from(control.slider_step()))
                .collect::<Vec<_>>();
            if control == Control::Duration {
                values.reverse();
            }
            labels = values.iter().map(|&v| control.slider_label(v)).collect();
            (control, stored(values))
        });
        let draft = signal(None::<usize>);
        if let Setting::Visual(item) = setting {
            effect(move || {
                if let Some(index) = draft.get() {
                    let mut value = self
                        .shell
                        .preferences
                        .with_untracked(|p| p.appearance.backdrop);
                    item.adjust(&mut value, index as u8);
                    crate::theme::local::preview_backdrop(value);
                }
            });
        }
        let selected = move || {
            self.shell.preferences.with(|p| {
                if let Some((control, values)) = stops {
                    let current = control.slider_value(&p.danmaku);
                    values.with(|steps| {
                        steps
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, v)| v.abs_diff(current))
                            .map_or(0, |(i, _)| i)
                    })
                } else {
                    setting.field(p).selected()
                }
            })
        };
        let style = setting.slider_style(compact);
        settings::slider(
            setting.title(),
            labels,
            stacked,
            style,
            selected,
            draft,
            move || self.shell.preferences.with(|p| setting.value(p)),
            move || !self.busy.get(),
            move |i| {
                let value = stops.map_or(i, |(_, values)| values.with(|v| usize::from(v[i])));
                self.change_number(setting, value);
            },
            move |readout| {
                let color = move || {
                    if draft.get().is_some() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    }
                    .rgba()
                };
                let input = self
                    .number_input(setting, move || readout.get())
                    .test_id("settings-slider-readout")
                    .text_color(color);
                if style == settings::SliderStyle::Levels {
                    return input.w(px(44.));
                }
                let width = settings::slider_readout_min_width(compact);
                let input = input.w(move || px(width * font_scale().max(1.)));
                if setting == Setting::FontSize {
                    view()
                        .flex_row()
                        .items_center()
                        .child(self.number_reset(setting))
                        .child(input)
                } else {
                    input
                }
            },
        )
    }

    pub(super) fn stepper(self, item: Setting) -> View {
        let index = computed(move || {
            self.shell.preferences.with(|p| {
                let field = item.field(p);
                (field.selected(), field.count())
            })
        });
        let target = move |delta: isize| {
            let (current, count) = index.get();
            settings::destination(current, delta, count)
        };
        let readout = self
            .number_input(item, move || self.shell.preferences.with(|p| item.value(p)))
            .w(move || px(84. * font_scale().max(1.)));
        settings::stepper(
            self.shell.ui_ctx,
            item.id(),
            item.title(),
            readout,
            move |delta| !self.busy.get() && target(delta).is_some(),
            move |delta| {
                if let Some(i) = target(delta) {
                    self.change_number(item, i);
                }
            },
        )
        .when(item == Setting::AudioDelay, |row| {
            row.child(self.number_reset(item))
        })
    }
}

#[derive(Clone, Copy)]
enum NumericGroup {
    Wallpaper,
    Captions,
    Danmaku,
    Motion,
}

impl NumericGroup {
    fn for_items(items: &[Setting]) -> Option<Self> {
        if items.contains(&Setting::Visual(Visual::Blur)) {
            Some(Self::Wallpaper)
        } else if items.contains(&Setting::CaptionScale) {
            Some(Self::Captions)
        } else if items.contains(&Setting::Comment(Control::Opacity)) {
            Some(Self::Danmaku)
        } else if items.contains(&Setting::Comment(Control::Duration)) {
            Some(Self::Motion)
        } else {
            None
        }
    }

    fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::Wallpaper => ("settings-wallpaper-reset", "恢复默认壁纸效果"),
            Self::Captions => ("settings-caption-reset", "恢复默认字幕样式"),
            Self::Danmaku => ("settings-danmaku-reset", "恢复默认弹幕样式和不透明度"),
            Self::Motion => ("settings-motion-reset", "恢复默认弹幕速度与时长"),
        }
    }

    fn controls(self) -> &'static [Control] {
        match self {
            Self::Danmaku => &[
                Control::Opacity,
                Control::WindowSize,
                Control::FullscreenSize,
                Control::FontWeight,
                Control::Outline,
                Control::LineHeight,
            ],
            Self::Motion => &[Control::Duration, Control::FixedDuration],
            _ => &[],
        }
    }

    fn changed(self, current: &Preferences, defaults: &Preferences) -> bool {
        match self {
            Self::Wallpaper => current.appearance.backdrop != defaults.appearance.backdrop,
            Self::Captions => {
                current.caption_style != defaults.caption_style
                    || current.caption_scales() != defaults.caption_scales()
            }
            Self::Danmaku | Self::Motion => self
                .controls()
                .iter()
                .any(|c| c.slider_value(&current.danmaku) != c.slider_value(&defaults.danmaku)),
        }
    }

    fn restore(self, current: &mut Preferences, defaults: &Preferences) {
        match self {
            Self::Wallpaper => current.appearance.backdrop = defaults.appearance.backdrop,
            Self::Captions => {
                current.caption_style = defaults.caption_style;
                current.caption_scale = defaults.caption_scale;
                current.fullscreen_caption_scale = defaults.fullscreen_caption_scale;
            }
            Self::Danmaku | Self::Motion => {
                for c in self.controls() {
                    c.set_slider(&mut current.danmaku, c.slider_value(&defaults.danmaku));
                }
            }
        }
    }
}
