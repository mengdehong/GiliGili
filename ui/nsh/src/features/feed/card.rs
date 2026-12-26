use super::*;
use crate::kit::media::{TileState, VideoCover, VideoTile};
impl Browser {
    pub(super) fn card(self, at: Position, directory: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(at.index()));
        let ranked = move || {
            self.shell.family == UiFamily::Phone
                && self.route.with(Browse::tab) == Some(Home::Ranking)
        };
        let read = move || {
            self.revision.get();
            let index = at.index();
            self.rows.with(|r| r.items.get(index).cloned())
        };
        if directory
            && self.shell.policy_untracked().is_tablet()
            && self.route.with_untracked(filters::users)
        {
            return view().child(dynamic(move || {
                let card = read()?;
                let scale = TypeScale::for_distance(ctx.get().distance);
                let bio = card
                    .owner_id
                    .and_then(|uid| self.rows.with(|r| r.bios.get(&uid).cloned()));
                let style = ui_nsh_widgets::UserCard {
                    gap: 10.,
                    line_gap: 3.,
                    name_weight: FontWeight::MEDIUM,
                    name_color: tokens::ACCENT,
                    ..ui_nsh_widgets::UserCard::new(46., scale.body, scale.meta)
                };
                let identity = style
                    .identity(
                        rich::avatar(card.cover.as_deref(), 46.),
                        card.title.clone(),
                        Some(text(card.owner.clone())),
                        bio.map(text),
                        None::<View>,
                    )
                    .flex_1()
                    .accessibility_state(move || selection(focused()))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.show(at.index())
                    });
                let row = crate::kit::focus::focus_chrome(
                    view()
                        .flex_row()
                        .w_full()
                        .items_center()
                        .gap(px(6.))
                        .p(px(10.))
                        .bg(tokens::SURFACE)
                        .child(identity)
                        .children(card.owner_id.map(|uid| self.follows.button(self, uid))),
                    ctx,
                    focused,
                    || false,
                    6.,
                );
                Some(row.bind_test_id(move || format!("video-card-{}", at.index())))
            }));
        }
        if directory {
            return social::tile(self, at, read, focused);
        }
        let geo = self.geometry;
        let cover_size = computed(move || {
            let layout = geo.get();
            let display = layout.width * pixel_ratio();
            let width = if display <= 352. {
                352
            } else if display <= 480. {
                480
            } else {
                640
            };
            (width, layout.portrait)
        });
        let cover = VideoCover::new(ctx, move || {
            let Some(card) = read() else {
                return Default::default();
            };
            let (width, portrait) = cover_size.get();
            let cover = catalog::cover_url(card.cover.as_deref(), width, portrait);
            let mut item = video_item(&card, cover);
            if ctx.get().is_tablet() && self.route.with(library::history) {
                item.history = true;
                if self.history.list_mode.get() {
                    let date = item.badge.take();
                    let progress = ui_model::format::history_duration(item.duration, item.progress);
                    item.owner = [Some(item.owner), date, progress]
                        .into_iter()
                        .flatten()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                }
                if item.progress == Some(app_core::list::Progress::Completed) {
                    item.badge = Some(
                        item.badge
                            .map_or_else(|| "已看完".into(), |date| format!("已看完 · {date}")),
                    );
                }
            }
            if self.shell.family == UiFamily::LargeScreen
                && let Some(tab @ (Home::Anime | Home::Film)) = self.route.with(Browse::tab)
            {
                use app_core::pgc_browse::BrowseKind;
                let kind = if tab == Home::Anime {
                    BrowseKind::Anime
                } else {
                    BrowseKind::Film
                };
                item.owner =
                    ui_model::format::compact_pgc_details(std::slice::from_ref(&card.owner), kind);
            }
            item.fallback = Some(match card.target {
                Target::Creator(at)
                    if matches!(at.shelf, mobile_client::creator::Shelf::List(_)) =>
                {
                    (LIST, card.owner.chars().take(12).collect())
                }
                Target::Creator(_) => (PROFILE, "查看详情".into()),
                Target::Reading(_) => (CHAT, "阅读全文".into()),
                Target::Live(_) => (LIVE, "查看详情".into()),
                _ => (PLAY, "查看详情".into()),
            });
            item
        });
        let has_menu = move || {
            !self.route.with(|r| matches!(r, Browse::History(_)))
                && read().is_some_and(|c| matches!(c.target, Target::Online(_)))
        };
        let single = computed(move || {
            if self.shell.family == UiFamily::Phone {
                return false;
            }
            self.revision.get();
            let layout = geo.get();
            let row = at.index() / layout.columns * layout.columns;
            self.rows.with(|rows| {
                rows.items
                    .iter()
                    .skip(row)
                    .take(layout.columns)
                    .all(|c| layout.metrics.fits_title(&c.display_title()))
            })
        });
        let tile = VideoTile {
            cover,
            metrics: computed(move || geo.get().metrics),
        };
        let list_mode = move || {
            self.route.with(|r| {
                (library::favorites::active(ctx.get(), r) && self.favorites.list_mode.get())
                    || (ctx.get().is_tablet()
                        && library::history(r)
                        && self.history.list_mode.get())
            })
        };
        let card = view().w_full().child(
            when(list_mode, move || {
                crate::kit::media::VideoRow {
                    cover,
                    width: computed(move || {
                        if ctx.get().content_width() < 510. {
                            112.
                        } else {
                            164.
                        }
                    }),
                }
                .render(
                    false,
                    focused,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.show(at.index())
                    },
                )
                .bind_test_id(move || format!("video-card-{}", at.index()))
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.options(at.index());
                })
                .on_context_menu(move |_: &ContextMenuEvent| {
                    self.shell.note_touch_input();
                    self.options(at.index());
                })
            })
            .otherwise(move || {
                tile.grid(
                    move || at.index(),
                    move || TileState {
                        focused: focused(),
                        ranked: ranked(),
                        editing: self.history.editing.get(),
                        has_menu: has_menu(),
                        creator: !self.history.editing.get()
                            && read().is_some_and(|c| c.owner_id.is_some() && !c.owner.is_empty()),
                        single_line: single.get(),
                    },
                    move || {
                        self.shell.note_touch_input();
                        self.show(at.index())
                    },
                    move || {
                        self.shell.note_touch_input();
                        self.options(at.index())
                    },
                    move || {
                        if let Some(uid) = read().and_then(|c| c.owner_id) {
                            self.shell.note_touch_input();
                            self.focus.set(Focus::Card(at.index()));
                            self.open(Target::Creator(uid.into()));
                        }
                    },
                )
            }),
        );
        if !ctx.get_untracked().is_tablet() {
            return card;
        }
        card.child(when(
            move || self.favorites.selecting.get(),
            move || self.favorites.mark(self, at),
        ))
    }
}
