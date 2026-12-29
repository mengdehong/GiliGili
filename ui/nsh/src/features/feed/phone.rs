use super::*;
use nsh_core::{TouchEvent, TouchPhase};

fn slide(old: &Browse, new: &Browse) -> Option<f32> {
    fn primary(route: &Browse) -> bool {
        !phone_subpage(route)
            && (Tab::of(route).is_some()
                || social::phone_index(route).is_some()
                || route == &Browse::Mine)
    }
    if let Some(delta) = subpage_slide(old, new) {
        return Some(delta);
    }
    match (primary(old), primary(new)) {
        (true, false) => Some(16.),
        (false, true) => Some(-12.),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PhoneContentKind {
    SpaceAccount(std::num::NonZeroU64, mobile_client::creator::Section),
    Directory,
    Posts,
    LiveDetail,
    Home,
    Feed,
}

impl Browser {
    pub(super) fn phone_workspace(self) -> View {
        let b = self;
        let shell = self.shell;
        let route = self.route;
        let ctx = shell.ui_ctx;
        let in_subpage = computed(move || route.with(phone_subpage));
        let embedded_downloads = move || b.phone_downloads.get() && shell.offline;
        let embedded_search = move || b.search.get() && !embedded_downloads();
        let search_open_id = computed(move || {
            !b.search.get()
                && !b.phone_downloads.get()
                && route.with(|r| {
                    Tab::of(r).is_some()
                        || social::phone_index(r).is_some()
                        || matches!(r, Browse::Mine)
                })
        });
        let pager = stored(None);
        let content_kind = computed(move || {
            if let Some((uid, section)) = route.with(mine::space::account) {
                PhoneContentKind::SpaceAccount(uid, section)
            } else if route.with(discovery::subpage) {
                PhoneContentKind::LiveDetail
            } else if !in_subpage.get() && route.with(home_index).is_some() {
                PhoneContentKind::Home
            } else if route.with(social::directory) {
                PhoneContentKind::Directory
            } else if route.with(social::posts) {
                PhoneContentKind::Posts
            } else {
                PhoneContentKind::Feed
            }
        });
        let workspace = view().flex_1().min_w_0().min_h_0();
        let row = view().flex_1().min_h_0().flex_row().child(when(
            move || !b.geometry.get().bottom && !in_subpage.get(),
            move || dynamic(move || b.rail(false, search_open_id)),
        ));
        view()
            .flex_1()
            .child(
                row.child(
                    workspace.child(
                        when(embedded_downloads, move || {
                            downloads::embedded_page(
                                shell,
                                b,
                                move || {
                                    b.detail.is_open()
                                        || b.gallery.visible()
                                        || b.sheet.get().is_some()
                                },
                                b.detail,
                                move || b.phone_downloads.set(false),
                            )
                        })
                        .otherwise(move || {
                            when(embedded_search, move || b.global_search()).otherwise(move || {
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_col()
                                    .child(when(
                                        move || !in_subpage.get(),
                                        move || {
                                            when(
                                                move || route.get() == Browse::Mine,
                                                move || b.mine_header(),
                                            )
                                            .otherwise(
                                                move || {
                                                    when(
                                                        move || route.with(Tab::of).is_some(),
                                                        move || b.phone_header(false, pager),
                                                    )
                                                    .otherwise(move || {
                                                        when(
                                                            move || {
                                                                route
                                                                    .with(social::phone_index)
                                                                    .is_some()
                                                            },
                                                            move || b.phone_header(true, pager),
                                                        )
                                                        .otherwise(move || b.phone_subpage_bar())
                                                    })
                                                },
                                            )
                                        },
                                    ))
                                    .child(when(in_subpage, move || b.chart_header()))
                                    .child(when(
                                        move || route.with(discovery::personal),
                                        move || discovery::personal_tabs(b),
                                    ))
                                    .child(when(
                                        move || {
                                            route.with(|r| {
                                                library::keyword(r).is_some()
                                                    && !library::favorites::active(ctx.get(), r)
                                            })
                                        },
                                        move || {
                                            when(b.history.editing, move || b.history.batch(b))
                                                .otherwise(move || library::bar(b))
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            route.with(|r| library::favorites::active(ctx.get(), r))
                                        },
                                        move || b.favorites.phone_bar(b),
                                    ))
                                    .child(when(
                                        move || {
                                            route.with(library::watch_later)
                                                && b.watch_later_batch.selecting.get()
                                        },
                                        move || b.watch_later_batch.phone_bar(b),
                                    ))
                                    .child(when(
                                        move || {
                                            route.with(|r| {
                                                matches!(r, Browse::Channel(Channel::Following(_)))
                                            })
                                        },
                                        move || b.sections.bar(b),
                                    ))
                                    .child(when(
                                        move || matches!(route.get(), Browse::Creator(_)),
                                        move || {
                                            view()
                                                .w_full()
                                                .flex_none()
                                                .pl(move || px(b.left_inset()))
                                                .pr(move || px(ctx.get().overscan_padding().right))
                                                .child(
                                                    when(
                                                        move || b.route.with(mine::space::own),
                                                        move || b.space.header(b),
                                                    )
                                                    .otherwise(move || b.creator.view(b)),
                                                )
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            route.with(|r| {
                                                matches!(r, Browse::Social(_)) && social::topic(r)
                                            })
                                        },
                                        move || b.social.view(b),
                                    ))
                                    .child(b.refresh_failure())
                                    .child(when(
                                        move || route.with(social::timeline),
                                        move || b.following.strip(b, false),
                                    ))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .map(crate::kit::transition::changes_when(
                                                ctx,
                                                move || route.get(),
                                                slide,
                                            ))
                                            .pl(move || {
                                                if b.geometry.get().bottom || in_subpage.get() {
                                                    px(ctx.get().overscan_padding().left)
                                                } else {
                                                    px(0.)
                                                }
                                            })
                                            .pr(move || px(ctx.get().overscan_padding().right))
                                            .child(
                                                when(
                                                    move || route.get() == Browse::Mine,
                                                    move || b.mine(),
                                                )
                                                .otherwise(move || {
                                                    dynamic(move || {
                                                        b.phone_content(content_kind.get(), pager)
                                                    })
                                                }),
                                            ),
                                    )
                                    .pb(move || {
                                        if b.geometry.get().bottom
                                            || route.with(|r| mine::space::account(r).is_some())
                                        {
                                            px(0.)
                                        } else {
                                            px(ctx.get().overscan_padding().bottom)
                                        }
                                    })
                                    .child(b.detail.audio_strip(shell))
                            })
                        }),
                    ),
                ),
            )
            .child(when(
                move || {
                    b.geometry.get().bottom
                        && !in_subpage.get()
                        && !((b.search.get() || route.with(|r| mine::space::account(r).is_some()))
                            && keyboard_height().0 > 0.)
                },
                move || dynamic(move || b.rail(true, search_open_id)),
            ))
    }

    fn phone_content(self, kind: PhoneContentKind, pager: Stored<Option<Pager>>) -> View {
        let content = match kind {
            PhoneContentKind::Home => {
                let page = Pager::new(self);
                pager.replace(Some(page));
                cleanup(move || {
                    pager.replace(None);
                });
                return page.view(self);
            }
            PhoneContentKind::SpaceAccount(uid, section) => {
                untracked(|| self.space.account(self, uid, section))
            }
            PhoneContentKind::Directory => self.grid(true, false),
            PhoneContentKind::Posts => self.grid(false, true),
            PhoneContentKind::LiveDetail => self.grid_with_header(false, false, GridHeader::Live),
            PhoneContentKind::Feed => self.grid(false, false),
        };
        swipe_from(self.shell, move |direction, x| self.swipe(direction, x))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(content)
    }

    fn phone_header(self, social: bool, pager: Stored<Option<Pager>>) -> View {
        let ctx = self.shell.ui_ctx;
        let private = move || !self.shell.preferences.with(|prefs| prefs.remember());
        view()
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(tokens::hairline)
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset()))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .h(move || px(ctx.get().top_bar_height()))
                    .test_id("phone-toolbar")
                    .child(self.phone_tabs(social, pager))
                    .child(when(
                        move || social && self.shell.secure_storage,
                        move || self.social.compose_button(self),
                    )),
            )
            .child(when(
                move || !social && private(),
                move || {
                    view()
                        .h(px(28.))
                        .justify_center()
                        .px(px(tokens::space::SM))
                        .child(
                            text(move || self.shell.preferences.with(|p| p.history_mode.label()))
                                .text_color(tokens::status::WARNING)
                                .text_size(px(13.)),
                        )
                },
            ))
    }

    fn phone_subpage_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_none()
            .pt(move || px(ctx.get().overscan_padding().top))
            .pl(move || px(self.left_inset() + 4.))
            .pr(move || px(ctx.get().overscan_padding().right + 4.))
            .child(
                when(
                    move || matches!(self.route.get(), Browse::Search(_)),
                    move || filters::search_toolbar(self, self.search_tabs),
                )
                .otherwise(move || {
                    when(
                        move || {
                            self.route
                                .with(|r| library::favorites::active(ctx.get(), r))
                        },
                        move || self.phone_favorites_bar(),
                    )
                    .otherwise(move || {
                        view()
                            .flex_row()
                            .h(move || px(ctx.get().top_bar_height()))
                            .items_center()
                            .pl(move || {
                                px(if self.phone_library_root() {
                                    tokens::space::SM
                                } else {
                                    0.
                                })
                            })
                            .child(when(
                                move || !self.phone_library_root(),
                                move || self.tool_icon(BACK_TOOL, BACK, "返回", "browse-back"),
                            ))
                            .child(self.page_title())
                            .child(self.history.phone_tools(self))
                            .child(
                                when(
                                    move || matches!(self.route.get(), Browse::History(_)),
                                    move || self.history_tools(),
                                )
                                .otherwise(move || {
                                    when(
                                        move || {
                                            self.route.with(|r| {
                                                !matches!(r, Browse::Creator(_))
                                                    || creator::searchable(r)
                                            })
                                        },
                                        move || {
                                            self.tool_icon(
                                                SEARCH_TOOL,
                                                SEARCH,
                                                "搜索",
                                                "search-open",
                                            )
                                        },
                                    )
                                }),
                            )
                    })
                }),
            )
    }

    fn phone_favorites_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let guest = move || self.load.with(FeedLoad::needs_sign_in);
        let searchable = move || !guest() && self.route.with(|r| library::keyword(r).is_some());
        let trigger = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .items_center()
            .child(when(guest, move || {
                text("收藏与订阅")
                    .test_id("favorites-heading")
                    .flex_1()
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(tokens::INK)
                    .font_weight(tokens::TITLE_WEIGHT)
                    .number_of_lines(1)
            }))
            .child(when(
                move || !guest(),
                move || {
                    let focused = move || self.focused(Focus::Tool(DIRECTORY_TOOL));
                    let visual = crate::kit::focus::focus_chrome(
                        view()
                            .min_w_0()
                            .h(px(34.))
                            .px(px(6.))
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                text(move || self.favorites.phone_title(self))
                                    .test_id("favorites-heading")
                                    .flex_shrink(1.)
                                    .min_w_0()
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).section)
                                    })
                                    .text_color(tokens::INK)
                                    .font_weight(tokens::TITLE_WEIGHT)
                                    .number_of_lines(1),
                            )
                            .child(icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba())),
                        ctx,
                        focused,
                        || false,
                        tokens::radius::SM,
                    )
                    .pointer_events(PointerEvents::None);
                    view()
                        .test_id("favorites-toggle")
                        .min_w_0()
                        .h(px(44.))
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label(move || self.favorites.phone_title(self))
                        .accessibility_state(move || selection(focused()))
                        .active(|s| s.opacity(0.76))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.select_tool(DIRECTORY_TOOL);
                        })
                        .child(visual)
                },
            ));
        view()
            .flex_row()
            .h(move || px(ctx.get().top_bar_height()))
            .items_center()
            .gap(px(4.))
            .pl(move || {
                px(if self.phone_library_root() {
                    tokens::space::SM
                } else {
                    0.
                })
            })
            .child(when(
                move || !self.phone_library_root(),
                move || self.tool_icon(BACK_TOOL, BACK, "返回", "browse-back"),
            ))
            .child(trigger)
            .child(when(searchable, move || {
                self.tool_icon(SEARCH_TOOL, SEARCH, "搜索收藏夹", "favorites-search")
            }))
    }
}

