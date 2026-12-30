use super::*;
use crate::kit::{
    controls::icon_button,
    focus::{focus_ring_only, reveal_focused},
    sheet::{SheetConfig, adaptive_sheet_with_height, bottom_sheet_chrome},
    tabs::{TabItem, TopTabItem, TopTabs},
};
use app_core::feed::RankCategory as Rank;
use nsh_client::preferences::MAX_RANK_PINS;

pub(super) fn category(route: &Browse) -> Option<Rank> {
    match route {
        Browse::Home(Home::Ranking) => Some(Rank::All),
        Browse::Channel(Channel::Rank(rank)) => Some(*rank),
        _ => None,
    }
}

pub(super) fn visit(b: Browser, rank: Rank) {
    if b.route.with_untracked(category) != Some(rank) {
        b.go(if rank == Rank::All {
            Browse::Home(Home::Ranking)
        } else {
            Browse::Channel(Channel::Rank(rank))
        });
    }
}

fn tabs(pins: &[Rank], current: Rank) -> Vec<Rank> {
    let mut ranks = vec![Rank::All];
    ranks.extend_from_slice(pins);
    if !ranks.contains(&current) {
        ranks.push(current);
    }
    ranks
}

pub(super) fn range(b: Browser, route: &Browse) -> Option<(usize, usize)> {
    let current = category(route)?;
    let ranks = b
        .shell
        .preferences
        .with_untracked(|p| tabs(&p.phone_rank_pins, current));
    Some((ranks.iter().position(|r| *r == current)?, ranks.len() - 1))
}

pub(super) fn select(b: Browser, index: usize) {
    if let Some(current) = b.route.with_untracked(category)
        && let Some(rank) = b
            .shell
            .preferences
            .with_untracked(|p| tabs(&p.phone_rank_pins, current).get(index).copied())
    {
        visit(b, rank);
    }
}

pub(super) fn swipe(b: Browser, route: &Browse, swipe: Swipe) {
    if let Some((active, last)) = range(b, route)
        && let Some(index) = swipe.adjacent(active, last + 1)
    {
        select(b, index);
    }
}

fn id(rank: Rank) -> String {
    format!("rank-{rank:?}")
}

pub(super) fn header(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    let items = computed(move || {
        let current = b.route.with(category).unwrap_or_default();
        b.shell
            .preferences
            .with(|p| tabs(&p.phone_rank_pins, current))
    });
    let selected = move || {
        let current = b.route.with(category)?;
        items.with(|ranks| ranks.iter().position(|r| *r == current))
    };
    let press = move |i| {
        b.shell.note_touch_input();
        select(b, i);
    };
    let strip = dynamic(move || {
        let ranks = items.get();
        if (2..=4).contains(&ranks.len()) && ranks.iter().all(|r| r.label().chars().count() == 2) {
            let tabs = ranks
                .into_iter()
                .map(|r| TopTabItem::new(r.label()).with_test_id(id(r)))
                .collect();
            TopTabs::new().view(
                ctx,
                tabs,
                selected,
                move |i| b.focused(Focus::Filter(i)),
                press,
            )
        } else {
            ScrollableTabs::new().view(
                ctx,
                move || {
                    items
                        .get()
                        .into_iter()
                        .map(|r| TabItem::new(r.label()).with_test_id(id(r)))
                        .collect()
                },
                selected,
                move || match b.focus.get() {
                    Focus::Filter(i) => Some(i),
                    _ => None,
                },
                press,
            )
        }
    });
    view()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex_row()
        .items_center()
        .child(
            view()
                .test_id("rank-tabs")
                .flex_1()
                .min_w_0()
                .h_full()
                .flex_row()
                .items_center()
                .child(strip),
        )
        .child(
            icon_button(
                ctx,
                VIEW_GRID,
                "排行榜分区",
                move || b.focused(Focus::Tool(DIRECTORY_TOOL)),
                || false,
                move || {
                    b.shell.note_touch_input();
                    b.sheet.set(Some(Sheet::Ranks));
                },
            )
            .test_id("rank-directory"),
        )
}

const CELL: f32 = 50.;
const HEADER: f32 = 52.;

#[derive(Clone, Copy)]
struct Panel {
    b: Browser,
    pins: Signal<Vec<Rank>>,
    editing: Signal<bool>,
    saving: Signal<bool>,
    error: Signal<bool>,
    write: Task,
    focus: Signal<Rank>,
    cols: Signal<usize>,
}

