use super::*;
use mobile_client::preferences::{Preferences, SidebarWidths};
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
        let drag = stored(None::<(u32, f32, f32)>);
        let tap = stored(None::<f64>);
        let cancel = move || {
            if drag.replace(None).is_some() {
                state.preview.set(None);
            }
        };
        cleanup(cancel);
        effect(move || {
            let _ = window();
            let _ = lifecycle();
            cancel();
            tap.replace(None);
        });
        let active = move || {
            state
                .preview
                .with(|v| v.is_some_and(|(kind, _)| kind == self))
        };
        let hover = signal(false);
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
            })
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
                let policy = ctx.get_untracked();
                match event.phase {
                    TouchPhase::Start => {
                        shell.note_touch_input();
                        drag.replace(Some((point.id, x, self.width(policy))));
                    }
                    TouchPhase::Cancel => cancel(),
                    TouchPhase::Move | TouchPhase::End => {
                        let Some((id, start, width)) = drag.get() else {
                            return;
                        };
                        if id != point.id {
                            cancel();
                            return;
                        }
                        let delta = if self == Self::Navigation {
                            x - start
                        } else {
                            start - x
                        };
                        let end = event.phase == TouchPhase::End;
                        if delta.abs() < 3. && !untracked(active) {
                            if end {
                                cancel();
                                if tap
                                    .replace(Some(event.timestamp))
                                    .is_some_and(|t| (0.0..=350.).contains(&(event.timestamp - t)))
                                {
                                    tap.replace(None);
                                    state.commit(
                                        shell,
                                        self,
                                        (self == Self::Navigation)
                                            .then_some(SidebarWidths::RAIL_DEFAULT),
                                    );
                                }
                            }
                            return;
                        }
                        tap.replace(None);
                        let width = width + delta;
                        if end {
                            state.commit(shell, self, self.dragged(policy, width));
                            cancel();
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
            })
            .child(
                view()
                    .w(px(3.))
                    .h(px(42.))
                    .rounded_full()
                    .pointer_events(PointerEvents::None)
                    .bg(move || {
                        if active() || hover.get() {
                            rgb(tokens::ACCENT)
                        } else {
                            rgb(tokens::MUTED).opacity(0.42)
                        }
                    }),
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

#[derive(Clone, Copy)]
pub(crate) struct Sidebars {
    owner: Owner,
    preview: Signal<Option<(Sidebar, Option<u16>)>>,
    pending: Signal<Option<SidebarWidths>>,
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
            .unwrap_or_else(|| prefs.with(|p| p.sidebars));
        if let Some((kind, width)) = self.preview.get() {
            kind.set(&mut widths, width);
        }
        widths
    }

    fn commit(self, shell: Shell, kind: Sidebar, width: Option<u16>) {
        let pending = self.pending.get_untracked();
        let mut widths =
            pending.unwrap_or_else(|| shell.preferences.with_untracked(|p| p.sidebars));
        if kind.value(widths) == width {
            return;
        }
        kind.set(&mut widths, width);
        self.pending.set(Some(widths));
        if pending.is_some() {
            return;
        }
        self.owner.run(|| {
            spawn(async move {
                let client = shell.client.get();
                while let Some(sidebars) = self.pending.get_untracked() {
                    let expected = shell.preferences.get_untracked();
                    let mut next = expected.clone();
                    next.sidebars = sidebars;
                    let saved = client.update_preferences(expected, next).await;
                    shell.preferences.set(client.preferences());
                    if saved.is_err() {
                        log::warn!("unable to save sidebar width");
                    }
                    if self.pending.get_untracked() == Some(sidebars) {
                        self.pending.set(None);
                    }
                }
            })
        });
    }
}