pub(super) fn home_index(route: &Browse) -> Option<usize> {
    let tab = Tab::of(route)?.primary();
    PHONE_TABS.iter().position(|&t| t == tab)
}

impl Tab {
    fn header(self) -> GridHeader {
        match self {
            Self::Live => GridHeader::Live,
            Self::Feed(Home::Anime) => GridHeader::Anime,
            Self::Feed(Home::Film) => GridHeader::Film,
            _ => GridHeader::None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pager {
    index: Memo<Option<usize>>,
    width: Stored<f32>,
    x: AnimatedValue,
    neighbor: Signal<Option<usize>>,
    settle: Task,
}

impl Pager {
    fn new(b: Browser) -> Self {
        Self {
            index: computed(move || b.route.with(home_index)),
            width: stored(0.),
            x: animated_value(0.),
            neighbor: signal(None),
            settle: Task::new(),
        }
    }

    fn reset(self) {
        self.settle.cancel();
        self.neighbor.set(None);
        self.x.set(0.);
    }

    fn adjacent(self, direction: Swipe) -> Option<usize> {
        direction.adjacent(self.index.get_untracked()?, PHONE_TABS.len())
    }

    fn preview(self, dx: f32) {
        if dx != 0. {
            let direction = if dx < 0. {
                Swipe::Next
            } else {
                Swipe::Previous
            };
            self.neighbor.set(self.adjacent(direction));
        }
    }

    pub(super) fn select(self, b: Browser, target: usize) {
        if Some(target) == self.index.get_untracked() {
            self.reset();
            b.home(PHONE_TABS[target]);
        } else {
            self.finish(b, Some(target));
        }
    }

    fn finish(self, b: Browser, target: Option<usize>) {
        let width = self.width.get();
        if b.covered() {
            self.reset();
            return;
        }
        let Some(current) = self.index.get_untracked() else {
            self.reset();
            return;
        };
        let done = (width > 0. && !untracked(reduce_motion)).then(|| {
            let end = match target {
                Some(next) => {
                    self.neighbor.set(target);
                    if next > current { -width } else { width }
                }
                None => 0.,
            };
            self.x.timing(
                end,
                if target.is_some() { 150. } else { 110. },
                Easing::EaseOut,
            )
        });
        self.settle.start(async move {
            if let Some(done) = done
                && !done.await
            {
                return;
            }
            self.x.set(0.);
            if let Some(next) = target
                && self.index.get_untracked() == Some(current)
                && !b.covered()
            {
                b.home(PHONE_TABS[next]);
                if self.neighbor.get_untracked() == target {
                    next_frame().await;
                }
            }
            self.neighbor.set(None);
        });
    }

    fn view(self, b: Browser) -> View {
        let width = animated_value(1.);
        let start = stored(None);
        let drag_offset = stored(None);
        let direction = animated_value(0.);
        let distance = direction.mul(&width);
        let offset = self
            .x
            .div(&width)
            .mul(&direction)
            .interpolate(&[0., 1.], &[0., 1.])
            .mul(&distance);
        effect(move || {
            direction.set(match (self.index.get(), self.neighbor.get()) {
                (Some(current), Some(next)) if next > current => -1.,
                (Some(current), Some(next)) if next < current => 1.,
                _ => 0.,
            });
        });
        view()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .on_layout(move |bounds: &Bounds<Points>| {
                let w = bounds.size.width.0;
                if self.width.replace(w) != w {
                    self.reset();
                    start.replace(None);
                    width.set(w.max(1.));
                }
            })
            .pan_values(Some(&self.x), None)
            .on_touch(move |event: &TouchEvent| {
                if event.points.len() != 1 || event.phase == TouchPhase::Cancel {
                    start.replace(None);
                    return;
                }
                let point = &event.points[0];
                if event.phase == TouchPhase::Start {
                    drag_offset.replace(None);
                    start.replace(
                        (point.pointer_type == PointerType::Touch && !b.covered())
                            .then_some(point.page.x.0),
                    );
                } else if event.phase == TouchPhase::Move
                    && let (Some(x), Some(offset)) = (start.get(), drag_offset.get())
                {
                    self.preview(point.page.x.0 - x + offset);
                }
            })
            .on_pan_start(move |event: &PanEvent| {
                self.settle.cancel();
                if start.get().is_some() {
                    let dx = event.value_x.unwrap_or(event.translation.x.0);
                    drag_offset.replace(Some(dx - event.translation.x.0));
                    self.preview(dx);
                }
            })
            .on_pan_end(move |event: &PanEvent| {
                let mut release = *event;
                release.translation.x += px(drag_offset.replace(None).unwrap_or(0.));
                let target = start
                    .replace(None)
                    .and_then(|_| Swipe::from_pan(&release))
                    .and_then(|swipe| self.adjacent(swipe));
                if target.is_some() {
                    b.shell.note_touch_input();
                }
                self.finish(b, target);
            })
            .child(
                view()
                    .test_id("home-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bind_translate_x(&offset)
                    .child(dynamic(move || {
                        let tab = PHONE_TABS[self.index.get()?];
                        Some(
                            b.grid_with_header(false, false, tab.header())
                                .key(tab.label()),
                        )
                    })),
            )
            .child(dynamic(move || {
                let next = self.neighbor.get()?;
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .test_id("home-preview")
                        .bg(tokens::BG)
                        .overflow_hidden()
                        .pointer_events(PointerEvents::None)
                        .accessibility_elements_hidden(true)
                        .bind_translate_x(&offset.sub(&distance))
                        .child(untracked(|| b.home_preview(PHONE_TABS[next]))),
                )
            }))
    }
}

impl Browser {
    pub(super) fn in_home_pager(self) -> bool {
        self.shell.family == UiFamily::Phone
            && self
                .route
                .with_untracked(|r| !phone_subpage(r) && home_index(r).is_some())
    }

    fn home_preview(self, tab: Tab) -> View {
        use ui_model::grid::GridKind;
        let (route, items, discovery, saved) = self.tabs.with(|tabs| {
            let route = tabs.last(tab);
            let page = tabs.saved.iter().find(|page| page.route == route);
            (
                route,
                page.map(|p| p.rows.items.clone()).unwrap_or_default(),
                page.and_then(|p| p.rows.discovery.clone()),
                page.map(|p| (p.geometry, p.offset)),
            )
        });
        let ctx = self.shell.policy_untracked();
        let count = items.len();
        let mut geometry = Geometry::for_pane(
            0.,
            ctx,
            if route.portrait() {
                GridKind::Posters
            } else {
                GridKind::Home
            },
            self.chrome.get_untracked().primary.len(),
            self.shell.preferences.with_untracked(|p| p.card_density),
            saved.map(|(g, _)| g.columns as u16),
        );
        if tab == Tab::Feed(Home::Recommended) {
            geometry.feature_first(ctx, count);
        }
        let offset = saved.filter(|(g, _)| *g == geometry).map_or(0., |(_, y)| y);
        let preview = Browser {
            route: signal(route),
            geometry: computed(move || geometry),
            rows: stored(Rows {
                items,
                discovery,
                ..Default::default()
            }),
            count: signal(count),
            list: element_ref(),
            revision: signal(0),
            load: signal(if count == 0 {
                FeedLoad::Loading {
                    mode: Load::Open,
                    refreshing: false,
                }
            } else {
                FeedLoad::Idle
            }),
            ..self
        };
        preview.grid_content(false, false, tab.header(), Some(offset))
    }
}
