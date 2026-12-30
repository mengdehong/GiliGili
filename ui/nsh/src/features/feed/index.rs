use super::*;
use crate::kit::navigation::{toolbar, toolbar_button};
use app_core::pgc_browse::{FilmCategory, IndexCategory, IndexField, IndexFilters, IndexGroup};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Live,
    Series(IndexCategory),
}

pub(super) fn surface(opaque: Signal<bool>) -> View {
    if reduce_motion() {
        opaque.set(true);
        return view();
    }
    opaque.set(false);
    let opacity = animated_value(0.);
    let enter = opacity.timing(1., 180., Easing::EaseInOut);
    spawn(async move {
        if enter.await {
            opaque.set(true);
        }
    });
    view().bind_opacity(&opacity)
}

pub(super) fn page(b: Browser, page: Page) -> View {
    match page {
        Page::Live => areas::page(b),
        Page::Series(category) => series_page(b, category),
    }
}

pub(super) fn frame(
    b: Browser,
    title: impl IntoReactive<SharedString>,
    back: impl Fn() + Copy + 'static,
    action: View,
    body: impl IntoElement,
) -> View {
    let ctx = b.shell.ui_ctx;
    on_back_press(move || {
        back();
        true
    });
    view()
        .size_full()
        .bg(tokens::BG)
        .child(toolbar(
            ctx,
            toolbar_button(ctx, BACK, "返回", || false, || false, back).test_id("index-back"),
            text(title)
                .text_color(tokens::INK)
                .font_weight(tokens::TITLE_WEIGHT)
                .number_of_lines(1)
                .text_size(px(TypeScale::HANDHELD.page_title)),
            action,
        ))
        .child(
            view()
                .flex_1()
                .min_h_0()
                .pl(move || px(ctx.get().overscan_padding().left))
                .pr(move || px(ctx.get().overscan_padding().right))
                .pb(move || px(ctx.get().overscan_padding().bottom.max(keyboard_height().0)))
                .child(body),
        )
}

pub(super) fn open(b: Browser, route: Browse) {
    b.shell.note_touch_input();
    b.sheet.set(None);
    let current = b.route.get_untracked();
    if current == route {
        return;
    }
    if b.shell.family == UiFamily::Phone
        && phone_subpage(&route)
        && !same_phone_subpage(&current, &route)
    {
        b.open_grid(route, None);
    } else {
        b.go(route);
    }
}

pub(super) fn option(
    name: impl Into<String>,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let name = name.into();
    view()
        .role(AccessibilityRole::Button)
        .label(name.clone())
        .accessibility_state(move || selection(selected()))
        .min_h(px(46.))
        .px(px(tokens::space::XS))
        .items_center()
        .justify_center()
        .rounded(px(tokens::radius::SM))
        .bg(move || {
            if selected() {
                tokens::active_fill_rgba()
            } else {
                tokens::transparent()
            }
        })
        .active(|s| s.opacity(0.65))
        .on_press(press)
        .child(
            text(name)
                .text_center()
                .text_size(px(TypeScale::HANDHELD.section))
                .text_color(move || {
                    if selected() {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::INK.rgba()
                    }
                })
                .number_of_lines(2),
        )
}

