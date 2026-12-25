use std::sync::Arc;

use nsh_platform_gpui::ContentSlot;

use super::*;

#[derive(Clone, PartialEq)]
pub(super) struct Caption {
    name: Arc<str>,
    title: String,
    highlights: Vec<Range<usize>>,
    accent: u32,
    size: f32,
    weight: u16,
    line: f32,
    single: bool,
}

impl Caption {
    pub(super) fn content(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;

        let mut parts = Vec::new();
        let mut start = 0;
        for range in &self.highlights {
            if start < range.start {
                parts.push(text(self.title[start..range.start].to_owned()));
            }
            parts.push(text(self.title[range.clone()].to_owned()).text_color(rgb(self.accent)));
            start = range.end;
        }
        let label = if parts.is_empty() {
            text(self.title.clone())
        } else {
            if start < self.title.len() {
                parts.push(text(self.title[start..].to_owned()));
            }
            text("").children(parts)
        };
        let (size, line_height, single_line) = (self.size, self.line, self.single);
        view()
            .native_id(&self.name)
            .pointer_events(PointerEvents::None)
            .absolute()
            .left_0()
            .top_0()
            .w_full()
            .child(ui_nsh_widgets::tile_title(
                label,
                move || ui_nsh_widgets::TitleMetrics { size, line_height, single_line },
                FontWeight(self.weight),
                rgb(0),
            ))
    }
}

#[derive(Default)]
pub struct TileTitle {
    pub(super) index: Option<usize>,
    highlights: Vec<Range<usize>>,
    accent: u32,
    pub(super) label: Option<(Caption, ContentSlot)>,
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
        let Some(index) = self.index else {
            return reference().into_any_element();
        };
        let name: Arc<str> = Arc::from(format!("title-{index}"));
        let slot = ContentSlot::new(name.clone());
        self.label = Some((
            Caption {
                name,
                title: title.to_owned(),
                highlights: std::mem::take(&mut self.highlights),
                accent: self.accent,
                size: tile.title_size.into(),
                weight: tile.title_weight.0 as u16,
                line: tile.title_line.into(),
                single: height == tile.title_line,
            },
            slot.clone(),
        ));
        Label(slot).into_any_element()
    }
}

#[derive(IntoElement)]
struct Label(ContentSlot);

impl RenderOnce for Label {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let ink = window.text_style().color;
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _painted = self.0.paint(bounds, Some(ink), window, cx);
                #[cfg(feature = "playback-test")]
                crate::gallery::probe::paint_title(window, cx, _painted);
            },
        )
        .size_full()
    }
}
