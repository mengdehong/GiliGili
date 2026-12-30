mod fonts;
mod palette;

pub use fonts::{InterfaceFonts, PreparedInterfaceFonts};
pub use palette::{BackdropPreview, Palette, StatusColor};

use std::{cell::RefCell, time::Duration};

use app_core::segments::Category;
use gpui_kit::{
    AnyElement, App, FontWeight, Global, IntoElement, RenderScope, Rgba, Window,
    base::{self, ScrollbarMode, ScrollbarStyles},
    black,
    component::{Theme, ThemeMode},
    px, rgb,
};

use ui_core::preferences::ThemeSettings;
use super::motion;

pub const SCROLLBAR_TRACK_WIDTH: f32 = 12.;

pub fn segment_color(category: Category) -> Rgba {
    rgb(ui_core::design::theme::segment_color(category))
}

pub fn apply(theme: &ThemeSettings, window: &Window, family: &str, cx: &mut App) {
    let mode = theme.effective_mode(window.appearance());
    let palette = Palette::for_mode(theme, mode);
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    Theme::update(cx, |theme| {
        theme.font_family = family.to_owned().into();
        theme.font_size = super::BASE_REM_SIZE;
        theme.radius = px(4.);
        theme.radius_lg = px(6.);
        theme.window_radius = px(0.);
        theme.focus_ring = false;
        theme.scrollbar_mode = ScrollbarMode::Hover;
        theme.notification.autohide_timeout = Duration::from_secs(2);
        motion::configure(&mut theme.motion);

        apply_colors(theme, palette);
        theme.tokens = theme.colors.into();
    });
    let player_palette = palette.player();
    cx.set_global(PlayerTheme {
        standard: palette_scope(player_palette, false, cx).with_global(player_palette),
        sidebar: palette_scope(player_palette, true, cx).with_global(player_palette),
    });
    cx.set_global(GalleryTheme(palette_scope(palette.gallery(), false, cx)));

    let base = base::Theme::global_mut(cx);
    let transparent = gpui_kit::transparent_black();
    let thumb = |style: base::ScrollbarThumbStyle, active| {
        style
            .bg(rgb(if active {
                palette.scrollbar_hover
            } else {
                palette.input
            }))
            .width(px(if active { 6. } else { 4. }))
            .radius(px(if active { 3. } else { 2. }))
            .min_length(px(28.))
            .inset(px(2.))
    };
    let track = |style: base::ScrollbarTrackStyle| {
        style
            .width(px(SCROLLBAR_TRACK_WIDTH))
            .bg(transparent)
            .border_color(transparent)
    };
    let styles = ScrollbarStyles::default()
        .track(track)
        .track_hover(track)
        .track_active(track)
        .thumb(|style| thumb(style, false))
        .thumb_hover(|style| thumb(style, true))
        .thumb_active(|style| thumb(style, true));
    let motion = motion::scrollbar(base.scrollbar.motion());
    base.scrollbar = base.scrollbar.clone().with_styles(styles).with_motion(motion);

    let mut edge = base.clone();
    edge.scrollbar = edge
        .scrollbar
        .with_mode(ScrollbarMode::Hover)
        .with_motion(motion.with_idle(Duration::ZERO));
    cx.set_global(EdgeScrollbarTheme(RenderScope::default().with_global(edge)));
    cx.set_global(WallpaperTheme::default());
}

pub fn sync_window_backdrop(fill: Rgba, window: &mut Window, cx: &mut App) {
    if let Some(Some(root)) = window.root::<gpui_kit::component::Root>() {
        let next = Some(fill.into());
        let changed = root.update(cx, |root, _| {
            let style = gpui_kit::Styled::style(root);
            if style.background == next {
                return false;
            }
            style.background = next;
            true
        });
        if changed {
            window.refresh();
        }
    }
}

pub struct EdgeScrollbarTheme(RenderScope);

impl Global for EdgeScrollbarTheme {}

impl EdgeScrollbarTheme {
    pub fn scope(child: impl IntoElement, cx: &App) -> AnyElement {
        cx.global::<Self>().0.wrap(child)
    }
}

pub struct PlayerTheme {
    standard: RenderScope,
    sidebar: RenderScope,
}

impl Global for PlayerTheme {}

