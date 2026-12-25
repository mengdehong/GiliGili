use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU64,
    time::Instant,
};

use gpui_kit::{App, Bounds, Div, ElementId, Pixels};

#[derive(Clone, PartialEq)]
pub struct RowTarget {
    pub id: ElementId,
    pub title: String,
    pub subtitle: String,
    pub layout: crate::ui::page::MediaLayout,
    pub menu: bool,
}

#[derive(Clone, Copy, Default)]
pub struct LibraryTools {
    pub list: Option<Bounds<Pixels>>,
    pub batch: Option<Bounds<Pixels>>,
}

impl gpui::Global for LibraryTools {}

impl LibraryTools {
    pub fn track_layout(element: Div) -> Div {
        element.on_children_prepainted(move |bounds, _, cx| {
            if cx.has_global::<Self>() {
                cx.global_mut::<Self>().list = bounds.get(1).copied();
            }
        })
    }

    pub fn track_batch(element: Div, index: Option<usize>) -> Div {
        element.on_children_prepainted(move |bounds, _, cx| {
            if let Some(index) = index
                && cx.has_global::<Self>()
            {
                cx.global_mut::<Self>().batch = bounds.get(index).copied();
            }
        })
    }
}

#[derive(PartialEq)]
pub struct Item<T> {
    pub target: T,
    pub owner: Option<NonZeroU64>,
    pub wallpaper: bool,
    pub bounds: Vec<Bounds<Pixels>>,
    pub selected: bool,
}

struct Reference(bool);

impl gpui::Global for Reference {}

pub fn reference(cx: &App) -> bool {
    cx.try_global::<Reference>().is_some_and(|r| r.0)
}

#[derive(Default)]
struct Painted {
    failed: bool,
    titles: HashSet<usize>,
    owners: HashSet<usize>,
}

#[derive(Default)]
struct Regions {
    require_titles: bool,
    require_owners: bool,
    painted: HashMap<gpui::EntityId, Painted>,
    frame: Option<Instant>,
    hosts: Vec<(ElementId, gpui::EntityId)>,
}

impl gpui::Global for Regions {}

pub fn begin_surfaces(reference: bool, cx: &mut App) {
    cx.set_global(Reference(reference));
    cx.set_global(Regions::default());
}

fn current_host<'a>(window: &gpui::Window, cx: &'a App) -> Option<&'a (ElementId, gpui::EntityId)> {
    cx.try_global::<Regions>()
        .filter(|regions| regions.frame == Some(window.frame_time()))
        .and_then(|regions| regions.hosts.iter().find(|(_, id)| *id == window.current_view()))
}

pub fn current_region(window: &gpui::Window, cx: &App) -> Option<gpui::EntityId> {
    current_host(window, cx).map(|(_, id)| *id)
}

pub fn painted_titles(views: &[gpui::EntityId], count: usize, cx: &App) -> bool {
    let [host] = views else {
        return false;
    };
    cx.try_global::<Regions>()
        .and_then(|regions| regions.painted.get(host))
        .is_some_and(|painted| {
            !painted.failed
                && painted.titles.len() == count
                && (0..count).all(|i| painted.titles.contains(&i))
        })
}

pub(crate) fn enter_region(region: &(ElementId, gpui::EntityId), window: &gpui::Window, cx: &mut App) {
    if !cx.has_global::<Regions>() {
        return;
    }
    let regions = cx.global_mut::<Regions>();
    if regions.frame.replace(window.frame_time()) != Some(window.frame_time()) {
        regions.hosts.clear();
        regions.painted.clear();
    }
    if !regions.hosts.contains(region) {
        regions.hosts.push(region.clone());
    }
}

pub(crate) fn paint_title(
    window: &gpui::Window,
    cx: &mut App,
    index: Option<usize>,
    owner: Option<usize>,
    ok: bool,
) {
    if !cx.has_global::<Regions>() {
        return;
    }
    let regions = cx.global_mut::<Regions>();
    let painted = regions.painted.entry(window.current_view()).or_default();
    painted.failed |= !ok || regions.frame != Some(window.frame_time());
    if let Some(index) = index {
        painted.titles.insert(index);
    }
    if let Some(index) = owner {
        painted.owners.insert(index);
    }
}

pub struct Grid<T> {
    regions: Option<Vec<(ElementId, gpui::EntityId)>>,
    wrong_renderer: bool,
    frame: Option<Instant>,
    items: Vec<Item<T>>,
}

