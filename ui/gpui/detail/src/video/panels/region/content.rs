use nsh_core::JsonValue;
use nsh_core::prelude::*;
use ui_nsh_widgets::RelatedStyle;

use super::{Data, Scene, Source, RelatedCardSite, PLACEHOLDER_WIDTHS};

pub(super) const STATUS: &str = "related-status";
pub(super) const PLACEHOLDER: &str = "giligili.loading";
pub(super) const NOTICE: &str = "giligili.notice";
pub(super) const HINT: &str = "giligili.shortcut";

pub(super) const COVER: &str = "giligili.cover";
pub(super) const ACTIONS: &str = "giligili.actions";
pub(super) const BACKGROUND: &str = "giligili.row-fill";
pub(super) const DETAILS: &str = "giligili.season-details";

fn part(name: &str, index: usize) -> NativeView {
    native(name).prop("index", JsonValue::from(index))
}

#[component]
pub(super) fn Recommendations() -> impl IntoElement {
    let Some(scene) = engine_context::<Scene>() else {
        return view();
    };
    let scale = scene.scale;
    let gap = px(7. * scale);
    let columns = scene.site.columns();
    let style = RelatedStyle {
        scale,
        ink: rgb(scene.palette.ink),
        meta: rgb(scene.palette.meta),
        gap: 10.5 * scale,
        inset: 3.5 * scale,
        menu: 0.,
        owner_size: 12.25,
    };
    let card = |index: usize| {
        let (title, subtitle, width, height, details) = match &scene.data {
            Data::Videos(related) => {
                let item = &related.cards[index];
                (item.title.clone(), Some(item.owner.clone()), 96., 54., None)
            }
            Data::Seasons(cards) => {
                let item = &cards[index];
                (
                    item.title.clone(),
                    item.subtitle.clone(),
                    48.,
                    64.,
                    if item.rating_score.is_some() || item.stat.is_some() {
                        Some(22.)
                    } else {
                        item.badge.as_ref().map(|_| 18.)
                    },
                )
            }
            Data::Loading(source) => {
                let height = match source {
                    Source::Videos => 54.,
                    Source::Seasons => 64.,
                };
                return view()
                    .w_full()
                    .flex_none()
                    .p(px(style.inset))
                    .child(part(PLACEHOLDER, index).w_full().h(px(height * scale)));
            }
            _ => unreachable!(),
        };
        let cover = part(COVER, index)
            .w(px(width * scale))
            .h(px(height * scale))
            .flex_none();
        let info = details.map(|height| part(DETAILS, index).w_full().h(px(height * scale)));
        let title = text(title).font_weight(FontWeight(scene.palette.title_weight().0 as u16));
        let subtitle = subtitle.map(|label| {
            text(label)
                .tabular_nums()
                .when(scene.palette.has_wallpaper(), |text| text.font_weight(FontWeight::MEDIUM))
        });
        let row = style
            .row_with_labels(cover, title, subtitle, info)
            .overflow_hidden()
            .test_id(&format!("related-{index}"))
            .when(matches!(scene.data, Data::Videos(_)), |row| row.pr(px(38. * scale)))
            .pointer_events(PointerEvents::None);
        view()
            .w_full()
            .flex_none()
            .p(px(1.))
            .child(part(BACKGROUND, index).absolute().inset_0())
            .child(row)
            .child(part(ACTIONS, index).absolute().inset_0())
    };
    let region = view().w_full().flex_none().gap(gap).children(scene.heading.then(|| {
        let rem = ui_kit::ui::BASE_REM_SIZE * scale;
        view()
            .w_full()
            .flex_none()
            .child(
                text(super::DetailView::RELATED_TITLE)
                    .text_size(px(ui_kit::ui::rem(16.).to_pixels(rem).into()))
                    .line_height(px(ui_kit::ui::rem(24.).to_pixels(rem).into()))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(scene.palette.ink)),
            )
            .children(
                matches!(scene.site, RelatedCardSite::PageSidebar)
                    .then(|| native(HINT).absolute().inset_0()),
            )
    }));
    let body = view().w_full().flex_none().gap(gap);
    let count = match scene.data {
        Data::Notice | Data::Failed(..) => {
            return region.child(
                body.test_id(STATUS)
                    .child(part(NOTICE, 0).w_full().min_h(px(192.)).flex_none()),
            );
        }
        Data::Empty => {
            return region.child(
                body.test_id(STATUS).child(
                    text("暂无相关推荐")
                        .text_size(px(style.owner_size * scale))
                        .tabular_nums()
                        .when(scene.palette.has_wallpaper(), |text| text.font_weight(FontWeight::MEDIUM))
                        .text_color(style.meta),
                ),
            );
        }
        Data::Loading(_) => PLACEHOLDER_WIDTHS.len(),
        _ => scene.data.len(),
    };
    let body = body.when(scene.data.len() == 0, |body| body.test_id(STATUS));
    region.child(if columns == 1 {
        body.children((0..count).map(card))
    } else {
        body.children((0..count).step_by(columns).map(|start| {
            view().flex_row().w_full().flex_none().gap(gap).children(
                (start..start + columns)
                    .map(|i| view().flex_1().min_w_0().children((i < count).then(|| card(i)))),
            )
        }))
    })
}
