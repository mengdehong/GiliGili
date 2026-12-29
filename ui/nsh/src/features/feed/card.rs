use super::*;
use crate::kit::media::{RowState, TileState, VideoCover, VideoTile};
impl Browser {
    pub(super) fn card(self, at: Position, directory: bool) -> View {
        let index = move || {
            self.history_sections.with(|s| {
                s.as_ref().map_or_else(
                    || Some(self.geometry.get().card_index(at.index())),
                    |g| g.item(at.index()),
                )
            })
        };
        if self.shell.tv || directory {
            return self.video_card(
                move || self.geometry.get().card_index(at.index()),
                Some(at),
                directory,
                false,
            );
        }
        view()
            .w_full()
            .child(dynamic(move || {
                let groups = self.history_sections.get()?;
                let title = groups.heading(at.index(), self.geometry.get().columns)?;
                Some(
                    text(title)
                        .text_color(tokens::INK)
                        .font_weight(tokens::TITLE_WEIGHT)
                        .text_size(px(16.))
                        .h(px(32.))
                        .pl(px(3.)),
                )
            }))
            .child(when(
                move || index().is_some(),
                move || {
                    self.video_card(
                        move || index().unwrap_or(usize::MAX),
                        Some(at),
                        directory,
                        false,
                    )
                },
            ))
    }

