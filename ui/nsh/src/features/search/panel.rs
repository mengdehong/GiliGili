use super::*;
use crate::kit::focus::{focus_chrome, reveal_focused};

pub(super) const RECENT: usize = 5;

impl Search {
    pub(super) fn search_page(self, panel: View) -> View {
        let ctx = self.shell.ui_ctx;
        let container = if self.embedded {
            view().flex_1().min_w_0().min_h_0().bg(tokens::BG)
        } else {
            crate::kit::transition::page(ctx)
                .absolute()
                .inset_0()
                .bg(tokens::BG)
        };
        let embedded = self.embedded;
        crate::kit::back::page(container)
            .child(
                view()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .pt(move || px(ctx.get().overscan_padding().top))
                    .pb(move || {
                        let kb = keyboard_height().0;
                        if embedded && kb <= 0. && ctx.get().uses_bottom_nav() {
                            px(0.)
                        } else {
                            px(ctx.get().overscan_padding().bottom.max(kb))
                        }
                    })
                    .pl(move || {
                        if embedded && !ctx.get().uses_bottom_nav() {
                            px(0.)
                        } else {
                            px(ctx.get().overscan_padding().left)
                        }
                    })
                    .pr(move || px(ctx.get().overscan_padding().right))
                    .child(
                        panel
                            .test_id("search-panel")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .max_w(px(840.))
                            .pt(px(6.))
                            .px(px(8.))
                            .gap(px(6.))
                            .overflow_hidden(),
                    ),
            )
            .child(when(self.recording_open, move || {
                settings::recording(self.shell, move || {
                    self.recording_open.set(false);
                    if self.shell.preferences.with_untracked(|p| p.remember()) {
                        self.read_history();
                    } else {
                        self.read.cancel();
                        self.history.set(vec![]);
                    }
                })
            }))
    }

    pub(super) fn overlay(self, panel: View) -> View {
        let ctx = self.shell.ui_ctx;
        let tablet = ctx.get_untracked().is_tablet();
        let gap = if tablet { 10. } else { 0. };
        let bottom = move || ctx.get().overscan_padding().bottom.max(keyboard_height().0);
        let height = move || {
            let p = ctx.get();
            let room = (p.viewport.height.0 - p.overscan_padding().top - bottom() - gap).max(0.);
            px(room.min(156.))
        };
        ui_nsh_widgets::sheet::modal_backdrop(rgb(tokens::player::SCRIM).opacity(0.42), move || {
            self.shell.note_touch_input();
            self.back();
        })
        .items_center()
        .when(!tablet, |v| v.justify_end())
        .pt(move || px(ctx.get().overscan_padding().top + gap))
        .pb(move || px(bottom()))
        .pl(move || px(ctx.get().overscan_padding().left + gap))
        .pr(move || px(ctx.get().overscan_padding().right + gap))
        .child(
            panel
                .map(crate::kit::transition::dialog(ctx))
                .test_id("search-panel")
                .w_full()
                .h(height)
                .when(tablet, |v| {
                    v.max_w(px(548.)).rounded(px(tokens::radius::LG))
                })
                .when(!tablet, |v| v.rounded_t(px(tokens::radius::SHEET)))
                .pt(px(10.))
                .px(px(8.))
                .gap(px(6.))
                .bg(tokens::POPOVER)
                .overflow_hidden()
                .on_press(|| {}),
        )
    }

    pub(super) fn paste_query(self) {
        let previous = self.term.get_untracked();
        self.paste.start(async move {
            let text = nsh_core::element::clipboard_text().await;
            if self.pending.get_untracked()
                || self.term.get_untracked() != previous
                || lifecycle() == Lifecycle::Background
            {
                return;
            }
            let term = text.trim();
            if term.is_empty() {
                self.error.set("未读取到剪贴板文字".into());
            } else if term.chars().count() > 2048 {
                self.error.set("剪贴板文字超过 2048 字".into());
            } else if self.shell.caps.incoming
                && !self.shell.tv
                && let Scope::Global(_, finish) = self.scope
                && let Some(link) = nsh_client::incoming::parse(term)
            {
                self.input.blur();
                dismiss_keyboard();
                finish.with(|f| f(Some(Selection::Link(link))));
            } else {
                self.edit(term);
                self.input.focus();
            }
        });
    }

