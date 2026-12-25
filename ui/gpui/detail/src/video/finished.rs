use app_core::{
    VideoCard,
    links::{VideoId, VideoLink},
};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Context, Div, Entity, Pixels, RenderOnce, WeakEntity, Window,
    assets::IconName,
    component::button::{Button, ButtonCustomVariant, ButtonVariants},
    div,
    prelude::*,
    px, size, white,
};
use nsh_core::{JsonValue, element::EngineContext};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use std::rc::Rc;
use ui_kit::{
    gallery::{VideoCardMenu, VideoCreator},
    ui,
};
use ui_nsh_widgets::{FinishedMetrics, FinishedPanel};

use super::{DetailView, OpenRelated};
use crate::{RelatedAction, overlay::PlayerLayout};

pub(super) use ui_core::design::finished::MAX_FINISHED_RECOMMENDATIONS;
use ui_core::design::finished::{
    CARD_GAP, HEADER_HEIGHT, META_LINE_HEIGHT, TITLE_LINE_HEIGHT, RecommendationRow,
};

impl DetailView {
    pub(crate) fn playback_finished(&self, layout: PlayerLayout, cx: &Context<Self>) -> Div {
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        let cards = self.related_cards();
        let [width, height] = layout.stage();
        let inset = layout.overlay_inset();
        let row = RecommendationRow::fit(
            [(width - inset) / scale, height / scale],
            layout.fullscreen().is_some(),
            cards.len(),
        );
        let count = row.as_ref().map_or(0, |row| row.count);
        let items = cards
            .iter()
            .take(count)
            .map(|card| (card.title.clone(), metadata(card)))
            .collect();
        div().absolute().inset_0().child(EndScreen {
            detail: cx.weak_entity(),
            scale,
            inset,
            width: row.map_or(0., |row| row.card_width * scale),
            items,
        })
    }

    fn finished_input(
        &self,
        card: &VideoCard,
        scale: f32,
        cx: &Context<Self>,
    ) -> (AnyElement, gpui::FocusHandle) {
        let target = card.clone();
        let play = card.clone();
        let video = VideoCardMenu::new(
            VideoLink {
                id: VideoId::Bv(card.bvid.clone()),
                part: None,
                start: None,
            },
            &card.title,
            card.cover.as_deref(),
            VideoCreator::known(card.owner_id, &card.owner),
        )
        .metrics(card.duration, card.views, None)
        .on_play(cx.listener(move |_, _, _, cx| {
            cx.emit(OpenRelated {
                card: play.clone(),
                action: RelatedAction::ContinueInPlayer,
            });
        }));
        let opener = video.window_opener();
        let id = format!("after-play-{}", card.bvid);
        let mut handles = self.tools.related_focus.borrow_mut();
        let focus = handles
            .entry((true, id.clone()))
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
        let element =
            action_layer(id, &card.title, focus).on_click(cx.listener(move |_, event, window, cx| {
                if opener.handle_click(event, window, cx) {
                    return;
                }
                cx.emit(OpenRelated {
                    card: target.clone(),
                    action: RelatedAction::ContinueInPlayer,
                });
            }));
        (video.attach(element, scale, cx), focus.clone())
    }
}

fn action_layer(id: String, title: &str, focus: &gpui::FocusHandle) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .flex()
        .flex_col()
        .justify_end()
        .role(gpui_kit::accesskit::Role::Button)
        .aria_label(FinishedPanel::play_label(title))
        .rounded(px(6.))
        .border_1()
        .border_color(white().opacity(0.))
        .cursor_pointer()
        .track_focus(focus)
        .tab_stop(true)
}

fn metadata(card: &VideoCard) -> String {
    let views = card.views.map(ui::abbreviated_count);
    match (card.owner.is_empty(), views) {
        (true, views) => views.unwrap_or_default(),
        (false, Some(views)) => format!("{} · {views}", card.owner),
        (false, None) => card.owner.clone(),
    }
}

fn replay(cx: &App) -> Button {
    Button::new("playback-replay")
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(white())
                .hover(white().opacity(0.21))
                .active(white().opacity(0.26)),
        )
        .h(ui::rem(HEADER_HEIGHT))
        .flex_none()
        .rounded(px(6.))
        .border_1()
        .border_color(white().opacity(0.18))
        .bg(white().opacity(0.14))
        .label(FinishedPanel::REPLAY)
        .icon(IconName::RotateCcw)
}

