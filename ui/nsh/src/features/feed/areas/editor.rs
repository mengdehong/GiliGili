use super::super::discovery::action;
use super::*;
use crate::{
    picker::{Choice, Picker},
    theme::icons,
};
use mobile_client::live::discovery::{self as model, Area, Layout, Source};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Browse,
    Layout,
    Pins(bool),
}

#[derive(Clone, Copy)]
pub(super) struct Editor {
    b: Browser,
    pub mode: Signal<Mode>,
    draft: Signal<Layout>,
    before: Stored<Layout>,
    pick: Signal<Option<usize>>,
}

fn title(s: impl Into<String>) -> View {
    view()
        .h(px(42.))
        .justify_center()
        .child(label(s.into(), 15., tokens::INK).font_weight(tokens::TITLE_WEIGHT))
}

fn row() -> View {
    view()
        .flex_row()
        .items_center()
        .h(px(54.))
        .border_b_1()
        .border_color(tokens::hairline)
}

fn drag(i: usize, pins: bool, draft: Signal<Layout>, content: View) -> View {
    let y = animated_value(0.);
    let moving = signal(false);
    let handle = view()
        .w(px(42.))
        .h_full()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label("拖动排序")
        .test_id(&format!("live-drag-{i}"))
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |_: &ResponderEvent| moving.set(true))
        .on_responder_move(move |e: &ResponderEvent| y.set(e.gesture.delta.y.0))
        .on_responder_terminate(move |_: &ResponderEvent| {
            moving.set(false);
            y.set(0.);
        })
        .on_responder_release(move |e: &ResponderEvent| {
            moving.set(false);
            y.set(0.);
            let distance = (e.gesture.delta.y.0 / 54.).round() as isize;
            if distance != 0 {
                draft.update(|d| {
                    if pins {
                        reorder(&mut d.pins, i, distance)
                    } else {
                        reorder(&mut d.blocks, i, distance)
                    }
                });
            }
        })
        .child(icon(icons::MENU, 18., || tokens::MUTED.rgba()));
    let line = row()
        .bind_translate_y(&y)
        .style_when(moving, |v| v.bg(tokens::SELECTION).z_index(2));
    if pins {
        line.child(content).child(handle)
    } else {
        line.child(handle).child(content)
    }
}

fn reorder<T>(rows: &mut Vec<T>, i: usize, distance: isize) {
    if i < rows.len() {
        let entry = rows.remove(i);
        rows.insert(i.saturating_add_signed(distance).min(rows.len()), entry)
    }
}

impl Editor {
    pub fn new(b: Browser) -> Self {
        let layout = b.shell.preferences.with_untracked(|p| p.live_home.clone());
        Self {
            b,
            mode: signal(Mode::Browse),
            draft: signal(layout.clone()),
            before: stored(layout),
            pick: signal(None),
        }
    }

    pub fn open(self, mode: Mode) {
        dismiss_keyboard();
        if mode == Mode::Pins(true) {
            self.before.replace(self.draft.get_untracked());
        } else {
            self.draft.set(
                self.b
                    .shell
                    .preferences
                    .with_untracked(|p| p.live_home.clone()),
            );
        }
        self.mode.set(mode)
    }

    fn leave(self, commit: bool) {
        dismiss_keyboard();
        if self.pick.get_untracked().is_some() {
            return self.pick.set(None);
        }
        if self.mode.get_untracked() == Mode::Pins(true) {
            if !commit {
                self.draft.set(self.before.get())
            }
            self.mode.set(Mode::Layout)
        } else if commit {
            self.b
                .live_home
                .save(self.b, self.draft.get_untracked(), true)
        } else {
            self.mode.set(Mode::Browse)
        }
    }

    fn frame(self, name: &'static str, body: impl IntoElement) -> View {
        index::frame(
            self.b,
            name,
            move || self.leave(false),
            action("完成", "live-edit-done", move || self.leave(true)),
            body,
        )
    }

    fn toggle(self, a: Area) {
        if self
            .draft
            .with_untracked(|d| d.pins.len() >= Layout::MAX_PINS && !d.pins.contains(&a))
        {
            self.b.notify("常用分区已满");
            return;
        }
        self.draft.update(|d| {
            if d.pins.contains(&a) {
                d.remove(a)
            } else {
                d.add(a, 0)
            }
        })
    }

