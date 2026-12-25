use crate::tokens::{self, MUTED};
#[path = "gallery_controls.rs"]
mod controls;
pub use controls::*;
use nsh_core::{ResizeMode, TouchEvent, TouchPhase, element::ImageSrc, prelude::*};

#[path = "gallery_camera.rs"]
mod camera;
#[rustfmt::skip]
#[path = "../../../../shared/ui-model/src/gallery.rs"]
mod geometry;
pub use camera::Canvas;
use camera::{Camera, decode_size};

type Export = Stored<Box<dyn Fn(Action, usize)>>;

#[derive(Clone)]
pub struct Picture {
    pub url: String,
    pub size: Option<(u32, u32)>,
    pub thumbnail: Option<String>,
}

fn label(s: impl IntoReactive<SharedString>, size: f32, color: impl Into<tokens::Tone>) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color.into())
        .number_of_lines(1)
}
#[derive(Clone, Copy)]
struct Gesture {
    origin: Camera,
    center: [f32; 2],
    distance: f32,
    moved: bool,
    turn: bool,
}

#[derive(Clone, Copy)]
pub struct Lightbox {
    tv: bool,
    keys: Signal<bool>,
    overlay: fn() -> View,
    pictures: Stored<Vec<Picture>>,
    index: Signal<Option<usize>>,
    camera: Signal<Camera>,
    gesture: Stored<Option<Gesture>>,
    failed: Signal<bool>,
    ready: Signal<bool>,
    chrome: Signal<bool>,
    export: Option<Export>,
    generation: Stored<u64>,
}

impl Lightbox {
    pub fn new(tv: bool, keys: Signal<bool>, overlay: fn() -> View) -> Self {
        Self {
            tv,
            keys,
            overlay,
            pictures: stored(vec![]),
            index: signal_with(None, SignalEquals::Never),
            camera: signal(Camera::default()),
            gesture: stored(None),
            failed: signal(false),
            ready: signal(false),
            chrome: signal(true),
            export: None,
            generation: stored(0),
        }
    }

    pub fn with_export(mut self, callback: impl Fn(Action, usize) + 'static) -> Self {
        self.export = Some(stored(Box::new(callback)));
        self
    }

    pub fn show(self, pictures: Vec<Picture>, index: usize) {
        if index >= pictures.len() {
            return;
        }
        self.chrome.set(true);
        self.pictures.replace(pictures);
        self.present(Some(index));
    }

    pub fn visible(self) -> bool {
        self.index.with(Option::is_some)
    }

    fn present(self, index: Option<usize>) {
        self.gesture.replace(None);
        self.failed.set(false);
        self.ready.set(false);
        self.camera.update(|at| {
            let viewport = at.view;
            *at = Camera::default();
            at.resize(viewport);
        });
        self.generation
            .replace(self.generation.get().wrapping_add(1));
        self.index.set(index);
    }

    fn close(self) {
        self.present(None);
        self.pictures.replace(vec![]);
    }

    pub fn dispatch(self, action: Action) {
        let Some(index) = self.index.get_untracked() else {
            return;
        };
        if let Some(next) = self.pictures.with(|p| action.destination(index, p.len())) {
            self.present(Some(next));
            return;
        }
        match action {
            Action::Close => self.close(),
            Action::Fit => self.toggle(None),
            Action::Rotate if self.ready.get_untracked() => {
                self.gesture.replace(None);
                self.camera.update(Camera::rotate);
            }
            Action::Smaller | Action::Larger if self.ready.get_untracked() => {
                self.gesture.replace(None);
                self.camera.update(|at| {
                    at.zoom_by(
                        if action == Action::Smaller { 0.8 } else { 1.25 },
                        at.view.map(|v| v / 2.),
                    )
                });
            }
            Action::Save | Action::Copy if self.ready.get_untracked() => {
                if let Some(export) = self.export {
                    export.with(|send| send(action, index));
                }
            }
            _ => {}
        }
    }

    fn toggle(self, anchor: Option<[f32; 2]>) {
        if self.failed.get_untracked() {
            self.present(self.index.get_untracked());
        } else if self.ready.get_untracked() {
            self.camera.update(|at| at.toggle(anchor));
        }
    }

