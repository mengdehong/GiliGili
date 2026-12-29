use super::*;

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
    Live,
    Anime,
    Film,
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
        let content_kind = computed(move || {
            if let Some((uid, section)) = route.with(mine::space::account) {
                PhoneContentKind::SpaceAccount(uid, section)
            } else if route.with(|route| {
                matches!(
                    route,
                    Browse::Live(_, _)
                        if !discovery::personal(route)
                )
            }) {
                PhoneContentKind::Live
            } else if route.get() == Browse::Home(Home::Anime) {
                PhoneContentKind::Anime
            } else if route.get() == Browse::Home(Home::Film) {
                PhoneContentKind::Film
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
                                                        move || b.phone_header(false),
                                                    )
                                                    .otherwise(move || {
                                                        when(
                                                            move || {
                                                                route
                                                                    .with(social::phone_index)
                                                                    .is_some()
                                                            },
                                                            move || b.phone_header(true),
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
                                                        b.phone_content(content_kind.get())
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

    fn phone_content(self, kind: PhoneContentKind) -> View {
        let swipe = move |direction, x| self.swipe(direction, x);
        let surface = if matches!(
            kind,
            PhoneContentKind::Live | PhoneContentKind::Anime | PhoneContentKind::Film
        ) {
            crate::kit::tabs::swipe_over_scroll(self.shell, swipe)
        } else {
            swipe_from(self.shell, swipe)
        };
        surface.flex_1().min_w_0().min_h_0().child(match kind {
            PhoneContentKind::SpaceAccount(uid, section) => {
                untracked(|| self.space.account(self, uid, section))
            }
            PhoneContentKind::Directory => self.grid(true, false),
            PhoneContentKind::Posts => self.grid(false, true),
            PhoneContentKind::Live => self.grid_with_header(false, false, GridHeader::Live),
            PhoneContentKind::Anime => self.grid_with_header(false, false, GridHeader::Anime),
            PhoneContentKind::Film => self.grid_with_header(false, false, GridHeader::Film),
            PhoneContentKind::Feed => self.grid(false, false),
        })
    }

    fn phone_header(self, social: bool) -> View {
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
                    .child(self.phone_tabs(social))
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