pub(super) fn sheet(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    let panel = Panel {
        b,
        pins: signal(
            b.shell
                .preferences
                .with_untracked(|p| p.phone_rank_pins.clone()),
        ),
        editing: signal(false),
        saving: signal(false),
        error: signal(false),
        write: Task::new(),
        focus: signal(b.route.with_untracked(category).unwrap_or_default()),
        cols: signal(4),
    };
    let close = move || panel.dismiss();
    on_back_press(move || {
        close();
        true
    });
    b.shell.on_key(move |key| panel.key(key));
    let height = signal(0.);
    let content = view()
        .px(px(tokens::space::MD))
        .pb(px(tokens::space::SM))
        .on_layout(move |bounds: &Bounds<Points>| {
            let cols = if bounds.size.width.0 < 346. { 3 } else { 4 };
            if cols != panel.cols.get_untracked() {
                panel.cols.set(cols);
            }
            height.set(bounds.size.height.0);
        })
        .child(dynamic(move || {
            let pins = panel.pins.get();
            let mine = tabs(&pins, Rank::All);
            let others = Rank::ALL
                .into_iter()
                .filter(|r| !mine.contains(r))
                .collect();
            let hint = if panel.error.get() {
                "保存失败，请重试".into()
            } else if panel.editing.get() {
                format!("点按增删，拖动排序  {}/{}", pins.len(), MAX_RANK_PINS)
            } else {
                "我的分区".into()
            };
            view()
                .child(label(hint, 13., tokens::MUTED).mx(px(4.)).mb(px(6.)))
                .child(panel.grid(mine, true))
                .child(
                    label("其他分区", 13., tokens::MUTED)
                        .mx(px(4.))
                        .mt(px(14.))
                        .mb(px(6.)),
                )
                .child(panel.grid(others, false))
        }));
    let header = view()
        .h(px(HEADER))
        .flex_none()
        .flex_row()
        .items_center()
        .pl(px(16.))
        .pr(px(4.))
        .child(
            label("排行榜分区", 17., tokens::INK)
                .font_weight(tokens::TITLE_WEIGHT)
                .flex_1(),
        )
        .child(dynamic(move || {
            if panel.editing.get() {
                discovery::action(
                    if panel.saving.get() {
                        "保存中"
                    } else {
                        "完成"
                    },
                    "rank-done",
                    move || panel.save(),
                )
            } else {
                discovery::action("编辑", "rank-edit", move || panel.editing.set(true))
            }
        }))
        .child(icon_button(ctx, CLOSE, "关闭", || false, || false, close));
    adaptive_sheet_with_height(
        ctx,
        SheetConfig::new("rank-sheet", "排行榜分区").without_header(),
        move || (height.get() > 0.).then(|| height.get() + HEADER + bottom_sheet_chrome(true)),
        close,
        view()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(scroll().flex_1().scrollbar(false).child(content)),
    )
}

impl Panel {
    fn dismiss(self) {
        if !self.saving.get_untracked() {
            self.b.sheet.set(None);
        }
    }

    fn save(self) {
        if self.saving.get_untracked() {
            return;
        }
        let b = self.b;
        let pins = self.pins.get_untracked();
        let expected = b.shell.preferences.get_untracked();
        if pins == expected.phone_rank_pins {
            b.sheet.set(None);
            return;
        }
        let mut next = expected.clone();
        next.phone_rank_pins = pins;
        let client = b.shell.client.get();
        self.saving.set(true);
        self.write.start(async move {
            let result = client.update_preferences(expected, next).await;
            b.shell.preferences.set(client.preferences());
            self.saving.set(false);
            match result {
                Ok(()) => b.sheet.set(None),
                Err(_) => self.error.set(true),
            }
        });
    }

    fn choose(self, rank: Rank) {
        if self.saving.get_untracked() {
            return;
        }
        if !self.editing.get_untracked() {
            self.b.sheet.set(None);
            visit(self.b, rank);
        } else if rank != Rank::All {
            self.pins.update(|pins| {
                if let Some(i) = pins.iter().position(|r| *r == rank) {
                    pins.remove(i);
                } else if pins.len() < MAX_RANK_PINS {
                    pins.push(rank);
                }
            });
        }
    }

    fn key(self, key: &str) {
        let rank = self.focus.get_untracked();
        let cols = self.cols.get_untracked();
        let delta = match key {
            "back" => return self.dismiss(),
            "menu" if !self.editing.get_untracked() => return self.editing.set(true),
            "menu" => return self.save(),
            "ok" => return self.choose(rank),
            "left" | "shiftTab" => -1,
            "right" | "tab" => 1,
            "up" => -(cols as isize),
            "down" => cols as isize,
            _ => return,
        };
        let mut order = tabs(&self.pins.get_untracked(), Rank::All);
        for item in Rank::ALL {
            if !order.contains(&item) {
                order.push(item);
            }
        }
        if let Some(i) = order.iter().position(|r| *r == rank) {
            self.focus
                .set(order[i.saturating_add_signed(delta).min(order.len() - 1)]);
        }
    }