    pub fn key(self, key: &str) -> bool {
        if self.index.get_untracked().is_none() {
            return false;
        }
        if let Some(action) = Action::key(key) {
            self.dispatch(action);
            return true;
        }
        match key {
            "left" | "right"
                if !self.ready.get_untracked() || self.camera.get_untracked().can_turn() =>
            {
                self.dispatch(if key == "left" {
                    Action::Previous
                } else {
                    Action::Next
                });
            }
            "left" | "right" | "up" | "down" if self.ready.get_untracked() => {
                self.camera.update(|at| at.direction(key));
            }
            _ => {}
        }
        true
    }

    fn wheel(self, event: &WheelEvent) {
        if !self.ready.get_untracked() {
            return;
        }
        let zoom = event.modifiers.ctrl || event.modifiers.cmd;
        if !zoom && event.modifiers != Default::default() {
            return;
        }
        let (dx, dy) = event.delta.xy();
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let points = if event.delta.precise() { 1. } else { 24. };
        self.keys.set(false);
        self.gesture.replace(None);
        self.camera.update(|at| {
            if !zoom && (at.reading() || dx.abs() > dy.abs()) {
                at.pan([-dx * points, -dy * points]);
            } else if dy != 0. {
                at.zoom_by(
                    geometry::wheel_factor(-dy * points),
                    [event.position.x.0, event.position.y.0],
                );
            }
        });
    }

    fn touch(self, event: &TouchEvent) {
        if event.phase == TouchPhase::Cancel || event.points.len() > 2 || event.points.is_empty() {
            self.gesture.replace(None);
            return;
        }
        let first = &event.points[0];
        let (mut x, mut y) = (first.location.x.0, first.location.y.0);
        let mut distance = 0.;
        if let Some(other) = event.points.get(1) {
            let (u, v) = (other.location.x.0, other.location.y.0);
            distance = (u - x).hypot(v - y).max(1.);
            x = (x + u) * 0.5;
            y = (y + v) * 0.5;
        }
        let origin = self.camera.get_untracked();
        if event.phase == TouchPhase::Start {
            self.keys.set(false);
            self.gesture.replace(Some(Gesture {
                origin,
                center: [x, y],
                distance,
                moved: false,
                turn: distance == 0. && (!self.ready.get_untracked() || origin.can_turn()),
            }));
            return;
        }
        let Some(mut gesture) = self.gesture.get() else {
            return;
        };
        let (dx, dy) = (x - gesture.center[0], y - gesture.center[1]);
        if event.phase == TouchPhase::End {
            self.gesture
                .replace(event.points.iter().find(|p| !p.changed).map(|p| Gesture {
                    origin,
                    center: [p.location.x.0, p.location.y.0],
                    distance: 0.,
                    moved: true,
                    turn: false,
                }));
            if gesture.turn && distance == 0. && dx.abs() > 55. && dx.abs() > dy.abs() * 1.2 {
                self.dispatch(if dx > 0. {
                    Action::Previous
                } else {
                    Action::Next
                });
            }
            return;
        }
        if !self.ready.get_untracked() || (gesture.distance == 0.) != (distance == 0.) {
            return;
        }
        if !gesture.moved
            && dx
                .abs()
                .max(dy.abs())
                .max((gesture.distance - distance).abs())
                < 3.
        {
            return;
        }
        gesture.moved = true;
        self.gesture.replace(Some(gesture));
        let mut at = gesture.origin;
        if distance > 0. {
            at.zoom_by(distance / gesture.distance, gesture.center);
        }
        at.pan([dx, dy]);
        self.camera.set(at);
    }

