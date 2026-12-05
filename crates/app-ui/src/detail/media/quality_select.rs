use gpui_kit::{
    App, Context, Entity, IntoElement, RenderOnce, SharedString, Subscription, WeakEntity, Window,
    component::{
        IndexPath, Sizable,
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    rems, rgb, transparent_black,
};

use super::{DetailView, Palette, SelectedStreams, stream_track, video_quality_label};

#[derive(Clone, PartialEq)]
struct QualityChoice {
    quality: Option<u32>,
    label: SharedString,
}

impl SearchableListItem for QualityChoice {
    type Value = Option<u32>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.quality
    }
}

struct QualityPicker {
    choices: Vec<QualityChoice>,
    select: Entity<SelectState<Vec<QualityChoice>>>,
    _subscription: Subscription,
}

#[derive(IntoElement)]
pub(super) struct QualitySelect {
    choices: Vec<QualityChoice>,
    selected: Option<u32>,
    palette: Palette,
    view: WeakEntity<DetailView>,
}

impl QualitySelect {
    pub(super) fn new(
        streams: &SelectedStreams,
        palette: Palette,
        cx: &Context<DetailView>,
    ) -> Self {
        let selected = streams.fixed_quality();
        let automatic = QualityChoice {
            quality: None,
            label: if selected.is_none() {
                let track = &streams.catalog.video[streams.selection.video];
                format!("自动 · {}", video_quality_label(track)).into()
            } else {
                "自动".into()
            },
        };
        let choices = std::iter::once(automatic)
            .chain(streams.video_qualities().map(|track| QualityChoice {
                quality: Some(track.quality),
                label: video_quality_label(track).to_owned().into(),
            }))
            .collect();
        Self {
            choices,
            selected,
            palette,
            view: cx.weak_entity(),
        }
    }
}

impl RenderOnce for QualitySelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let picker = window.use_keyed_state("stream-quality-picker", cx, |window, cx| {
            let index = self
                .choices
                .iter()
                .position(|choice| choice.quality == self.selected)
                .map(IndexPath::new);
            let select = cx.new(|cx| SelectState::new(self.choices.clone(), index, window, cx));
            let view = self.view;
            let subscription = window.subscribe(&select, cx, move |_, event, window, cx| {
                if let SelectEvent::Confirm(Some(quality)) = event {
                    let _ = view.update(cx, |view, cx| {
                        view.apply_quality_choice(*quality, window, cx);
                    });
                }
            });
            QualityPicker {
                choices: self.choices.clone(),
                select,
                _subscription: subscription,
            }
        });
        let select = picker.read(cx).select.clone();
        if picker.read(cx).choices != self.choices {
            select.update(cx, |select, cx| {
                select.set_items(self.choices.clone(), window, cx);
            });
            picker.update(cx, |picker, _| picker.choices = self.choices);
        }
        if select.read(cx).selected_value() != Some(&self.selected) {
            select.update(cx, |select, cx| {
                select.set_selected_value(&self.selected, window, cx);
            });
        }
        stream_track(div(), self.palette).child(
            div().h_6().w_full().child(
                Select::new(&select)
                    .id("stream-quality-select")
                    .accessibility_label("画质")
                    .small()
                    .menu_max_h(rems(13.))
                    .bg(rgb(self.palette.background))
                    .border_color(transparent_black())
                    .rounded_sm()
                    .text_color(rgb(self.palette.ink)),
            ),
        )
    }
}
