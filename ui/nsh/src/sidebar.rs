use super::*;
use mobile_client::preferences::{GridKind, GridWidth, GridWidths, Preferences, SidebarWidths};
use nsh_core::{TouchEvent, TouchPhase};
use policy::UiContext;
use ui_model::design;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sidebar {
    Navigation,
    Detail,
    Fullscreen,
}

impl Sidebar {
    pub(crate) const ALL: [Self; 3] = [Self::Navigation, Self::Detail, Self::Fullscreen];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Navigation => "导航栏宽度",
            Self::Detail => "详情侧栏宽度",
            Self::Fullscreen => "全屏侧栏宽度",
        }
    }

    pub(crate) fn value(self, widths: SidebarWidths) -> Option<u16> {
        match self {
            Self::Navigation => widths.navigation,
            Self::Detail => widths.detail,
            Self::Fullscreen => widths.fullscreen,
        }
    }

    pub(crate) fn set(self, widths: &mut SidebarWidths, value: Option<u16>) {
        match self {
            Self::Navigation => widths.navigation = value,
            Self::Detail => widths.detail = value,
            Self::Fullscreen => widths.fullscreen = value,
        }
    }

    fn limits(self, ctx: UiContext) -> (f32, f32) {
        match self {
            Self::Navigation => (f32::from(SidebarWidths::RAIL_MIN), ctx.rail_limit()),
            Self::Detail => ctx.detail_limits(ctx.detail_content_width()),
            Self::Fullscreen => (
                f32::from(design::PLAYER_DRAWER_MIN),
                (ctx.viewport.width.0 * 0.48 - ctx.overscan_padding().right)
                    .floor()
                    .min(f32::from(design::PLAYER_DRAWER_MAX)),
            ),
        }
    }

    fn width(self, ctx: UiContext) -> f32 {
        match self {
            Self::Navigation => ctx.rail_width(),
            Self::Detail => ctx.detail_right_pane_width(ctx.detail_content_width()),
            Self::Fullscreen => ctx.playback_panel_insets().right - ctx.overscan_padding().right,
        }
    }

    fn dragged(self, ctx: UiContext, width: f32) -> Option<u16> {
        let (min, max) = self.limits(ctx);
        if max < min {
            return None;
        }
        let width = if self == Self::Navigation {
            if width < (ctx.metrics().rail_width + min * ctx.rail_scale()) / 2. {
                return None;
            }
            width / ctx.rail_scale()
        } else {
            width
        };
        Some(width.round().clamp(min, max) as u16)
    }

    pub(crate) fn divider(self, shell: Shell) -> View {
        let ctx = shell.ui_ctx;
        let state = shell.sidebars;
        let id = match self {
            Self::Navigation => "sidebar-divider",
            Self::Detail => "detail-divider",
            Self::Fullscreen => "fullscreen-divider",
        };
        let handle = view()
            .absolute()
            .test_id(id)
            .label(self.title())
            .tooltip(kit::controls::icon_hint(if self == Self::Navigation {
                "拖动调整导航栏，双击展开到默认宽度"
            } else {
                "拖动调整侧栏，双击恢复自动宽度"
            }))
            .w(move || {
                let (min, max) = self.limits(ctx.get());
                px(if max > min || (self == Self::Navigation && max == min) {
                    16.
                } else {
                    0.
                })
            });
        let handle = width_handle(
            handle,
            shell,
            move || self.width(ctx.get_untracked()),
            move |event| {
                let policy = ctx.get_untracked();
                match event {
                    Resize::Cancel => state.preview.set(None),
                    Resize::Reset => state.commit(
                        shell,
                        self,
                        (self == Self::Navigation).then_some(SidebarWidths::RAIL_DEFAULT),
                    ),
                    Resize::Drag { start, delta, end } => {
                        let width = start
                            + if self == Self::Navigation {
                                delta
                            } else {
                                -delta
                            };
                        if end {
                            state.commit(shell, self, self.dragged(policy, width));
                        } else {
                            let preview = if self == Self::Navigation {
                                Some(
                                    (width / policy.rail_scale())
                                        .round()
                                        .min(policy.rail_limit())
                                        as u16,
                                )
                            } else {
                                self.dragged(policy, width)
                            };
                            state.preview.set(Some((self, preview)));
                        }
                    }
                }
            },
        );
        match self {
            Self::Navigation => handle.right_0().top_0().bottom_0(),
            Self::Detail => handle
                .left(move || px((ctx.get().detail_gap() - 16.) / 2.))
                .top_0()
                .bottom_0(),
            Self::Fullscreen => handle
                .right(move || px(ctx.get().playback_panel_insets().right - 8.))
                .top_0()
                .bottom_0(),
        }
    }
}

pub(crate) enum Resize {
    Cancel,
    Reset,
    Drag { start: f32, delta: f32, end: bool },
}