    fn grid(self, ranks: Vec<Rank>, mine: bool) -> View {
        let cols = self.cols.get();
        let editing = self.editing.get();
        let full = self.pins.with(|pins| pins.len() >= MAX_RANK_PINS);
        let active = self.b.route.with_untracked(category);
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .children(ranks.into_iter().enumerate().map(move |(i, rank)| {
                let selected = !editing && active == Some(rank);
                let disabled = editing && (rank == Rank::All || (!mine && full));
                let ctx = self.b.shell.ui_ctx;
                let focused = move || self.b.shell.keys.get() && self.focus.get() == rank;
                let caption = match (editing, mine, rank) {
                    (false, _, _) => rank.label().to_owned(),
                    (true, _, Rank::All) => "全站，固定".to_owned(),
                    (true, true, _) => format!("移除{}，拖动排序", rank.label()),
                    (true, false, _) => format!("添加{}", rank.label()),
                };
                let chip = view()
                    .test_id(&format!("rank-option-{rank:?}"))
                    .element_ref(&reveal_focused(ctx, focused))
                    .role(AccessibilityRole::Button)
                    .label(caption)
                    .accessibility_state(move || AccessibilityState {
                        selected,
                        disabled: disabled || self.saving.get(),
                        ..Default::default()
                    })
                    .disabled(move || disabled || self.saving.get())
                    .on_press(move || {
                        self.b.shell.note_touch_input();
                        self.choose(rank);
                    })
                    .size_full()
                    .items_center()
                    .justify_center()
                    .bg(move || {
                        if selected {
                            tokens::active_fill_rgba()
                        } else {
                            tokens::INK.rgba().opacity(0.055)
                        }
                    })
                    .map(|v| focus_ring_only(v, ctx, focused, tokens::radius::SM))
                    .opacity(if disabled { 0.5_f32 } else { 1. })
                    .active(|s| s.opacity(0.65))
                    .child(label(
                        rank.label(),
                        14.,
                        if selected {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        },
                    ))
                    .when(editing && rank != Rank::All, |v| {
                        v.child(
                            view()
                                .absolute()
                                .top(px(2.))
                                .right(px(2.))
                                .pointer_events(PointerEvents::None)
                                .child(icon(if mine { REMOVE } else { PLUS }, 13., || {
                                    tokens::MUTED.rgba()
                                })),
                        )
                    });
                view()
                    .w(relative(1. / cols as f32))
                    .h(px(CELL))
                    .p(px(3.))
                    .child(chip)
                    .when(editing && mine && rank != Rank::All, |v| {
                        self.draggable(v, i, cols)
                    })
            }))
    }

    fn draggable(self, cell: View, index: usize, cols: usize) -> View {
        let width = stored(0.);
        let x = animated_value(0.);
        let y = animated_value(0.);
        let moving = signal(false);
        cell.on_layout(move |bounds: &Bounds<Points>| {
            width.replace(bounds.size.width.0);
        })
        .claim_touches(TouchClaim::on_pan(PanActivation::default()))
        .bind_translate_x(&x)
        .bind_translate_y(&y)
        .style_when(moving, |s| s.z_index(2))
        .on_responder_grant(move |_: &ResponderEvent| moving.set(true))
        .on_responder_move(move |event: &ResponderEvent| {
            x.set(event.gesture.delta.x.0);
            y.set(event.gesture.delta.y.0);
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            moving.set(false);
            x.set(0.);
            y.set(0.);
        })
        .on_responder_release(move |event: &ResponderEvent| {
            moving.set(false);
            x.set(0.);
            y.set(0.);
            if self.saving.get_untracked() || width.get() <= 0. {
                return;
            }
            let dx = (event.gesture.delta.x.0 / width.get()).round() as isize;
            let dy = (event.gesture.delta.y.0 / CELL).round() as isize;
            let row = (index / cols).saturating_add_signed(dy);
            let col = (index % cols).saturating_add_signed(dx).min(cols - 1);
            self.pins.update(|pins| {
                if index <= pins.len() {
                    let target = (row * cols + col).clamp(1, pins.len());
                    let rank = pins.remove(index - 1);
                    pins.insert(target - 1, rank);
                }
            });
        })
    }
}