    fn tiles(self, entries: Vec<(Area, String)>, editing: bool) -> View {
        let ctx = self.b.shell.ui_ctx;
        view().w_full().child(dynamic(move || {
            let cols = (ctx.get().safe_width() / 112.).floor().clamp(3., 6.) as usize;
            view()
                .gap(px(6.))
                .children(entries.chunks(cols).map(|chunk| {
                    view()
                        .flex_row()
                        .gap(px(7.))
                        .children(chunk.iter().map(|(a, n)| {
                            let a = *a;
                            let name = n.clone();
                            let selected = move || self.draft.with(|d| d.pins.contains(&a));
                            view()
                                .flex_1()
                                .min_w_0()
                                .h(px(43.))
                                .rounded(px(tokens::radius::SM))
                                .role(AccessibilityRole::Button)
                                .label(n.clone())
                                .test_id(&format!(
                                    "live-{}-{}-{}",
                                    if editing { "add" } else { "tile" },
                                    a.parent,
                                    a.child.map_or(0, |id| id.get())
                                ))
                                .bg(move || {
                                    if editing && selected() {
                                        tokens::active_fill_rgba()
                                    } else {
                                        tokens::RAISED.rgba()
                                    }
                                })
                                .active(|v| v.opacity(0.6))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .px(px(5.))
                                .on_press(move || {
                                    if editing {
                                        self.toggle(a)
                                    } else {
                                        index::open(
                                            self.b,
                                            Browse::Live(
                                                Section::Area {
                                                    parent: a.parent,
                                                    child: a.child,
                                                },
                                                name.clone(),
                                            ),
                                        )
                                    }
                                })
                                .child(label(n.clone(), 14., tokens::INK).flex_shrink(1.))
                                .children(editing.then(|| {
                                    dynamic(move || {
                                        icon(
                                            if selected() { DONE } else { icons::PLUS },
                                            14.,
                                            || tokens::ACCENT.rgba(),
                                        )
                                    })
                                }))
                        }))
                        .children((chunk.len()..cols).map(|_| view().flex_1()))
                }))
        }))
    }

    pub fn overview(self, areas: &[LiveArea]) -> View {
        let pinned = self.draft.with_untracked(|d| {
            d.pins
                .iter()
                .filter_map(|a| Some((*a, model::name(areas, *a)?.to_owned())))
                .collect::<Vec<_>>()
        });
        let mut seen: HashSet<_> = pinned.iter().map(|(id, _)| *id).collect();
        let popular = self
            .b
            .live_home
            .popular_areas(self.b)
            .into_iter()
            .chain(areas.iter().flat_map(|a| {
                a.children.iter().take(2).map(move |child| Area {
                    parent: a.id,
                    child: Some(child.id),
                })
            }))
            .filter(|id| seen.insert(*id))
            .filter_map(|id| Some((id, model::name(areas, id)?.to_owned())))
            .take(6)
            .collect::<Vec<_>>();
        view()
            .children((!pinned.is_empty()).then(|| self.tiles(pinned, false)))
            .children((!popular.is_empty()).then(|| {
                view()
                    .child(title("热门分区"))
                    .child(self.tiles(popular, false))
            }))
            .child(title("全部分类"))
    }

