use super::*;
use crate::kit::{
    focus::{focus_chrome, reveal_focused},
    player_chrome::{ToolEntry, ToolEntryKind},
    sheet::{SheetConfig, adaptive_sheet, bottom_sheet_chrome},
};
use nsh_client::preferences::SuperResolutionMode;

const TILE: f32 = 64.;
const COLS: usize = 4;
const TARGET: f32 = tokens::MIN_TOUCH_TARGET;

impl MoreToolAction {
    fn phone_rank(self) -> usize {
        use MoreToolAction::*;
        match self {
            Video => 0,
            Speed => 1,
            Captions => 2,
            AudioOnly => 3,
            Timer => 4,
            Episodes => 5,
            Picture => 6,
            Cast => 7,
            Rotate => 8,
            Danmaku => 9,
            DanmakuList => 10,
            EndBehavior => 11,
            _ => 12,
        }
    }
}

impl Player {
    pub(super) fn prepare_phone_tools(self, tools: &mut Vec<(ToolEntry, Option<MoreToolAction>)>) {
        use MoreToolAction::*;
        tools.retain(|(_, action)| action.is_some());
        for (entry, action) in tools.iter_mut() {
            let short = match action {
                Some(Speed) => "倍速",
                Some(Rotate) => "横屏",
                Some(OrientationLock) => "锁定方向",
                Some(Fit) => "画面",
                Some(Video) if self.audio_only() => "音质",
                _ => continue,
            };
            entry.label = short.to_owned();
        }
        self.with_catalog(|catalog| {
            let Some(p) = catalog else { return };
            if p.audio_only() {
                return;
            }
            let mut add = |id, glyph, title: &'static str, action| {
                tools.push((ToolEntry::action(id, glyph, title), Some(action)));
            };
            if p.multiple_audio_tracks() {
                add("more-audio", HEADSET, "音轨", AudioTracks);
            }
            if p.has_translations() {
                add("more-translation", SUBTITLE, "原声翻译", Translation);
            }
            if p.video_routes().len() > 1 {
                add("more-video-route", NETWORK, "视频线路", VideoRoutes);
            }
            if p.audio_routes().len() > 1 {
                add("more-audio-route", NETWORK, "音频线路", AudioRoutes);
            }
            if p.video_choice().is_some() {
                add("more-auto-quality", REFRESH, "恢复自动画质", AutoQuality);
            }
        });
        tools.sort_by_key(|(_, a)| a.map(MoreToolAction::phone_rank));
    }

    fn primary_count(self) -> usize {
        self.more_actions.with(|items| {
            items
                .iter()
                .take_while(|a| a.is_some_and(|action| action.phone_rank() < 12))
                .count()
        })
    }

    pub(super) fn phone_tools(self) -> View {
        let ctx = self.shell.ui_ctx;
        let entries = self.more_entries.get();
        let main = self.primary_count();
        let rows = main.div_ceil(COLS) + (entries.len() - main).div_ceil(COLS);
        let grid = |from: usize, entries: &[ToolEntry]| {
            view().grid().grid_cols(COLS as u16).w_full().children(
                entries
                    .iter()
                    .enumerate()
                    .map(|(offset, entry)| {
                        let index = from + offset;
                        let action = self.more_actions.with(|actions| actions[index]);
                        let focused = move || self.more_focus.get() == index;
                        let active = matches!(entry.kind, ToolEntryKind::Toggle { active: true })
                            || (action == Some(MoreToolAction::Timer)
                                && self.shell.sleep.summary().is_some());
                        let color = if active { ACCENT } else { PRIMARY };
                        let value = match action {
                            Some(MoreToolAction::Video) if !self.audio_only() => self
                                .quality
                                .get_untracked()
                                .split_whitespace()
                                .next()
                                .filter(|s| *s != "画质")
                                .map(str::to_owned),
                            Some(MoreToolAction::Speed) => {
                                Some(format!("{}×", self.speed.get_untracked()))
                            }
                            _ => None,
                        };
                        let tile = view()
                            .test_id(entry.id)
                            .element_ref(&reveal_focused(ctx, focused))
                            .h(px(TILE))
                            .min_w_0()
                            .items_center()
                            .justify_center()
                            .gap(px(5.))
                            .role(AccessibilityRole::Button)
                            .label(entry.label.clone())
                            .accessibility_state(selection(active))
                            .hover(|s| s.bg(tokens::HOVER))
                            .active(|s| s.bg(tokens::PRESSED))
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.choose_more_tool(index);
                            })
                            .child(if let Some(value) = value {
                                label(value, 15., color)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .into_element()
                            } else {
                                icon(entry.icon.unwrap_or(MORE_HORIZ), 22., move || color.rgba())
                                    .into_element()
                            })
                            .child(label(entry.label.clone(), 12., color));
                        focus_chrome(tile, ctx, focused, || false, tokens::radius::SM)
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let secondary = entries.len() > main;
        let body = view()
            .test_id("player-tools-grid")
            .px(px(8.))
            .child(grid(0, &entries[..main]))
            .children(secondary.then(|| {
                view()
                    .mt(px(5.))
                    .pt(px(5.))
                    .border_t(tokens::hairline_width)
                    .border_t_color(tokens::hairline)
                    .child(grid(main, &entries[main..]))
            }));
        let mut config = SheetConfig::new("player-more-tools", "播放工具")
            .translucent()
            .without_header();
        config.dim = false;
        config.content_height =
            Some(bottom_sheet_chrome(true) + (rows as f32 * TILE).min(3.5 * TILE) + 20.);
        adaptive_sheet(
            ctx,
            config,
            move || self.close_more_tools(),
            scroll().flex_1().min_h_0().child(body),
        )
    }
}

fn quality_columns(count: usize) -> usize {
    match count {
        0..=4 => count.max(1),
        5..=6 => 3,
        _ => 4,
    }
}

impl Player {
    pub(super) fn phone_quality(self, menu: Menu) -> bool {
        self.shell.family == UiFamily::Phone && menu == Menu::Video && !self.audio_only()
    }

    pub(super) fn phone_grid(self, menu: Menu) -> bool {
        self.phone_quality(menu)
            || (self.shell.family == UiFamily::Phone
                && matches!(menu, Menu::Caption(captions::Panel::Tracks)))
    }

    fn phone_cells(self, menu: Menu) -> (usize, usize) {
        self.menu_labels.with(|labels| {
            let count = if matches!(menu, Menu::Caption(_)) {
                (0..labels.len())
                    .find(|&i| self.captions.phone_action(i).is_some())
                    .unwrap_or(labels.len())
            } else {
                labels.len()
            };
            let cols = match menu {
                Menu::Video => quality_columns(count),
                _ if labels[..count]
                    .iter()
                    .any(|label| label.chars().count() > 14) =>
                {
                    1
                }
                _ => 2,
            };
            (count, cols)
        })
    }

    pub(super) fn phone_grid_key(self, menu: Option<Menu>, key: &str) -> bool {
        let (focus, count, cols, end) = if let Some(menu) = menu {
            let (count, cols) = self.phone_cells(menu);
            let end = if menu == Menu::Video {
                count + SuperResolutionMode::ALL.len()
            } else {
                self.menu_labels.with(|items| items.len())
            };
            (self.item, count, cols, end)
        } else {
            (
                self.more_focus,
                self.primary_count(),
                COLS,
                self.more_actions.with(|items| items.len()),
            )
        };
        let index = focus.get_untracked();
        let next = match key {
            "back" | "escape" | "menu" => return self.back(),
            "ok" => {
                if let Some(menu) = menu {
                    if menu == Menu::Video && index >= count {
                        self.choose_super_resolution(index - count);
                    } else {
                        self.choose(menu, index);
                    }
                } else {
                    self.choose_more_tool(index);
                }
                return true;
            }
            "tab" | "right" => index + 1,
            "shiftTab" | "left" => index.saturating_sub(1),
            "up" | "down" => {
                let mut rows: Vec<_> = (0..count).step_by(cols).collect();
                let extra = (count..end).step_by(if menu.is_none() { COLS } else { 3 });
                if matches!(menu, Some(Menu::Caption(_))) {
                    rows.splice(0..0, extra);
                } else {
                    rows.extend(extra);
                }
                let len = |start: usize| {
                    if start < count {
                        cols.min(count - start)
                    } else {
                        COLS.min(end - start)
                    }
                };
                let Some(row) = rows
                    .iter()
                    .position(|&start| (start..start + len(start)).contains(&index))
                else {
                    return true;
                };
                let dest = if key == "up" {
                    row.saturating_sub(1)
                } else {
                    (row + 1).min(rows.len() - 1)
                };
                rows[dest] + (index - rows[row]).min(len(rows[dest]) - 1)
            }
            _ => return false,
        };
        focus.set(next.min(end.saturating_sub(1)));
        true
    }

    fn phone_sr(self, start: usize) -> View {
        use kit::controls::{SegmentedControl, SegmentedItem};
        let ctx = self.shell.ui_ctx;
        let items = SuperResolutionMode::ALL
            .into_iter()
            .enumerate()
            .map(|(i, mode)| {
                SegmentedItem::new(mode.label()).with_test_id(format!("player-sr-option-{i}"))
            })
            .collect();
        let segments = SegmentedControl::new()
            .equal_width(true)
            .full_width(true)
            .view(
                ctx,
                items,
                move || {
                    self.sr_override.get();
                    self.super_resolution_index()
                },
                move |i| self.shell.keys.get() && self.item.get() == start + i,
                || true,
                move |i| {
                    self.shell.note_touch_input();
                    self.choose_super_resolution(i);
                },
            );
        view()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .h(px(TARGET + 6.))
            .when(start > 0, |v| {
                v.border_t(tokens::hairline_width)
                    .border_t_color(tokens::hairline)
            })
            .child(label("超分辨率", 14., PRIMARY))
            .child(view().flex_1().min_w_0().child(segments))
    }

    pub(super) fn phone_options(self, menu: Menu, tool: Option<Tool>) -> View {
        let ctx = self.shell.ui_ctx;
        let dismiss = move || self.menu_back(menu);
        let back = self.menu_parent_untracked().is_some();
        let caption = matches!(menu, Menu::Caption(_));
        let (count, cols) = self.phone_cells(menu);
        let labels = self.menu_labels.with(|labels| labels[..count].to_vec());
        let header = back || caption;
        let heading = move || {
            let mut row = view().flex_row().items_center().h(px(TARGET)).flex_none();
            if back {
                row = row.child(
                    kit::controls::icon_button(ctx, BACK, "返回", || false, || false, dismiss)
                        .test_id("player-options-back"),
                );
            }
            row = row.child(
                label(menu.title(), 15., PRIMARY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1()
                    .min_w_0(),
            );
            if caption {
                for i in count..self.menu_labels.with(|items| items.len()) {
                    if let Some((id, glyph, name)) = self.captions.phone_action(i) {
                        row = row.child(
                            kit::controls::icon_button(
                                ctx,
                                glyph,
                                name,
                                move || self.shell.keys.get() && self.item.get() == i,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.choose(menu, i);
                                },
                            )
                            .test_id(id)
                            .tooltip(kit::controls::icon_hint(name)),
                        );
                    }
                }
            }
            row
        };
        let selected = self.checked.get();
        let grid = view()
            .test_id("player-choice-grid")
            .grid()
            .grid_cols(cols as u16)
            .w_full()
            .children(labels.into_iter().enumerate().map(move |(i, name)| {
                let active = selected == Some(i);
                let focused = move || self.item.get() == i;
                let cell = view()
                    .test_id(&format!("player-choice-{i}"))
                    .element_ref(&reveal_focused(ctx, focused))
                    .role(AccessibilityRole::Button)
                    .label(name.clone())
                    .accessibility_state(selection(active))
                    .min_w_0()
                    .h(px(TARGET))
                    .items_center()
                    .justify_center()
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.choose(menu, i);
                    })
                    .child(
                        label(name, 14., if active { ACCENT } else { PRIMARY })
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .max_w_full(),
                    );
                focus_chrome(cell, ctx, focused, move || active, tokens::radius::SM)
            }));
        let empty = caption && count == 0;
        let content = view()
            .children((count > 0).then_some(grid))
            .children(empty.then(|| {
                view()
                    .h(px(TARGET))
                    .justify_center()
                    .items_center()
                    .child(label(
                        if self.captions_loading() {
                            "正在读取字幕…"
                        } else {
                            "暂无在线字幕"
                        },
                        13.,
                        MUTED,
                    ))
            }))
            .children((menu == Menu::Video).then(|| self.phone_sr(count)));
        let body = view()
            .flex_1()
            .min_h_0()
            .children(header.then(heading))
            .child(scroll().flex_1().min_h_0().child(content));
        let height = TARGET
            * (count.div_ceil(cols) + usize::from(empty) + usize::from(header)) as f32
            + if menu == Menu::Video { TARGET + 6. } else { 0. };
        if let Some(tool) = tool {
            let room = signal(None::<f32>);
            let width: f32 = if caption { 240. } else { 294. };
            let panel =
                kit::transition::panel(ctx)
                    .test_id("player-options")
                    .w(move || px(width.min(ctx.get().safe_width() - 16.)))
                    .h(move || {
                        px((height + 18.).min(room.get().unwrap_or(ctx.get().viewport.height.0)))
                    })
                    .p(px(8.))
                    .child(body);
            ui_nsh_widgets::sheet::anchored_popover(
                self.triggers.anchor(tool),
                panel,
                || px(8.),
                room,
                |_| {},
                dismiss,
            )
        } else {
            let mut config = SheetConfig::new("player-options", menu.title())
                .translucent()
                .without_header();
            config.dim = false;
            config.content_height = Some(bottom_sheet_chrome(true) + height + 12.);
            adaptive_sheet(ctx, config, dismiss, body.px(px(12.)).pb(px(8.)))
        }
    }
}