    pub(super) fn directory(self) -> View {
        let typing = move || self.term.with(|s| !s.trim().is_empty());
        view()
            .map(crate::kit::transition::changes(
                self.shell.ui_ctx,
                typing,
                |_, _| 0.,
            ))
            .flex_1()
            .min_h_0()
            .child(
                when(typing, move || self.directory_scroll(self.suggestions()))
                    .otherwise(move || self.directory_scroll(self.discovery())),
            )
    }

    fn directory_scroll(self, content: View) -> View {
        view().flex_1().min_h_0().child(
            scroll()
                .test_id("search-directory")
                .flex_1()
                .keyboard_taps(KeyboardTaps::Handled)
                .on_scroll_drag_start(move |_: &Point<Points>| {
                    self.shell.note_touch_input();
                    if self.embedded {
                        self.input.blur();
                        dismiss_keyboard();
                    }
                })
                .child(content),
        )
    }

    fn discovery(self) -> View {
        let standalone_topics = !self.visible(Tab::Discovery) && !self.visible(Tab::Hot);
        view()
            .w_full()
            .px(px(6.))
            .pb(px(12.))
            .gap(px(6.))
            .child(when(
                move || !self.history.with(Vec::is_empty),
                move || self.group(Tab::History),
            ))
            .children(
                [Tab::Hot, Tab::Discovery]
                    .into_iter()
                    .filter(|tab| self.visible(*tab))
                    .map(|tab| self.group(tab)),
            )
            .child(standalone_topics.then(|| {
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .pt(px(4.))
                    .child(self.topics_link())
            }))
    }