    fn picture(self, index: usize, picture: Picture) -> impl IntoElement {
        let generation = self.generation.get();
        let density = pixel_ratio().max(0.5);
        let hint = picture.size.filter(|(w, h)| *w > 0 && *h > 0);
        let initial = hint.map_or_else(
            || [window().width.0, window().height.0],
            |(w, h)| decode_size([w as f32, h as f32], density),
        );
        let layout = signal(initial);
        image(ImageSrc::from(picture.url))
            .test_id("gallery-photo")
            .w(move || px(layout.get()[0]))
            .h(move || px(layout.get()[1]))
            .flex_none()
            .object_fit(if hint.is_some() {
                ResizeMode::Cover
            } else {
                ResizeMode::Contain
            })
            .on_load(move |size: &Size<DevicePixels>| {
                if self.generation.get() != generation || self.index.get_untracked() != Some(index)
                {
                    return;
                }
                let native = [size.width.0.max(1) as f32, size.height.0.max(1) as f32];
                layout.set(decode_size(native, density));
                self.camera.update(|at| at.photo(native, density));
                self.gesture.replace(None);
                self.ready.set(true);
            })
            .on_error(move |_: &str| {
                if self.generation.get() == generation && self.index.get_untracked() == Some(index)
                {
                    self.failed.set(true);
                }
            })
            .rotate(move || deg(self.camera.get().degrees()))
            .scale(move || {
                if self.ready.get() {
                    self.camera.get().scale(layout.get())
                } else {
                    1.
                }
            })
            .translate_x(move || px(self.camera.get().offset[0]))
            .translate_y(move || px(self.camera.get().offset[1]))
    }