impl PlayerTheme {
    pub fn scope(child: impl IntoElement, cx: &App) -> AnyElement {
        cx.global::<Self>().standard.wrap(child)
    }

    pub fn sidebar_scope(child: impl IntoElement, cx: &App) -> AnyElement {
        cx.global::<Self>().sidebar.wrap(child)
    }
}

pub struct GalleryTheme(RenderScope);

impl Global for GalleryTheme {}

impl GalleryTheme {
    pub fn scope(child: impl IntoElement, cx: &App) -> AnyElement {
        cx.global::<Self>().0.wrap(child)
    }
}

#[derive(Default)]
struct WallpaperTheme(RefCell<Option<(Palette, RenderScope)>>);

impl Global for WallpaperTheme {}
impl Global for Palette {}

pub fn workspace(palette: Palette, preview: bool, child: impl IntoElement, cx: &App) -> AnyElement {
    if !preview && !palette.has_wallpaper() {
        return child.into_any_element();
    }
    let make_scope = || palette_scope(palette, false, cx).with_global(palette);
    if preview {
        return make_scope().wrap(child);
    }
    let mut cached = cx.global::<WallpaperTheme>().0.borrow_mut();
    if let Some((key, scope)) = cached.as_ref()
        && *key == palette
    {
        return scope.wrap(child);
    }
    let scope = make_scope();
    let element = scope.wrap(child);
    *cached = Some((palette, scope));
    element
}

fn palette_scope(palette: Palette, compact_scrollbars: bool, cx: &App) -> RenderScope {
    use gpui_kit::component::theme::ThemeColor;

    let mut theme = Theme::global(cx).clone();
    if theme.is_dark() != palette.is_dark() {
        (theme.mode, theme.colors) = if palette.is_dark() {
            (ThemeMode::Dark, *ThemeColor::dark())
        } else {
            (ThemeMode::Light, *ThemeColor::light())
        };
    }
    apply_colors(&mut theme, palette);
    theme.tokens = theme.colors.into();
    let mut base = theme.base_theme();
    let motion = motion::scrollbar(base.scrollbar.motion());
    base.scrollbar = base.scrollbar.with_motion(motion);
    if compact_scrollbars {
        let active_thumb = |style: base::ScrollbarThumbStyle| style.width(px(4.)).radius(px(2.));
        let styles = base
            .scrollbar
            .styles()
            .clone()
            .thumb(|style| style.width(px(3.)).radius(px(1.5)))
            .thumb_hover(active_thumb)
            .thumb_active(active_thumb);
        base.scrollbar = base.scrollbar.with_styles(styles);
    }
    RenderScope::default().with_global(base).with_global(theme)
}

impl Palette {
    pub fn segmented_background(self) -> gpui_kit::Hsla {
        if self.has_wallpaper() {
            rgb(self.ink).opacity(0.15 * self.interface_alpha()).into()
        } else if self.is_dark() {
            rgb(self.hover).into()
        } else {
            black().opacity(0.05)
        }
    }
}

