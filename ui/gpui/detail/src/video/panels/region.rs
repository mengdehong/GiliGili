mod content;
#[cfg(test)]
mod tests;

use std::{cell::Cell, rc::Rc};

use app_core::pgc::RelatedSeason;
use gpui_kit::{App, WeakEntity};
use nsh_core::{JsonValue, element::EngineContext};
use nsh_platform_gpui::{AppOptions, AppView, NativeComponent, Root};

use super::*;
use super::super::RelatedVideos;

#[derive(Clone)]
enum Data {
    Videos(Arc<RelatedVideos>),
    Seasons(Arc<[RelatedSeason]>),
    Loading(Source),
    Failed(Source, RequestError),
    Empty,
    Notice,
}

impl Data {
    fn len(&self) -> usize {
        match self {
            Self::Videos(data) => data.cards.len(),
            Self::Seasons(data) => data.len(),
            _ => 0,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Videos(a), Self::Videos(b)) => Arc::ptr_eq(a, b),
            (Self::Seasons(a), Self::Seasons(b)) => Arc::ptr_eq(a, b),
            (Self::Loading(a), Self::Loading(b)) => a == b,
            (Self::Failed(a, x), Self::Failed(b, y)) => {
                a == b
                    && x.can_retry() == y.can_retry()
                    && x.needs_sign_in() == y.needs_sign_in()
                    && x.to_string() == y.to_string()
            }
            (Self::Empty, Self::Empty) | (Self::Notice, Self::Notice) => true,
            _ => false,
        }
    }
}

#[derive(Clone)]
struct Scene {
    data: Data,
    site: RelatedCardSite,
    heading: bool,
    palette: Palette,
    scale: f32,
    density: f32,
    font: gpui::Font,
}

impl Scene {
    fn same(&self, other: &Self) -> bool {
        self.data.same(&other.data)
            && self.site.columns() == other.site.columns()
            && std::mem::discriminant(&self.site) == std::mem::discriminant(&other.site)
            && self.heading == other.heading
            && self.palette == other.palette
            && self.scale == other.scale
            && self.density == other.density
            && self.font == other.font
    }
}

struct Mounted {
    scene: Rc<Scene>,
    selection: Rc<Cell<Option<usize>>>,
    app: Entity<AppView>,
}

#[derive(IntoElement)]
struct Region {
    detail: WeakEntity<DetailView>,
    selected: Option<usize>,
    scene: Scene,
}

impl Region {
    fn mount(&self, window: &mut Window, cx: &mut App) -> Mounted {
        let scene = Rc::new(self.scene.clone());
        let selection = Rc::new(Cell::new(self.selected));
        let detail = self.detail.clone();
        let app = cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(self.scene.clone()),
                cache: nsh_platform_gpui::CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = AppView::new(options, window, cx).fit_content_height(window);
            for name in [
                content::ACTIONS,
                content::BACKGROUND,
                content::COVER,
                content::DETAILS,
                content::HINT,
                content::PLACEHOLDER,
                content::NOTICE,
            ] {
                let detail = detail.clone();
                let scene = scene.clone();
                let selection = selection.clone();
                host.register_component(
                    name,
                    Rc::new(move |context| {
                        Box::new(Service {
                            context,
                            selection: selection.clone(),
                            measured: Default::default(),
                            name,
                            detail: detail.clone(),
                            scene: scene.clone(),
                            index: None,
                        })
                    }),
                );
            }
            host.on_error(|_| eprintln!("相关推荐区域的 NSH 应用发生错误"));
            host.load(nsh_platform_gpui::App::Rust(Root::of::<content::Recommendations>()));
            host
        });
        Mounted { scene, selection, app }
    }
}

impl gpui_kit::RenderOnce for Region {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ("recommendations", self.detail.entity_id());
        let app = window.with_global_id(key.into(), |id, window| {
            window.with_element_state(id, |previous: Option<Mounted>, window| {
                let mounted = previous
                    .filter(|m| m.scene.same(&self.scene))
                    .unwrap_or_else(|| self.mount(window, cx));
                mounted.selection.set(self.selected);
                (mounted.app.clone(), mounted)
            })
        });
        let frame = div().min_w_0().w_full().flex_none().child(app.clone());
        #[cfg(feature = "playback-test")]
        if cx.has_global::<crate::playback_test::RelatedRows>() {
            return self.observe(frame, app);
        }
        frame
    }
}