#[derive(IntoElement)]
struct EndScreen {
    detail: WeakEntity<DetailView>,
    scale: f32,
    inset: f32,
    width: f32,
    items: Vec<(String, String)>,
}

#[derive(PartialEq, Clone)]
struct Scene {
    scale: f32,
    density: f32,
    rem: Pixels,
    font: gpui::Font,
    inset: f32,
    width: f32,
    items: Vec<(String, String)>,
}

struct Content {
    style: FinishedPanel,
    replay: gpui::Size<Pixels>,
    items: Vec<(String, String)>,
}

const REPLAY: &str = "giligili.replay";
const COVER: &str = "giligili.cover";
const INPUT: &str = "giligili.video-actions";

mod content {
    use super::{Content, REPLAY, COVER, INPUT};
    use nsh_core::prelude::*;

    #[component]
    pub(super) fn EndPanel() -> impl IntoElement {
        let Some(content) = engine_context::<Content>() else {
            return view();
        };
        let replay = native(REPLAY)
            .w(px(content.replay.width.into()))
            .h(px(content.replay.height.into()))
            .flex_none();
        let cards = content
            .items
            .iter()
            .enumerate()
            .map(|(index, (title, metadata))| {
                let part = |name| native(name).prop("index", nsh_core::JsonValue::from(index));
                content.style.card(
                    index,
                    title.clone(),
                    metadata.clone(),
                    part(COVER),
                    Some(part(INPUT)),
                )
            })
            .collect();
        content.style.render(replay, cards)
    }
}

impl Scene {
    fn content(&self, window: &Window, replay: gpui::Size<Pixels>) -> Content {
        let snap = |px| f32::from(window.pixel_snap(px));
        let rem = |v| snap(ui::rem(v).to_pixels(self.rem));
        let style = FinishedPanel::desktop(FinishedMetrics {
            sidebar_inset: snap(px(self.inset)),
            card_width: snap(px(self.width)),
            cover_height: snap(px((self.width - 2.).max(0.) / ui::player::ASPECT_RATIO)),
            gap: rem(CARD_GAP),
            padding: [snap(self.rem * 0.5), snap(self.rem * 0.25)],
            menu: rem(20.),
            header_size: (self.rem * 0.875).into(),
            title_size: (self.rem * 0.875).into(),
            title_height: rem(2. * TITLE_LINE_HEIGHT),
            title_line: rem(TITLE_LINE_HEIGHT),
            meta_size: (self.rem * 0.75).into(),
            meta_line: rem(META_LINE_HEIGHT),
        });
        Content { style, replay, items: self.items.clone() }
    }

    fn mount(
        &self,
        detail: WeakEntity<DetailView>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<AppView> {
        let replay = window.with_element_namespace("replay-measure", |window| {
            replay(cx).into_any_element().layout_as_root(
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                window,
                cx,
            )
        });
        let content = self.content(window, replay);
        cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(content),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let app = AppView::new(options, window, cx)
                .hosted(window)
                .with_host_colors(FinishedPanel::desktop_colors())
                .label_ellipsis("...");
            let scale = self.scale;
            for kind in [REPLAY, COVER, INPUT] {
                let detail = detail.clone();
                app.register_component(
                    kind,
                    Rc::new(move |_| {
                        Box::new(Control {
                            kind,
                            scale,
                            detail: detail.clone(),
                            index: None,
                            focus: None,
                        })
                    }),
                );
            }
            app.on_error(|_| eprintln!("NSH 片尾推荐面板加载失败"));
            app.load(nsh_platform_gpui::App::Rust(Root::of::<content::EndPanel>()));
            app
        })
    }
}

impl RenderOnce for EndScreen {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scene = Scene {
            items: self.items,
            inset: self.inset,
            width: self.width,
            scale: self.scale,
            density: window.scale_factor(),
            font: window.text_style().font(),
            rem: window.rem_size(),
        };
        let id = ("end-screen", self.detail.entity_id());
        let app = window.with_global_id(id.into(), |key, window| {
            window.with_element_state(key, |last: Option<(Scene, Entity<AppView>)>, window| {
                let app = last
                    .filter(|(old, _)| old == &scene)
                    .map(|(_, app)| app)
                    .unwrap_or_else(|| scene.mount(self.detail.clone(), window, cx));
                (app.clone(), (scene, app))
            })
        });
        let frame = div().size_full().child(app.clone());
        #[cfg(feature = "playback-test")]
        if cx.has_global::<crate::playback_test::RelatedRows>() {
            return observe(frame, self.detail, app);
        }
        frame
    }
}

