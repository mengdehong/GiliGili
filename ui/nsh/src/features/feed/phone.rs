use super::*;
use nsh_core::{TouchEvent, TouchPhase};

fn slide(b: Browser, old: &Browse, new: &Browse) -> Option<f32> {
    fn primary(route: &Browse) -> bool {
        !phone_subpage(route)
            && (Tab::of(route).is_some()
                || social::phone_index(route).is_some()
                || route == &Browse::Mine)
    }
    if let (Some(from), Some(to)) = (ranking::range(b, old), ranking::range(b, new)) {
        return Some(crate::kit::transition::ordered(&from.0, &to.0));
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
    SpaceAccount(std::num::NonZeroU64, nsh_client::creator::Section),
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
        let embedded_downloads = move || b.phone_downloads.get() && shell.caps.offline;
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
        let pager = Pager::new(self);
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
                            b.with_search(embedded_search, move || {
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
                                        move || b.favorites.phone_categories(b),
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
                                                move |old, new| slide(b, old, new),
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
                                    .child(when(
                                        move || {
                                            b.favorites.selecting.get()
                                                && route.with(|r| {
                                                    library::favorites::active(ctx.get(), r)
                                                })
                                        },
                                        move || b.favorites.phone_batch(b),
                                    ))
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

    fn with_search(
        self,
        open: impl Fn() -> bool + Copy + 'static,
        content: impl FnOnce() -> View,
    ) -> View {
        view()
            .flex_1()
            .child(
                content()
                    .accessibility_elements_hidden(open)
                    .pointer_events(move || {
                        if open() {
                            PointerEvents::None
                        } else {
                            PointerEvents::Auto
                        }
                    })
                    .style_when(open, |s| s.invisible()),
            )
            .child(when(open, move || {
                self.global_search().absolute().inset_0()
            }))
    }

    fn phone_content(self, kind: PhoneContentKind, pager: Pager) -> View {
        let content = match kind {
            PhoneContentKind::Home => return pager.view(self),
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

    fn phone_header(self, social: bool, pager: Pager) -> View {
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
                        move || social && self.shell.caps.secure_storage,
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
        let selecting = self.favorites.selecting;
        let searching = move || {
            self.route
                .with(|r| library::keyword(r).is_some_and(|q| !q.is_empty()))
        };
        let trigger = view()
            .flex_shrink(1.)
            .min_w_0()
            .flex_row()
            .items_center()
            .child(when(guest, move || {
                text("收藏与订阅")
                    .test_id("favorites-heading")
                    .flex_shrink(1.)
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(tokens::INK)
                    .font_weight(tokens::TITLE_WEIGHT)
                    .number_of_lines(1)
            }))
            .child(when(
                move || !guest() && !selecting.get() && !searching(),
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
                        .flex_shrink(1.)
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
            .test_id("favorites-toolbar")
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
                move || !self.phone_library_root() && !selecting.get(),
                move || self.tool_icon(BACK_TOOL, BACK, "返回", "browse-back"),
            ))
            .child(trigger)
            .child(when(
                move || !guest(),
                move || self.favorites.phone_actions(self),
            ))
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
    active: Stored<bool>,
    width: Stored<f32>,
    width_anim: AnimatedValue,
    x: AnimatedValue,
    direction: AnimatedValue,
    base: AnimatedValue,
    delta: AnimatedValue,
    progress: AnimatedNode,
    indicator: AnimatedNode,
    neighbor: Signal<Option<usize>>,
    pending: Signal<Option<usize>>,
    settled: Stored<Option<usize>>,
    settle: Task,
}

impl Pager {
    fn new(b: Browser) -> Self {
        let index = computed(move || b.route.with(home_index));
        let width_anim = animated_value(1.);
        let x = animated_value(0.);
        let direction = animated_value(0.);
        let base = animated_value(index.get_untracked().unwrap_or(0) as f32);
        let delta = animated_value(0.);
        let progress = x
            .div(&width_anim)
            .mul(&direction)
            .interpolate(&[0., 1.], &[0., 1.]);
        let indicator = base.add(&delta.mul(&progress));
        let neighbor = signal(None);
        let pending = signal(None);
        let settled = stored(None);
        let settle = Task::new();
        let previous = stored(index.get_untracked());

        effect(move || {
            let current = index.get();
            let last = previous.replace(current);
            let Some(current) = current else {
                settled.replace(None);
                return;
            };
            let target = current as f32;
            if settled.replace(None) == Some(current) {
                base.set(target);
                return;
            }
            settle.cancel();
            pending.set(None);
            neighbor.set(None);
            x.set(0.);
            if !reduce_motion() && last.is_some_and(|i| i != current) {
                let _ = base.timing(
                    target,
                    tokens::motion::TOP_TAB_MS,
                    tokens::motion::DECELERATE,
                );
            } else {
                base.set(target);
            }
        });

        effect(move || {
            let (dir, step) = match (index.get(), neighbor.get()) {
                (Some(current), Some(next)) if next > current => {
                    (-1., next as f32 - current as f32)
                }
                (Some(current), Some(next)) if next < current => (1., next as f32 - current as f32),
                _ => (0., 0.),
            };
            direction.set(dir);
            delta.set(step);
        });

        Self {
            index,
            active: stored(false),
            width: stored(0.),
            width_anim,
            x,
            direction,
            base,
            delta,
            progress,
            indicator,
            neighbor,
            pending,
            settled,
            settle,
        }
    }

    pub(super) fn indicator(self) -> AnimatedNode {
        self.indicator
    }

    pub(super) fn selected(self) -> Option<usize> {
        self.pending.get().or_else(|| self.index.get())
    }

    pub(super) fn is_active(self) -> bool {
        self.active.get()
    }

    fn reset(self) {
        self.settle.cancel();
        self.pending.set(None);
        self.neighbor.set(None);
        self.x.set(0.);
    }

    fn drag_target(self, dx: f32) -> Option<usize> {
        let direction = if dx < 0. {
            Swipe::Next
        } else if dx > 0. {
            Swipe::Previous
        } else {
            return None;
        };
        direction.adjacent(self.index.get_untracked()?, PHONE_TABS.len())
    }

    pub(super) fn select(self, b: Browser, target: usize) {
        if Some(target) == self.index.get_untracked() {
            self.reset();
            b.home(PHONE_TABS[target]);
        } else {
            self.finish(b, Some(target), None);
        }
    }

    fn finish(self, b: Browser, target: Option<usize>, drag_x: Option<f32>) {
        let width = self.width.get();
        if b.covered() {
            self.reset();
            return;
        }
        let Some(current) = self.index.get_untracked() else {
            self.reset();
            return;
        };
        let dir = match target.or_else(|| self.neighbor.get_untracked()) {
            Some(next) if next > current => -1.,
            Some(next) if next < current => 1.,
            _ => 0.,
        };
        let progress = drag_x.map_or(0., |dx| {
            if width > 0. {
                (dx / width * dir).clamp(0., 1.)
            } else {
                0.
            }
        });
        let remaining = if target.is_some() {
            1. - progress
        } else {
            progress
        };
        self.pending.set(target);
        let done = (width > 0. && !untracked(reduce_motion) && remaining > 0.001).then(|| {
            let (end, ms) = match target {
                Some(next) => {
                    if drag_x.is_none()
                        && self
                            .neighbor
                            .get_untracked()
                            .is_some_and(|prev| (prev > current) != (next > current))
                    {
                        self.x.set(0.);
                    }
                    self.neighbor.set(target);
                    (
                        if next > current { -width } else { width },
                        60. + 70. * remaining,
                    )
                }
                None => (0., 55. + 45. * remaining),
            };
            self.x.timing(end, ms, tokens::motion::DECELERATE)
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
                self.base.set(next as f32);
                self.delta.set(0.);
                self.direction.set(0.);
                self.settled.replace(Some(next));
                b.home(PHONE_TABS[next]);
                if self.neighbor.get_untracked() == target {
                    next_frame().await;
                }
            }
            self.pending.set(None);
            self.neighbor.set(None);
        });
    }

    fn view(self, b: Browser) -> View {
        self.active.replace(true);
        self.reset();
        cleanup(move || {
            self.active.replace(false);
            self.reset();
        });
        let start = stored(None);
        let drag_offset = stored(None);
        let distance = self.direction.mul(&self.width_anim);
        let offset = self.progress.mul(&distance);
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
                    self.width_anim.set(w.max(1.));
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
                    let dx = point.page.x.0 - x + offset;
                    self.neighbor.set(self.drag_target(dx));
                }
            })
            .on_pan_start(move |event: &PanEvent| {
                self.settle.cancel();
                self.pending.set(None);
                if start.get().is_some() {
                    let dx = event.value_x.unwrap_or(event.translation.x.0);
                    drag_offset.replace(Some(dx - event.translation.x.0));
                    self.neighbor.set(self.drag_target(dx));
                }
            })
            .on_pan_end(move |event: &PanEvent| {
                let dx = event.value_x.unwrap_or(event.translation.x.0);
                let target = if start.replace(None).is_some() && !event.cancelled {
                    self.drag_target(dx)
                } else {
                    None
                };
                if target.is_some() {
                    b.shell.note_touch_input();
                }
                self.finish(b, target, Some(dx));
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
        let (route, items, discovery, pgc_discovery, saved) = self.tabs.with(|tabs| {
            let route = tabs.last(tab);
            let page = tabs.saved.iter().find(|page| page.route == route);
            (
                route,
                page.map(|p| p.rows.items.clone()).unwrap_or_default(),
                page.and_then(|p| p.rows.discovery.clone()),
                page.and_then(|p| p.rows.pgc_discovery.clone()),
                page.map(|p| (p.geometry, p.offset)),
            )
        });
        if tab == Tab::Live
            && saved.is_none()
            && self.live_home.areas.with_untracked(|a| a.is_empty())
        {
            let epoch = self.shell.identity_epoch.get_untracked();
            spawn(async move {
                if let Ok(areas) = self
                    .live_home
                    .directory(self, Priority::Background, false)
                    .await
                    && self.shell.identity_epoch.get_untracked() == epoch
                    && self.live_home.areas.with_untracked(|a| a.is_empty())
                {
                    self.live_home.areas.set(areas);
                }
            });
        }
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
        let preview_count = signal(count);
        let preview = Browser {
            route: signal(route),
            geometry: computed(move || {
                let mut layout = geometry;
                if tab == Tab::Feed(Home::Recommended) {
                    layout.feature_first(ctx, preview_count.get());
                }
                layout
            }),
            rows: stored(Rows {
                items,
                discovery,
                pgc_discovery,
                ..Default::default()
            }),
            count: preview_count,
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
        if saved.is_none()
            && let Tab::Feed(home) = tab
            && !matches!(home, Home::Anime | Home::Film)
        {
            preview.prepare_home(home);
        }
        preview.grid_content(false, false, tab.header(), Some(offset))
    }

    fn prepare_home(self, tab: Home) {
        let shell = self.shell;
        let owner = shell.identity_epoch.get_untracked();
        let epoch = snapshots::epoch();
        let client = shell.client.get();
        let prefs = shell.preferences.with_untracked(|p| p.feed.clone());
        cleanup(move || {
            self.prepared_home.replace(None);
        });
        spawn(async move {
            let selection = prefs.clone();
            let Ok(mut opening) = client
                .read_local(move |app| snapshots::open(app, tab, SnapshotLoad::Open, &selection))
                .await
            else {
                return;
            };
            if shell.identity_epoch.get_untracked() != owner
                || epoch != snapshots::epoch()
                || shell.preferences.with_untracked(|p| p.feed != prefs)
            {
                return;
            }
            if let Some(loaded) = &mut opening.cached {
                self.filter_blocked(&mut loaded.page);
                let layout = self.geometry.get_untracked();
                let rows = (shell.policy_untracked().content_height() / layout.estimated.max(1.))
                    .ceil() as usize;
                let count = (rows * layout.columns.max(1)).min(loaded.page.items.len());
                self.rows.with(|r| {
                    r.items
                        .extend(loaded.page.items.iter().take(count).cloned().map(Rc::new))
                });
                self.count.set(count);
                self.revision.update(|n| *n += 1);
                self.load.set(FeedLoad::Idle);
            }
            self.prepared_home
                .replace(Some(Recent::new(owner, epoch, (prefs, opening))));
        });
    }
}
