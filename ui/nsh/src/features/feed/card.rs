use super::*;
use crate::kit::media::{TileState, VideoCover, VideoTile};
impl Browser {
    pub(super) fn card(self, at: Position, directory: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(at.index()));
        let ranked = move || self.route.with(Browse::tab) == Some(Home::Ranking);
        let read = move || {
            self.revision.get();
            let index = at.index();
            self.rows.with(|r| r.items.get(index).cloned())
        };
        if directory {
            return social::tile(self, at, read, focused);
        }
        let geo = self.geometry;
        let width = move || {
            let display = ctx.get().viewport.width.0 * pixel_ratio() / geo.get().columns as f32;
            if display <= 352. {
                352
            } else if display <= 480. {
                480
            } else {
                640
            }
        };
        let cover = VideoCover::new(ctx, move || {
            let Some(card) = read() else {
                return Default::default();
            };
            let cover = catalog::cover_url(card.cover.as_deref(), width(), geo.get().portrait);
            let mut item = video_item(&card, cover);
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
            ctx.get().card_shows_overflow_button()
                && !self.route.with(|r| matches!(r, Browse::History(_)))
                && read().is_some_and(|c| matches!(c.target, Target::Online(_)))
        };
        VideoTile {
            cover,
            metrics: computed(move || geo.get().metrics),
        }
        .grid(
            move || at.index(),
            move || TileState {
                focused: focused(),
                ranked: ranked(),
                editing: self.history.editing.get(),
                has_menu: has_menu(),
            },
            move || {
                self.shell.note_touch_input();
                self.show(at.index())
            },
            move || {
                self.shell.note_touch_input();
                self.options(at.index())
            },
        )
    }
}