fn series_page(b: Browser, initial: IndexCategory) -> View {
    let ctx = b.shell.ui_ctx;
    let kind = match initial {
        IndexCategory::Anime => app_core::pgc_browse::BrowseKind::Anime,
        IndexCategory::Film(_) => app_core::pgc_browse::BrowseKind::Film,
    };
    let editor = pgc_home::editor::Editor::new(b, kind);
    let category = signal(initial);
    view()
        .size_full()
        .child(dynamic(move || match editor.mode.get() {
            pgc_home::editor::Mode::Layout => editor.layout(),
            pgc_home::editor::Mode::Pins(_) => editor.pins(),
            pgc_home::editor::Mode::Browse => {
                let current = category.get();
                let request = Task::new();
                let result = signal(None);
                let fetch = move || {
                    result.set(None);
                    b.shell.load(
                        request,
                        Priority::Interactive,
                        move |app| nsh_client::series::index_filters(app, current),
                        move |response| {
                            if let Ok(filters) = &response {
                                b.pgc_home.remember_filters(current, filters.clone());
                            }
                            result.set(Some(response.map_err(|error| {
                                log::warn!("series index: {}", error.diagnostic());
                                describe(&error)
                            })))
                        },
                    );
                };
                fetch();
                view().size_full().child(dynamic(move || {
                    let pending = match result.get() {
                        None => Notice::Loading.panel(ctx, "正在加载选项…", None),
                        Some(Err(error)) => {
                            Notice::Error.action(ctx, error, "重试", || false, fetch)
                        }
                        Some(Ok(filters)) => return series_form(b, category, filters, editor),
                    };
                    series_frame(b, category, editor, view(), pending)
                }))
            }
        }))
}

#[cfg(test)]
pub(super) fn form(b: Browser, category: Signal<IndexCategory>, initial: IndexFilters) -> View {
    let kind = match category.get_untracked() {
        IndexCategory::Anime => app_core::pgc_browse::BrowseKind::Anime,
        IndexCategory::Film(_) => app_core::pgc_browse::BrowseKind::Film,
    };
    let editor = pgc_home::editor::Editor::new(b, kind);
    b.pgc_home
        .remember_filters(category.get_untracked(), initial.clone());
    view()
        .size_full()
        .child(dynamic(move || match editor.mode.get() {
            pgc_home::editor::Mode::Layout => editor.layout(),
            pgc_home::editor::Mode::Pins(_) => editor.pins(),
            pgc_home::editor::Mode::Browse => series_form(b, category, initial.clone(), editor),
        }))
}