#[cfg(feature = "playback-test")]
impl Region {
    fn observe(self, frame: Div, app: Entity<AppView>) -> Div {
        use crate::playback_test::{RelatedRows, RelatedTarget};
        let data = self.scene.data;
        frame.on_children_prepainted(move |children, _, cx| {
            let Some(bounds) = children.first() else {
                return;
            };
            if app
                .read(cx)
                .content_height()
                .is_none_or(|h| px(h.0) != bounds.size.height)
            {
                return;
            }
            let mut rows = vec![None; data.len()];
            let mut status = None;
            app.read(cx).visit_element_bounds(|id, bounds| {
                if id == content::STATUS {
                    status = Some(bounds);
                } else if let Some(index) =
                    id.strip_prefix("related-").and_then(|i| i.parse::<usize>().ok())
                    && let Some(slot) = rows.get_mut(index)
                {
                    let target = match &data {
                        Data::Videos(data) => RelatedTarget::Video(data.cards[index].bvid.clone()),
                        Data::Seasons(cards) => RelatedTarget::Season(cards[index].season_id),
                        _ => return,
                    };
                    *slot = Some((target, bounds));
                }
            });
            let Some(rows) = rows.into_iter().collect::<Option<Vec<_>>>() else {
                return;
            };
            let sample = cx.global_mut::<RelatedRows>();
            if sample.expected_cards.is_some() {
                return;
            }
            if !sample.app_views.contains(&app.entity_id()) {
                sample.app_views.push(app.entity_id());
            }
            sample.wrong_renderer |= sample.reference;
            sample.status = status;
            sample.rows = rows;
        })
    }
}

struct Service {
    name: &'static str,
    detail: WeakEntity<DetailView>,
    scene: Rc<Scene>,
    selection: Rc<Cell<Option<usize>>>,
    index: Option<usize>,
    context: nsh_platform_gpui::ComponentContext,
    measured: Rc<Cell<Option<gpui::Size<Pixels>>>>,
}

impl NativeComponent for Service {
    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        if name == "index" {
            self.index = value.and_then(JsonValue::as_u64).and_then(|i| usize::try_from(i).ok());
        }
    }

    fn takes_pointer(&self) -> bool {
        false
    }

    fn render_in(
        &mut self,
        bounds: gpui::Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !bounds.intersects(&window.content_mask().bounds)
            && !matches!(self.name, content::ACTIONS | content::NOTICE)
            && !(self.name == content::COVER && ui::cover_in_range(bounds, window, cx))
        {
            return None;
        }
        let palette = self.scene.palette;
        let site = self.scene.site;
        if self.name == content::HINT {
            return self
                .detail
                .update(cx, |view, cx| {
                    div()
                        .relative()
                        .size_full()
                        .children(view.related_hint(cx))
                        .into_any_element()
                })
                .ok();
        }
        let index = self.index?;
        if self.name == content::BACKGROUND {
            let selected = self.selection.get() == Some(index);
            let background = div()
                .id("row-fill")
                .size_full()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.accent).opacity(0.));
            return Some(related_fill(background, palette, selected).into_any_element());
        }
        match &self.scene.data {
            Data::Loading(source) => {
                let width = *PLACEHOLDER_WIDTHS.get(index)?;
                let cover = match source {
                    Source::Videos => ui::related_cover(None, window),
                    Source::Seasons => div().w(ui::rem(48.)).h(ui::rem(64.)).rounded_md(),
                };
                Some(
                    ui::player::shell::loading_row(cover, [width, 0.4], cx)
                        .items_center()
                        .size_full()
                        .into_any_element(),
                )
            }
            Data::Notice | Data::Failed(..) => {
                let notice = match &self.scene.data {
                    Data::Failed(source, error) => self
                        .detail
                        .update(cx, |view, cx| view.related_error(*source, palette, error, cx))
                        .ok()?,
                    _ => ui::notice(palette, "暂无相关推荐", None),
                };
                let context = self.context.clone();
                let measured = self.measured.clone();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .size_full()
                        .child(notice.flex_none())
                        .on_children_prepainted(move |children, _, _| {
                            if let Some(child) = children.first()
                                && measured.replace(Some(child.size)) != Some(child.size)
                            {
                                context.set_size(child.size.width.into(), child.size.height.into());
                            }
                        })
                        .into_any_element(),
                )
            }
            Data::Empty => None,
            Data::Videos(data) => {
                let card = data.cards.get(index)?;
                match self.name {
                    content::COVER => {
                        Some(ui::related_cover(card.cover.as_ref(), window).into_any_element())
                    }
                    content::ACTIONS => self
                        .detail
                        .update(cx, |view, cx| {
                            let selected = self.selection.get() == Some(index);
                            if selected && view.reveal_related_row.get() {
                                view.related_reveal(card.bvid.clone(), cx)(bounds, window);
                            }
                            let element = view
                                .related_control(format!("related-{}", card.bvid), site, cx)
                                .pr(ui::rem(38.))
                                .size_full();
                            view.related_actions(element, card, site, selected, cx)
                        })
                        .ok(),
                    _ => None,
                }
            }
            Data::Seasons(cards) => {
                let card = cards.get(index)?;
                let id = card.season_id;
                match self.name {
                    content::COVER => {
                        let width = ui::rem(48.).to_pixels(window.rem_size());
                        let height = ui::rem(64.).to_pixels(window.rem_size());
                        let size = ui::cover_size(width, height, window.scale_factor());
                        Some(
                            div()
                                .relative()
                                .w(width)
                                .h(height)
                                .flex_none()
                                .rounded_md()
                                .overflow_hidden()
                                .child(ui::sized_cover_with_radius(card.cover.as_ref(), size, px(6.)))
                                .into_any_element(),
                        )
                    }
                    content::ACTIONS => self
                        .detail
                        .update(cx, |view, cx| {
                            view.related_input(format!("related-season-{id}"), site, cx)
                                .size_full()
                                .focus_visible(move |row| row.border_color(rgb(palette.accent)))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(SeasonEvent::Open(SeasonLink::Season(id)));
                                }))
                                .into_any_element()
                        })
                        .ok(),
                    content::DETAILS => self
                        .detail
                        .read_with(cx, |view, _| {
                            let rating = card.rating_score.map(|score| format!("{score:.1} 分"));
                            let stat = card.stat.map(|stat| match stat {
                                RelatedSeasonStat::Views(count) => {
                                    format!("{} 播放", ui::abbreviated_count(count))
                                }
                                RelatedSeasonStat::Followers(count) => {
                                    format!("{} 追看", ui::abbreviated_count(count))
                                }
                            });
                            let meta = join_metadata([rating, stat]);
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .children(
                                    card.badge
                                        .as_ref()
                                        .map(|badge| ui::badge(palette, badge.clone(), None, false)),
                                )
                                .children(meta.map(|text| {
                                    view.video_caption(&text)
                                        .text_color(rgb(palette.meta))
                                        .min_w_0()
                                        .truncate()
                                }))
                                .into_any_element()
                        })
                        .ok(),
                    _ => None,
                }
            }
        }
    }
}

