use super::*;

#[derive(Clone, Copy)]
pub struct MediaRail {
    ctx: Memo<UiContext>,
    scroller: ElementRef,
    width: Signal<f32>,
}

impl MediaRail {
    pub fn new(ctx: Memo<UiContext>) -> Self {
        Self {
            ctx,
            scroller: element_ref(),
            width: signal(0_f32),
        }
    }
    fn large(self) -> bool {
        self.ctx.get_untracked().family() == UiFamily::LargeScreen
    }
    fn gap(self) -> f32 {
        if self.large() { design::GUTTER } else { 6. }
    }
    fn inset(self) -> f32 {
        if self.large() { 0. } else { 12. }
    }
    fn style(self) -> ui_nsh_widgets::RailStyle {
        let large = self.large();
        let scale = TypeScale::for_distance(self.ctx.get_untracked().distance);
        ui_nsh_widgets::RailStyle {
            title_size: if large { scale.card_title } else { 13. },
            title_lines: 2,
            title_weight: Some(if large {
                design::CARD_WEIGHT
            } else {
                design::TITLE_WEIGHT
            }),
            subtitle_size: if large { scale.meta } else { 11. },
            gap: if large { design::TITLE_GAP } else { 4. },
        }
    }
    pub fn item_width(self) -> f32 {
        let ctx = self.ctx.get();
        if !self.large() {
            return ((ctx.content_width() - 2. * self.inset()) * 0.41).clamp(112., 182.);
        }
        let width = self.width.get().max(1.);
        let target = if ctx.is_tv() { 238. } else { 204. };
        let visible = (width / target).floor().clamp(1., 7.);
        (width / (visible + 0.2)).clamp(138., 260.) - self.gap()
    }
    pub fn has_controls(self, count: usize) -> bool {
        let width = self.width.get();
        !self.ctx.get().is_tv() && width > 440. && self.extent(count) > width
    }
    fn extent(self, count: usize) -> f32 {
        (count as f32 * (self.item_width() + self.gap()) - self.gap() + 2. * self.inset()).max(0.)
    }
    pub fn page(self, count: usize, current: f32, forward: bool) {
        let width = self.width.get();
        let stride = self.item_width() + self.gap();
        let page = (width / stride).floor().max(1.) * stride;
        let max = (self.extent(count) - width).max(0.);
        self.scroller.scroll_to_offset(
            px((current + if forward { page } else { -page }).clamp(0., max)),
            true,
        );
    }
    pub(crate) fn covers(self, offset: Signal<f32>) -> Memo<std::ops::Range<usize>> {
        computed(move || {
            let width = self.width.get();
            let width = if width > 1. {
                width
            } else {
                self.ctx.get().content_width()
            };
            rail_window(offset.get(), width, self.item_width() + self.gap())
        })
    }

    pub fn visible_columns(self) -> usize {
        let ctx = self.ctx.get_untracked();
        let width = self.width.get_untracked();
        let available = if width > 1. {
            width
        } else {
            ctx.content_width().max(320.)
        };
        let stride = (self.item_width() + self.gap()).max(1.);
        ((available / stride).ceil() as usize + 1).clamp(2, 8)
    }

    pub fn row_height(self) -> f32 {
        let border = 2. * crate::kit::focus::focus_border_width(self.ctx.get());
        (self.item_width() - border) * 9. / 16. + self.style().caption_height() + border
    }

    pub fn placeholder(self) -> View {
        let style = self.style();
        let large = self.large();
        let radius = TileMetrics::cover_radius(large);
        let count = self.visible_columns();
        let bar = |width: f32, height: f32| {
            view()
                .w(relative(width))
                .h(px(height))
                .rounded(px(tokens::radius::XS))
                .bg(tokens::hairline)
        };
        let cards = (0..count).map(move |_| {
            view()
                .flex_none()
                .w(move || px(self.item_width()))
                .gap(px(style.gap))
                .child(
                    view()
                        .w_full()
                        .aspect_ratio(16. / 9.)
                        .rounded(px(radius))
                        .bg(tokens::RAISED),
                )
                .child(
                    view()
                        .w_full()
                        .h(px(style.title_height()))
                        .justify_evenly()
                        .child(bar(0.88, style.title_size * 0.78))
                        .child(bar(0.62, style.title_size * 0.78)),
                )
                .child(
                    view()
                        .w_full()
                        .h(px(style.metadata_height()))
                        .justify_center()
                        .child(bar(0.45, style.subtitle_size * 0.85)),
                )
        });
        view()
            .w_full()
            .overflow_hidden()
            .h(move || px(self.row_height()))
            .on_layout(move |bounds: &Bounds<Points>| self.width.set(bounds.size.width.0))
            .child(ui_nsh_widgets::MediaRail::strip(self.gap(), cards).px(px(self.inset())))
            .map(crate::kit::transition::skeleton_pulse(self.ctx))
    }

