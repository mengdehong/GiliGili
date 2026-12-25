use nsh_platform_gpui::ContentSlot;

use super::*;
use crate::ui::page::{MediaLayout, GRID_TITLE_LINE};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum PairLayout {
    Rail,
    Row(MediaLayout),
}

#[derive(Clone, PartialEq)]
pub(super) enum Caption {
    Video {
        title: String,
        owner: Option<(String, f32)>,
        highlights: Vec<Range<usize>>,
        accent: u32,
        size: f32,
        weight: u16,
        line: f32,
        single: bool,
    },
    Finished {
        title: String,
        metadata: String,
        lines: [f32; 2],
    },
    Pair {
        layout: PairLayout,
        title: String,
        subtitle: String,
        weight: u16,
        wallpaper: bool,
    },
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct RailMetrics {
    sizes: [f32; 2],
    lines: [f32; 2],
    weight: u16,
    menu: f32,
    grid_line: f32,
}

impl RailMetrics {
    pub(super) fn new(window: &Window) -> Self {
        let text = window.text_style();
        let rem = window.rem_size();
        let sizes = [rem * 0.875, rem * 0.75];
        let lines =
            sizes.map(|size| f32::from(window.pixel_snap(text.line_height.to_pixels(size.into(), rem))));
        Self {
            sizes: sizes.map(f32::from),
            lines,
            weight: text.font_weight.0 as u16,
            menu: crate::ui::rem(22.).to_pixels(rem).into(),
            grid_line: window.pixel_snap(crate::ui::rem(GRID_TITLE_LINE).to_pixels(rem)).into(),
        }
    }
}

fn name(index: usize, secondary: bool) -> String {
    if secondary {
        format!("subtitle-{index}")
    } else {
        format!("title-{index}")
    }
}

impl Caption {
    pub(super) fn snap_lines(&mut self, window: &Window) {
        if let Self::Finished { lines, .. } = self {
            *lines = lines.map(|height| {
                window
                    .pixel_snap(crate::ui::rem(height).to_pixels(window.rem_size()))
                    .into()
            });
        }
    }

