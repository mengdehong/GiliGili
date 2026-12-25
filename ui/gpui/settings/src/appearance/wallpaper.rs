use std::path::PathBuf;

use gpui_kit::{
    App, Context, Div, ObjectFit, Subscription, Task, Window,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    img,
    prelude::*,
    rems, rgb,
};
use ui_core::preferences::{Wallpaper, WallpaperAdjustments};
use ui_kit::ui::{
    Palette,
    settings::{CONTROL_HEIGHT, SettingRow, action_flow, hint},
    wallpaper::{PreparedWallpaper, WallpaperFrame, WallpaperTarget},
};

use crate::{SettingsView, controls::disclosure_button, data};

pub(super) const LABEL: &str = "背景图片";
pub(super) const BLUR: &str = "背景模糊";
pub(super) const MASK: &str = "遮罩浓度";
pub(super) const OPACITY: &str = "界面不透明度";
pub(super) const CHROME_OPACITY: &str = "导航栏不透明度";
pub(super) const CHROME_DIVIDER: &str = "导航栏分隔线";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    Restore,
    Select,
    Follow,
}

pub(crate) struct WallpaperEditor {
    saved: Wallpaper,
    extracting: Option<Task<()>>,
    displayed: Option<WallpaperFrame>,
    expanded: bool,
    error: Option<String>,
    render_error: Option<&'static str>,
    loading: Option<(Load, Task<()>)>,
    rendering: Option<Task<()>>,
    preview: Option<WallpaperAdjustments>,
    bounds: Option<Subscription>,
}

