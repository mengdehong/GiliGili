use nsh_platform_gpui::ContentSlot;

use super::*;

#[derive(Clone, PartialEq)]
pub(super) enum Caption {
    Video {
        title: String,
        highlights: Vec<Range<usize>>,
        accent: u32,
        size: f32,
        weight: u16,
        line: f32,
        single: bool,
    },
    Rail {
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
                primary.child(ui_nsh_widgets::tile_title(
                    label,
                    move || ui_nsh_widgets::TitleMetrics { size, line_height, single_line },
                    FontWeight(*weight),
                    rgb(0),
                ))
            }
            Self::Rail { title, subtitle, weight, wallpaper } => {
                let metrics = engine_context::<RailMetrics>().unwrap_or_default();
                let style = ui_nsh_widgets::RailStyle {
                    title_size: metrics.sizes[0],
                    title_lines: 1,
                    title_weight: Some(*weight),
                    subtitle_size: metrics.sizes[1],
                    gap: 0.,
                };
                let title = style.title(title.clone(), rgb(0)).line_height(px(metrics.lines[0]));
                let subtitle = style
                    .subtitle(subtitle.clone(), rgb(0))
                    .font_weight(if *wallpaper {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight(metrics.weight)
                    })
                    .line_height(px(metrics.lines[1]));
                frame().child(primary.child(title)).child(
                    frame()
                        .native_id(&name(index, true))
                        .pr(px(metrics.menu))
                        .child(subtitle),
                )
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Labels {
    pub(super) captions: std::collections::BTreeMap<usize, Caption>,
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
        let Some(labels) = &self.labels else {
            return reference().into_any_element();
        };
        let mut labels = labels.borrow_mut();
        labels.captions.insert(
            self.index,
            Caption::Video {
                title: title.to_owned(),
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
        let Some(labels) = &self.labels else {
            return (title.into_any_element(), subtitle.into_any_element());
        };
        let mut labels = labels.borrow_mut();
        labels.captions.insert(
            self.index,
            Caption::Rail {
                title,
                subtitle,
                weight: palette.title_weight().0 as u16,
                wallpaper: palette.has_wallpaper(),
            },
        );
        (labels.slot(self.index, false, true), labels.slot(self.index, true, true))
    }
}

impl Labels {
    fn slot(&mut self, index: usize, secondary: bool, single: bool) -> AnyElement {
        let slot = ContentSlot::new(name(index, secondary));
        self.slots.push(slot.clone());
        Label { slot, single }.into_any_element()
    }
}

#[derive(IntoElement)]
struct Label {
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
                crate::gallery::probe::paint_title(window, cx, _painted);
            },
        )
        .size_full()
        .when(self.single, |label| label.h(window.pixel_snap(window.line_height())))
    }
}
