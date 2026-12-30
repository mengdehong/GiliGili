use super::*;
use nsh_client::preferences::{
    GridKind, GridWidth, LayoutPrefs, PlaybackLayouts, PlaybackSurface, PlayerSidebarTab,
    Preferences, SidebarWidths,
};
use policy::UiContext;
use ui_model::{
    design,
    player_sidebar::{ExpandedSidebar, TheaterDrawerMode},
    split_sidebar::SidebarMemory,
};
use ui_nsh_widgets::nav_shell;

#[derive(Clone, Copy)]
pub(crate) struct TheaterDividerLayout {
    pub(crate) viewport: f32,
    pub(crate) top: f32,
    pub(crate) height: f32,
    pub(crate) right_edge: f32,
    pub(crate) width: f32,
    pub(crate) mode: TheaterDrawerMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sidebar {
    Navigation,
    Detail,
    Fullscreen,
}

impl Sidebar {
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
        self.divider_at(shell, move || self.width(shell.ui_ctx.get_untracked()))
    }

    pub(crate) fn divider_at(self, shell: Shell, width: impl Fn() -> f32 + Copy + 'static) -> View {
        let ctx = shell.ui_ctx;
        let state = shell.sidebars;
        let id = match self {
            Self::Navigation => "sidebar-divider",
            Self::Detail => "detail-divider",
            Self::Fullscreen => "fullscreen-divider",
        };
        const HANDLE_WIDTH: f32 = 16.;
        let handle = view()
            .absolute()
            .test_id(id)
            .label(self.title())
            .tooltip(kit::controls::icon_hint(if self == Self::Navigation {
                "拖动调整导航栏，双击展开或收起"
            } else {
                "拖动调整侧栏，双击恢复自动宽度"
            }))
            .w(move || {
                let (min, max) = self.limits(ctx.get());
                px(if max > min || (self == Self::Navigation && max == min) {
                    HANDLE_WIDTH
                } else {
                    0.
                })
            });
        let handle = width_handle(handle, shell, width, move |event| {
            let policy = ctx.get_untracked();
            match event {
                Resize::Cancel => state.preview.set(None),
                Resize::Reset => {
                    if self == Self::Navigation {
                        state.toggle_navigation(shell);
                    } else {
                        state.commit(shell, self, None);
                    }
                }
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
        });
        match self {
            Self::Navigation => handle.right(px(-HANDLE_WIDTH * 0.5)).top_0().bottom_0(),
            Self::Detail => handle
                .left(move || px((ctx.get().detail_gap() - HANDLE_WIDTH) * 0.5))
                .top_0()
                .bottom_0(),
            Self::Fullscreen => handle
                .right(move || px(ctx.get().playback_panel_insets().right - HANDLE_WIDTH * 0.5))
                .top_0()
                .bottom_0(),
        }
    }
}

pub(crate) use nav_shell::Resize;

pub(crate) fn width_handle(
    handle: View,
    shell: Shell,
    width: impl Fn() -> f32 + 'static,
    change: impl Fn(Resize) + Copy + 'static,
) -> View {
    nav_shell::width_handle(handle, move || shell.note_touch_input(), width, change)
}

#[derive(Clone, Copy)]
pub(crate) struct Sidebars {
    owner: Owner,
    preview: Signal<Option<(Sidebar, Option<u16>)>>,
    pending: Signal<Option<LayoutPrefs>>,
}

impl Sidebars {
    pub(crate) fn new() -> Self {
        Self {
            owner: Owner::current(),
            preview: signal(None),
            pending: signal(None),
        }
    }