    pub fn row(
        self,
        id: &str,
        initial: f32,
        track: impl Fn(f32) + 'static,
        drag: impl Fn() + 'static,
        items: impl IntoIterator<Item = View>,
    ) -> Scroll {
        ui_nsh_widgets::MediaRail::scroll(&self.scroller, initial, track, drag)
            .on_layout(move |bounds: &Bounds<Points>| self.width.set(bounds.size.width.0))
            .h(move || px(self.row_height()))
            .test_id(id)
            .child(ui_nsh_widgets::MediaRail::strip(self.gap(), items).px(px(self.inset())))
    }

    pub fn item(
        self,
        id: &str,
        video: Video,
        more: Option<impl Fn() + Copy + 'static>,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        self.item_revealed(id, video, more, focused, press, None)
    }

    pub(crate) fn item_revealed(
        self,
        id: &str,
        video: Video,
        more: Option<impl Fn() + Copy + 'static>,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
        observed: Option<(RevealSlot, Memo<bool>)>,
    ) -> View {
        let reveal = observed.map(|(slot, _)| slot);
        let visible = observed.map(|(_, visible)| visible);
        let ctx = self.ctx;
        let large = self.large();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let style = self.style();
        let owner = video.owner.clone();
        let watched = video
            .watched(true)
            .or_else(|| video.history.then(|| "刚刚开始".to_owned()))
            .map(|text| {
                let color = if video.finished() {
                    tokens::status::SUCCESS
                } else {
                    tokens::MUTED
                };
                (text, color)
            });
        let title = video.title.clone();
        let summary = video.summary();
        let views = video.views;
        let video = Rc::new(video);
        let cover = VideoCover {
            ctx,
            data: computed(move || video.clone()),
        };
        let policy = ctx.get_untracked();
        let action = more
            .filter(|_| policy.card_shows_overflow_button() || policy.is_tv())
            .map(|open| {
                view()
                    .w(px(26.))
                    .h(px(22.))
                    .items_center()
                    .justify_center()
                    .test_id(&format!("{id}-more"))
                    .role(AccessibilityRole::Button)
                    .label("更多操作")
                    .child(icon(MORE_HORIZ, 15., || tokens::MUTED.rgba()))
                    .on_press(open)
            });
        let details = if let Some((progress, color)) = watched {
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .child(label(progress, style.subtitle_size, color))
                    .child(action),
            )
        } else {
            action.or_else(|| {
                views.filter(|_| large).map(|count| {
                    view()
                        .flex_row()
                        .gap(px(3.))
                        .items_center()
                        .child(icon(EYE, scale.meta, || tokens::MUTED.rgba()))
                        .child(label(number(count), scale.meta, tokens::MUTED))
                })
            })
        };
        let base = style
            .tile_with_caption_opacity(
                cover
                    .render_revealed(
                        Format::Rail(if large { scale.badge } else { 11. }, visible),
                        reveal,
                    )
                    .w_full(),
                title,
                owner,
                [tokens::INK, tokens::MUTED],
                details,
                reveal.map(|slot| slot.text),
            )
            .test_id(id)
            .element_ref(&reveal_focused(ctx, focused))
            .label(summary)
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .w(move || px(self.item_width()));
        let base = if let Some(open) = more {
            with_card_menu(base, open)
        } else {
            base
        };
        focus_chrome(base, ctx, focused, || false, tokens::radius::MD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, reactive_context};
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    #[test]
    fn cover_window_includes_partial_items_and_one_neighbor_across_jumps() {
        assert_eq!(rail_window(0., 390., 150.), 0..4);
        assert_eq!(rail_window(770., 390., 150.), 4..9);
        assert_eq!(rail_window(300., 760., 150.), 1..9);
    }

