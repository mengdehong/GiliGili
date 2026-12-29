mod editor;
use super::*;
use crate::{
    kit::search::{field_action, search_input},
    tokens::ControlContext,
};
use mobile_client::live::{self, Browse as Section, LiveArea};

pub(super) fn page(b: Browser) -> View {
    let request = Task::new();
    let result = signal(None);
    let fetch = move || {
        result.set(None);
        b.shell.load(
            request,
            Priority::Interactive,
            live::areas,
            move |response| {
                result.set(Some(response.map(Rc::new).map_err(|error| {
                    log::warn!("live areas: {}", error.diagnostic());
                    describe(&error)
                })));
            },
        );
    };
    fetch();
    directory(b, result, fetch)
}

type Areas = Result<Rc<Vec<LiveArea>>, String>;

pub(super) fn directory(
    b: Browser,
    result: Signal<Option<Areas>>,
    fetch: impl Fn() + Copy + 'static,
) -> View {
    let editor = editor::Editor::new(b);
    view()
        .size_full()
        .child(dynamic(move || match editor.mode.get() {
            editor::Mode::Browse => browse(b, result, fetch, editor),
            editor::Mode::Layout => editor.layout(),
            editor::Mode::Pins(_) => editor.pins(),
        }))
}

fn browse(
    b: Browser,
    result: Signal<Option<Areas>>,
    fetch: impl Fn() + Copy + 'static,
    editor: editor::Editor,
) -> View {
    let ctx = b.shell.ui_ctx;
    let parent = signal(None::<usize>);
    let query = signal(String::new());
    let input = element_ref();
    let back = move || {
        input.blur();
        dismiss_keyboard();
        if !query.get_untracked().is_empty() {
            query.set(String::new());
        } else if parent.get_untracked().is_some() {
            parent.set(None);
        } else {
            b.sheet.set(None);
        }
    };
    let title = move || {
        if query.get().trim().is_empty()
            && let Some(i) = parent.get()
            && let Some(Ok(areas)) = result.get()
        {
            return areas[i].name.clone();
        }
        "直播分区".to_owned()
    };
    let hot = move || {
        view()
            .role(AccessibilityRole::Button)
            .label("热门直播")
            .test_id("areas-hot")
            .h(px(44.))
            .px(px(tokens::space::MD))
            .justify_center()
            .active(|s| s.opacity(0.65))
            .on_press(move || index::open(b, Tab::Live.root()))
            .child(label("热门直播", 16., tokens::ACCENT))
    };
    let action = discovery::action("首页布局", "live-layout", move || {
        editor.open(editor::Mode::Layout)
    });
    let body = dynamic(move || {
        let areas = match result.get() {
            None => return Notice::Loading.panel(ctx, "正在加载分区…", None),
            Some(Err(error)) => return Notice::Error.action(ctx, error, "重试", || false, fetch),
            Some(Ok(areas)) if areas.is_empty() => {
                return Notice::Empty.action(ctx, "暂无直播分区", "重新加载", || false, fetch);
            }
            Some(Ok(areas)) => areas,
        };
        b.live_home.areas.set(areas.clone());
        let active =
            match b.route.get_untracked() {
                Browse::Live(section, _) => mobile_client::live::discovery::selection(section)
                    .map_or(section, |a| Section::Area {
                        parent: a.parent,
                        child: a.child,
                    }),
                _ => Section::Hot,
            };
        let search = view()
            .flex_row()
            .items_center()
            .h(move || px(ui_nsh_widgets::search::field_height(ctx.get().controls())))
            .bg(tokens::SEGMENT_TROUGH)
            .rounded(px(tokens::radius::MD))
            .border(move || px(1. / pixel_ratio().max(1.)))
            .border_color(tokens::hairline)
            .mx(px(tokens::space::LG))
            .my(px(tokens::space::MD))
            .pl(px(10.))
            .pr(px(3.))
            .gap(px(6.))
            .child(icon(SEARCH, 16., || tokens::MUTED.rgba()))
            .child(
                search_input(ctx, "搜索分区或游戏", 64)
                    .test_id("area-query")
                    .element_ref(&input)
                    .value(query)
                    .on_change(move |s: &str| query.set(s.to_owned()))
                    .on_submit(move |_: &str| {
                        input.blur();
                        dismiss_keyboard();
                    }),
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
                    .test_id("area-clear")
                },
            ));
        let browsing = computed(move || query.get().trim().is_empty());
        let overview = overview(b, &areas, active, parent, browsing, editor);
        let detail_areas = areas.clone();
        view().flex_1().min_h_0().child(search).child(
            view()
                .flex_1()
                .min_h_0()
                .child(overview)
                .child(dynamic(move || {
                    let i = parent.get()?;
                    let area = &detail_areas[i];
                    let entries = (0..=area.children.len()).map(|child| (i, child)).collect();
                    Some(
                        view()
                            .absolute()
                            .inset_0()
                            .style_when(move || !browsing.get(), |s| s.invisible())
                            .child(choices(b, detail_areas.clone(), entries, active, false)),
                    )
                }))
                .child(dynamic(move || {
                    let term = query.get().trim().to_lowercase();
                    if term.is_empty() {
                        return None;
                    }
                    let mut matches = Vec::new();
                    for (i, area) in areas.iter().enumerate() {
                        for (child, name) in std::iter::once(&area.name)
                            .chain(area.children.iter().map(|c| &c.name))
                            .enumerate()
                        {
                            let name = name.to_lowercase();
                            if let Some(offset) = name.find(&term) {
                                matches.push((name != term, offset, i, child));
                            }
                        }
                    }
                    matches.sort_unstable();
                    let entries = matches
                        .into_iter()
                        .map(|(_, _, i, child)| (i, child))
                        .collect();
                    Some(view().absolute().inset_0().child(choices(
                        b,
                        areas.clone(),
                        entries,
                        active,
                        true,
                    )))
                })),
        )
    });
    let body = view()
        .flex_1()
        .child(when(
            move || parent.get().is_none() && query.get().is_empty(),
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(hot())
                    .child(
                        discovery::action("编辑常用", "live-pins", move || {
                            editor.open(editor::Mode::Pins(false))
                        })
                        .mr(px(8.)),
                    )
            },
        ))
        .child(body);
    index::frame(b, title, back, action, body).test_id("live-directory")
}