struct Control {
    kind: &'static str,
    detail: WeakEntity<DetailView>,
    scale: f32,
    index: Option<usize>,
    focus: Option<gpui::FocusHandle>,
}

impl NativeComponent for Control {
    fn parent_focus_ring(&self) -> Option<&gpui::FocusHandle> {
        self.focus.as_ref()
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        if name == "index" {
            self.index = value.and_then(JsonValue::as_u64).and_then(|n| usize::try_from(n).ok());
        }
    }

    fn takes_pointer(&self) -> bool {
        false
    }

    fn render(&mut self, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.detail
            .update(cx, |view, cx| {
                if self.kind == REPLAY {
                    return Some(
                        replay(cx)
                            .on_click(cx.listener(|view, _, window, cx| {
                                window.focus(&view.focus, cx);
                                view.toggle(window, cx);
                            }))
                            .into_any_element(),
                    );
                }
                let card = view.related_cards().get(self.index?)?;
                match self.kind {
                    COVER => Some(
                        ui::finished_recommendation_cover(
                            card.cover.as_ref(),
                            card.duration,
                            view.palette,
                        )
                        .into_any_element(),
                    ),
                    INPUT => {
                        let (element, focus) = view.finished_input(card, self.scale, cx);
                        self.focus = Some(focus);
                        Some(element)
                    }
                    _ => None,
                }
            })
            .ok()
            .flatten()
    }
}