    pub(super) fn content(&self, index: usize) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let frame = || {
            view()
                .pointer_events(PointerEvents::None)
                .absolute()
                .left_0()
                .top_0()
                .w_full()
        };
        let primary = frame().native_id(&name(index, false));
        match self {
            Self::Video {
                title,
                owner,
                highlights,
                accent,
                size,
                weight,
                line,
                single,
            } => {
                let mut parts = Vec::new();
                let mut start = 0;
                for range in highlights {
                    if start < range.start {
                        parts.push(text(title[start..range.start].to_owned()));
                    }
                    parts.push(text(title[range.clone()].to_owned()).text_color(rgb(*accent)));
                    start = range.end;
                }
                let label = if parts.is_empty() {
                    text(title.clone())
                } else {
                    if start < title.len() {
                        parts.push(text(title[start..].to_owned()));
                    }
                    text("").children(parts)
                };
                let (size, line_height, single_line) = (*size, *line, *single);
                let primary = primary.child(ui_nsh_widgets::tile_title(
                    label,
                    move || ui_nsh_widgets::TitleMetrics { size, line_height, single_line },
                    FontWeight(*weight),
                    rgb(0),
                ));
                let Some((owner, scale)) = owner else {
                    return primary;
                };
                let scale = *scale;
                let nameplate = ui_nsh_widgets::tile_owner(owner.clone(), move || scale, false, rgb(0))
                    .line_height(px(18. * scale));
                let secondary = frame().native_id(&name(index, true));
                frame().child(primary).child(secondary.child(nameplate))
            }
            Self::Finished { title, metadata, lines } => {
                let metrics = engine_context::<RailMetrics>().unwrap_or_default();
                let (title, metadata) = ui_nsh_widgets::FinishedStyle::labels(
                    title.clone(),
                    metadata.clone(),
                    metrics.sizes,
                    *lines,
                );
                let secondary = frame().native_id(&name(index, true));
                frame().child(primary.child(title)).child(secondary.child(metadata))
            }
            Self::Pair { title, subtitle, weight, wallpaper, layout } => {
                let metrics = engine_context::<RailMetrics>().unwrap_or_default();
                let style = ui_nsh_widgets::RailStyle {
                    title_size: metrics.sizes[0],
                    title_lines: if *layout == PairLayout::Rail { 1 } else { 2 },
                    title_weight: Some(*weight),
                    subtitle_size: metrics.sizes[1],
                    gap: 0.,
                };
                let line = if *layout == PairLayout::Row(MediaLayout::Grid) {
                    metrics.grid_line
                } else {
                    metrics.lines[0]
                };
                let title = style.title(title.clone(), rgb(0)).line_height(px(line));
                let subtitle = style
                    .subtitle(subtitle.clone(), rgb(0))
                    .font_weight(if *wallpaper {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight(metrics.weight)
                    })
                    .line_height(px(metrics.lines[1]));
                let secondary = frame().native_id(&name(index, true));
                let secondary = if *layout == PairLayout::Rail {
                    secondary.pr(px(metrics.menu))
                } else {
                    secondary
                };
                frame().child(primary.child(title)).child(secondary.child(subtitle))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Labels {
    pub(super) captions: Captions,
    pub(super) slots: Vec<ContentSlot>,
}

#[derive(Default)]
pub struct TileTitle {
    pub(super) index: usize,
    pub(super) labels: Option<Rc<RefCell<Labels>>>,
    pub(super) highlights: Vec<Range<usize>>,
    pub(super) accent: u32,
}

impl TileTitle {
    pub fn highlight(&mut self, ranges: Vec<Range<usize>>, accent: u32) -> &mut Self {
        self.highlights = ranges;
        self.accent = accent;
        self
    }

    pub fn render<E: IntoElement>(
        &mut self,
        tile: VideoTile,
        title: &str,
        height: Pixels,
        reference: impl FnOnce() -> E,
    ) -> AnyElement {
        self.video_title(tile, title, height, None, reference)
    }

    pub fn render_with_owner<E: IntoElement>(
        &mut self,
        tile: VideoTile,
        title: &str,
        height: Pixels,
        owner: &str,
        reference: impl FnOnce() -> E,
    ) -> (AnyElement, AnyElement) {
        let title = self.video_title(tile, title, height, Some(owner), reference);
        let owner = match &self.labels {
            Some(labels) => labels.borrow_mut().measured(self.index, true),
            None => owner.to_owned().into_any_element(),
        };
        (title, owner)
    }

    fn video_title<E: IntoElement>(
        &mut self,
        tile: VideoTile,
        title: &str,
        height: Pixels,
        owner: Option<&str>,
        reference: impl FnOnce() -> E,
    ) -> AnyElement {
        let Some(labels) = &self.labels else {
            return reference().into_any_element();
        };
        let mut labels = labels.borrow_mut();
        labels.captions.insert(
            self.index,
            Caption::Video {
                title: title.to_owned(),
                owner: owner.map(|owner| (owner.to_owned(), tile.scale)),
                highlights: std::mem::take(&mut self.highlights),
                accent: self.accent,
                size: tile.title_size.into(),
                weight: tile.title_weight.0 as u16,
                line: tile.title_line.into(),
                single: height == tile.title_line,
            },
        );
        labels.slot(self.index, false, false)
    }

    pub(crate) fn rail_labels(
        &self,
        title: String,
        subtitle: String,
        palette: Palette,
    ) -> (AnyElement, AnyElement) {
        self.pair(title, subtitle, PairLayout::Rail, palette)
    }

    pub fn row_labels(
        &self,
        title: &str,
        subtitle: &str,
        palette: Palette,
        layout: MediaLayout,
    ) -> (AnyElement, AnyElement) {
        self.pair(title.to_owned(), subtitle.to_owned(), PairLayout::Row(layout), palette)
    }

    pub fn finished_labels(
        &self,
        title: &str,
        metadata: String,
        lines: [f32; 2],
    ) -> (AnyElement, AnyElement) {
        let Some(labels) = &self.labels else {
            return (title.to_owned().into_any_element(), metadata.into_any_element());
        };
        let mut labels = labels.borrow_mut();
        let empty = metadata.is_empty();
        labels
            .captions
            .insert(self.index, Caption::Finished { title: title.to_owned(), metadata, lines });
        labels.measured_pair(self.index, empty)
    }

    fn pair(
        &self,
        title: String,
        subtitle: String,
        layout: PairLayout,
        palette: Palette,
    ) -> (AnyElement, AnyElement) {
        let Some(labels) = &self.labels else {
            return (title.into_any_element(), subtitle.into_any_element());
        };
        let mut labels = labels.borrow_mut();
        let empty = subtitle.is_empty();
        labels.captions.insert(
            self.index,
            Caption::Pair {
                title,
                subtitle,
                layout,
                weight: palette.title_weight().0 as u16,
                wallpaper: palette.has_wallpaper(),
            },
        );
        if layout == PairLayout::Rail {
            return (labels.slot(self.index, false, true), labels.slot(self.index, true, true));
        }
        labels.measured_pair(self.index, empty)
    }
}

impl Labels {
    fn measured_pair(&mut self, index: usize, empty: bool) -> (AnyElement, AnyElement) {
        let primary = self.measured(index, false);
        let secondary = if empty {
            div().into_any_element()
        } else {
            self.measured(index, true)
        };
        (primary, secondary)
    }

    fn measured(&mut self, index: usize, secondary: bool) -> AnyElement {
        let slot = ContentSlot::new(name(index, secondary));
        self.slots.push(slot.clone());
        #[cfg(feature = "playback-test")]
        let owner = secondary
            && matches!(self.captions.get(&index),Some(Caption::Video{owner: Some((owner,_)), ..}) if !owner.is_empty());
        slot.label(move |_painted, _window, _cx| {
            #[cfg(feature = "playback-test")]
            crate::gallery::probe::paint_title(
                _window,
                _cx,
                (!secondary).then_some(index),
                owner.then_some(index),
                _painted,
            );
        })
        .into_any_element()
    }

    fn slot(&mut self, index: usize, secondary: bool, single: bool) -> AnyElement {
        let slot = ContentSlot::new(name(index, secondary));
        self.slots.push(slot.clone());
        Label {
            slot,
            single,
            #[cfg(feature = "playback-test")]
            index: (!secondary).then_some(index),
        }
        .into_any_element()
    }
}

#[derive(IntoElement)]
struct Label {
    #[cfg(feature = "playback-test")]
    index: Option<usize>,
    slot: ContentSlot,
    single: bool,
}

impl RenderOnce for Label {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let ink = window.text_style().color;
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _painted = self.slot.paint(bounds, Some(ink), window, cx);
                #[cfg(feature = "playback-test")]
                crate::gallery::probe::paint_title(window, cx, self.index, None, _painted);
            },
        )
        .size_full()
        .when(self.single, |label| label.h(window.pixel_snap(window.line_height())))
    }
}