impl WallpaperEditor {
    pub(crate) fn new(
        saved: Wallpaper,
        prepared: Option<async_channel::Receiver<PreparedWallpaper>>,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Self {
        let mut editor = Self {
            saved,
            extracting: None,
            displayed: None,
            expanded: false,
            error: None,
            render_error: None,
            loading: None,
            rendering: None,
            preview: None,
            bounds: None,
        };
        if let Some(job) = prepared {
            if let Ok(result) = job.try_recv() {
                editor.apply(result, window, cx);
            } else {
                editor.loading = Some((
                    Load::Restore,
                    cx.spawn_in(window, async move |view, cx| {
                        let result = job.recv().await.unwrap_or(Err("背景图片加载失败，请重新选择"));
                        let _ = view.update_in(cx, |view, window, cx| {
                            view.wallpaper.apply(result, window, cx);
                        });
                    }),
                ));
            }
        } else if let Some(path) = editor.saved.path.clone() {
            editor.load(path, Load::Restore, window, cx);
        }
        editor
    }

    fn adjustments(&self) -> WallpaperAdjustments {
        self.preview.unwrap_or(self.saved.adjustments).normalized()
    }

    fn load(
        &mut self,
        path: PathBuf,
        reason: Load,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        let target = self.target(window);
        let follow_colors = reason == Load::Follow || self.saved.adjustments.follow_colors;
        self.error = None;
        self.loading = Some((
            reason,
            cx.spawn_in(window, async move |view, cx| {
                let worker_path = path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { WallpaperFrame::load(&worker_path, target, follow_colors) })
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if reason != Load::Restore && result.is_ok() {
                        let follow = matches!(view.wallpaper.loading, Some((Load::Follow, _)));
                        if let Err(error) = view.try_edit_settings(window, cx, |s| {
                            s.wallpaper.path = Some(path);
                            s.wallpaper.adjustments.follow_colors |= follow;
                        }) {
                            view.wallpaper.loading = None;
                            view.wallpaper.error = Some(error);
                            cx.notify();
                            return;
                        }
                        if follow {
                            view.theme_editor = None;
                        }
                        view.wallpaper.saved = view.settings.wallpaper.clone();
                        view.wallpaper.expanded = true;
                    }
                    view.wallpaper.apply(result, window, cx);
                });
            }),
        ));
        cx.notify();
    }

    fn apply(&mut self, result: PreparedWallpaper, window: &mut Window, cx: &mut Context<SettingsView>) {
        self.loading = None;
        match result {
            Err(message) => self.error = Some(message.into()),
            Ok(frame) => self.display(frame, window, cx),
        }
        window.refresh();
        cx.notify();
    }

    fn display(&mut self, frame: WallpaperFrame, window: &mut Window, cx: &mut Context<SettingsView>) {
        self.rendering = None;
        self.extracting = None;
        self.bounds = Some(cx.observe_window_bounds(window, |view, window, cx| {
            view.wallpaper.update_frame(window, cx);
        }));
        WallpaperFrame::replace(&mut self.displayed, Some(frame), cx);
        self.prepare_colors(window, cx);
        self.update_frame(window, cx);
    }

    pub(crate) fn clear_images(&mut self, cx: &mut App) {
        self.bounds = None;
        self.rendering = None;
        self.extracting = None;
        WallpaperFrame::replace(&mut self.displayed, None, cx);
    }

    fn prepare_colors(&mut self, window: &mut Window, cx: &mut Context<SettingsView>) {
        let Some(frame) = &self.displayed else { return };
        if !self.saved.adjustments.follow_colors
            || frame.source.colors_ready()
            || self.extracting.is_some()
        {
            return;
        }
        let source = frame.source.clone();
        self.extracting = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .spawn(async move { source.prepare_colors() })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallpaper.extracting = None;
                if view.wallpaper.following() {
                    window.refresh();
                    cx.notify();
                }
            });
        }));
    }

    fn target(&self, window: &Window) -> WallpaperTarget {
        WallpaperTarget::new(window, self.adjustments().blur)
    }

    fn update_frame(&mut self, window: &mut Window, cx: &mut Context<SettingsView>) {
        let Some(frame) = &self.displayed else { return };
        let target = self.target(window);
        self.render_error = None;
        if frame.matches(target) || self.rendering.is_some() {
            return;
        }
        let frame = frame.clone();
        self.rendering = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { frame.render(target) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let editor = &mut view.wallpaper;
                editor.rendering = None;
                let current = editor.target(window);
                match result {
                    Ok(frame) if frame.matches(current) => {
                        WallpaperFrame::replace(&mut editor.displayed, Some(frame), cx);
                        window.refresh();
                        cx.notify();
                    }
                    Err(message) if current == target => {
                        editor.render_error = Some(message);
                        cx.notify();
                    }
                    _ => editor.update_frame(window, cx),
                }
            });
        }));
    }

    pub(super) fn controls(&self, palette: Palette, cx: &Context<SettingsView>) -> Div {
        let configured = self.saved.path.is_some();
        let status = if self.loading.is_some() {
            Some("正在加载…")
        } else if let Some(error) = self.error.as_deref().or(self.render_error) {
            Some(error)
        } else if !configured {
            Some("未设置")
        } else {
            None
        };
        let control = action_flow()
            .justify_end()
            .max_w_full()
            .children(status.map(|message| {
                hint(message.to_owned(), cx)
                    .when(self.error.is_some() || self.render_error.is_some(), |el| {
                        el.text_color(rgb(palette.danger.ink))
                    })
            }))
            .children(self.displayed.as_ref().map(|frame| {
                img(frame.source.thumbnail.clone())
                    .w(rems(3.25))
                    .h(CONTROL_HEIGHT)
                    .rounded_md()
                    .object_fit(ObjectFit::Cover)
            }))
            .child(
                Button::new("choose-wallpaper")
                    .small()
                    .secondary()
                    .outline()
                    .h(CONTROL_HEIGHT)
                    .label(if configured { "更换" } else { "选择图片…" })
                    .disabled(self.loading.is_some())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.choose_wallpaper(Load::Select, window, cx)
                    })),
            )
            .when(configured, |row| {
                row.child(
                    Button::new("remove-wallpaper")
                        .small()
                        .secondary()
                        .outline()
                        .h(CONTROL_HEIGHT)
                        .label("移除")
                        .accessibility_label("移除背景图片")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.edit_settings(window, cx, |s| s.wallpaper.path = None);
                        })),
                )
            })
            .when(self.displayed.is_some(), |row| {
                row.child(disclosure_button("adjust-wallpaper", "效果", self.expanded).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.wallpaper.expanded = !view.wallpaper.expanded;
                        cx.notify();
                    }),
                ))
            });
        SettingRow::new(LABEL, control).render(cx)
    }

    pub(super) fn palette(&self, base: Palette) -> Option<Palette> {
        self.displayed.as_ref()?.source.palette(base)
    }

    pub(super) fn following(&self) -> bool {
        (self.saved.path.is_some() && self.saved.adjustments.follow_colors)
            || matches!(self.loading, Some((Load::Follow, _)))
    }

    pub(super) fn cancel_follow(&mut self) {
        if let Some((reason @ Load::Follow, _)) = &mut self.loading {
            *reason = Load::Select;
        }
    }

    pub(super) fn color_summary(&self, palette: Palette, cx: &Context<SettingsView>) -> Div {
        if palette.follows_wallpaper() {
            return super::swatch(palette, "浅色和深色均跟随壁纸");
        }
        if self.displayed.is_none() && self.loading.is_none() {
            return action_flow().child(hint("壁纸不可用，暂用原配色", cx)).child(
                Button::new("replace-wallpaper")
                    .small()
                    .secondary()
                    .outline()
                    .label("选择图片…")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.choose_wallpaper(Load::Follow, window, cx)
                    })),
            );
        }
        if self.displayed.as_ref().is_some_and(|frame| frame.source.colors_ready()) {
            hint("未提取到合适颜色，沿用原配色", cx)
        } else {
            hint("正在提取壁纸配色…", cx)
        }
    }

    pub(super) fn adjustment_rows(
        &self,
        palette: Palette,
        narrow: bool,
        cx: &Context<SettingsView>,
    ) -> Option<[Div; 5]> {
        if !self.expanded || self.displayed.is_none() {
            return None;
        }
        let values = self.saved.adjustments;
        let row = |title: &'static str,
                   range: std::ops::RangeInclusive<u8>,
                   value: u8,
                   set: fn(&mut WallpaperAdjustments, u8)| {
            let minimum = *range.start();
            let suffix = if title == BLUR { "" } else { "%" };
            let slider = ui_nsh_widgets::settings::Range {
                title,
                values: range.map(|n| format!("{n}{suffix}")).collect(),
                selected: usize::from(value.saturating_sub(minimum)),
                reset: None,
                stacked: narrow,
            };
            crate::host::range(slider, minimum, cx, move |view, event, window, cx| {
                use crate::host::Adjustment;
                match event {
                    Adjustment::Preview(value) => {
                        view.wallpaper.preview = value.map(|n| {
                            let mut draft = view.wallpaper.saved.adjustments;
                            set(&mut draft, n);
                            draft
                        });
                    }
                    Adjustment::Save(value) => {
                        view.wallpaper.preview = None;
                        view.edit_settings(window, cx, |s| set(&mut s.wallpaper.adjustments, value));
                        view.sync_wallpaper(window, cx);
                    }
                }
                if title == BLUR {
                    view.wallpaper.update_frame(window, cx);
                }
                window.refresh();
                cx.notify();
            })
        };
        let mut form = crate::Form::default();
        form.bind(
            crate::Row::new(CHROME_DIVIDER, crate::Control::Toggle(values.chrome_divider)),
            cx,
            |view, i, window, cx| {
                view.edit_settings(window, cx, |s| s.wallpaper.adjustments.chrome_divider = i != 0);
                view.sync_wallpaper(window, cx);
                window.refresh();
            },
        );
        Some([
            row(BLUR, WallpaperAdjustments::BLUR, values.blur, |a, v| a.blur = v),
            row(MASK, WallpaperAdjustments::MASK, values.mask, |a, v| a.mask = v),
            row(
                OPACITY,
                WallpaperAdjustments::OPACITY,
                values.interface_opacity(palette.is_dark()),
                |a, v| a.interface_opacity = Some(v),
            ),
            row(
                CHROME_OPACITY,
                WallpaperAdjustments::OPACITY,
                values.chrome_opacity,
                |a, v| a.chrome_opacity = v,
            ),
            form.render("chrome-divider", None, None, false),
        ])
    }
}