impl DetailView {
    pub(super) fn related_region(
        &self,
        site: RelatedCardSite,
        heading: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        #[cfg(feature = "playback-test")]
        if cx
            .try_global::<crate::playback_test::RelatedRows>()
            .is_some_and(|sample| sample.reference)
        {
            return self
                .reference_related(site, heading, window, cx)
                .map(IntoElement::into_any_element);
        }
        let player = matches!(site, RelatedCardSite::PlayerSidebar);
        let fallback = || {
            player.then_some(if matches!(self.detail, Load::Loading) {
                Data::Loading(Source::Videos)
            } else {
                Data::Notice
            })
        };
        let data = if let Some(season) = self.mode.season() {
            match &season.recommendations {
                _ if season.is_course() => fallback()?,
                SeasonRecommendations::Pending => fallback()?,
                SeasonRecommendations::Loading { .. } => Data::Loading(Source::Seasons),
                SeasonRecommendations::Failed(error) => Data::Failed(Source::Seasons, error.clone()),
                SeasonRecommendations::Ready { cards } if cards.is_empty() => Data::Empty,
                SeasonRecommendations::Ready { cards } => Data::Seasons(cards.clone()),
            }
        } else {
            match &self.tools.related {
                None => fallback()?,
                Some(Load::Loading) => Data::Loading(Source::Videos),
                Some(Load::Failed(error)) => Data::Failed(Source::Videos, error.clone()),
                Some(Load::Ready(related)) if related.cards.is_empty() => {
                    if player {
                        Data::Notice
                    } else {
                        Data::Empty
                    }
                }
                Some(Load::Ready(related)) => Data::Videos(related.clone()),
            }
        };
        let selected = match &data {
            Data::Videos(items) => self.selected_video(&items.cards, site, window),
            _ => None,
        };
        let scene = Scene {
            data,
            site,
            heading,
            palette: site.palette(self.palette),
            scale: ui::scale(window),
            density: window.scale_factor(),
            font: window.text_style().font(),
        };
        Some(Region { detail: cx.weak_entity(), scene, selected }.into_any_element())
    }
}