    pub fn pins(self) -> View {
        let query = signal(String::new());
        let filter = signal(None::<usize>);
        let ctx = self.b.shell.ui_ctx;
        let body = scroll().flex_1().child(
            view()
                .px(px(15.))
                .child(title("我的常用"))
                .child(dynamic(move || {
                    let pins = self.draft.with(|d| d.pins.clone());
                    view().children(pins.into_iter().enumerate().map(|(i, a)| {
                        let line = view()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .child(
                                crate::kit::controls::icon_button(
                                    ctx,
                                    icons::REMOVE,
                                    "移除常用",
                                    || false,
                                    || false,
                                    move || self.toggle(a),
                                )
                                .test_id(&format!("live-remove-{i}")),
                            )
                            .child(label(self.b.live_home.label(a), 15., tokens::INK).flex_1());
                        drag(i, true, self.draft, line)
                    }))
                }))
                .child(
                    view()
                        .mt(px(14.))
                        .h(px(42.))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::RAISED)
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .px(px(10.))
                        .child(icon(SEARCH, 16., || tokens::MUTED.rgba()))
                        .child(
                            search_input(ctx, "搜索分区或游戏", 64)
                                .value(query)
                                .test_id("live-pins-query")
                                .on_change(move |s: &str| query.set(s.to_owned())),
                        )
                        .child(when(
                            move || !query.get().is_empty(),
                            move || {
                                field_action(
                                    ctx,
                                    CLOSE,
                                    "清空搜索",
                                    || false,
                                    move || query.set(String::new()),
                                )
                            },
                        )),
                )
                .child(dynamic(move || {
                    let areas = self.b.live_home.areas.get();
                    let term = query.get().trim().to_lowercase();
                    let current = filter.get();
                    let mut entries = Vec::new();
                    for (i, area) in areas.iter().enumerate() {
                        if term.is_empty() && current.is_some_and(|j| i != j) {
                            continue;
                        }
                        let names = std::iter::once((None, &area.name))
                            .chain(area.children.iter().map(|c| (Some(c.id), &c.name)));
                        for (child, name) in names {
                            if term.is_empty() && current.is_none() && child.is_some() {
                                break;
                            }
                            if name.to_lowercase().contains(&term) {
                                entries.push((
                                    Area {
                                        parent: area.id,
                                        child,
                                    },
                                    name.clone(),
                                ))
                            }
                        }
                    }
                    view()
                        .pb(px(14.))
                        .children(term.is_empty().then(|| {
                            scroll().horizontal().scrollbar(false).child(
                                view()
                                    .flex_row()
                                    .child(action("全部", "pins-all", move || filter.set(None)))
                                    .children(areas.iter().enumerate().map(|(i, a)| {
                                        action(
                                            a.name.clone(),
                                            &format!("pins-cat-{i}"),
                                            move || filter.set(Some(i)),
                                        )
                                        .style_when(
                                            move || filter.get() == Some(i),
                                            |v| v.bg(tokens::SELECTION),
                                        )
                                    })),
                            )
                        }))
                        .children(entries.is_empty().then(|| title("未找到匹配的分区")))
                        .child(self.tiles(entries, true))
                })),
        );
        self.frame("编辑常用分区", body).test_id("live-pins-editor")
    }

    pub fn layout(self) -> View {
        let ctx = self.b.shell.ui_ctx;
        let body = scroll().flex_1().child(
            view()
                .px(px(15.))
                .pb(px(16.))
                .child(title("顶部内容"))
                .child(
                    row()
                        .role(AccessibilityRole::Button)
                        .label("关注直播")
                        .test_id("live-follow-toggle")
                        .on_press(move || self.draft.update(|d| d.following = !d.following))
                        .child(label("关注直播", 15., tokens::INK).flex_1())
                        .child(ui_nsh_widgets::controls::switch_indicator(ctx, move || {
                            self.draft.with(|d| d.following)
                        })),
                )
                .child(
                    row()
                        .on_press(move || self.open(Mode::Pins(true)))
                        .test_id("live-edit-pins")
                        .child(label("常用分区", 15., tokens::INK).flex_1())
                        .child(label(
                            move || format!("{} 个", self.draft.with(|d| d.pins.len())),
                            14.,
                            tokens::MUTED,
                        ))
                        .child(icon(CHEVRON_RIGHT, 16., || tokens::MUTED.rgba())),
                )
                .child(title("首页内容"))
                .child(dynamic(move || {
                    let blocks = self.draft.with(|d| d.blocks.clone());
                    view().children(blocks.into_iter().enumerate().map(|(i, (s, n))| {
                        let name = match s {
                            Source::Popular => "此刻热门".into(),
                            Source::Platform => "平台推荐".into(),
                            Source::Area(a) => self.b.live_home.label(a),
                        };
                        let line = view()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex_row()
                            .items_center()
                            .role(AccessibilityRole::Button)
                            .label(name.clone())
                            .test_id(&format!("live-layout-row-{i}"))
                            .child(label(name, 15., tokens::INK).flex_1())
                            .on_press(move || {
                                if s == Source::Platform {
                                    self.draft.update(|d| d.blocks[i].1 = usize::from(n == 0))
                                } else {
                                    self.pick.set(Some(i))
                                }
                            });
                        let line = if s == Source::Platform {
                            line.child(ui_nsh_widgets::controls::switch_indicator(ctx, move || {
                                n != 0
                            }))
                        } else {
                            line.child(label(amount(s, n), 14., tokens::MUTED))
                                .child(icon(CHEVRON_DOWN, 15., || tokens::MUTED.rgba()))
                        };
                        drag(i, false, self.draft, line)
                    }))
                }))
                .child(action("＋ 添加分区", "live-layout-add", move || {
                    self.open(Mode::Pins(true))
                }))
                .child(
                    text(
                        "关闭平台推荐后，直播首页不再请求平台推荐流。关注直播和分区仍需联网加载。",
                    )
                    .text_color(tokens::MUTED)
                    .text_size(px(13.)),
                )
                .child(action(
                    "恢复默认布局",
                    "live-layout-reset",
                    move || self.pick.set(Some(usize::MAX)),
                )),
        );
        self.frame("编辑直播首页", body)
            .test_id("live-layout-editor")
            .child(dynamic(move || self.pick.get().map(|i| self.choices(i))))
    }

    fn choices(self, i: usize) -> View {
        let picker = Picker::for_shell(self.b.shell);
        let block = self.draft.with_untracked(|d| d.blocks.get(i).copied());
        let counts = [0, 2, 4, 6];
        if let Some((source, count)) = block {
            picker.set(
                "首页展示",
                counts
                    .into_iter()
                    .map(|n| Choice::new(amount(source, n), "", count == n))
                    .collect(),
                None,
            );
        } else {
            picker.set(
                "恢复默认布局？",
                vec![Choice::new(
                    "恢复默认布局",
                    "常用分区和展示顺序将重置",
                    false,
                )],
                None,
            )
        }
        let close = move || self.pick.set(None);
        let choose = move |at| {
            if block.is_some() {
                self.draft.update(|d| d.blocks[i].1 = counts[at])
            } else {
                self.draft.set(Layout::default())
            }
            close()
        };
        self.b.shell.on_key(move |key| {
            picker.key(key, close, choose);
        });
        view()
            .absolute()
            .inset_0()
            .child(picker.view(close, choose))
    }
}

fn amount(source: Source, n: usize) -> String {
    match (source, n) {
        (Source::Popular, 0) => "隐藏".into(),
        (_, 0) => "仅快捷入口".into(),
        _ => format!("{n} 个房间"),
    }
}