    fn stage(self, index: usize, picture: Picture) -> View {
        let thumb = computed(move || {
            self.ready
                .get()
                .then(|| self.camera.get().thumb())
                .flatten()
        });
        view()
            .test_id("gallery-stage")
            .flex_1()
            .overflow_hidden()
            .items_center()
            .justify_center()
            .on_layout(move |bounds: &Bounds<Points>| {
                let viewport = [bounds.size.width.0, bounds.size.height.0];
                if self.camera.get_untracked().view != viewport {
                    self.gesture.replace(None);
                    self.camera.update(|at| at.resize(viewport));
                }
            })
            .pointer_events(PointerEvents::BoxOnly)
            .on_touch(move |event: &TouchEvent| self.touch(event))
            .on_wheel(move |event: &WheelEvent| self.wheel(event))
            .on_press(move |e: &PressEvent| {
                if e.clicks == 1 && !self.tv {
                    self.chrome.update(|v| *v = !*v);
                } else if e.clicks == 2 {
                    self.toggle(Some([e.position.x.0, e.position.y.0]));
                }
            })
            .child(self.picture(index, picture))
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .child(when(
                        move || !self.ready.get() && !self.failed.get(),
                        || label("正在载入图片", 17., MUTED),
                    ))
                    .child(when(self.failed, || label("图片暂时无法显示", 17., MUTED)))
                    .child(when(
                        move || thumb.get().is_some(),
                        move || {
                            view()
                                .test_id("gallery-scroll")
                                .absolute()
                                .top_0()
                                .right(px(4.))
                                .w(px(if self.tv { 5. } else { 3. }))
                                .h(move || px(thumb.get().map_or(0., |v| v.height)))
                                .translate_y(move || px(thumb.get().map_or(0., |v| v.top)))
                                .rounded(px(3.))
                                .bg(rgb(0xffffff).opacity(0.65))
                        },
                    )),
            )
    }

    pub fn view(self) -> impl IntoElement {
        dynamic(move || {
            let index = self.index.get()?;
            let (picture, count) = self
                .pictures
                .with(|pics| (pics.get(index).cloned(), pics.len()));
            let picture = picture?;
            let tv = self.tv;
            Some(
                if tv { view() } else { (self.overlay)() }
                    .test_id("gallery")
                    .absolute()
                    .inset_0()
                    .bg(rgb(0x040506))
                    .pt(move || safe_area().top)
                    .pb(move || safe_area().bottom)
                    .pl(move || safe_area().left)
                    .pr(move || safe_area().right)
                    .child(self.stage(index, picture))
                    .child(when(self.chrome, move || {
                        let control = move |action: Action| {
                            tool(action, 46.)
                                .role(AccessibilityRole::Button)
                                .label(action.title())
                                .on_press(move || self.dispatch(action))
                                .active(|v| v.opacity(0.55))
                        };
                        let strip = (count > 1).then(|| {
                            thumbnail_strip(index, count, move |i| {
                                let source = self.pictures.with(|pictures| {
                                    pictures.get(i).and_then(|p| p.thumbnail.clone())
                                });
                                view()
                                    .size_full()
                                    .role(AccessibilityRole::Button)
                                    .label(format!("查看第 {} 张图片", i + 1))
                                    .accessibility_state(move || {
                                        crate::controls::selection(i == index)
                                    })
                                    .on_press(move || self.dispatch(Action::Select(i)))
                                    .child(source.map(|src| {
                                        image(src).size_full().object_fit(ResizeMode::Cover)
                                    }))
                            })
                        });
                        view()
                            .absolute()
                            .inset_0()
                            .pointer_events(PointerEvents::BoxNone)
                            .pt(move || safe_area().top)
                            .pb(move || safe_area().bottom)
                            .pl(move || safe_area().left)
                            .pr(move || safe_area().right)
                            .justify_between()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .bg(rgb(0x000000).opacity(0.56))
                                    .px(px(8.))
                                    .child(control(Action::Close))
                                    .child(counter(index, count, if tv { 19. } else { 15. }))
                                    .child(
                                        view()
                                            .flex_row()
                                            .child(self.export.map(|_| control(Action::Copy)))
                                            .child(self.export.map(|_| control(Action::Save)))
                                            .child(control(Action::Rotate)),
                                    ),
                            )
                            .child(
                                view()
                                    .items_center()
                                    .gap(px(6.))
                                    .mb(px(14.))
                                    .child(strip)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_center()
                                            .self_center()
                                            .px(px(6.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgb(0xffffff).opacity(0.22))
                                            .bg(rgb(0x22252a).opacity(0.86))
                                            .child(
                                                control(Action::Previous).opacity(if index == 0 {
                                                    0.46_f32
                                                } else {
                                                    1.
                                                }),
                                            )
                                            .child(control(Action::Smaller))
                                            .child(
                                                view()
                                                    .h(px(48.))
                                                    .min_w(px(74.))
                                                    .items_center()
                                                    .justify_center()
                                                    .role(AccessibilityRole::Button)
                                                    .label(move || {
                                                        if self.failed.get() {
                                                            "重试"
                                                        } else {
                                                            self.camera.get().button()
                                                        }
                                                    })
                                                    .on_press(move || self.toggle(None))
                                                    .child(label(
                                                        move || {
                                                            if self.failed.get() {
                                                                "重试"
                                                            } else if self.ready.get() {
                                                                self.camera.get().button()
                                                            } else {
                                                                "放大"
                                                            }
                                                        },
                                                        if tv { 18. } else { 15. },
                                                        0xffffff,
                                                    )),
                                            )
                                            .child(control(Action::Larger))
                                            .child(control(Action::Next).opacity(
                                                if index + 1 == count { 0.46_f32 } else { 1. },
                                            )),
                                    ),
                            )
                    })),
            )
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{ApproxTextEngine, Core, element::Root};
    #[component]
    fn Viewer() -> impl IntoElement {
        let sent = stored(Vec::new());
        let viewer = Lightbox::new(false, signal(false), view)
            .with_export(move |action, index| sent.with(|v| v.push((action, index))));
        let photo = Picture {
            url: "https://example.org/post.png".into(),
            size: None,
            thumbnail: None,
        };
        viewer.show(vec![photo.clone(), photo], 0);
        assert!(viewer.key("previous"));
        assert_eq!(viewer.index.get_untracked(), Some(0));
        viewer.key("next");
        viewer.key("next");
        assert_eq!(viewer.index.get_untracked(), Some(1));
        viewer.dispatch(Action::Save);
        assert!(sent.get().is_empty());
        viewer.ready.set(true);
        viewer.dispatch(Action::Save);
        viewer.dispatch(Action::Copy);
        assert_eq!(sent.get(), vec![(Action::Save, 1), (Action::Copy, 1)]);
        assert!(viewer.key("escape"));
        assert!(!viewer.visible());
        assert!(!viewer.key("next"));
        text("dismissed")
    }
    #[test]
    fn navigation_stops_at_edges_and_escape_releases_the_viewer() {
        let mut core = Core::new(
            ApproxTextEngine,
            Size {
                width: px(420.),
                height: px(600.),
            },
        );
        core.mount_root(&Root::of::<Viewer>());
        assert!(core.commit().is_some_and(|batch| batch.items.iter().any(
            |item| matches!(item,nsh_core::MountItem::Text{text,..} if text.text=="dismissed")
        )));
    }
}