pub(crate) fn width_handle(
    handle: View,
    shell: Shell,
    width: impl Fn() -> f32 + 'static,
    change: impl Fn(Resize) + Copy + 'static,
) -> View {
    let drag = stored(None::<(u32, f32, f32)>);
    let active = signal(false);
    let hover = signal(false);
    let tap = stored(None::<f64>);
    let cancel = move || {
        drag.replace(None);
        tap.replace(None);
        if active.get_untracked() {
            active.set(false);
            change(Resize::Cancel);
        }
    };
    cleanup(cancel);
    effect(move || {
        let _ = window();
        let _ = lifecycle();
        cancel();
    });
    handle
        .overflow_hidden()
        .items_center()
        .justify_center()
        .on_mouse_enter(move |_: &MouseEvent| hover.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
        .on_touch(move |event: &TouchEvent| {
            let [point] = event.points.as_slice() else {
                cancel();
                return;
            };
            let x = point.page.x.0;
            match event.phase {
                TouchPhase::Start => {
                    shell.note_touch_input();
                    drag.replace(Some((point.id, x, width())));
                }
                TouchPhase::Cancel => cancel(),
                TouchPhase::Move | TouchPhase::End => {
                    let Some((id, origin, start)) = drag.get() else {
                        return;
                    };
                    if id != point.id {
                        cancel();
                        return;
                    }
                    let delta = x - origin;
                    let end = event.phase == TouchPhase::End;
                    if delta.abs() < 3. && !active.get_untracked() {
                        if end {
                            drag.replace(None);
                            if tap
                                .replace(Some(event.timestamp))
                                .is_some_and(|t| (0.0..=350.).contains(&(event.timestamp - t)))
                            {
                                tap.replace(None);
                                change(Resize::Reset);
                            }
                        }
                        return;
                    }
                    tap.replace(None);
                    active.set(true);
                    change(Resize::Drag { start, delta, end });
                    if end {
                        cancel();
                    }
                }
            }
        })
        .child(
            view()
                .w(px(3.))
                .h(px(42.))
                .rounded_full()
                .pointer_events(PointerEvents::None)
                .bg(move || {
                    if active.get() || hover.get() {
                        rgb(tokens::ACCENT)
                    } else {
                        rgb(tokens::MUTED).opacity(0.42)
                    }
                }),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Widths {
    sidebars: SidebarWidths,
    grids: GridWidths,
}

impl From<&Preferences> for Widths {
    fn from(p: &Preferences) -> Self {
        Self {
            sidebars: p.sidebars,
            grids: p.grid_widths,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sidebars {
    owner: Owner,
    preview: Signal<Option<(Sidebar, Option<u16>)>>,
    pending: Signal<Option<Widths>>,
}

impl Sidebars {
    pub(crate) fn new() -> Self {
        Self {
            owner: Owner::current(),
            preview: signal(None),
            pending: signal(None),
        }
    }

    pub(crate) fn widths(self, prefs: Signal<Preferences>) -> SidebarWidths {
        let mut widths = self
            .pending
            .get()
            .map(|w| w.sidebars)
            .unwrap_or_else(|| prefs.with(|p| p.sidebars));
        if let Some((kind, width)) = self.preview.get() {
            kind.set(&mut widths, width);
        }
        widths
    }

    fn commit(self, shell: Shell, kind: Sidebar, width: Option<u16>) {
        self.save(shell, |w| kind.set(&mut w.sidebars, width));
    }

    pub(crate) fn grid(self, shell: Shell, kind: GridKind) -> GridWidth {
        self.pending
            .get()
            .map(|w| w.grids)
            .unwrap_or_else(|| shell.preferences.with(|p| p.grid_widths))
            .get(kind)
    }

    pub(crate) fn commit_grid(self, shell: Shell, kind: GridKind, value: Option<(f32, bool)>) {
        self.save(shell, |w| {
            w.grids.set(kind, w.grids.get(kind).resized(kind, value))
        });
    }

    fn save(self, shell: Shell, apply: impl FnOnce(&mut Widths)) {
        let pending = self.pending.get_untracked();
        let current =
            pending.unwrap_or_else(|| shell.preferences.with_untracked(|p| Widths::from(p)));
        let mut widths = current;
        apply(&mut widths);
        if widths == current {
            return;
        }
        self.pending.set(Some(widths));
        if pending.is_some() {
            return;
        }
        self.owner.run(|| {
            spawn(async move {
                let client = shell.client.get();
                while let Some(widths) = self.pending.get_untracked() {
                    let expected = shell.preferences.get_untracked();
                    let mut next = expected.clone();
                    next.sidebars = widths.sidebars;
                    next.grid_widths = widths.grids;
                    let saved = client.update_preferences(expected, next).await;
                    shell.preferences.set(client.preferences());
                    if saved.is_err() {
                        log::warn!("unable to save layout widths");
                    }
                    if self.pending.get_untracked() == Some(widths) {
                        self.pending.set(None);
                    }
                }
            })
        });
    }
}
