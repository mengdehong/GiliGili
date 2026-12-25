mod content;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use app_core::pgc::RelatedSeason;
use gpui_kit::{App, WeakEntity, FocusHandle};
use ui_nsh_widgets::RelatedStatus;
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
    selected: Option<usize>,
    skeleton: nsh_core::Rgba,
    outline: nsh_core::Rgba,
    retry: [f32; 2],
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
            && self.skeleton == other.skeleton
            && self.outline == other.outline
            && self.font == other.font
    }
}

struct Mounted {
    scene: Rc<Scene>,
    selection: Option<usize>,
    app: Entity<AppView>,
}

#[derive(IntoElement)]
struct Region {
    detail: WeakEntity<DetailView>,
    scene: Scene,
}

impl Region {
    fn mount(&self, window: &mut Window, cx: &mut App) -> Mounted {
        let mut scene = self.scene.clone();
        if let Data::Failed(source, ref error) = scene.data
            && error.can_retry()
        {
            let size = window.with_element_namespace("related-retry-measure", |window| {
                retry_button(source).into_any_element().layout_as_root(
                    gpui::size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                    window,
                    cx,
                )
            });
            scene.retry = [size.width.into(), size.height.into()];
        }
        let panel = scene.panel();
        let colors = [
            panel.hover,
            panel.selected_fill(),
            panel.metadata.badge_fill,
            scene.skeleton,
            scene.outline,
        ];
        let selection = scene.selected;
        let scene = Rc::new(scene);
        let app = cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(scene.as_ref().clone()),
                cache: nsh_platform_gpui::CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = AppView::new(options, window, cx)
                .fit_content_height(window)
                .with_host_colors(colors);
            for name in [
                content::ACTIONS,
                content::COVER,
                content::HINT,
                content::ICON,
                content::RETRY,
            ] {
                let detail = self.detail.clone();
                let scene = scene.clone();
                host.register_component(
                    name,
                    Rc::new(move |_| {
                        Box::new(Service {
                            name,
                            detail: detail.clone(),
                            scene: scene.clone(),
                            index: None,
                            selected: false,
                            focus: None,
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
                let mut mounted = previous
                    .filter(|m| m.scene.same(&self.scene))
                    .unwrap_or_else(|| self.mount(window, cx));
                if mounted.selection != self.scene.selected {
                    let value = self.scene.selected.map_or(JsonValue::Null, JsonValue::from);
                    if mounted
                        .app
                        .read(cx)
                        .send_host_event_now(content::SELECTION, value)
                        .is_ok()
                    {
                        mounted.selection = self.scene.selected;
                    } else {
                        mounted = self.mount(window, cx);
                    }
                }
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
mod observe;

fn season_meta(card: &RelatedSeason) -> Option<String> {
    let rating = card.rating_score.map(|score| format!("{score:.1} 分"));
    let stat = card.stat.map(|stat| match stat {
        RelatedSeasonStat::Views(count) => {
            format!("{} 播放", ui::abbreviated_count(count))
        }
        RelatedSeasonStat::Followers(count) => {
            format!("{} 追看", ui::abbreviated_count(count))
        }
    });
    join_metadata([rating, stat])
}

fn retry_button(source: Source) -> Button {
    let id = match source {
        Source::Videos => "retry-page-recommendations",
        Source::Seasons => "retry-season-recommendations",
    };
    ui::button(id, RelatedStatus::RETRY, false).text_center()
}

struct Service {
    name: &'static str,
    detail: WeakEntity<DetailView>,
    scene: Rc<Scene>,
    index: Option<usize>,
    selected: bool,
    focus: Option<FocusHandle>,
}

impl NativeComponent for Service {
    fn parent_focus_ring(&self) -> Option<&FocusHandle> {
        self.focus.as_ref()
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        match name {
            "index" => {
                self.index = value.and_then(JsonValue::as_u64).and_then(|i| usize::try_from(i).ok())
            }
            "selected" => self.selected = value.and_then(JsonValue::as_bool).unwrap_or(false),
            _ => {}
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
            && !matches!(self.name, content::ACTIONS | content::RETRY)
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
        if self.name == content::ICON {
            let login = matches!(&self.scene.data,Data::Failed(_,error) if error.needs_sign_in() && !error.can_retry());
            let (icon, color) = if login {
                (IconName::CircleUser, palette.accent)
            } else {
                (IconName::Inbox, palette.muted)
            };
            return Some(Icon::new(icon).size(px(24.)).text_color(rgb(color)).into_any_element());
        }
        if self.name == content::RETRY {
            let Data::Failed(source, ref error) = self.scene.data else {
                return None;
            };
            if !error.can_retry() {
                return None;
            }
            return self
                .detail
                .update(cx, |_, cx| {
                    retry_button(source)
                        .on_click(cx.listener(move |view, _, _, cx| match source {
                            Source::Videos => view.load_related_videos(cx),
                            Source::Seasons => view.load_season_recommendations(cx),
                        }))
                        .into_any_element()
                })
                .ok();
        }
        let index = self.index?;
        match &self.scene.data {
            Data::Videos(data) => {
                let card = data.cards.get(index)?;
                match self.name {
                    content::COVER => {
                        Some(ui::related_cover(card.cover.as_ref(), window).into_any_element())
                    }
                    content::ACTIONS => self
                        .detail
                        .update(cx, |view, cx| {
                            let selected = self.selected;
                            if selected && view.reveal_related_row.get() {
                                view.related_reveal(card.bvid.clone(), cx)(bounds, window);
                            }
                            let id = format!("related-{}", card.bvid);
                            let (element, focus) = view.related_trigger(id, site, &card.title, cx);
                            self.focus =
                                matches!(site, RelatedCardSite::PageContent(_)).then_some(focus);
                            let element = element
                                .flex()
                                .items_center()
                                .gap_3()
                                .min_w_0()
                                .p_1()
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
                            let (element, focus) = view.related_trigger(
                                format!("related-season-{id}"),
                                site,
                                &card.title,
                                cx,
                            );
                            self.focus = Some(focus);
                            element
                                .size_full()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(SeasonEvent::Open(SeasonLink::Season(id)));
                                }))
                                .into_any_element()
                        })
                        .ok(),
                    _ => None,
                }
            }
            _ => None,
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
            selected,
            skeleton: content::rgba(cx.theme().skeleton.to_rgb()),
            outline: content::rgba(
                if cx.theme().is_dark() {
                    gpui::white()
                } else {
                    gpui::black()
                }
                .opacity(0.06)
                .to_rgb(),
            ),
            retry: [0.; 2],
        };
        Some(Region { detail: cx.weak_entity(), scene }.into_any_element())
    }
}
