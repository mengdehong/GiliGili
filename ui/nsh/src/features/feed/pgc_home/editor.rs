use super::super::discovery::action;
use super::*;
use crate::{
    picker::{Choice, Picker},
    theme::icons,
};
use app_core::pgc_browse::{BrowseKind, FilmCategory, IndexCategory, IndexField, IndexFilters};
use ui_model::pgc_home::{PgcHomeLayout, PgcPin, PgcSelection, PgcSource, PgcView};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features::feed) enum Mode {
    Browse,
    Layout,
    Pins(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    Rows(usize),
    FallbackSort,
    Reset,
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct Editor {
    b: Browser,
    kind: BrowseKind,
    pub mode: Signal<Mode>,
    draft: Signal<PgcHomeLayout>,
    before: Stored<PgcHomeLayout>,
    modal: Signal<Option<Modal>>,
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

fn reorder<T>(rows: &mut Vec<T>, i: usize, distance: isize) {
    if i < rows.len() {
        let entry = rows.remove(i);
        rows.insert(i.saturating_add_signed(distance).min(rows.len()), entry);
    }
}

fn drag(i: usize, pins: bool, draft: Signal<PgcHomeLayout>, content: View) -> View {
    let y = animated_value(0.);
    let moving = signal(false);
    let handle = view()
        .w(px(42.))
        .h_full()
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label("拖动排序")
        .test_id(&format!("pgc-drag-{i}"))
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
                        reorder(&mut d.pins, i, distance);
                    } else {
                        reorder(&mut d.blocks, i, distance);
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

fn amount(rows: u8) -> &'static str {
    match rows {
        0 => "仅快捷入口",
        1 => "1 行",
        _ => "2 行",
    }
}

fn order_options(kind: BrowseKind, template: Option<&IndexFilters>) -> Vec<(PgcSelection, String)> {
    if let Some(filters) = template
        && let Some(group) = filters
            .groups()
            .iter()
            .find(|g| *g.field() == IndexField::Order)
    {
        return group
            .items()
            .iter()
            .map(|opt| {
                (
                    PgcSelection {
                        field: IndexField::Order,
                        keywords: vec![opt.keyword.clone()],
                        sort: opt.sort.clone(),
                    },
                    opt.name.clone(),
                )
            })
            .collect();
    }
    match kind {
        BrowseKind::Anime => [
            ("8", "综合排序"),
            ("3", "最多追番"),
            ("2", "最多播放"),
            ("0", "最近更新"),
            ("4", "最高评分"),
        ]
        .into_iter()
        .map(|(k, n)| (PgcSelection::order(k, Some("0")), n.into()))
        .collect(),
        BrowseKind::Film => [("2", "最多播放"), ("0", "最近更新"), ("6", "最新上映")]
            .into_iter()
            .map(|(k, n)| (PgcSelection::order(k, Some("0")), n.into()))
            .collect(),
    }
}

impl Editor {
    pub(in crate::features::feed) fn new(b: Browser, kind: BrowseKind) -> Self {
        let layout = b
            .shell
            .preferences
            .with_untracked(|p| p.pgc_home(kind).clone());
        Self {
            b,
            kind,
            mode: signal(Mode::Browse),
            draft: signal(layout.clone()),
            before: stored(layout),
            modal: signal(None),
        }
    }

    pub(in crate::features::feed) fn open(self, mode: Mode) {
        dismiss_keyboard();
        if mode == Mode::Pins(true) {
            self.before.replace(self.draft.get_untracked());
        } else {
            self.draft.set(
                self.b
                    .shell
                    .preferences
                    .with_untracked(|p| p.pgc_home(self.kind).clone()),
            );
        }
        self.mode.set(mode);
    }

    fn leave(self, commit: bool) {
        dismiss_keyboard();
        if self.modal.get_untracked().is_some() {
            self.modal.set(None);
            return;
        }
        if self.mode.get_untracked() == Mode::Pins(true) {
            if !commit {
                self.draft.set(self.before.get());
            }
            self.mode.set(Mode::Layout);
        } else if commit {
            self.b
                .pgc_home
                .save(self.b, self.kind, self.draft.get_untracked(), true);
        } else {
            self.mode.set(Mode::Browse);
        }
    }

    fn frame(self, name: &'static str, body: impl IntoElement) -> View {
        index::frame(
            self.b,
            name,
            move || self.leave(false),
            action("完成", "pgc-edit-done", move || self.leave(true)),
            body,
        )
    }

    fn toggle_pin(self, pin: PgcPin) {
        if self
            .draft
            .with_untracked(|d| d.pins.len() >= PgcHomeLayout::MAX_PINS && !d.contains(&pin.view))
        {
            self.b.notify("常用视图已满");
            return;
        }
        self.draft.update(|d| {
            if d.contains(&pin.view) {
                d.remove(&pin.view);
            } else {
                d.add(pin, 0);
            }
        });
    }

    fn tiles(self, entries: Vec<PgcPin>) -> View {
        let ctx = self.b.shell.ui_ctx;
        view().w_full().child(dynamic(move || {
            let cols = (ctx.get().safe_width() / 112.).floor().clamp(3., 6.) as usize;
            view()
                .gap(px(6.))
                .children(entries.chunks(cols).map(|chunk| {
                    view()
                        .flex_row()
                        .gap(px(7.))
                        .children(chunk.iter().map(|pin| {
                            let target = pin.clone();
                            let check_view = pin.view.clone();
                            let selected =
                                computed(move || self.draft.with(|d| d.contains(&check_view)));
                            view()
                                .flex_1()
                                .min_w_0()
                                .h(px(43.))
                                .rounded(px(tokens::radius::SM))
                                .role(AccessibilityRole::Button)
                                .label(pin.label.clone())
                                .bg(move || {
                                    if selected.get() {
                                        tokens::active_fill_rgba()
                                    } else {
                                        tokens::RAISED.rgba()
                                    }
                                })
                                .active(|v| v.opacity(0.6))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap(px(4.))
                                .px(px(5.))
                                .on_press(move || self.toggle_pin(target.clone()))
                                .child(label(pin.label.clone(), 14., tokens::INK).flex_shrink(1.))
                                .child(dynamic(move || {
                                    icon(
                                        if selected.get() { DONE } else { icons::PLUS },
                                        14.,
                                        || tokens::ACCENT.rgba(),
                                    )
                                }))
                        }))
                        .children((chunk.len()..cols).map(|_| view().flex_1()))
                }))
        }))
    }

    pub(in crate::features::feed) fn pins(self) -> View {
        let ctx = self.b.shell.ui_ctx;
        let root = super::root_category(self.kind);
        let body = scroll().flex_1().child(
            view()
                .px(px(15.))
                .pb(px(18.))
                .child(title("我的常用"))
                .child(dynamic(move || {
                    let pins = self.draft.with(|d| d.pins.clone());
                    if pins.is_empty() {
                        return view().py(px(12.)).child(label(
                            "暂未添加常用视图",
                            14.,
                            tokens::MUTED,
                        ));
                    }
                    view().children(pins.into_iter().enumerate().map(|(i, pin)| {
                        let remove_view = pin.view.clone();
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
                                    move || {
                                        self.draft.update(|d| d.remove(&remove_view));
                                    },
                                )
                                .test_id(&format!("pgc-remove-{i}")),
                            )
                            .child(label(pin.label, 15., tokens::INK).flex_1());
                        drag(i, true, self.draft, line)
                    }))
                }))
                .child(title("排序视角"))
                .child(dynamic(move || {
                    let template = self.b.pgc_home.template(root);
                    let entries: Vec<PgcPin> = order_options(self.kind, template.as_ref())
                        .into_iter()
                        .map(|(sel, name)| {
                            let mut view = PgcView {
                                category: root,
                                selections: vec![sel],
                            };
                            view.canonicalize();
                            PgcPin { view, label: name }
                        })
                        .collect();
                    self.tiles(entries)
                }))
                .children((self.kind == BrowseKind::Film).then(|| {
                    let entries: Vec<PgcPin> = [
                        FilmCategory::Movie,
                        FilmCategory::Series,
                        FilmCategory::Documentary,
                        FilmCategory::Variety,
                    ]
                    .into_iter()
                    .map(|cat| PgcPin {
                        view: PgcView::category_only(IndexCategory::Film(cat)),
                        label: cat.label().into(),
                    })
                    .collect();
                    view().child(title("影视分类")).child(self.tiles(entries))
                }))
                .child(
                    view().pt(px(14.)).child(
                        text("如需多条件筛选组合，可在索引结果页点击右上角星标加入常用。")
                            .text_color(tokens::MUTED)
                            .text_size(px(13.)),
                    ),
                ),
        );
        self.frame("编辑常用视图", body).test_id("pgc-pins-editor")
    }

    pub(in crate::features::feed) fn layout(self) -> View {
        let ctx = self.b.shell.ui_ctx;
        let root = super::root_category(self.kind);
        let (page_title, continue_label, fallback_label) = match self.kind {
            BrowseKind::Anime => ("编辑番剧首页", "继续追番", "全部番剧"),
            BrowseKind::Film => ("编辑影视首页", "继续追剧", "全部影视"),
        };
        let body = scroll().flex_1().child(
            view()
                .px(px(15.))
                .pb(px(18.))
                .child(title("顶部内容"))
                .child(
                    row()
                        .role(AccessibilityRole::Button)
                        .label(continue_label)
                        .test_id("pgc-continue-toggle")
                        .on_press(move || {
                            self.draft
                                .update(|d| d.continue_watching = !d.continue_watching);
                        })
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .child(label(continue_label, 15., tokens::INK))
                                .child(label("无内容时自动隐藏", 12., tokens::MUTED)),
                        )
                        .child(ui_nsh_widgets::controls::switch_indicator(ctx, move || {
                            self.draft.with(|d| d.continue_watching)
                        })),
                )
                .child(
                    row()
                        .role(AccessibilityRole::Button)
                        .label("常用视图")
                        .test_id("pgc-edit-pins")
                        .on_press(move || self.open(Mode::Pins(true)))
                        .child(label("常用视图", 15., tokens::INK).flex_1())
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
                    let pins = self.draft.with(|d| d.pins.clone());
                    view().children(blocks.into_iter().enumerate().map(|(i, (source, rows))| {
                        let name = match &source {
                            PgcSource::Fallback => fallback_label.to_owned(),
                            PgcSource::View(v) => pins
                                .iter()
                                .find(|p| p.view == *v)
                                .map(|p| p.label.clone())
                                .unwrap_or_else(|| self.b.pgc_home.label(self.b, self.kind, v)),
                        };
                        let is_fallback = source == PgcSource::Fallback;
                        let line = view()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex_row()
                            .items_center()
                            .role(AccessibilityRole::Button)
                            .label(name.clone())
                            .test_id(&format!("pgc-layout-row-{i}"))
                            .child(label(name, 15., tokens::INK).flex_1())
                            .on_press(move || {
                                if is_fallback {
                                    self.draft
                                        .update(|d| d.blocks[i].1 = u8::from(rows == 0));
                                } else {
                                    self.modal.set(Some(Modal::Rows(i)));
                                }
                            });
                        let line = if is_fallback {
                            line.child(ui_nsh_widgets::controls::switch_indicator(ctx, move || {
                                rows != 0
                            }))
                        } else {
                            line.child(label(amount(rows), 14., tokens::MUTED))
                                .child(icon(CHEVRON_DOWN, 15., || tokens::MUTED.rgba()))
                        };
                        drag(i, false, self.draft, line)
                    }))
                }))
                .child(when(
                    move || {
                        self.draft.with(|d| {
                            d.blocks
                                .iter()
                                .any(|(s, rows)| *s == PgcSource::Fallback && *rows > 0)
                        })
                    },
                    move || {
                        row()
                            .role(AccessibilityRole::Button)
                            .label("底部列表排序")
                            .test_id("pgc-fallback-sort")
                            .on_press(move || self.modal.set(Some(Modal::FallbackSort)))
                            .child(label("底部列表排序", 15., tokens::INK).flex_1())
                            .child(label(
                                move || {
                                    let template = self.b.pgc_home.template(root);
                                    self.draft
                                        .with(|d| d.fallback_label(self.kind, template.as_ref()))
                                },
                                14.,
                                tokens::MUTED,
                            ))
                            .child(icon(CHEVRON_DOWN, 15., || tokens::MUTED.rgba()))
                    },
                ))
                .child(action("＋ 添加视图", "pgc-layout-add", move || {
                    self.open(Mode::Pins(true));
                }))
                .child(
                    text("关闭底部列表后，首页仅加载自选区块；选择「仅快捷入口」时，该视图仅保留在顶部吸顶栏。")
                        .text_color(tokens::MUTED)
                        .text_size(px(13.)),
                )
                .child(action("恢复默认布局", "pgc-layout-reset", move || {
                    self.modal.set(Some(Modal::Reset));
                })),
        );
        self.frame(page_title, body)
            .test_id("pgc-layout-editor")
            .child(dynamic(move || self.modal.get().map(|m| self.picker(m))))
    }

    fn picker(self, modal: Modal) -> View {
        let picker = Picker::for_shell(self.b.shell);
        let root = super::root_category(self.kind);
        let sort_choices = stored(Vec::<PgcSelection>::new());
        match modal {
            Modal::Rows(i) => {
                let current = self
                    .draft
                    .with_untracked(|d| d.blocks.get(i).map_or(0, |(_, r)| *r));
                picker.set(
                    "首页展示",
                    [0u8, 1, 2]
                        .into_iter()
                        .map(|r| Choice::new(amount(r), "", current == r))
                        .collect(),
                    None,
                );
            }
            Modal::FallbackSort => {
                let template = self.b.pgc_home.template_untracked(root);
                let current = self.draft.with_untracked(|d| d.fallback_order.clone());
                let options = order_options(self.kind, template.as_ref());
                let choices = options
                    .iter()
                    .map(|(sel, name)| {
                        Choice::new(
                            name.clone(),
                            "",
                            sel.order_keyword() == current.order_keyword(),
                        )
                    })
                    .collect();
                sort_choices.replace(options.into_iter().map(|(sel, _)| sel).collect());
                picker.set("底部列表排序", choices, None);
            }
            Modal::Reset => {
                picker.set(
                    "恢复默认布局？",
                    vec![Choice::new(
                        "恢复默认布局",
                        "常用视图和首页区块顺序将重置",
                        false,
                    )],
                    None,
                );
            }
        }
        let close = move || self.modal.set(None);
        let choose = move |at: usize| {
            match modal {
                Modal::Rows(i) => {
                    if let Some(&rows) = [0u8, 1, 2].get(at) {
                        self.draft.update(|d| {
                            if let Some(entry) = d.blocks.get_mut(i) {
                                entry.1 = rows;
                            }
                        });
                    }
                }
                Modal::FallbackSort => {
                    if let Some(sel) = sort_choices.with(|v| v.get(at).cloned()) {
                        self.draft.update(|d| d.fallback_order = sel);
                    }
                }
                Modal::Reset => {
                    self.draft.set(PgcHomeLayout::default_for(self.kind));
                }
            }
            close();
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