fn apply_colors(theme: &mut Theme, palette: Palette) {
    theme.primary_button_weight = palette.has_wallpaper().then_some(FontWeight::MEDIUM);
    theme.selected_tab_weight = palette.has_wallpaper().then_some(FontWeight::SEMIBOLD);
    theme.segmented_thumb = palette.segment_fill().map(Into::into);
    theme.input_surface = palette.has_wallpaper().then(|| palette.control_fill().into());
    let colors = &mut theme.colors;
    let background = rgb(palette.background).into();
    let chrome = palette.navigation_fill().into();
    let ink = rgb(palette.ink).into();
    let muted = rgb(palette.muted).into();
    let border = if palette.has_wallpaper() {
        palette.panel_border().into()
    } else if palette.is_dark() {
        rgb(palette.border).into()
    } else {
        black().opacity(0.09)
    };
    let hover = palette.hover_fill().into();
    let pressed = palette.pressed_fill().into();
    let selection = palette.selection_fill().into();
    let accent = rgb(palette.accent).into();

    colors.background = background;
    colors.list = palette.background_fill().into();
    colors.list_even = colors.list;
    colors.tab_bar = colors.list;
    colors.tab = colors.list;
    colors.tab_active = colors.list;
    colors.tab_bar_segmented = palette.segmented_background();
    colors.title_bar = chrome;
    colors.sidebar = chrome;
    colors.popover = palette.popover_fill().into();
    colors.muted = palette.surface_fill().into();
    colors.button = palette.control_fill().into();
    colors.border = border;
    colors.title_bar_border = if palette.has_wallpaper() {
        palette.navigation_divider().into()
    } else {
        border
    };
    colors.sidebar_border = colors.title_bar_border;
    colors.input = if palette.has_wallpaper() || palette.is_dark() {
        border
    } else {
        black().opacity(0.12)
    };
    colors.scrollbar = gpui_kit::transparent_black();
    colors.scrollbar_thumb = rgb(palette.input).into();
    colors.scrollbar_thumb_hover = rgb(palette.scrollbar_hover).into();
    colors.foreground = ink;
    colors.sidebar_foreground = ink;
    colors.popover_foreground = ink;
    colors.button_foreground = ink;
    colors.secondary_foreground = ink;
    colors.button_secondary_foreground = ink;
    colors.accent_foreground = ink;
    colors.muted_foreground = muted;
    colors.tab_foreground = muted;
    colors.accent = hover;
    colors.secondary = palette.subtle_fill().into();
    colors.button_secondary = colors.secondary;
    colors.button_hover = hover;
    colors.secondary_hover = hover;
    colors.button_secondary_hover = pressed;
    colors.list_hover = hover;
    colors.skeleton = colors.secondary;
    colors.button_active = pressed;
    colors.secondary_active = pressed;
    colors.button_secondary_active = pressed;
    colors.selection = selection;
    colors.sidebar_accent = selection;
    colors.list_active = selection;
    colors.link = accent;
    colors.link_hover = accent;
    colors.link_active = accent;
    colors.sidebar_accent_foreground = rgb(palette.chrome_accent()).into();
    colors.tab_active_foreground = accent;
    colors.list_active_border = rgb(palette.focus_ring()).into();
    colors.list_highlight_foreground = accent;
    colors.ring = rgb(palette.focus_ring()).into();
    colors.caret = accent;
    colors.primary = rgb(palette.primary_fill()).into();
    colors.switch = if palette.has_generated_colors() {
        rgb(palette.input).into()
    } else {
        colors.background.blend(colors.foreground.alpha(0.24))
    };
    colors.switch_thumb = if palette.has_generated_colors() {
        rgb(palette.on_accent()).into()
    } else if palette.is_dark() {
        ink
    } else {
        background
    };
    colors.primary_hover = rgb(palette.primary_hover).into();
    colors.primary_active = rgb(palette.primary_active).into();
    colors.primary_foreground = rgb(palette.on_accent()).into();
    colors.button_primary = colors.primary;
    colors.button_primary_hover = colors.primary_hover;
    colors.button_primary_active = colors.primary_active;
    colors.button_primary_foreground = colors.primary_foreground;
    colors.progress_bar = colors.primary;
    colors.slider_thumb = colors.primary;
    colors.sidebar_primary = colors.primary;
    colors.sidebar_primary_foreground = colors.primary_foreground;

    colors.danger = rgb(palette.danger.ink).into();
    colors.danger_foreground = rgb(palette.danger.on_fill).into();
    colors.danger_hover = rgb(palette.danger_hover()).into();
    colors.danger_active = rgb(palette.danger_active()).into();
    colors.button_danger = colors.danger;
    colors.button_danger_foreground = colors.danger_foreground;
    colors.button_danger_hover = colors.danger_hover;
    colors.button_danger_active = colors.danger_active;
    colors.warning = rgb(palette.warning.ink).into();
    colors.warning_foreground = rgb(palette.warning.on_fill).into();
    colors.warning_hover = colors.warning;
    colors.warning_active = colors.warning;
    colors.button_warning = colors.warning;
    colors.button_warning_foreground = colors.warning_foreground;
    colors.button_warning_hover = colors.warning;
    colors.button_warning_active = colors.warning;
    colors.success = rgb(palette.success.ink).into();
    colors.success_foreground = rgb(palette.success.on_fill).into();
    colors.success_hover = colors.success;
    colors.success_active = colors.success;
    colors.button_success = colors.success;
    colors.button_success_foreground = colors.success_foreground;
    colors.button_success_hover = colors.success;
    colors.button_success_active = colors.success;
    colors.info = rgb(palette.info.ink).into();
    colors.info_foreground = rgb(palette.info.on_fill).into();
    colors.info_hover = colors.info;
    colors.info_active = colors.info;
    colors.button_info = colors.info;
    colors.button_info_foreground = colors.info_foreground;
    colors.button_info_hover = colors.info;
    colors.button_info_active = colors.info;
}

