use crate::ui::browse::nsh_host::DesktopTheme;
use std::{cell::RefCell, sync::Arc};

use gpui_kit::{Entity, RenderOnce};
use nsh_core::{JsonValue, element::EngineContext};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};

use super::*;

mod content;
mod title;
mod virtual_list;
use virtual_list::{Live, Pool};
pub use title::TileTitle;
use title::{Caption, Labels, RailMetrics};

type Captions = std::collections::BTreeMap<usize, Caption>;
#[cfg(all(test, feature = "playback-test"))]
mod tests;

#[derive(Clone)]
pub struct CardFocus<K>(Rc<RefCell<Vec<(K, gpui::WeakFocusHandle)>>>);

impl<K> Default for CardFocus<K> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<K: Eq> CardFocus<K> {
    pub fn handle(&self, key: K, cx: &App) -> gpui::FocusHandle {
        let mut handles = self.0.borrow_mut();
        if let Some(focus) = handles
            .iter()
            .find(|(k, _)| k == &key)
            .and_then(|(_, focus)| focus.upgrade())
        {
            return focus;
        }
        handles.retain(|(_, focus)| focus.upgrade().is_some());
        let focus = cx.focus_handle().tab_stop(true);
        handles.push((key, focus.downgrade()));
        focus
    }
}

#[derive(Clone)]
pub struct Region {
    id: ElementId,
    labels: Rc<RefCell<Labels>>,
    fixed_rows: bool,
    live: Option<Live>,
    #[cfg(feature = "playback-test")]
    reference: bool,
}

impl Region {
    pub fn new(id: impl Into<ElementId>, _cx: &App) -> Self {
        Self {
            id: id.into(),
            labels: Rc::default(),
            fixed_rows: false,
            live: None,
            #[cfg(feature = "playback-test")]
            reference: crate::gallery::probe::reference(_cx),
        }
    }

    pub fn media_rows(id: impl Into<ElementId>, layout: crate::ui::page::MediaLayout, cx: &App) -> Self {
        Self {
            fixed_rows: layout == crate::ui::page::MediaLayout::List,
            ..Self::new(id, cx)
        }
    }

    pub fn is_reference(&self) -> bool {
        #[cfg(feature = "playback-test")]
        return self.reference;
        #[cfg(not(feature = "playback-test"))]
        false
    }

    pub fn title(&self, index: usize) -> TileTitle {
        TileTitle {
            index: self.live.as_ref().map_or(index, |live| live.index(index)),
            labels: (!self.is_reference()).then(|| self.labels.clone()),
            ..Default::default()
        }
    }

    pub fn rail(
        &self,
        left: Pixels,
        width: f32,
        height: Option<Pixels>,
        gap: f32,
        cards: Vec<AnyElement>,
    ) -> impl IntoElement + use<> {
        let layout = Layout::Rail {
            left: left.into(),
            width,
            height: height.map(f32::from),
            gap,
            count: cards.len(),
        };
        self.clone().host(layout, cards)
    }