fn series_frame(
    b: Browser,
    category: Signal<IndexCategory>,
    editor: pgc_home::editor::Editor,
    action: View,
    content: View,
) -> View {
    let initial = category.get_untracked();
    let (title, kind, follows_label) = match initial {
        IndexCategory::Anime => (
            "番剧索引",
            app_core::pgc_browse::BrowseKind::Anime,
            "我的追番",
        ),
        IndexCategory::Film(_) => (
            "影视索引",
            app_core::pgc_browse::BrowseKind::Film,
            "我的追剧",
        ),
    };
    let phone_tools = (b.shell.family == UiFamily::Phone).then(|| {
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(tokens::space::MD))
            .border_b(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline())
            .child(discovery::action(
                follows_label,
                "index-follows",
                move || {
                    open(
                        b,
                        Browse::Channel(Channel::Following(
                            nsh_client::catalog::channels::FollowQuery::new(kind, None),
                        )),
                    );
                },
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(discovery::action("编辑常用", "pgc-pins", move || {
                        editor.open(pgc_home::editor::Mode::Pins(false));
                    }))
                    .child(discovery::action("首页布局", "pgc-layout", move || {
                        editor.open(pgc_home::editor::Mode::Layout);
                    })),
            )
    });
    let types = matches!(initial, IndexCategory::Film(_)).then(|| {
        view()
            .flex_row()
            .px(px(tokens::space::SM))
            .py(px(tokens::space::XS))
            .border_b(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline())
            .children(FilmCategory::ALL.into_iter().map(|kind| {
                let target = IndexCategory::Film(kind);
                option(
                    kind.label(),
                    move || category.get() == target,
                    move || category.set(target),
                )
                .flex_1()
                .min_w_0()
                .px(px(0.))
            }))
    });
    let body = view()
        .flex_1()
        .min_h_0()
        .children(phone_tools)
        .children(types)
        .child(content);
    frame(b, title, move || b.sheet.set(None), action, body)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum YearRange {
    #[default]
    Off,
    Start,
    End {
        group: usize,
        start: usize,
    },
}

fn series_form(
    b: Browser,
    category: Signal<IndexCategory>,
    mut initial: IndexFilters,
    editor: pgc_home::editor::Editor,
) -> View {
    let active_category = category.get_untracked();
    match b.route.get_untracked() {
        Browse::Channel(Channel::Index(previous, applied)) if previous == active_category => {
            initial.retain_selections(&applied);
        }
        Browse::Channel(Channel::View(_, active_view))
            if active_view.category == active_category =>
        {
            initial = active_view.apply_to(&initial);
        }
        _ => {}
    }
    let ctx = b.shell.ui_ctx;
    let draft = signal(initial.clone());
    let range = signal(YearRange::Off);
    let can_reset = move || {
        draft.with(|f| {
            f.groups()
                .iter()
                .any(|g| *g.field() != IndexField::Order && g.active_option().is_some())
        })
    };
    let actions = view()
        .flex_row()
        .items_center()
        .child(when(can_reset, move || {
            toolbar_button(
                ctx,
                UNDO,
                "重置筛选，保留排序",
                || false,
                || false,
                move || {
                    range.set(YearRange::Off);
                    draft.update(|f| {
                        f.reset();
                    });
                },
            )
            .test_id("index-reset")
        }))
        .child(
            view()
                .role(AccessibilityRole::Button)
                .label("查看结果")
                .test_id("index-apply")
                .h(px(44.))
                .px(px(tokens::space::LG))
                .justify_center()
                .active(|s| s.opacity(0.65))
                .on_press(move || {
                    let mut filters = draft.get_untracked();
                    if let YearRange::End { group, start } = range.get_untracked() {
                        filters.select(group, start);
                    }
                    open(
                        b,
                        Browse::Channel(Channel::Index(
                            category.get_untracked(),
                            Arc::new(filters),
                        )),
                    )
                })
                .child(label("完成", 16., tokens::ACCENT).font_weight(tokens::TITLE_WEIGHT)),
        );
    let mut groups: Vec<_> = initial.groups().iter().enumerate().collect();
    let priority = |group: &IndexGroup| match group.field() {
        IndexField::Order => 0,
        IndexField::Region => 1,
        IndexField::Style => 2,
        IndexField::Year | IndexField::ReleaseDate => 3,
        _ => 4,
    };
    groups.sort_by_key(|(_, g)| priority(g));
    let secondary = groups.partition_point(|(_, g)| priority(g) < 4);
    let (main, other) = groups.split_at(secondary);
    let row = |&(i, g): &(usize, &IndexGroup)| filter_group(ctx, draft, range, i, g);
    let more = (other.len() > 1).then(|| {
        let expanded = signal(other.iter().any(|(_, g)| g.active_option().is_some()));
        let names = other
            .iter()
            .map(|(_, g)| g.name())
            .collect::<Vec<_>>()
            .join("、");
        let extra_indices = other.iter().map(|&(i, _)| i).collect::<Vec<_>>();
        let extra = other
            .iter()
            .map(|&(i, g)| (i, g.clone()))
            .collect::<Vec<_>>();
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .min_h(px(58.))
                    .gap(px(tokens::space::MD))
                    .role(AccessibilityRole::Button)
                    .label("更多筛选")
                    .test_id("index-more")
                    .on_press(move || expanded.update(|value| *value = !*value))
                    .child(label("更多筛选", 16., tokens::INK).font_weight(tokens::TITLE_WEIGHT))
                    .child(
                        label(
                            move || {
                                let choices = draft.with(|f| {
                                    extra_indices
                                        .iter()
                                        .map(|&i| &f.groups()[i])
                                        .filter(|g| g.active_option().is_some())
                                        .map(summary)
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                });
                                if choices.is_empty() && !expanded.get() {
                                    names.clone()
                                } else {
                                    choices
                                }
                            },
                            14.,
                            tokens::MUTED,
                        )
                        .flex_1(),
                    )
                    .child(chevron(expanded)),
            )
            .child(when(expanded, move || {
                view().children(
                    extra
                        .iter()
                        .map(|(i, g)| filter_group(ctx, draft, range, *i, g)),
                )
            }))
    });
    let content = view().flex_1().min_h_0().child(
        scroll().flex_1().test_id("index-filters").child(
            view()
                .px(px(tokens::space::LG))
                .children(main.iter().map(row))
                .children(other.iter().filter(|_| other.len() == 1).map(row))
                .children(more),
        ),
    );
    series_frame(b, category, editor, actions, content)
}