    fn current(self, shell: Shell) -> LayoutPrefs {
        self.pending
            .get()
            .unwrap_or_else(|| shell.preferences.with(Preferences::layout))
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

    pub(crate) fn toggle_navigation(self, shell: Shell) {
        let policy = shell.ui_ctx.get_untracked();
        if !policy.is_tablet() || policy.rail_limit() < f32::from(SidebarWidths::RAIL_MIN) {
            return;
        }
        self.save(shell, |w| {
            w.sidebars.toggle_navigation();
        });
    }

    pub(crate) fn grid(self, shell: Shell, kind: GridKind) -> GridWidth {
        self.current(shell).grid_widths.get(kind)
    }

    pub(crate) fn commit_grid(self, shell: Shell, kind: GridKind, value: Option<(f32, bool)>) {
        self.save(shell, |w| {
            w.grid_widths
                .set(kind, w.grid_widths.get(kind).resized(kind, value))
        });
    }

    pub(crate) fn dynamics_width(self, shell: Shell) -> GridWidth {
        self.current(shell).grid_widths.dynamics()
    }

    pub(crate) fn commit_dynamics_width(self, shell: Shell, value: Option<(f32, bool)>) {
        self.save(shell, |w| {
            let next = w.grid_widths.dynamics().resized(GridKind::Home, value);
            w.grid_widths.set_dynamics(next);
        });
    }

    pub(crate) fn playback_layouts(self, shell: Shell) -> PlaybackLayouts {
        self.pending
            .get_untracked()
            .map(|w| w.playback_layouts)
            .unwrap_or_else(|| shell.preferences.with_untracked(|p| p.playback_layouts))
    }

    pub(crate) fn commit_theater(self, shell: Shell, surface: PlaybackSurface, theater: bool) {
        self.save(shell, |w| w.playback_layouts.set_theater(surface, theater));
    }

    pub(crate) fn theater_sidebar_open(self, shell: Shell) -> bool {
        self.pending
            .get_untracked()
            .map(|w| w.theater_sidebar_open)
            .unwrap_or_else(|| shell.preferences.with_untracked(|p| p.theater_sidebar_open))
    }

    pub(crate) fn commit_theater_sidebar(self, shell: Shell, open: bool) {
        self.save(shell, |w| w.theater_sidebar_open = open);
    }

    pub(crate) fn theater_sidebar_tab(self, shell: Shell) -> PlayerSidebarTab {
        self.pending
            .get_untracked()
            .map(|w| w.theater_sidebar_tab)
            .unwrap_or_else(|| shell.preferences.with_untracked(|p| p.theater_sidebar_tab))
    }

    pub(crate) fn commit_theater_sidebar_tab(self, shell: Shell, tab: PlayerSidebarTab) {
        self.save(shell, |w| w.theater_sidebar_tab = tab);
    }

    pub(crate) fn theater_divider(
        self,
        shell: Shell,
        layout: impl Fn() -> TheaterDividerLayout + Copy + 'static,
    ) -> View {
        const HANDLE_WIDTH: f32 = 16.;
        let handle = view()
            .absolute()
            .right(move || px(layout().right_edge - HANDLE_WIDTH * 0.5))
            .top(move || px(layout().top))
            .h(move || px(layout().height))
            .test_id("theater-sidebar-divider")
            .label("调整侧栏宽度")
            .tooltip(kit::controls::icon_hint("拖动调整侧栏，双击恢复自动宽度"))
            .w(move || {
                let current = layout();
                px(
                    if ExpandedSidebar::can_resize(current.viewport, current.mode) {
                        HANDLE_WIDTH
                    } else {
                        0.
                    },
                )
            });
        width_handle(
            handle,
            shell,
            move || layout().width,
            move |event| {
                let current = layout();
                let (min, max) = ExpandedSidebar::width_limits(current.viewport, current.mode);
                match event {
                    Resize::Cancel => self.preview.set(None),
                    Resize::Reset => {
                        self.preview.set(None);
                        self.commit(shell, Sidebar::Fullscreen, None);
                    }
                    Resize::Drag { start, delta, end } => {
                        let target = (start - delta).round().clamp(min, max.max(min)) as u16;
                        if end {
                            self.preview.set(None);
                            self.commit(shell, Sidebar::Fullscreen, Some(target));
                        } else {
                            self.preview.set(Some((Sidebar::Fullscreen, Some(target))));
                        }
                    }
                }
            },
        )
    }

    pub(crate) fn split_sidebar(self, shell: Shell) -> SidebarMemory {
        self.pending
            .get_untracked()
            .map(|w| w.split_sidebar)
            .unwrap_or_else(|| shell.preferences.with_untracked(|p| p.split_sidebar))
    }

    pub(crate) fn commit_split_sidebar(self, shell: Shell, memory: SidebarMemory) {
        self.save(shell, |w| w.split_sidebar = memory);
    }

    fn save(self, shell: Shell, apply: impl FnOnce(&mut LayoutPrefs)) {
        let pending = self.pending.get_untracked();
        let current =
            pending.unwrap_or_else(|| shell.preferences.with_untracked(Preferences::layout));
        let mut layout = current;
        apply(&mut layout);
        if layout == current {
            return;
        }
        self.pending.set(Some(layout));
        if pending.is_some() {
            return;
        }
        self.owner.run(|| {
            spawn(async move {
                let client = shell.client.get();
                while let Some(layout) = self.pending.get_untracked() {
                    match client
                        .update_layout(move |target| {
                            *target = layout;
                        })
                        .await
                    {
                        Ok(updated) => shell.preferences.set(updated),
                        Err(_) => {
                            shell.preferences.set(client.preferences());
                            log::warn!("unable to save layout preferences");
                        }
                    }
                    if self.pending.get_untracked() == Some(layout) {
                        self.pending.set(None);
                    }
                }
            })
        });
    }
}