fn overview(
    b: Browser,
    areas: &[LiveArea],
    active: Section,
    parent: Signal<Option<usize>>,
    browsing: Memo<bool>,
    editor: editor::Editor,
) -> View {
    let ctx = b.shell.ui_ctx;
    view().flex_1().child(
        scroll()
            .flex_1()
            .test_id("live-areas")
            .style_when(
                move || parent.get().is_some() || !browsing.get(),
                |s| s.invisible(),
            )
            .child(
                view()
                    .px(px(tokens::space::LG))
                    .child(editor.overview(areas))
                    .children(areas.iter().enumerate().map(|(i, area)| {
                        let current =
                            matches!(active, Section::Area {parent, ..} if parent == area.id);
                        let current_child = match active {
                            Section::Area {
                                child: Some(id), ..
                            } if current => area.children.iter().find(|c| c.id == id),
                            _ => None,
                        };
                        let names = current_child
                            .into_iter()
                            .chain(area.children.iter().filter(|c| Some(*c) != current_child))
                            .take(3)
                            .map(|c| c.name.clone())
                            .collect::<Vec<_>>();
                        let preview = move || {
                            let trailing =
                                if current { 2. } else { 1. } * (19. + tokens::space::SM);
                            let available =
                                ctx.get().safe_width() - 2. * tokens::space::LG - trailing;
                            let mut n = names.len();
                            while n > 1
                                && measure_text("400 15px sans-serif", &names[..n].join("  ·  ")).0
                                    > available
                            {
                                n -= 1;
                            }
                            names[..n].join("  ·  ")
                        };
                        let leaf = area.children.is_empty();
                        let name = area.name.clone();
                        let section = Section::Area {
                            parent: area.id,
                            child: None,
                        };
                        view()
                            .role(AccessibilityRole::Button)
                            .label(area.name.clone())
                            .accessibility_state(move || selection(current))
                            .test_id(&format!("live-area-{i}"))
                            .min_h(px(64.))
                            .py(px(tokens::space::MD))
                            .border_b(move || px(1. / pixel_ratio().max(1.)))
                            .border_color(tokens::hairline())
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .active(|s| s.opacity(0.65))
                            .on_press(move || {
                                if leaf {
                                    index::open(b, Browse::Live(section, name.clone()));
                                } else {
                                    parent.set(Some(i));
                                }
                            })
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(tokens::space::XS))
                                    .child(
                                        label(
                                            area.name.clone(),
                                            18.,
                                            if current { tokens::ACCENT } else { tokens::INK },
                                        )
                                        .font_weight(tokens::TITLE_WEIGHT),
                                    )
                                    .children((!leaf).then(|| label(preview, 15., tokens::MUTED))),
                            )
                            .children(current.then(|| icon(DONE, 19., || tokens::ACCENT.rgba())))
                            .children(
                                (!leaf).then(|| icon(CHEVRON_RIGHT, 19., || tokens::MUTED.rgba())),
                            )
                    })),
            ),
    )
}

