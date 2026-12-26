use crate::tokens::{self, MUTED};
#[path = "gallery_controls.rs"]
mod controls;
use controls::*;
use nsh_core::{ResizeMode, TouchEvent, TouchPhase, element::ImageSrc, prelude::*};

#[path = "gallery_camera.rs"]
mod camera;
#[rustfmt::skip]
#[path = "../../../../shared/ui-model/src/gallery.rs"]
mod geometry;
use camera::{Camera, decode_size};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageLoadState {
    Loading,
    Ready,
    Failed,
}

impl ImageLoadState {
    fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    fn is_failed(self) -> bool {
        matches!(self, Self::Failed)
    }
}

#[derive(Clone, Copy)]
enum TouchGesture {
    Idle,
    OneFinger {
        origin: Camera,
        start: [f32; 2],
        moved: bool,
        can_turn: bool,
    },
    Pinch {
        origin: Camera,
        center: [f32; 2],
        distance: f32,
        moved: bool,
    },
}

#[derive(Clone, Copy)]
pub struct Lightbox {
    tv: bool,
    keys: Signal<bool>,
    overlay: fn() -> View,
    pictures: Stored<Vec<Picture>>,
    index: Signal<Option<usize>>,
    camera: Signal<Camera>,
    gesture: Stored<TouchGesture>,
    load: Signal<ImageLoadState>,
    chrome: Signal<bool>,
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
            gesture: stored(TouchGesture::Idle),
            load: signal(ImageLoadState::Loading),
            chrome: signal(true),
            generation: stored(0),
        }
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
        self.gesture.replace(TouchGesture::Idle);
        self.load.set(ImageLoadState::Loading);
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

    fn dispatch(self, action: Action) {
        let Some(index) = self.index.get_untracked() else {
            return;
        };
        if let Some(next) = self.pictures.with(|p| action.destination(index, p.len())) {
            self.present(Some(next));
            return;
        }
        let ready = self.load.get_untracked().is_ready();
        match action {
            Action::Close => self.close(),
            Action::Fit => self.toggle(None),
            Action::Rotate if ready => {
                self.gesture.replace(TouchGesture::Idle);
                self.camera.update(Camera::rotate);
            }
            Action::Smaller | Action::Larger if ready => {
                self.gesture.replace(TouchGesture::Idle);
                self.camera.update(|at| {
                    at.zoom_by(
                        if action == Action::Smaller { 0.8 } else { 1.25 },
                        at.view.map(|v| v / 2.),
                    )
                });
            }
            _ => {}
        }
    }

    fn toggle(self, anchor: Option<[f32; 2]>) {
        match self.load.get_untracked() {
            ImageLoadState::Failed => self.present(self.index.get_untracked()),
            ImageLoadState::Ready => self.camera.update(|at| at.toggle(anchor)),
            ImageLoadState::Loading => {}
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
        let ready = self.load.get_untracked().is_ready();
        match key {
            "left" | "right" if !ready || self.camera.get_untracked().can_turn() => {
                self.dispatch(if key == "left" {
                    Action::Previous
                } else {
                    Action::Next
                });
            }
            "left" | "right" | "up" | "down" if ready => {
                self.camera.update(|at| at.direction(key));
            }
            _ => {}
        }
        true
    }

    fn wheel(self, event: &WheelEvent) {
        if !self.load.get_untracked().is_ready() {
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
        self.gesture.replace(TouchGesture::Idle);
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
            self.gesture.replace(TouchGesture::Idle);
            return;
        }
        let ready = self.load.get_untracked().is_ready();
        let origin = self.camera.get_untracked();
        if event.phase == TouchPhase::Start {
            self.keys.set(false);
            let next = match event.points.as_slice() {
                [first] => TouchGesture::OneFinger {
                    origin,
                    start: [first.location.x.0, first.location.y.0],
                    moved: false,
                    can_turn: !ready || origin.can_turn(),
                },
                [first, second] => {
                    let (x, y) = (first.location.x.0, first.location.y.0);
                    let (u, v) = (second.location.x.0, second.location.y.0);
                    TouchGesture::Pinch {
                        origin,
                        center: [(x + u) * 0.5, (y + v) * 0.5],
                        distance: (u - x).hypot(v - y).max(1.),
                        moved: false,
                    }
                }
                _ => TouchGesture::Idle,
            };
            self.gesture.replace(next);
            return;
        }
        let gesture = self.gesture.get();
        if event.phase == TouchPhase::End {
            let next = event
                .points
                .iter()
                .find(|p| !p.changed)
                .map_or(TouchGesture::Idle, |p| TouchGesture::OneFinger {
                    origin,
                    start: [p.location.x.0, p.location.y.0],
                    moved: true,
                    can_turn: false,
                });
            self.gesture.replace(next);
            if let (
                TouchGesture::OneFinger {
                    start,
                    can_turn: true,
                    ..
                },
                [first],
            ) = (gesture, event.points.as_slice())
            {
                let dx = first.location.x.0 - start[0];
                let dy = first.location.y.0 - start[1];
                if dx.abs() > 55. && dx.abs() > dy.abs() * 1.2 {
                    self.dispatch(if dx > 0. {
                        Action::Previous
                    } else {
                        Action::Next
                    });
                }
            }
            return;
        }
        if !ready {
            return;
        }
        match (gesture, event.points.as_slice()) {
            (
                TouchGesture::OneFinger {
                    origin,
                    start,
                    moved,
                    can_turn,
                },
                [first],
            ) => {
                let dx = first.location.x.0 - start[0];
                let dy = first.location.y.0 - start[1];
                if !moved && dx.abs().max(dy.abs()) < 3. {
                    return;
                }
                self.gesture.replace(TouchGesture::OneFinger {
                    origin,
                    start,
                    moved: true,
                    can_turn,
                });
                let mut at = origin;
                at.pan([dx, dy]);
                self.camera.set(at);
            }
            (
                TouchGesture::Pinch {
                    origin,
                    center,
                    distance,
                    moved,
                },
                [first, second],
            ) => {
                let (x, y) = (first.location.x.0, first.location.y.0);
                let (u, v) = (second.location.x.0, second.location.y.0);
                let cur_center = [(x + u) * 0.5, (y + v) * 0.5];
                let cur_distance = (u - x).hypot(v - y).max(1.);
                let dx = cur_center[0] - center[0];
                let dy = cur_center[1] - center[1];
                if !moved && dx.abs().max(dy.abs()).max((distance - cur_distance).abs()) < 3. {
                    return;
                }
                self.gesture.replace(TouchGesture::Pinch {
                    origin,
                    center,
                    distance,
                    moved: true,
                });
                let mut at = origin;
                at.zoom_by(cur_distance / distance, center);
                at.pan([dx, dy]);
                self.camera.set(at);
            }
            (
                TouchGesture::Idle | TouchGesture::OneFinger { .. } | TouchGesture::Pinch { .. },
                _,
            ) => {}
        }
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
                self.gesture.replace(TouchGesture::Idle);
                self.load.set(ImageLoadState::Ready);
            })
            .on_error(move |_: &str| {
                if self.generation.get() == generation && self.index.get_untracked() == Some(index)
                {
                    self.load.set(ImageLoadState::Failed);
                }
            })
            .rotate(move || deg(self.camera.get().degrees()))
            .scale(move || {
                if self.load.get().is_ready() {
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
            self.load
                .get()
                .is_ready()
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
                    self.gesture.replace(TouchGesture::Idle);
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
                    .child(dynamic(move || match self.load.get() {
                        ImageLoadState::Loading => Some(label("正在载入图片", 17., MUTED)),
                        ImageLoadState::Failed => Some(label("图片暂时无法显示", 17., MUTED)),
                        ImageLoadState::Ready => None,
                    }))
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
                                    .child(control(Action::Rotate)),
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
                                                        if self.load.get().is_failed() {
                                                            "重试"
                                                        } else {
                                                            self.camera.get().button()
                                                        }
                                                    })
                                                    .on_press(move || self.toggle(None))
                                                    .child(label(
                                                        move || match self.load.get() {
                                                            ImageLoadState::Failed => "重试",
                                                            ImageLoadState::Ready => {
                                                                self.camera.get().button()
                                                            }
                                                            ImageLoadState::Loading => "放大",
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
        let viewer = Lightbox::new(false, signal(false), view);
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
