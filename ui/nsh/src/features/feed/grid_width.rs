use super::*;
use crate::sidebar::{Resize, width_handle};
use mobile_client::preferences::{CardList, GridKind};
use ui_model::design;

#[derive(Clone, Copy, PartialEq)]
struct Pane {
    kind: GridKind,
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
            let kind = route.with(|r| match r {
                Browse::Search(_) => Some(GridKind::Shared),
                Browse::Live(..) => Some(GridKind::Live),
                Browse::Channel(_) | Browse::Home(_) => Some(if r.portrait() {
                    GridKind::Posters
                } else {
                    GridKind::Home
                }),
                _ => None,
            })?;
            let viewport = ctx.content_width() - ctx.rail_width();
            let maximum = (viewport - 2. * ctx.grid_margin()).max(1.);
            let list = if kind == GridKind::Shared {
                CardList::Search
            } else {
                CardList::Browse
            };
            let (base, custom) = shell
                .preferences
                .with(|p| (p.card_width(list), p.card_widths.get(list).is_some()));
            let minimum = kind.minimum_width(base).min(maximum);
            Some(Pane {
                kind,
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
        let width = match self.preview.get() {
            Some((width, _)) => width,
            None => shell
                .sidebars
                .grid(shell, p.kind)
                .resolve(p.kind, p.maximum)
                .or_else(|| p.custom.then_some(p.maximum))?,
        };
        Some((width.clamp(p.minimum, p.maximum), p.minimum))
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
        let gutter = move || geometry.get().margin + TileMetrics::INSET;
        let width = move || pane.viewport - 2. * gutter();
        let pending = stored(None);
        let handle = move |left: bool| {
            let offset = move || px((gutter() - HIT_WIDTH).max(0.));
            let base = view()
                .absolute()
                .top_0()
                .bottom_0()
                .w(move || px(gutter().min(HIT_WIDTH)))
                .label("内容网格宽度")
                .tooltip(kit::controls::icon_hint(
                    "拖动调整内容网格宽度，双击切换自动宽度",
                ));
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
                    Resize::Reset => shell.sidebars.commit_grid(shell, pane.kind, None),
                    Resize::Drag { start, delta, end } => {
                        let target = start + if left { -2. * delta } else { 2. * delta };
                        let value = design::resized_width(target, pane.minimum, pane.maximum);
                        if end {
                            shell.sidebars.commit_grid(shell, pane.kind, Some(value));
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
                    view()
                        .test_id("grid-width-preview")
                        .mt(px(16.))
                        .rounded(px(tokens::radius::MD))
                        .px(px(14.))
                        .py(px(8.))
                        .bg(rgb(tokens::player::SCRIM).opacity(0.92))
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(move || {
                                format!("{} 列 · {:.0} dp", geometry.get().columns, width())
                            })
                            .text_color(tokens::INK)
                            .text_size(px(14.)),
                        )
                },
            ))
    }
}
