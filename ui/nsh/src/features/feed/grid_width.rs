use super::*;
use crate::sidebar::{Resize, width_handle};
use mobile_client::preferences::{CardList, GridKind};
use ui_model::design;

const MIN_DYNAMICS_WIDTH: f32 = 440.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Grid(GridKind),
    Dynamics,
}

#[derive(Clone, Copy, PartialEq)]
struct Pane {
    target: ResizeTarget,
    minimum: f32,
    custom: bool,
    maximum: f32,
    viewport: f32,
}

#[derive(Clone, Copy)]
pub(super) struct GridResize {
    pane: Memo<Option<Pane>>,
    preview: Signal<Option<(f32, bool)>>,
}

impl GridResize {
    pub(super) fn new(shell: Shell, route: Signal<Browse>) -> Self {
        let pane = computed(move || {
            let ctx = shell.policy();
            if !ctx.is_tablet() {
                return None;
            }
            let target = route.with(|r| match r {
                Browse::Search(_) => Some(ResizeTarget::Grid(GridKind::Shared)),
                Browse::Live(..) => Some(ResizeTarget::Grid(GridKind::Live)),
                Browse::Channel(_) | Browse::Home(_) => Some(ResizeTarget::Grid(if r.portrait() {
                    GridKind::Posters
                } else {
                    GridKind::Home
                })),
                r if social::posts(r) => Some(ResizeTarget::Dynamics),
                _ => None,
            })?;
            let viewport = ctx.content_width() - ctx.rail_width();
            let maximum = (viewport - 2. * ctx.grid_margin()).max(1.);
            let (minimum, custom) = match target {
                ResizeTarget::Grid(kind) => {
                    let list = if kind == GridKind::Shared {
                        CardList::Search
                    } else {
                        CardList::Browse
                    };
                    let (base, custom) = shell
                        .preferences
                        .with(|p| (p.card_width(list), p.card_widths.get(list).is_some()));
                    (kind.minimum_width(base).min(maximum), custom)
                }
                ResizeTarget::Dynamics => (MIN_DYNAMICS_WIDTH.min(maximum), false),
            };
            Some(Pane {
                target,
                minimum,
                custom,
                maximum,
                viewport,
            })
        });
        Self {
            pane,
            preview: signal(None),
        }
    }

    pub(super) fn manual(self, shell: Shell) -> Option<(f32, f32)> {
        let p = self.pane.get()?;
        let ResizeTarget::Grid(kind) = p.target else {
            return None;
        };
        let width = match self.preview.get() {
            Some((width, _)) => width,
            None => shell
                .sidebars
                .grid(shell, kind)
                .resolve(kind, p.maximum)
                .or_else(|| p.custom.then_some(p.maximum))?,
        };
        Some((width.clamp(p.minimum, p.maximum), p.minimum))
    }

    pub(super) fn manual_dynamics(self, shell: Shell) -> Option<f32> {
        let p = self.pane.get()?;
        if p.target != ResizeTarget::Dynamics {
            return None;
        }
        let width = match self.preview.get() {
            Some((width, _)) => width,
            None => shell
                .sidebars
                .dynamics_width(shell)
                .resolve(GridKind::Home, p.maximum)?,
        };
        Some(width.clamp(p.minimum, p.maximum))
    }

    pub(super) fn overlay(self, b: Browser) -> impl IntoElement {
        dynamic(move || {
            if b.covered() {
                return None;
            }
            let pane = self.pane.get().filter(|p| p.maximum > p.minimum)?;
            Some(untracked(|| self.handles(b, pane)))
        })
    }

    fn handles(self, b: Browser, pane: Pane) -> View {
        let shell = b.shell;
        let geometry = b.geometry;
        const HIT_WIDTH: f32 = 20.;
        let dynamics = pane.target == ResizeTarget::Dynamics;
        let inset = if dynamics { 0. } else { TileMetrics::INSET };
        let gutter = move || geometry.get().margin + inset;
        let width = move || pane.viewport - 2. * gutter();
        let pending = stored(None);
        let commit = move |value: Option<(f32, bool)>| match pane.target {
            ResizeTarget::Grid(kind) => shell.sidebars.commit_grid(shell, kind, value),
            ResizeTarget::Dynamics => shell.sidebars.commit_dynamics_width(shell, value),
        };
        let handle = move |left: bool| {
            let offset = move || px((gutter() - HIT_WIDTH).max(0.));
            let base = view()
                .absolute()
                .top_0()
                .bottom_0()
                .w(move || px(gutter().min(HIT_WIDTH)))
                .label(if dynamics {
                    "动态栏宽度"
                } else {
                    "内容网格宽度"
                })
                .tooltip(kit::controls::icon_hint(if dynamics {
                    "拖动调整动态栏宽度，双击切换自动宽度"
                } else {
                    "拖动调整内容网格宽度，双击切换自动宽度"
                }));
            let base = if left {
                base.left(offset).test_id("grid-left")
            } else {
                base.right(offset).test_id("grid-right")
            };
            width_handle(
                base,
                shell,
                move || untracked(width),
                move |event| match event {
                    Resize::Cancel => {
                        pending.replace(None);
                        self.preview.set(None);
                    }
                    Resize::Reset => commit(None),
                    Resize::Drag { start, delta, end } => {
                        let target = start + if left { -2. * delta } else { 2. * delta };
                        let value = design::resized_width(target, pane.minimum, pane.maximum);
                        if end {
                            commit(Some(value));
                        } else if pending.replace(Some(value)).is_none() {
                            drop(request_animation_frame(move |_| {
                                if let Some(latest) = pending.replace(None) {
                                    self.preview.set(Some(latest));
                                }
                            }));
                        }
                    }
                },
            )
        };
        view()
            .absolute()
            .inset_0()
            .right(move || px(shell.policy().overscan_padding().right))
            .bottom(move || px(shell.policy().overscan_padding().bottom))
            .pointer_events(PointerEvents::BoxNone)
            .items_center()
            .child(handle(true))
            .child(handle(false))
            .child(when(
                move || self.preview.get().is_some(),
                move || {
                    ui_nsh_widgets::status::toast(shell.ui_ctx, move || {
                        format!("{} 列 · {:.0} dp", geometry.get().columns, width())
                    })
                    .test_id("grid-width-preview")
                    .mt(px(tokens::space::LG))
                },
            ))
    }
}