    fn host(self, layout: Layout, cards: Vec<AnyElement>) -> Host {
        Host {
            id: self.id,
            layout,
            cards,
            titles: self.labels.take(),
            live: self.live,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Layout {
    Viewport,
    Grid {
        columns: u16,
        gap: f32,
        heights: Vec<f32>,
        measure_width: Option<Pixels>,
        row_gap: f32,
        count: usize,
    },
    Rail {
        left: f32,
        width: f32,
        height: Option<f32>,
        gap: f32,
        count: usize,
    },
}

impl VisibleRows<'_> {
    pub fn render_region(
        &self,
        region: Region,
        card: impl FnMut(usize, Pixels) -> AnyElement,
    ) -> Vec<AnyElement> {
        self.render_cards(region, None, card)
    }

    fn render_cards(
        &self,
        region: Region,
        measure_width: Option<Pixels>,
        mut card: impl FnMut(usize, Pixels) -> AnyElement,
    ) -> Vec<AnyElement> {
        self.render_content(region, measure_width, |index, height, _| card(index, height))
    }

    pub fn render_titles(
        &self,
        region: Region,
        card: impl FnMut(usize, Pixels, &mut TileTitle) -> AnyElement,
    ) -> Vec<AnyElement> {
        self.render_content(region, None, card)
    }

    fn render_content(
        &self,
        region: Region,
        measure_width: Option<Pixels>,
        mut card: impl FnMut(usize, Pixels, &mut TileTitle) -> AnyElement,
    ) -> Vec<AnyElement> {
        if region.is_reference() {
            return self.render_with_height(|i, h| card(i, h, &mut TileTitle::default()));
        }
        if self.rows.is_empty() {
            return Vec::new();
        }
        let first = self.rows.start;
        let columns = usize::from(self.grid.columns);
        let heights = self
            .rows
            .clone()
            .map(|r| f32::from(self.layout.row(r).height))
            .collect();
        let row_gap = if self.rows.len() > 1 {
            self.layout.row(first + 1).offset
                - self.layout.row(first).offset
                - self.layout.row(first).height
        } else {
            px(0.)
        };
        let cards = self
            .card_range()
            .enumerate()
            .map(|(position, index)| {
                card(index, self.layout.row(index / columns).height, &mut region.title(position))
            })
            .collect::<Vec<_>>();
        let layout = Layout::Grid {
            columns: self.grid.columns,
            gap: self.grid.gap,
            heights,
            measure_width: measure_width.filter(|_| !region.fixed_rows),
            row_gap: row_gap.into(),
            count: cards.len(),
        };
        let top = self.layout.row(first).offset;
        let last = self.layout.row(self.rows.end - 1);
        let height = last.offset - top + last.height;
        let host = region.host(layout, cards);
        vec![div().w_full().h(height).flex_none().child(host).into_any_element()]
    }
}

impl CardGrid {
    pub fn region(
        self,
        region: Region,
        row_gap: Pixels,
        items: impl IntoIterator<Item = AnyElement>,
    ) -> Div {
        if region.is_reference() {
            return div().child(self.container().id(region.id).gap_y(row_gap).children(items));
        }
        let cards = items.into_iter().collect::<Vec<_>>();
        if cards.is_empty() {
            return div();
        }
        let layout = Layout::Grid {
            columns: self.columns,
            gap: self.gap,
            heights: Vec::new(),
            measure_width: Some(px((self.width + self.gap) * f32::from(self.columns) - self.gap)),
            row_gap: row_gap.into(),
            count: cards.len(),
        };
        div().w_full().min_w_0().flex_none().child(region.host(layout, cards))
    }

    pub fn region_items<
        V: 'static,
        F: Fn(&mut V, usize, &mut TileTitle, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        self,
        region: Region,
        count: usize,
        height: Pixels,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> impl IntoElement + use<V, F> {
        self.region_items_with_row_gap(region, count, height, px(self.gap), cx, item)
    }

    pub fn region_items_with_row_gap<
        V: 'static,
        F: Fn(&mut V, usize, &mut TileTitle, &gpui_kit::Context<V>) -> Option<AnyElement> + 'static,
    >(
        self,
        region: Region,
        count: usize,
        height: Pixels,
        row_gap: Pixels,
        cx: &gpui_kit::Context<V>,
        item: F,
    ) -> impl IntoElement + use<V, F> {
        let owner = cx.weak_entity();
        self.uniform_rows(count, height, row_gap, move |rows, _, cx| {
            if rows.is_empty() {
                return Vec::new();
            }
            owner
                .update(cx, |view, cx| {
                    rows.render_content(
                        region.clone(),
                        Some(rows.bounds.size.width),
                        |index, _, slot| {
                            item(view, index, slot, cx).unwrap_or_else(|| div().into_any_element())
                        },
                    )
                })
                .unwrap_or_default()
        })
        .with_adjacent_rows()
    }
}

type Cards = Rc<RefCell<Vec<Option<AnyElement>>>>;

#[derive(IntoElement)]
struct Host {
    id: ElementId,
    layout: Layout,
    cards: Vec<AnyElement>,
    titles: Labels,
    live: Option<Live>,
}

#[derive(PartialEq)]
struct Scene {
    viewport: bool,
    horizontal: bool,
    measure_width: Option<Pixels>,
    rail: RailMetrics,
    density: f32,
    rem: Pixels,
    font: gpui::Font,
    text_size: gpui::AbsoluteLength,
    revisions: [u64; app_core::accounts::Purpose::ALL.len()],
}

struct Mounted {
    scene: Scene,
    model: content::Model,
    cards: Cards,
    app: Entity<AppView>,
    theme: DesktopTheme,
    pool: Option<Pool>,
}

impl Mounted {
    fn new(
        scene: Scene,
        frame: Arc<content::Frame>,
        _id: ElementId,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let cards = Cards::default();
        let horizontal = scene.horizontal;
        let model = content::Model::new(frame);
        let pool = scene.viewport.then(Pool::default);
        let theme = DesktopTheme::new(palette(window, cx), f32::from(window.rem_size()) / 14.);
        let app = cx.new(|cx| {
            let mut context = EngineContext::default().with(model.clone()).with(scene.rail);
            if let Some(pool) = pool.as_ref() {
                context = context.with(pool.clone());
            }
            let options = AppOptions {
                context,
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = theme.view(options, window, cx);
            let host = if scene.viewport {
                host.hosted(window)
            } else {
                host.fit_content_height(window)
            }
            .label_ellipsis(if horizontal { "…" } else { "..." })
            .overflow_visible();
            if let Some(width) = scene.measure_width {
                host.measure_components_at(width);
            }
            let cards = cards.clone();
            #[cfg(feature = "playback-test")]
            let entity = cx.entity_id();
            host.register_component(
                content::CARD,
                Rc::new(move |_| {
                    Box::new(Card {
                        index: None,
                        horizontal,
                        cards: cards.clone(),
                        #[cfg(feature = "playback-test")]
                        region: (_id.clone(), entity),
                    })
                }),
            );
            host.on_error(|_| eprintln!("NSH 媒体区域渲染失败"));
            host.load(nsh_platform_gpui::App::Rust(Root::of::<content::Media>()));
            host
        });
        Self { scene, model, cards, app, pool, theme }
    }
}

fn palette(window: &Window, cx: &App) -> Palette {
    if cx.has_global::<ui_core::services::CurrentSettings>() {
        Palette::current(window, cx)
    } else {
        cx.try_global::<Palette>().copied().unwrap_or(Palette::DARK)
    }
}

impl RenderOnce for Host {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = window.text_style();
        let Labels { captions, slots } = self.titles;
        let scene = Scene {
            viewport: matches!(self.layout, Layout::Viewport),
            horizontal: matches!(self.layout, Layout::Rail { .. }),
            measure_width: match self.layout {
                Layout::Grid { measure_width, .. } => measure_width,
                Layout::Rail { left, width, height: None, gap, count } => {
                    Some(px(left + (width + gap) * count as f32 - gap))
                }
                Layout::Rail { .. } | Layout::Viewport => None,
            },
            rail: RailMetrics::new(window),
            density: window.scale_factor(),
            rem: window.rem_size(),
            font: text.font(),
            text_size: text.font_size,
            revisions: app_core::accounts::Purpose::ALL
                .map(|p| ui_core::accounts::AccountChanges::revision(cx, p)),
        };
        window.with_global_id(self.id.clone(), |key, window| {
            window.with_element_state(key, |previous: Option<Mounted>, window| {
                let frame = Arc::new(content::Frame { layout: self.layout, titles: captions });
                let host = previous
                    .filter(|state| {
                        state.scene == scene
                            && state
                                .theme
                                .sync(
                                    &state.app,
                                    palette(window, cx),
                                    f32::from(window.rem_size()) / 14.,
                                    cx,
                                )
                                .is_ok()
                            && state.model.update(&frame, state.app.read(cx))
                    })
                    .unwrap_or_else(|| Mounted::new(scene, frame, self.id, window, cx));
                if let (Some(live), Some(pool)) = (self.live, host.pool.as_ref()) {
                    live.bind(&host.app, pool);
                }
                for slot in slots {
                    host.app.read(cx).bind_slot(&slot);
                }
                host.cards.replace(self.cards.into_iter().map(Some).collect());
                (host.app.clone(), host)
            })
        })
    }
}

struct Card {
    horizontal: bool,
    index: Option<usize>,
    cards: Cards,
    #[cfg(feature = "playback-test")]
    region: (ElementId, gpui::EntityId),
}

impl NativeComponent for Card {
    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        if name == "index" {
            self.index = value.and_then(JsonValue::as_u64).and_then(|i| usize::try_from(i).ok());
        }
    }

    fn takes_pointer(&self) -> bool {
        false
    }

    fn render(&mut self, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> {
        let element = self.cards.borrow_mut().get_mut(self.index?)?.take()?;
        #[cfg(feature = "playback-test")]
        crate::gallery::probe::enter_region(&self.region, _window, _cx);
        let frame = div().size_full();
        let frame = if self.horizontal {
            frame.flex()
        } else {
            frame.grid().grid_cols(1)
        };
        Some(frame.child(element).into_any_element())
    }
}
