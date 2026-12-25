use super::*;
use crate::kit::controls::{check_button, checks_fit, control_row};

impl Setting {
    fn short_label(self) -> &'static str {
        match self {
            Self::VideoComments => "视频",
            Self::SeriesComments => "番剧与影视",
            Self::Comment(Control::Scroll) => "滚动",
            Self::Comment(Control::Top) => "顶部",
            Self::Comment(Control::Bottom) => "底部",
            Self::Comment(Control::Colored) => "彩色",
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
            ] => ("屏蔽弹幕类型", items),
            _ => return None,
        };
        let width = (self.rail.content_width(ctx) - 2. * tokens::space::XXL).min(SETTINGS_WIDTH);
        let names = fields.iter().copied().map(Setting::short_label);
        (fields.len() >= 2 && (width < 560. || checks_fit(ctx, names, width * 0.62)))
            .then_some((title, fields))
    }

    pub(super) fn switch_buttons(
        self,
        title: &'static str,
        items: &[Setting],
        input: InputMode,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let (unavailable, help) = self.setting_help(items[0], input);
        let buttons = items.iter().copied().map(|item| {
            let focus = move || self.focused(FocusArea::Item(item));
            let checked = move || self.checked(item);
            let target = self.setting_target(item);
            check_button(
                ctx,
                item.short_label(),
                focus,
                checked,
                move || !unavailable && !self.busy.get(),
                move || {
                    self.shell.note_touch_input();
                    self.focus_item(item);
                    self.activate(item);
                },
            )
            .when(self.stacked() && items.len() >= 4, |v| v.w(relative(0.48)))
            .label(item.title())
            .test_id(item.id())
            .element_ref(&target)
            .border_color(move || {
                if focus() || self.highlight.get() == Some(item) {
                    tokens::FOCUS_RING.rgba()
                } else {
                    tokens::transparent()
                }
            })
        });
        let row = view()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .when(self.stacked(), |v| v.w_full().flex_wrap())
            .children(buttons);
        control_row(ctx, None, title, help, row, || false, self.stacked())
            .px(px(16.))
            .py(px(5.))
    }

    pub(super) fn switch_row(self, item: Setting) -> Option<(&'static [Setting], usize)> {
        if self.shell.tv {
            return None;
        }
        let &(title, fields) = self
            .category
            .get_untracked()
            .groups(self.shell.policy_untracked().experience)
            .iter()
            .find(|(_, fields)| fields.contains(&item))?;
        let (_, items) = self.switches(title, fields)?;
        Some((items, items.iter().position(|&s| s == item)?))
    }
}