impl SettingsView {
    pub fn wallpaper(&self, cx: &App) -> Option<(&WallpaperFrame, WallpaperAdjustments)> {
        let frame = self.wallpaper.displayed.as_ref()?;
        let mut adjustments = self.wallpaper.adjustments();
        self.preview_wallpaper(&mut adjustments, cx);
        Some((frame, adjustments))
    }

    pub(super) fn choose_wallpaper(
        &mut self,
        reason: Load,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((intent, _)) = &mut self.wallpaper.loading {
            if reason == Load::Follow && *intent == Load::Select {
                *intent = reason;
                cx.notify();
            }
            return;
        }
        let prompt = cx.prompt_for_paths(data::file_picker("选择背景图片"));
        self.wallpaper.loading = Some((
            reason,
            cx.spawn_in(window, async move |view, cx| {
                let result = data::selected(prompt.await);
                let _ = view.update_in(cx, |view, window, cx| {
                    let Some((reason, _)) = view.wallpaper.loading.take() else {
                        return;
                    };
                    match result.map(data::first_path) {
                        Ok(Some(path)) => view.wallpaper.load(path, reason, window, cx),
                        Ok(None) => {}
                        Err(message) => view.wallpaper.error = Some(message),
                    }
                    cx.notify();
                });
            }),
        ));
        cx.notify();
    }

    pub(crate) fn wallpaper_changed(&self) -> bool {
        self.wallpaper.saved != self.settings.wallpaper
    }

    pub(crate) fn sync_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = &self.settings.wallpaper;
        let editor = &mut self.wallpaper;
        if editor.saved.path != saved.path {
            editor.clear_images(cx);
            *editor = WallpaperEditor::new(saved.clone(), None, window, cx);
            window.refresh();
        } else {
            let blur = editor.adjustments().blur;
            editor.preview = None;
            editor.saved.adjustments = saved.adjustments;
            editor.prepare_colors(window, cx);
            if blur != editor.adjustments().blur {
                editor.update_frame(window, cx);
            }
        }
    }
}