fn choices(
    b: Browser,
    areas: Rc<Vec<LiveArea>>,
    entries: Vec<(usize, usize)>,
    active: Section,
    searching: bool,
) -> impl IntoElement {
    let ctx = b.shell.ui_ctx;
    let count = entries.len();
    let entries = Rc::new(entries);
    let key = entries.clone();
    let start = if let Section::Area { parent, child } = active
        && !searching
    {
        entries
            .iter()
            .position(|&(i, j)| {
                let area = &areas[i];
                area.id == parent && j > 0 && Some(area.children[j - 1].id) == child
            })
            .unwrap_or(0)
    } else {
        0
    };
    list(
        move || count,
        move |at| {
            let entries = entries.clone();
            let areas = areas.clone();
            view().child(dynamic(move || {
                let &(i, j) = entries.get(at.index())?;
                let area = &areas[i];
                let child = j.checked_sub(1).map(|n| &area.children[n]);
                let section = Section::Area {
                    parent: area.id,
                    child: child.map(|c| c.id),
                };
                let name = child.map_or(&area.name, |c| &c.name).clone();
                let caption = if child.is_none() {
                    format!("全部{}", area.name)
                } else {
                    name.clone()
                };
                let choose = move || index::open(b, Browse::Live(section, name.clone()));
                let selected = section == active;
                if searching {
                    return Some(
                        view()
                            .test_id(&format!("area-result-{i}-{j}"))
                            .role(AccessibilityRole::Button)
                            .label(caption.clone())
                            .accessibility_state(move || selection(selected))
                            .h(px(56.))
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .border_b(move || px(1. / pixel_ratio().max(1.)))
                            .border_color(tokens::hairline())
                            .active(|s| s.opacity(0.65))
                            .on_press(choose)
                            .child(
                                label(
                                    caption,
                                    17.,
                                    if selected {
                                        tokens::ACCENT
                                    } else {
                                        tokens::INK
                                    },
                                )
                                .flex_1(),
                            )
                            .children(child.map(|_| label(area.name.clone(), 15., tokens::MUTED)))
                            .child(icon(CHEVRON_RIGHT, 17., || tokens::MUTED.rgba())),
                    );
                }
                Some(
                    index::option(caption, move || selected, choose)
                        .test_id(&format!("live-subarea-{j}"))
                        .min_h(px(54.))
                        .border_b(move || px(1. / pixel_ratio().max(1.)))
                        .border_color(tokens::hairline()),
                )
            }))
        },
    )
    .flex_1()
    .key_at(move |i| key.get(i).copied())
    .initial_scroll_index(start)
    .keyboard_taps(KeyboardTaps::Handled)
    .columns(move || {
        if searching {
            1
        } else {
            (ctx.get().safe_width() / 170.).floor().clamp(2., 5.) as u32
        }
    })
    .content_padding_x(px(tokens::space::LG))
    .column_gap(px(tokens::space::LG))
    .estimated_item_size(px(if searching { 56. } else { 54. }))
    .empty(view().p(px(tokens::space::XL)).items_center().child(label(
        "未找到匹配的分区",
        16.,
        tokens::MUTED,
    )))
}