    pub(super) fn video_card(
        self,
        index: impl Fn() -> usize + Copy + 'static,
        position: Option<Position>,
        directory: bool,
        preview: bool,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(index()));
        let ranked = move || {
            self.shell.family == UiFamily::Phone
                && self.route.with(Browse::tab) == Some(Home::Ranking)
        };
        let read = move || {
            self.revision.get();
            let index = index();
            self.rows.with(|r| r.items.get(index).cloned())
        };
        if let Some(at) = position
            && directory
        {
            if self.shell.policy_untracked().is_tablet()
                && self.route.with_untracked(filters::users)
            {
                return view().child(dynamic(move || {
                    let card = read()?;
                    Some(
                        filters::user_card(self, card, focused, move || self.show(at.index()))
                            .bind_test_id(move || format!("video-card-{}", at.index())),
                    )
                }));
            }
            let tile = social::tile(self, at, read, focused);
            if ctx.get_untracked().is_tv() {
                return tile;
            }
            let tile = tile.on_long_press(move || {
                if self.follows.selecting.get_untracked() {
                    return;
                }
                if let Some((_, shelf)) = self
                    .route
                    .with_untracked(relations::Follows::relation_route)
                    && let Some(uid) = read().and_then(|c| c.owner_id)
                {
                    self.shell.note_touch_input();
                    self.sheet.set(Some(Sheet::RelationUser(uid, shelf)));
                }
            });
            return view().w_full().child(tile).child(when(
                move || {
                    self.follows.selecting.get()
                        && self
                            .route
                            .with(relations::Follows::relation_route)
                            .is_some()
                },
                move || self.follows.mark(self, at),
            ));
        }
        let geo = self.geometry;
        let metrics = computed(move || geo.get().card_metrics(ctx.get(), index()));
        let cover_size = computed(move || {
            let layout = metrics.get();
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
            if self.route.with(|r| matches!(r, Browse::Live(..)))
                && card.active_live_room().is_some()
            {
                item.badge = self.rows.with(|r| {
                    r.discovery
                        .as_ref()?
                        .badge(self, card.active_live_room()?, index())
                });
            }
            if !ctx.get().is_tv() && self.route.with(library::history) {
                item.history = true;
                item.views = None;
                item.danmaku = None;
                let live_history = self.route.with(discovery::is_history);
                item.badge = history::time(
                    card.viewed_at,
                    live_history || self.history.list_mode.get(),
                    metrics.get().width,
                );
                if live_history && let Some(status @ ("直播中" | "已下播")) = card.badge.as_deref()
                {
                    item.badge = Some(
                        item.badge
                            .map_or_else(|| status.to_owned(), |time| format!("{status} · {time}")),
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
                && read().is_some_and(|c| {
                    matches!(c.target, Target::Online(_))
                        || (self.shell.family == UiFamily::Phone
                            && self.route.with(discovery::active)
                            && c.active_live_room().is_some())
                        || self.rows.with(|r| r.follows.contains_key(&c.target.key()))
                })
        };
        let single = computed(move || {
            self.revision.get();
            let layout = geo.get();
            if let Some(groups) = self.history_sections.get() {
                let row = layout.row(groups.position(index()));
                return self.rows.with(|rows| {
                    row.filter_map(|cell| groups.item(cell))
                        .filter_map(|i| rows.items.get(i))
                        .all(|c| metrics.get().fits_title(&c.display_title()))
                });
            }
            let row = layout.row(index());
            self.rows.with(|rows| {
                if row.end > rows.items.len() {
                    self.count.get();
                }
                rows.items
                    .iter()
                    .skip(row.start)
                    .take(row.len())
                    .all(|c| metrics.get().fits_title(&c.display_title()))
            })
        });
        let tile = VideoTile { cover, metrics };
        if preview {
            return tile.grid(
                index,
                move || TileState {
                    has_menu: has_menu(),
                    single_line: single.get(),
                    ..Default::default()
                },
                || {},
                || {},
                || {},
            );
        }
        let reveal_slot = (!self.in_home_pager()).then(|| {
            let reveal_slot = self.grid_reveal.dynamic_slot();
            effect(move || {
                self.revision.get();
                let idx = index();
                let (width, portrait) = cover_size.get();
                let info = self.rows.with(|rows| {
                    rows.items.get(idx).map(|card| {
                        let url = catalog::cover_url(card.cover.as_deref(), width, portrait);
                        let identity =
                            format!("{}|{}", card.target.key(), url.as_deref().unwrap_or(""));
                        (identity, url.is_some())
                    })
                });
                if let Some((identity, has_cover)) = info {
                    let layout = geo.get_untracked();
                    let cols = layout.columns.max(1);
                    let (row, col) = if layout.featured {
                        if idx == 0 {
                            (0, 0)
                        } else {
                            (1 + (idx - 1) / cols, (idx - 1) % cols)
                        }
                    } else {
                        (idx / cols, idx % cols)
                    };
                    reveal_slot.rebind(row, col, identity, has_cover);
                    self.grid_reveal.flush();
                }
            });
            reveal_slot
        });
        let list_mode = move || {
            self.route.with(|r| {
                (!ctx.get().is_tv()
                    && matches!(r, Browse::Channel(Channel::Following(_)))
                    && self.anime.list_mode.get())
                    || (library::favorites::active(ctx.get(), r) && self.favorites.list_mode.get())
                    || discovery::is_history(r)
                    || (library::uses_rows(ctx.get(), r) && self.history.list_mode.get())
            })
        };
        let history_actions = move || {
            !ctx.get().is_tv()
                && self.route.with(library::history)
                && !self.history.editing.get()
                && !self.cloud_history.selecting.get()
                && read().is_some_and(|c| {
                    matches!(c.target, Target::Online(_))
                        || (self.route.with(|r| matches!(r, Browse::History(_)))
                            && matches!(
                                c.target,
                                Target::Series(_) | Target::TimedSeries(..) | Target::Offline(_)
                            ))
                })
        };
        let is_follow_card = move || {
            read().is_some_and(|c| self.rows.with(|r| r.follows.contains_key(&c.target.key())))
        };
        let is_dismissed = move || {
            read().is_some_and(|c| {
                let key = c.target.key();
                self.dismissed.with(|map| map.contains_key(&key))
            })
        };
        let card = view().w_full().child(
            when(is_dismissed, move || {
                let scale = TypeScale::for_distance(ctx.get().distance);
                view()
                    .w_full()
                    .min_h(px(88.))
                    .px(px(12.))
                    .py(px(12.))
                    .rounded(px(tokens::radius::MD))
                    .bg(tokens::SURFACE)
                    .border_1()
                    .border_color(tokens::hairline)
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .bind_test_id(move || format!("feed-dismissed-{}", index()))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(px(6.))
                            .child(
                                text("已减少类似推荐 ·")
                                    .text_size(px(scale.meta))
                                    .text_color(tokens::MUTED),
                            )
                            .child(
                                view()
                                    .px(px(10.))
                                    .py(px(4.))
                                    .rounded(px(tokens::radius::SM))
                                    .bg(tokens::active_fill_rgba())
                                    .hover(|s| s.bg(tokens::HOVER))
                                    .role(AccessibilityRole::Button)
                                    .label("撤销")
                                    .bind_test_id(move || format!("feed-undo-{}", index()))
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        if let Some(card) = read() {
                                            self.undo_dismiss(card.target.key());
                                        }
                                    })
                                    .child(
                                        text("撤销")
                                            .text_size(px(scale.meta))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens::ACCENT),
                                    ),
                            ),
                    )
            })
            .otherwise(move || {
                let can_open_creator = move || {
                    !self.history.editing.get()
                        && !self.favorites.selecting.get()
                        && !self.watch_later_batch.selecting.get()
                        && !self.cloud_history.selecting.get()
                        && read().is_some_and(|c| c.owner_id.is_some() && !c.owner.is_empty())
                };
                let open_options = move || {
                    self.shell.note_touch_input();
                    self.options(index());
                };
                let open_creator = move || {
                    if let Some(uid) = read().and_then(|c| c.owner_id) {
                        self.shell.note_touch_input();
                        self.focus.set(Focus::Card(index()));
                        self.open(Target::Creator(uid.into()));
                    }
                };
                when(list_mode, move || {
                    when(is_follow_card, move || {
                        self.anime.row_card(self, index, read, focused)
                    })
                    .otherwise(move || {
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
                        .render_with_creator(
                            index,
                            move || RowState {
                                focused: focused(),
                                creator: can_open_creator(),
                                history_actions: history_actions(),
                            },
                            move || {
                                self.shell.note_touch_input();
                                self.show(index())
                            },
                            open_options,
                            open_creator,
                        )
                        .bind_test_id(move || format!("video-card-{}", index()))
                    })
                })
                .otherwise(move || {
                    let room = move || {
                        self.revision.get();
                        let i = index();
                        self.rows.with(|rows| rows.items.get(i)?.active_live_room())
                    };
                    let hold = live_preview::Hold::new(self, room);
                    tile.grid_revealed(
                        index,
                        move || TileState {
                            focused: focused(),
                            ranked: ranked(),
                            editing: ctx.get().is_tv() && self.history.editing.get(),
                            has_menu: has_menu(),
                            creator: can_open_creator(),
                            single_line: single.get(),
                        },
                        move || {
                            self.shell.note_touch_input();
                            self.show(index())
                        },
                        open_options,
                        open_creator,
                        reveal_slot,
                        hold.as_ref()
                            .map(|h| h as &dyn crate::kit::media::CardPreview),
                    )
                })
            }),
        );
        let card = if self.shell.secure_storage && !self.shell.tv {
            card.child(dynamic(move || {
                if list_mode()
                    || self
                        .route
                        .with(|route| library::watch_later(route) || library::history(route))
                    || self.history.editing.get()
                    || self.favorites.selecting.get()
                    || is_dismissed()
                {
                    return None;
                }
                let card = read()?;
                let Target::Online(link) = &card.target else {
                    return None;
                };
                let index = index();
                self.later
                    .button(self, index, &link.id)
                    .map(|button| button.test_id(&format!("watch-later-toggle-{index}")))
            }))
        } else {
            card
        };
        if position.is_none() {
            return card;
        }
        let card = card
            .child(when(
                move || {
                    !ctx.get().is_tv()
                        && self.shell.secure_storage
                        && self.route.with(library::watch_later)
                        && !self.watch_later_batch.selecting.get()
                        && read().is_some_and(|c| matches!(c.target, Target::Online(_)))
                },
                move || {
                    let pending = move || {
                        read().is_some_and(|c| {
                            let key = c.target.key();
                            self.watch_later_removing.with(|keys| keys.contains(&key))
                        })
                    };
                    view()
                        .absolute()
                        .top(px(8.))
                        .right(px(8.))
                        .size(px(26.))
                        .hit_slop(EdgeInsets::all(px(6.)))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_ICON_BG_ALPHA)
                        })
                        .hover(|s| s.bg(tokens::status::DANGER))
                        .active(|s| s.opacity(0.75))
                        .opacity(move || if pending() { 0.45_f32 } else { 1_f32 })
                        .disabled(pending)
                        .role(AccessibilityRole::Button)
                        .label("移出稍后再看")
                        .tooltip(crate::kit::controls::icon_hint("移出稍后再看"))
                        .bind_test_id(move || format!("watch-later-remove-{}", index()))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.remove_watch_later(index());
                        })
                        .child(icon(CLOSE, 13., || {
                            rgb(tokens::player::INK).opacity(tokens::player::COVER_ICON_ALPHA)
                        }))
                },
            ))
            .child(when(
                move || {
                    !ctx.get().is_tv()
                        && self.shell.secure_storage
                        && self.route.with(library::cloud_history)
                        && !(list_mode() && history_actions())
                        && self.cloud_history.can_manage(self)
                        && !self.cloud_history.selecting.get()
                        && read().is_some_and(|c| c.history_key.is_some())
                },
                move || {
                    view()
                        .absolute()
                        .top(px(8.))
                        .right(px(8.))
                        .size(px(26.))
                        .hit_slop(EdgeInsets::all(px(6.)))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_ICON_BG_ALPHA)
                        })
                        .hover(|s| s.bg(tokens::status::DANGER))
                        .active(|s| s.opacity(0.75))
                        .role(AccessibilityRole::Button)
                        .label("删除观看记录")
                        .tooltip(crate::kit::controls::icon_hint("删除观看记录"))
                        .bind_test_id(move || format!("cloud-history-remove-{}", index()))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            if let Some(key) = read().and_then(|c| c.history_key.clone()) {
                                self.cloud_history.delete_single(self, key);
                            }
                        })
                        .child(icon(CLOSE, 13., || {
                            rgb(tokens::player::INK).opacity(tokens::player::COVER_ICON_ALPHA)
                        }))
                },
            ))
            .child(when(
                move || {
                    self.route.with(library::watch_later) && self.watch_later_batch.selecting.get()
                },
                move || self.watch_later_batch.mark(self, index),
            ))
            .child(when(
                move || {
                    self.route.with(library::cloud_history) && self.cloud_history.selecting.get()
                },
                move || self.cloud_history.mark(self, index),
            ));
        if ctx.get_untracked().is_tv() {
            return card;
        }
        card.child(when(
            move || self.history.editing.get(),
            move || self.history.mark(self, index),
        ))
        .child(when(
            move || self.favorites.selecting.get(),
            move || self.favorites.mark(self, index),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn PhoneCards() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            b.route.set(Browse::Home(Home::Recommended));
            let items = (1..=5)
                .map(|id| {
                    let mut card = super::super::tests::sample_page(id).items.remove(0);
                    card.title = if id == 5 {
                        "一个需要折行显示的长标题".repeat(4)
                    } else {
                        format!("短标题{id}")
                    };
                    card.owner = format!("作者{id}");
                    card.owner_id = (id != 2)
                        .then(|| std::num::NonZeroU64::new(id * 100))
                        .flatten();
                    card
                })
                .collect();
            b.display(catalog::Page { items, next: None }.into(), Load::Open);
            view()
                .size_full()
                .child(b.grid(false, false))
                .child(text(move || match b.route.get() {
                    Browse::Creator(query) => format!("space:{}", query.at.uid),
                    _ => "feed".into(),
                }))
        })
    }

    #[test]
    fn phone_recommendations_fit_titles_by_row_and_reflow_on_rotation() -> Result<(), String> {
        let root = windowed_root::<PhoneCards>()
            .app_id("io.github.giligili.phonecards")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        let dir = crate::fixture_root();
        cfg.support_dir = Some(dir.runtime());
        cfg.data_dir = Some(dir.state());
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv":false, "smallest_width_dp":390, "secure_storage":false,
                "offline_replay":true, "files":dir.files(),"cache":dir.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:video-card-4")?;
        let bounds = |ui: &Headless, id: &str| {
            ui.screen()
                .layout(id)?
                .map(|item| item.bounds)
                .ok_or_else(|| id.to_owned())
        };
        let first = bounds(&ui, "id:video-card-0")?;
        let left = bounds(&ui, "id:video-card-1")?;
        let right = bounds(&ui, "id:video-card-2")?;
        let mixed = bounds(&ui, "id:video-card-3")?;
        assert_eq!(first.origin.x, left.origin.x);
        assert!(first.size.width.0 >= left.size.width.0 * 2.);
        assert_eq!(left.origin.y, right.origin.y);
        assert!(right.origin.x > left.origin.x);
        assert!(mixed.size.height.0 > left.size.height.0 + 12.);
        assert_eq!(
            bounds(&ui, "text:作者4")?.origin.y,
            bounds(&ui, "text:作者5")?.origin.y
        );
        assert!(ui.screen().id("id:card-owner-0").is_ok());
        assert!(ui.screen().id("id:card-owner-1").is_err());
        ui.set_viewport(Size {
            width: px(844.),
            height: px(390.),
        })?;
        ui.wait_for("id:video-card-0")?;
        assert_eq!(
            bounds(&ui, "id:video-card-0")?.origin.y,
            bounds(&ui, "id:video-card-1")?.origin.y
        );
        ui.press("text:作者1")?;
        assert!(ui.shows("space:100"));
        Ok(())
    }
}
