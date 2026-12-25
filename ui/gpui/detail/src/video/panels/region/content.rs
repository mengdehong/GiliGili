use nsh_core::{JsonValue, prelude::*};
use ui_nsh_widgets::{RelatedCard, RelatedMeta, RelatedPanel, RelatedStatus, RelatedStyle};

use super::{Data, RelatedCardSite, Scene, Source, season_meta};

pub(super) const STATUS: &str = "related-status";
pub(super) const HINT: &str = "giligili.shortcut";
pub(super) const COVER: &str = "giligili.cover";
pub(super) const ACTIONS: &str = "giligili.actions";
pub(super) const ICON: &str = "giligili.status-icon";
pub(super) const RETRY: &str = "giligili.retry";
pub(super) const SELECTION: &str = "giligili.related-selection";

pub(super) fn rgba(c: gpui::Rgba) -> Rgba {
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }
}

impl Scene {
    pub(super) fn panel(&self) -> RelatedPanel {
        let p = self.palette;
        let scale = self.scale;
        RelatedPanel {
            style: RelatedStyle::desktop(p.ink, p.meta, scale),
            heading: [16., 24.].map(|value| {
                ui_kit::ui::rem(value)
                    .to_pixels(ui_kit::ui::BASE_REM_SIZE * scale)
                    .into()
            }),
            columns: self.site.columns(),
            title_weight: FontWeight(p.title_weight().0 as u16),
            hover: rgba(p.hover_fill()),
            accent: rgb(p.accent),
            metadata: RelatedMeta {
                scale,
                badge_fill: rgb(p.surface).opacity(p.interface_alpha()),
                badge_ink: rgb(p.muted),
                meta: rgb(p.meta),
                medium: p.has_wallpaper(),
            },
        }
    }
}

#[component]
pub(super) fn Recommendations() -> impl IntoElement {
    let Some(scene) = engine_context::<Scene>() else {
        return view();
    };
    let panel = scene.panel();
    let status = RelatedStatus {
        scale: scene.scale,
        ink: panel.style.ink,
        meta: panel.style.meta,
        muted: rgb(scene.palette.muted),
        wallpaper: panel.metadata.medium,
    };
    let selected = signal(scene.selected);
    on_host_event(SELECTION, move |value| {
        selected.set(value.as_u64().and_then(|n| usize::try_from(n).ok()))
    });
    let body = match &scene.data {
        Data::Videos(_) | Data::Seasons(_) => panel.items(scene.data.len(), |index| {
            let item = match &scene.data {
                Data::Videos(videos) => {
                    let card = &videos.cards[index];
                    RelatedCard::Video {
                        title: card.title.clone(),
                        owner: card.owner.clone(),
                    }
                }
                Data::Seasons(items) => {
                    let card = &items[index];
                    RelatedCard::Season {
                        title: card.title.clone(),
                        subtitle: card.subtitle.clone(),
                        badge: card.badge.clone(),
                        metadata: season_meta(card),
                    }
                }
                _ => unreachable!(),
            };
            let part = |name| native(name).prop("index", JsonValue::from(index));
            let active = move || selected.get() == Some(index);
            panel.card(
                index,
                item,
                active,
                part(COVER),
                part(ACTIONS).prop("selected", move || JsonValue::Bool(active())),
            )
        }),
        Data::Loading(source) => panel.items(RelatedStatus::PLACEHOLDER_WIDTHS.len(), |index| {
            status.loading(index, matches!(source, Source::Seasons), scene.skeleton, scene.outline)
        }),
        Data::Empty => status.empty(),
        Data::Notice => status.panel(native(ICON).size_full(), RelatedStatus::EMPTY, None, None::<View>),
        Data::Failed(_, error) => {
            let message = error.to_string();
            let (title, detail) = if error.can_retry() {
                (RelatedStatus::FAILED.to_owned(), Some(message))
            } else {
                (message.trim_end_matches('。').to_owned(), None)
            };
            let retry = error
                .can_retry()
                .then(|| native(RETRY).w(px(scene.retry[0])).h(px(scene.retry[1])).flex_none());
            status.panel(native(ICON).size_full(), title, detail, retry)
        }
    };
    let hint =
        matches!(scene.site, RelatedCardSite::PageSidebar).then(|| native(HINT).absolute().inset_0());
    panel.render(
        scene.heading,
        hint,
        body.when(scene.data.len() == 0, |view| view.test_id(STATUS)),
    )
}