pub use ui_core::design::{COVER_TIME, player};

#[cfg(test)]
mod tests {
    use super::*;
    use ui_core::preferences::WallpaperAdjustments;

    #[test]
    fn notification_timeout_resumes_when_pointer_leaves_the_window() {
        use gpui_kit::{
            AppContext, Empty, MouseExitEvent, TestAppContext, TestDispatcher,
            component::{Root, WindowExt},
            point,
        };

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|window, cx| {
            apply(&Default::default(), window, "System", cx);
            Root::new(cx.new(|_| Empty), window, cx)
        });
        cx.update(|window, cx| window.push_notification("已保存", cx));
        cx.dispatcher.advance_clock(Duration::from_millis(500));
        let inside = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let settings = &Theme::global(cx).notification;
            point(
                window.viewport_size().width - settings.margins.right - settings.width / 2.,
                settings.margins.top + px(20.),
            )
        });
        cx.simulate_mouse_move(inside, None, Default::default());
        cx.dispatcher.advance_clock(Duration::from_secs(3));
        cx.update(|window, cx| assert_eq!(window.notifications(cx).len(), 1));
        cx.simulate_event(MouseExitEvent::default());
        cx.dispatcher.advance_clock(Duration::from_secs(3));
        cx.update(|window, cx| assert!(window.notifications(cx).is_empty()));
    }

    #[test]
    fn component_surfaces_follow_the_window_and_reset_without_wallpaper() {
        for base in [Palette::LIGHT, Palette::DARK] {
            let mut theme = Theme::default();
            theme.mode = if base.is_dark() {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            apply_colors(&mut theme, base);
            let input = theme.input_background();
            let border = theme.border;
            for percent in [0, 42, 100] {
                let palette = base.with_wallpaper(
                    WallpaperAdjustments {
                        interface_opacity: Some(percent),
                        ..Default::default()
                    },
                    rgb(base.background),
                );
                apply_colors(&mut theme, palette);
                assert_eq!(theme.primary_button_weight, Some(FontWeight::MEDIUM));
                assert_eq!(theme.selected_tab_weight, Some(FontWeight::SEMIBOLD));
                assert_eq!(theme.input_background().a, palette.control_fill().a);
                assert_eq!(theme.segmented_thumb.unwrap().a, palette.segment_fill().unwrap().a);
                assert_eq!(theme.input.a, palette.panel_border().a);
                assert_eq!(theme.border.a, palette.panel_border().a);
                assert_eq!(theme.colors.list.a, palette.interface_alpha());
                assert_eq!(theme.popover.a, palette.popover_fill().a);
                assert_eq!(theme.foreground.a, 1.);
                assert_eq!(theme.ring.a, 1.);
            }
            apply_colors(&mut theme, base);
            assert_eq!(theme.input_background(), input);
            assert_eq!(theme.border, border);
            assert!(theme.segmented_thumb.is_none());
            assert!(theme.primary_button_weight.is_none());
            assert!(theme.selected_tab_weight.is_none());
        }
    }

    #[test]
    fn control_input_border_uses_subtle_border_instead_of_scrollbar_token() {
        for base in [Palette::LIGHT, Palette::DARK, Palette::DARK.player()] {
            let mut theme = Theme::default();
            theme.mode = if base.is_dark() {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            apply_colors(&mut theme, base);
            let scrollbar: gpui_kit::Hsla = rgb(base.input).into();
            assert_ne!(theme.input, scrollbar);
            assert_eq!(theme.colors.scrollbar_thumb, scrollbar);
            if base.is_dark() {
                assert_eq!(theme.input, theme.border);
            } else {
                assert_eq!(theme.input, black().opacity(0.12));
            }
        }
    }
}