#[cfg(feature = "playback-test")]
fn observe(frame: Div, detail: WeakEntity<DetailView>, app: Entity<AppView>) -> Div {
    use crate::playback_test::{RelatedRows, RelatedTarget};
    frame.on_children_prepainted(move |_, _, cx| {
        let Some(count) = cx.global::<RelatedRows>().expected_cards else {
            return;
        };
        let Some(view) = detail.upgrade() else { return };
        let surface = app.read(cx);
        let mut wrong = false;
        let mut bounds = std::collections::HashMap::new();
        surface.visit_element_bounds(|name, rect| {
            wrong |= bounds.insert(name.to_owned(), rect).is_some();
        });
        let mut text = std::collections::HashMap::new();
        surface.visit_visible_text(|name, label| {
            wrong |= text.insert(name.to_owned(), label.to_owned()).is_some();
        });
        let Some(overlay) = bounds.get("finished-panel").copied() else {
            return;
        };
        let mut rows = Vec::with_capacity(count);
        wrong |= bounds.keys().filter(|id| id.starts_with("finished-related-")).count() != count
            || text.get("finished-heading").map(String::as_str)
                != (count > 0).then_some(FinishedPanel::HEADING);
        for (index, card) in view.read(cx).related_cards().iter().take(count).enumerate() {
            let Some(rect) = bounds.get(&format!("finished-related-{index}")).copied() else {
                return;
            };
            wrong |= bounds
                .get(&format!("finished-cover-{index}"))
                .is_none_or(|b| b.is_empty() || !rect.contains(&b.center()))
                || text.get(&format!("finished-title-{index}")) != Some(&card.title)
                || text.get(&format!("finished-meta-{index}")).map_or("", String::as_str)
                    != metadata(card);
            rows.push((RelatedTarget::Finished(card.bvid.clone()), rect));
        }
        let sample = cx.global_mut::<RelatedRows>();
        if !sample.app_views.contains(&app.entity_id()) {
            sample.app_views.push(app.entity_id());
        }
        sample.wrong_renderer |= wrong || sample.reference;
        sample.rows = rows;
        sample.overlay = Some(overlay);
        sample.replay = bounds.get("playback-replay").copied();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_input_is_one_accessible_button_and_has_one_focus_ring() {
        use gpui_kit::{TestAppContext, TestDispatcher};
        use std::cell::Cell;
        #[derive(Clone)]
        struct Trigger {
            focus: gpui::FocusHandle,
            next: gpui::FocusHandle,
            clicks: Rc<Cell<usize>>,
        }

        impl NativeComponent for Trigger {
            fn parent_focus_ring(&self) -> Option<&gpui::FocusHandle> {
                Some(&self.focus)
            }

            fn set_prop(&mut self, _: &str, _: Option<&JsonValue>, _: &mut Window, _: &mut App) {}

            fn takes_pointer(&self) -> bool {
                false
            }

            fn render(&mut self, _: &mut Window, _: &mut App) -> Option<AnyElement> {
                let clicks = self.clicks.clone();
                Some(
                    action_layer("test-action".to_owned(), "测试视频", &self.focus)
                        .child(div().size(px(16.)).track_focus(&self.next))
                        .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                        .into_any_element(),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let trigger = app.update(|cx| Trigger {
            focus: cx.focus_handle().tab_stop(true),
            next: cx.focus_handle().tab_stop(true),
            clicks: Rc::default(),
        });
        let (host, cx) = app.add_window_view(|window, cx| {
            let scene = Scene {
                scale: 1.,
                density: window.scale_factor(),
                rem: window.rem_size(),
                font: window.text_style().font(),
                inset: 0.,
                width: 206.,
                items: vec![("测试视频".into(), "测试作者".into())],
            };
            let content = scene.content(window, size(px(64.), px(32.)));
            let options = AppOptions {
                context: EngineContext::default().with(content),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let app = AppView::new(options, window, cx)
                .hosted(window)
                .with_host_colors(FinishedPanel::desktop_colors());
            let trigger = trigger.clone();
            app.register_component(INPUT, Rc::new(move |_| Box::new(trigger.clone())));
            app.load(nsh_platform_gpui::App::Rust(Root::of::<content::EndPanel>()));
            app
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let center = cx.update(|window, cx| {
            let tree = window.debug_a11y_tree_json().unwrap();
            assert_eq!(tree.matches("测试视频").count(), 1, "{tree}");
            assert!(
                tree.contains("播放 测试视频")
                    && tree.contains("\"Click\"")
                    && tree.contains("\"Button\""),
                "{tree}"
            );
            let mut center = None;
            host.read(cx).visit_element_bounds(|key, b| {
                if key == "finished-related-0" {
                    center = Some(b.center())
                }
            });
            center.unwrap()
        });
        cx.simulate_click(center, Default::default());
        cx.run_until_parked();
        assert_eq!(trigger.clicks.get(), 1);
        cx.simulate_keystrokes("right");
        cx.update(|window, cx| {
            for (target, alpha) in [
                (&trigger.focus, 0.7),
                (&trigger.next, 0.08),
                (&trigger.focus, 0.7),
                (&trigger.next, 0.08),
            ] {
                target.focus(window, cx);
                window.draw(cx).clear(cx);
                assert!(window.last_input_was_keyboard());
                let borders = window
                    .rendered_scene()
                    .quads
                    .iter()
                    .filter(|q| q.border_color.a > 0.)
                    .map(|q| q.border_color.a)
                    .collect::<Vec<_>>();
                assert!(
                    !borders.is_empty() && borders.iter().all(|a| *a == alpha),
                    "{alpha} {borders:?}"
                );
            }
        });
    }

    #[test]
    fn large_fullscreen_fits_three_cards_in_744_pixels() {
        let row = RecommendationRow::fit([1920., 1080.], true, 5).unwrap();
        assert_eq!(row.count, 3);
        assert_eq!(row.card_width * 3. + 2. * CARD_GAP, 744.);
    }

    #[test]
    fn windowed_cards_keep_their_original_width() {
        let row = RecommendationRow::fit([1920., 1080.], false, 3).unwrap();
        assert_eq!(row.count, 3);
        assert_eq!(row.card_width, 206.);
    }

    #[test]
    fn fullscreen_cards_fit_narrow_and_short_viewports() {
        let narrow = RecommendationRow::fit([440., 900.], true, 3).unwrap();
        assert_eq!(narrow.count, 2);
        assert_eq!(narrow.card_width * 2. + CARD_GAP, 400.);

        let short = RecommendationRow::fit([1280., 242.], true, 3).unwrap();
        assert_eq!(short.count, 3);
        assert_eq!(short.card_width, 192.);
    }

    #[test]
    fn fullscreen_omits_cards_when_missing_or_too_large_to_fit() {
        assert_eq!(RecommendationRow::fit([1920., 1080.], true, 1).unwrap().count, 1);
        assert!(RecommendationRow::fit([1920., 1080.], true, 0).is_none());
        assert!(RecommendationRow::fit([160., 900.], true, 3).is_none());
        assert!(RecommendationRow::fit([1280., 200.], true, 3).is_none());
    }
}