    #[component]
    fn CoverRail() -> impl IntoElement {
        let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(390.));
        let rail = MediaRail::new(ctx);
        let offset = signal(0.);
        let covers = rail.covers(offset);
        let reveal = crate::kit::reveal::CoverReveal::new(1);
        reveal.begin_row(0, 10, rail.visible_columns());
        let items = (0..10).map(move |i| {
            let id = format!("rail-cover-{i}");
            rail.item_revealed(
                &id,
                Video {
                    cover: Some(format!("https://i0.hdslb.com/bfs/archive/{id}.jpg")),
                    ..Default::default()
                },
                None::<fn()>,
                || false,
                || {},
                Some((
                    reveal.slot(0, i, id.clone(), true),
                    computed(move || covers.with(|window| window.contains(&i))),
                )),
            )
        });
        view()
            .size_full()
            .child(rail.row("covers", 0., move |x| offset.set(x), || {}, items))
    }

    #[test]
    fn cover_window_mounts_only_nearby_images_on_a_phone() -> Result<(), String> {
        use std::sync::{Arc, Mutex};
        let mut cfg = EngineConfig::new(
            windowed_root::<CoverRail>()
                .capabilities_json(r#"{"network":{"hosts":["i0.hdslb.com"]}}"#),
        );
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(480.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        let images = Arc::new(Mutex::new(std::collections::BTreeSet::new()));
        let observed = images.clone();
        ui.observe(move |_, batch| {
            for item in &batch.items {
                if let nsh_core::MountItem::Image {
                    source: Some(src), ..
                } = item
                    && src.uri.contains("rail-cover-")
                {
                    observed.lock().unwrap().insert(src.uri.to_string());
                }
            }
        });
        ui.first_render()?;
        let actual = images.lock().unwrap();
        let expected = (0..4)
            .map(|i| format!("https://i0.hdslb.com/bfs/archive/rail-cover-{i}.jpg"))
            .collect();
        assert_eq!(*actual, expected);
        Ok(())
    }

    #[component]
    fn ResumeRail() -> impl IntoElement {
        let ctx = reactive_context(DeviceKind::Handheld, signal(false), Some(320.));
        let rail = MediaRail::new(ctx);
        view().size_full().child(
            rail.row(
                "history",
                0.,
                |_| {},
                || {},
                [
                    ("山川", "小林", 30),
                    ("北京中轴线的前世今生：从钟鼓楼一直走到永定门", "小江", 90),
                ]
                .map(|(title, owner, elapsed)| {
                    rail.item(
                        owner,
                        Video {
                            title: title.into(),
                            owner: owner.into(),
                            duration: Some(Duration::from_secs(100)),
                            progress: Some(WatchProgress::Elapsed(Duration::from_secs(elapsed))),
                            history: true,
                            ..Default::default()
                        },
                        Some(|| {}),
                        || false,
                        || {},
                    )
                }),
            ),
        )
    }

    #[test]
    fn mixed_titles_keep_author_and_resume_progress_aligned() -> Result<(), String> {
        let mut cfg = EngineConfig::new(windowed_root::<ResumeRail>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(320.),
            height: px(480.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        let mut baseline = None;
        for (owner, status) in [
            ("text:小林", "text:已看 00:30"),
            ("text:小江", "text:已看 01:30"),
        ] {
            let author = ui.screen().layout(owner)?.ok_or(owner)?;
            let progress = ui.screen().layout(status)?.ok_or(status)?;
            assert!(!author.clipped && !progress.clipped);
            assert!(
                author.bounds.origin.x.0 + author.bounds.size.width.0 <= progress.bounds.origin.x.0
            );
            assert_eq!(author.bounds.origin.y, progress.bounds.origin.y);
            assert_eq!(
                author.bounds.origin.y,
                *baseline.get_or_insert(author.bounds.origin.y)
            );
        }
        Ok(())
    }
}