fn chevron(expanded: Signal<bool>) -> impl IntoElement {
    dynamic(move || {
        icon(
            if expanded.get() {
                CHEVRON_UP
            } else {
                CHEVRON_DOWN
            },
            18.,
            || tokens::MUTED.rgba(),
        )
    })
}

fn summary(group: &IndexGroup) -> String {
    let names = group
        .active_options()
        .map(|o| o.name.as_str())
        .collect::<Vec<_>>();
    if group.is_year() && names.len() > 1 {
        let oldest = names[names.len() - 1];
        let start = oldest.rsplit_once('-').map_or(oldest, |(_, from)| from);
        let end = names[0].split_once('-').map_or(names[0], |(to, _)| to);
        format!("{start}–{end}")
    } else {
        names.join("、")
    }
}

fn visible_options(count: usize, limit: usize, selected: &[usize]) -> Vec<usize> {
    let mut remaining = limit.saturating_sub(selected.len() + usize::from(selected[0] != 0));
    (0..count)
        .filter(|i| {
            if *i == 0 || selected.contains(i) {
                return true;
            }
            if remaining == 0 {
                return false;
            }
            remaining -= 1;
            true
        })
        .collect()
}

fn filter_group(
    ctx: Memo<UiContext>,
    draft: Signal<IndexFilters>,
    range: Signal<YearRange>,
    i: usize,
    group: &IndexGroup,
) -> View {
    let mut options: Vec<_> = group.options().map(str::to_owned).collect();
    let order = group.field() == &IndexField::Order;
    if !order
        && (options[0].starts_with("全部")
            || options[0].ends_with("类型")
            || options[0] == "完结状态")
    {
        options[0] = "全部".into();
    }
    let year = group.is_year();
    let selected = computed(move || draft.with(|f| f.groups()[i].selections().to_vec()));
    let selecting = move || year && range.get() != YearRange::Off;
    let expanded = signal(false);
    let count = options.len();
    let width = options
        .iter()
        .map(|name| measure_text("400 16px sans-serif", name).0 + 16.)
        .fold(72., f32::max)
        .min(120.);
    let columns = computed(move || {
        let available = ctx.get().safe_width() - tokens::space::LG * 2.;
        let cols = ((available / width).floor() as usize).clamp(2, 6);
        if count > cols && count < cols * 2 {
            count.div_ceil(2)
        } else {
            cols.min(count)
        }
    });
    let limit = move || columns.get() * 2;
    let header = view()
        .flex_row()
        .items_center()
        .min_h(px(44.))
        .child(label(group.name().to_owned(), 18., tokens::INK).font_weight(tokens::TITLE_WEIGHT))
        .child(
            label(
                move || {
                    if selecting() {
                        return match range.get() {
                            YearRange::Start => "选择起点".into(),
                            YearRange::End { .. } => "再选另一端".into(),
                            YearRange::Off => String::new(),
                        };
                    }
                    if order {
                        return if draft.with(IndexFilters::has_multiple) {
                            "按各组排名交替展示".into()
                        } else {
                            String::new()
                        };
                    }
                    let n = selected.with(|ids| if ids[0] == 0 { 0 } else { ids.len() });
                    if n == 1 && !year && count > 2 {
                        "可多选".into()
                    } else if n <= 1 {
                        String::new()
                    } else if year {
                        draft.with(|f| summary(&f.groups()[i]))
                    } else {
                        format!("已选 {n} 项")
                    }
                },
                14.,
                tokens::MUTED,
            )
            .ml(px(tokens::space::SM))
            .flex_1(),
        )
        .children((year && count > 2).then(|| {
            view()
                .h(px(44.))
                .min_w(px(52.))
                .justify_center()
                .items_center()
                .role(AccessibilityRole::Button)
                .test_id("index-year-range")
                .label(move || {
                    if selecting() {
                        "取消区间选择"
                    } else {
                        "选择年份区间"
                    }
                })
                .on_press(move || {
                    if range.get_untracked() == YearRange::Off {
                        expanded.set(true);
                        range.set(YearRange::Start);
                    } else {
                        range.set(YearRange::Off);
                    }
                })
                .child(label(
                    move || if selecting() { "取消" } else { "区间" },
                    15.,
                    tokens::ACCENT,
                ))
        }))
        .child(when(
            move || count > limit(),
            move || {
                view()
                    .size(px(44.))
                    .items_center()
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .test_id(&format!("index-expand-{i}"))
                    .label(move || if expanded.get() { "收起" } else { "展开" })
                    .on_press(move || {
                        if year {
                            range.set(YearRange::Off);
                        }
                        expanded.update(|v| *v = !*v);
                    })
                    .child(chevron(expanded))
            },
        ));
    let visible = computed(move || {
        if expanded.get() || count <= limit() {
            (0..count).collect()
        } else {
            selected.with(|ids| visible_options(count, limit(), ids))
        }
    });
    view()
        .flex_none()
        .py(px(tokens::space::XS))
        .border_b(move || px(1. / pixel_ratio().max(1.)))
        .border_color(tokens::hairline())
        .child(header)
        .child(dynamic(move || {
            let cols = columns.get().max(1);
            let items = visible.get();
            view().w_full().children(items.chunks(cols).map(|chunk| {
                let padding = cols - chunk.len();
                view()
                    .w_full()
                    .flex_row()
                    .children(chunk.iter().enumerate().map(|(col_index, &j)| {
                        let active = move || {
                            if year && let YearRange::End { start, .. } = range.get() {
                                return j == start;
                            }
                            selected.with(|ids| ids.contains(&j))
                        };
                        let button = option(options[j].clone(), active, move || {
                            if year && j != 0 {
                                match range.get_untracked() {
                                    YearRange::Start => {
                                        return range.set(YearRange::End { group: i, start: j });
                                    }
                                    YearRange::End { start, .. } => {
                                        draft.update(|f| {
                                            f.select_years(i, start, j);
                                        });
                                        range.set(YearRange::Off);
                                        expanded.set(false);
                                        return;
                                    }
                                    YearRange::Off => {}
                                }
                            }
                            if year {
                                range.set(YearRange::Off);
                            }
                            draft.update(|f| {
                                f.toggle(i, j);
                            });
                        })
                        .test_id(&format!("index-option-{i}-{j}"));
                        let cell = view().flex_1().min_w_0().py(px(2.));
                        if year {
                            let corner = move |neighbor: Option<usize>| {
                                let joined = !selecting()
                                    && active()
                                    && neighbor
                                        .is_some_and(|n| selected.with(|ids| ids.contains(&n)));
                                px(if joined { 0. } else { tokens::radius::SM })
                            };
                            let left = move || corner(j.checked_sub(1).filter(|_| col_index > 0));
                            let right = move || corner((col_index + 1 < cols).then_some(j + 1));
                            return cell.child(
                                button
                                    .rounded_tl(left)
                                    .rounded_bl(left)
                                    .rounded_tr(right)
                                    .rounded_br(right),
                            );
                        }
                        cell.px(px(2.)).child(button.when(!order && j != 0, |v| {
                            v.child(when(active, || {
                                view()
                                    .absolute()
                                    .top(px(2.))
                                    .right(px(3.))
                                    .pointer_events(PointerEvents::None)
                                    .child(icon(DONE, 11., || tokens::ACCENT.rgba()))
                            }))
                        }))
                    }))
                    .children((0..padding).map(|_| view().flex_1().min_w_0()))
            }))
        }))
}
