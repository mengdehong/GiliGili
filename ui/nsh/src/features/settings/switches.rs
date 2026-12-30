use super::*;
use crate::kit::controls::{CheckStyle, control_row};

impl Setting {
    pub(super) fn danmaku_visibility(self) -> Option<&'static str> {
        match self {
            Self::Comment(Control::Scroll) => Some("显示滚动弹幕"),
            Self::Comment(Control::Top) => Some("显示顶部弹幕"),
            Self::Comment(Control::Bottom) => Some("显示底部弹幕"),
            Self::Comment(Control::Colored) => Some("显示彩色弹幕"),
            Self::Comment(Control::Advanced) => Some("显示高级弹幕"),
            _ => None,
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            Self::VideoComments => "视频",
            Self::SeriesComments => "番剧与影视",
            Self::Comment(Control::Scroll) => "滚动",
            Self::Comment(Control::Top) => "顶部",
            Self::Comment(Control::Bottom) => "底部",
            Self::Comment(Control::Colored) => "彩色",
            Self::Comment(Control::Advanced) => "高级",
            _ => self.title(),
        }
    }
}

impl Editor {
    pub(super) fn switches<'a>(
        self,
        title: &'static str,
        items: &'a [Setting],
    ) -> Option<(&'static str, &'a [Setting])> {
        use Setting::*;
        let ctx = self.shell.ui_ctx.get();
        if ctx.is_tv() {
            return None;
        }
        let (title, fields) = match items {
            [Search(None), hints @ ..] if hints.iter().all(|i| matches!(i, Search(Some(_)))) => {
                ("搜索页显示", hints)
            }
            [VideoComments, SeriesComments] | [Location, Vip, Level, AuthorLiked] => (title, items),
            [Attachment(_), ..] if items.iter().all(|i| matches!(i, Attachment(_))) => {
                (title, items)
            }
            [
                Comment(Control::Scroll),
                Comment(Control::Top),
                Comment(Control::Bottom),
                Comment(Control::Colored),
                Comment(Control::Advanced),
            ] => ("按类型显示", items),
            _ => return None,
        };
        if matches!(fields.first(), Some(Attachment(_))) {
            let width = self.row_usable_width();
            let names = fields.iter().copied().map(Setting::short_label);
            if width >= 560. && !CheckStyle::Chip.fits(ctx, names, width * 0.62) {
                return None;
            }
        }
        (fields.len() >= 2).then_some((title, fields))
    }

    pub(super) fn switch_buttons(
        self,
        title: &'static str,
        items: &[Setting],
        input: InputMode,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let (unavailable, help) = self.setting_help(items[0], input);
        let width = self.row_usable_width();
        let style = if matches!(items[0], Setting::Attachment(_)) {
            CheckStyle::Chip
        } else {
            CheckStyle::Segment
        };
        let stacked = width < 560.
            || !style.fits(
                ctx.get(),
                items.iter().copied().map(Setting::short_label),
                width * 0.62,
            );
        let selected = move |item: Setting| {
            let checked = self.checked(item);
            if item.danmaku_visibility().is_some() {
                !checked
            } else {
                checked
            }
        };
        let button = |item: Setting| {
            let focus = move || self.focused(FocusArea::Item(item));
            let target = self.setting_target(item);
            style
                .render(
                    ctx,
                    item.short_label(),
                    focus,
                    move || selected(item),
                    move || !unavailable && !self.busy.get(),
                    move || {
                        self.shell.note_touch_input();
                        self.focus_item(item);
                        self.activate(item);
                    },
                )
                .label(item.danmaku_visibility().unwrap_or_else(|| item.title()))
                .test_id(item.id())
                .element_ref(&target)
                .border_color(move || {
                    if focus() || self.highlight.get() == Some(item) {
                        tokens::FOCUS_RING.rgba()
                    } else {
                        tokens::transparent()
                    }
                })
        };
        let row = if style == CheckStyle::Chip {
            view()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::XS))
                .when(stacked, |v| v.w_full().flex_wrap())
                .children(items.iter().copied().map(|item| {
                    button(item).when(stacked && items.len() >= 4, |v| v.w(relative(0.48)))
                }))
        } else {
            let slot = (width - 2. - settings::SEGMENT_INSET * (items.len() as f32 + 1.))
                / items.len() as f32;
            let wrap = stacked
                && items.len() >= 4
                && items
                    .iter()
                    .any(|item| style.item_width(ctx.get(), item.short_label()) > slot);
            joined_switches(items, stacked, wrap, button)
        };
        control_row(ctx, None, title, help, row, || false, stacked)
            .px(move || px(settings::row_padding(ctx.get())))
            .min_h(px(48.))
            .py(px(5.))
    }

    pub(super) fn grouped_row(self, item: Setting) -> Option<(&'static [Setting], usize)> {
        if self.shell.tv {
            return None;
        }
        let &(title, fields) = self
            .category
            .get_untracked()
            .groups(self.shell.policy_untracked().experience)
            .iter()
            .find(|(_, fields)| fields.contains(&item))?;
        let items =
            if matches!(fields, [Setting::FoldLines, Setting::FoldDepth]) && self.paired_folds() {
                fields
            } else {
                self.switches(title, fields)?.1
            };
        Some((items, items.iter().position(|&s| s == item)?))
    }
}

fn joined_switches(
    items: &[Setting],
    stacked: bool,
    wrap: bool,
    button: impl Fn(Setting) -> View,
) -> View {
    let columns = if wrap {
        items.len().div_ceil(2)
    } else {
        items.len()
    };
    let height = if wrap {
        tokens::MIN_TOUCH_TARGET
    } else {
        settings::SEGMENT_HEIGHT
    };
    let vertical = px(((tokens::MIN_TOUCH_TARGET - height) * 0.5).max(0.));
    let outer_vertical =
        px(((tokens::MIN_TOUCH_TARGET - (height + 2. * settings::SEGMENT_INSET)) * 0.5).max(0.));
    settings::segment_trough(items, columns, stacked, |_, &item| {
        button(item)
            .relative()
            .when(stacked, |v| v.flex_1().min_w_0())
            .h(px(height))
            .hit_slop(move || EdgeInsets {
                top: vertical,
                bottom: vertical,
                ..Default::default()
            })
    })
    .when(stacked, |v| v.w_full())
    .when(!wrap, |v| {
        v.hit_slop(EdgeInsets {
            top: outer_vertical,
            bottom: outer_vertical,
            ..Default::default()
        })
    })
}
