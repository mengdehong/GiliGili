use std::{num::NonZeroU64, time::Instant};

use gpui_kit::{App, Bounds, Div, Pixels};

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

pub struct Grid<T> {
    wrong_renderer: bool,
    frame: Option<Instant>,
    items: Vec<Item<T>>,
}

impl<T: 'static> gpui::Global for Grid<T> {}

impl<T: Clone + 'static> Grid<T> {
    pub fn begin(reference: bool, cx: &mut App) {
        cx.set_global(Reference(reference));
        cx.set_global(Self {
            wrong_renderer: false,
            frame: None,
            items: Vec::new(),
        });
    }

    pub fn take(cx: &mut App) -> Option<(Vec<Item<T>>, bool)> {
        let grid = cx.global_mut::<Self>();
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
        if !cx.has_global::<Self>() {
            return element;
        }
        let target = target.clone();
        let reference = reference(cx);
        element.on_children_prepainted(move |bounds, window, cx| {
            let grid = cx.global_mut::<Self>();
            if grid.frame.replace(window.frame_time()) != Some(window.frame_time()) {
                grid.items.clear();
                grid.wrong_renderer = false;
            }
            grid.wrong_renderer |= reference == mounted;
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