impl<T: 'static> gpui::Global for Grid<T> {}

impl<T: Clone + 'static> Grid<T> {
    pub fn begin(reference: bool, cx: &mut App) {
        cx.set_global(Reference(reference));
        cx.set_global(Self {
            regions: None,
            wrong_renderer: false,
            frame: None,
            items: Vec::new(),
        });
    }

    pub fn begin_regions(reference: bool, cx: &mut App) {
        Self::begin(reference, cx);
        cx.set_global(Regions::default());
        cx.global_mut::<Self>().regions = Some(Vec::new());
    }

    pub fn begin_titles(reference: bool, cx: &mut App) {
        Self::begin_regions(reference, cx);
        cx.global_mut::<Regions>().require_titles = true;
    }

    pub fn begin_owners(reference: bool, cx: &mut App) {
        Self::begin_titles(reference, cx);
        cx.global_mut::<Regions>().require_owners = true;
    }

    pub fn region_count(cx: &App) -> usize {
        cx.global::<Self>().regions.as_ref().map_or(0, Vec::len)
    }

    pub fn painted_title_count(cx: &App) -> usize {
        let Some(regions) = cx.try_global::<Regions>() else {
            return 0;
        };
        cx.global::<Self>()
            .regions
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|(_, id)| regions.painted.get(id))
            .filter(|p| !p.failed)
            .map(|p| p.titles.len())
            .sum()
    }

    pub fn take(cx: &mut App) -> Option<(Vec<Item<T>>, bool)> {
        let bad_title = cx.try_global::<Regions>().is_some_and(|regions| {
            regions.require_titles
                && if reference(cx) {
                    !regions.painted.is_empty()
                } else {
                    cx.global::<Self>().regions.as_ref().is_none_or(|hosts| {
                        hosts.is_empty()
                            || hosts.iter().any(|(_, id)| {
                                regions.painted.get(id).is_none_or(|painted| {
                                    painted.failed
                                        || painted.titles.is_empty()
                                        || (regions.require_owners
                                            && painted.owners.is_disjoint(&painted.titles))
                                })
                            })
                    })
                }
        });
        let grid = cx.global_mut::<Self>();
        grid.wrong_renderer |= bad_title;
        (!grid.items.is_empty())
            .then(|| (std::mem::take(&mut grid.items), std::mem::take(&mut grid.wrong_renderer)))
    }

    pub fn track(
        element: Div,
        target: &T,
        owner: Option<NonZeroU64>,
        wallpaper: bool,
        selected: bool,
        mounted: bool,
        cx: &App,
    ) -> Div {
        Self::observe(element, target, owner, wallpaper, selected, Some(mounted), cx)
    }

    pub fn track_region(
        element: Div,
        target: &T,
        owner: Option<NonZeroU64>,
        wallpaper: bool,
        selected: bool,
        cx: &App,
    ) -> Div {
        Self::observe(element, target, owner, wallpaper, selected, None, cx)
    }

    fn observe(
        element: Div,
        target: &T,
        owner: Option<NonZeroU64>,
        wallpaper: bool,
        selected: bool,
        legacy: Option<bool>,
        cx: &App,
    ) -> Div {
        if !cx.has_global::<Self>() {
            return element;
        }
        let target = target.clone();
        let reference = reference(cx);
        element.on_children_prepainted(move |bounds, window, cx| {
            let host = current_host(window, cx).cloned();
            let grid = cx.global_mut::<Self>();
            if grid.frame.replace(window.frame_time()) != Some(window.frame_time()) {
                grid.items.clear();
                grid.wrong_renderer = false;
                if let Some(regions) = &mut grid.regions {
                    regions.clear();
                }
            }
            if let Some(regions) = &mut grid.regions {
                grid.wrong_renderer |= legacy.is_some() || reference == host.is_some();
                if let Some(region) = host {
                    if let Some((_, existing)) = regions.iter().find(|(key, _)| *key == region.0) {
                        grid.wrong_renderer |= *existing != region.1;
                    } else {
                        regions.push(region);
                    }
                }
            } else {
                grid.wrong_renderer |= reference == legacy.unwrap_or(false);
            }
            grid.items.push(Item {
                target: target.clone(),
                owner,
                wallpaper,
                bounds: bounds.to_vec(),
                selected,
            });
        })
    }
}