    fn suggestions(self) -> View {
        view()
            .w_full()
            .px(px(8.))
            .pb(px(12.))
            .child(dynamic(move || {
                let term = self.term.get();
                self.suggestion(Item::Query, term.trim(), term.trim())
            }))
            .child(dynamic(move || {
                let term = self.term.get();
                let rows = self.rows(Tab::Suggestions).get();
                view().w_full().children(
                    rows.iter()
                        .enumerate()
                        .map(|(i, word)| self.suggestion(Item::Row(i), word, term.trim())),
                )
            }))
            .child(when(
                move || !self.words.prompt.with(String::is_empty),
                move || {
                    text(move || self.words.prompt.get())
                        .text_color(tokens::MUTED)
                        .text_size(px(13.))
                        .number_of_lines(2)
                },
            ))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .pt(px(4.))
                    .child(self.topics_link()),
            )
    }

    fn suggestion(self, item: Item, word: &str, term: &str) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.active(item);
        let mut title = text("")
            .text_color(tokens::INK)
            .text_size(px(15.))
            .number_of_lines(1)
            .min_w_0()
            .flex_1();
        let mut last = 0;
        for range in ui_model::format::search_matches(word, term) {
            if last < range.start {
                title = title.child(word[last..range.start].to_owned());
            }
            title = title.child(text(word[range.clone()].to_owned()).text_color(tokens::ACCENT));
            last = range.end;
        }
        if last < word.len() {
            title = title.child(word[last..].to_owned());
        }
        let button = view()
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(word.to_owned())
            .accessibility_state(move || selection(focused()))
            .flex_row()
            .items_center()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .h_full()
            .child(icon(SEARCH, 18., || tokens::MUTED.rgba()))
            .child(title)
            .on_press(move || {
                self.shell.note_touch_input();
                self.activate(item);
            });
        let button = focus_chrome(button, ctx, focused, || false, tokens::radius::SM);
        let row = view().w_full().flex_row().items_center().h(px(50.)).child(
            view()
                .absolute()
                .left(px(28.))
                .right_0()
                .bottom_0()
                .h(move || px(1. / pixel_ratio().max(1.)))
                .bg(tokens::BORDER),
        );
        let Item::Row(i) = item else {
            return row.child(button.test_id("search-query"));
        };
        let fill = Item::Complete(i);
        let focus_fill = move || self.active(fill);
        let arrow = view()
            .size(px(44.))
            .flex_none()
            .items_center()
            .justify_center()
            .test_id(&format!("search-complete-{i}"))
            .role(AccessibilityRole::Button)
            .label(format!("填入「{word}」"))
            .element_ref(&reveal_focused(ctx, focus_fill))
            .child(
                view()
                    .rotate(deg(-45.))
                    .child(icon(MOVE_UP, 18., || tokens::MUTED.rgba())),
            )
            .on_press(move || {
                self.shell.note_touch_input();
                self.activate(fill);
            });
        row.child(button.test_id(&format!("search-suggestion-{i}")))
            .child(focus_chrome(
                arrow,
                ctx,
                focus_fill,
                || false,
                tokens::radius::SM,
            ))
    }

    pub(super) fn topics_link(self) -> View {
        let ctx = self.shell.ui_ctx;
        crate::kit::controls::button(
            ctx,
            None,
            "话题广场",
            crate::kit::controls::ButtonVariant::Subtle,
            move || self.active(Item::Topics),
            || false,
            || true,
            move || {
                self.shell.note_touch_input();
                self.activate(Item::Topics);
            },
        )
        .h(px(30.))
        .px(px(tokens::space::SM))
        .gap(px(2.))
        .child(icon(CHEVRON_RIGHT, 13., || tokens::MUTED.rgba()))
        .test_id("search-topics")
    }

    pub(super) fn panel_step(self, focus: Item, key: &str) -> Item {
        let current = self.words.tab.get_untracked();
        let mut stops = vec![
            (current, Item::Back),
            (current, Item::Field),
            (current, Item::Submit),
        ];
        if self.shell.caps.clipboard && self.term.with_untracked(String::is_empty) {
            stops.push((current, Item::Paste));
        }
        if self.shell.policy_untracked().is_tablet() {
            stops.push((current, Item::Recording));
        }
        let typing = self.term.with_untracked(|s| !s.trim().is_empty());
        if !typing && (self.visible(Tab::Hot) || self.visible(Tab::Discovery)) {
            stops.push((current, Item::Refresh));
        }
        if typing {
            stops.push((current, Item::Query));
            for i in 0..self.rows(Tab::Suggestions).with_untracked(Vec::len) {
                stops.push((Tab::Suggestions, Item::Row(i)));
                stops.push((Tab::Suggestions, Item::Complete(i)));
            }
        }
        stops.push((current, Item::Topics));
        if !typing {
            for tab in [Tab::History, Tab::Hot, Tab::Discovery] {
                if !self.visible(tab) {
                    continue;
                }
                let mut n = self.rows(tab).with_untracked(Vec::len);
                if tab == Tab::Hot {
                    n = n.min(super::large_screen::HOT_LIMIT);
                }
                if tab == Tab::History {
                    if n == 0 {
                        continue;
                    }
                    if n > RECENT {
                        stops.push((current, Item::Expand));
                    }
                    if !self.expanded.get_untracked() {
                        n = n.min(RECENT);
                    }
                    stops.push((current, Item::Clear));
                }
                for i in 0..n {
                    stops.push((tab, Item::Row(i)));
                    if tab == Tab::History {
                        stops.push((tab, Item::Delete(i)));
                    }
                }
            }
        }
        let index = stops
            .iter()
            .position(|&s| s == (current, focus))
            .unwrap_or(1);
        let next = match key {
            "tab" | "right" => (index + 1) % stops.len(),
            "shiftTab" | "left" => (index + stops.len() - 1) % stops.len(),
            "down" => stops
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, (_, item))| matches!(item, Item::Query | Item::Row(_)))
                .map_or(index, |(i, _)| i),
            "up" => stops[..index]
                .iter()
                .rposition(|(_, item)| matches!(item, Item::Query | Item::Row(_)))
                .unwrap_or(1),
            _ => return focus,
        };
        let (tab, item) = stops[next];
        if tab != current {
            self.words.tab.set(tab);
            self.words.request.cancel();
            self.words.loading.set(false);
        }
        item
    }
}
