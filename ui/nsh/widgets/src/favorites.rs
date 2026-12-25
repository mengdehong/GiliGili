use crate::{
    controls::{self, ButtonVariant, button, selection},
    focus::focus_chrome,
    icons::*,
    library_list::{Batch, flow},
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub fn sidebar_width(width: f32, scale: f32) -> f32 {
    if width < 640. * scale {
        0.
    } else {
        (width * 0.2).clamp(168. * scale, 228. * scale)
    }
}

#[derive(Clone, PartialEq)]
pub struct DirectoryRow {
    pub title: String,
    pub count: Option<u64>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub enabled: bool,
}

impl DirectoryRow {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        height: f32,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let active = self.selected;
        let group = self.expanded.is_some();
        let ink = if active {
            tokens::ACCENT
        } else if group || !self.enabled {
            tokens::MUTED
        } else {
            tokens::INK
        };
        let enabled = self.enabled;
        let scale = ctx.get_untracked().controls().typography.body / 14.;
        let row = view()
            .w_full()
            .h(px(height))
            .flex_row()
            .items_center()
            .gap(px(6. * scale))
            .pl(px(if group { 4. } else { 22. } * scale))
            .pr(px(7. * scale))
            .role(AccessibilityRole::Button)
            .label(self.title.clone())
            .tooltip(controls::icon_hint(self.title.clone()))
            .disabled(!enabled)
            .accessibility_state(move || AccessibilityState {
                disabled: !enabled,
                ..selection(active)
            })
            .on_press(move || {
                if enabled {
                    press()
                }
            })
            .child(self.expanded.map(|open| {
                icon(
                    if open { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                    13. * scale,
                    || tokens::MUTED.rgba(),
                )
            }))
            .child(
                text(self.title.clone())
                    .number_of_lines(1)
                    .text_size(px(if group { 12. } else { 14. } * scale))
                    .text_color(ink)
                    .font_weight(if group {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .flex_1()
                    .min_w_0(),
            )
            .child(self.count.map(|n| {
                text(n.to_string())
                    .text_size(px(12. * scale))
                    .text_color(tokens::MUTED)
            }));
        focus_chrome(row, ctx, focused, move || active, tokens::radius::SM)
    }
}

pub fn heading(title: String, count: Option<u64>, scale: f32) -> View {
    view()
        .flex_row()
        .min_w_0()
        .items_center()
        .gap(px(6. * scale))
        .child(
            text(title)
                .text_size(px(16. * scale))
                .text_color(tokens::INK)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1)
                .min_w_0()
                .test_id("favorites-heading"),
        )
        .child(count.map(|n| {
            text(format!("{n} 个视频"))
                .text_size(px(12. * scale))
                .text_color(tokens::MUTED)
                .flex_none()
        }))
}

pub fn toolbar(
    title: View,
    search: Option<impl IntoElement>,
    sort: impl IntoElement,
    play: Option<impl IntoElement>,
    menu: impl IntoElement,
) -> View {
    flow()
        .w_full()
        .child(title)
        .child(view().flex_1())
        .child(search)
        .child(sort)
        .child(play)
        .child(menu)
}

#[derive(Clone, Copy, PartialEq)]
pub enum FolderAction {
    Privacy,
    Save,
}

pub fn folder_form(
    ctx: Memo<impl ControlContext>,
    fields: impl IntoElement,
    extra: impl IntoElement,
    public: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn(FolderAction) + Copy + 'static,
) -> View {
    view()
        .w_full()
        .gap(px(8.))
        .child(fields)
        .child(
            controls::switch_row(
                ctx,
                None,
                "公开收藏夹",
                None,
                || false,
                public,
                move || !busy(),
                move || press(FolderAction::Privacy),
            )
            .test_id("folder-public"),
        )
        .child(extra)
        .child(
            button(
                ctx,
                None,
                move || if busy() { "正在保存…" } else { "保存" },
                ButtonVariant::Primary,
                || false,
                || false,
                move || enabled() && !busy(),
                move || press(FolderAction::Save),
            )
            .test_id("save-folder"),
        )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BatchAction {
    Copy,
    Move,
    Remove,
}
impl BatchAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "复制到",
            Self::Move => "移动到",
            Self::Remove => "移出收藏夹",
        }
    }
}
pub fn batch_actions(owned: bool, has_target: bool) -> Vec<BatchAction> {
    [
        has_target.then_some(BatchAction::Copy),
        (owned && has_target).then_some(BatchAction::Move),
        owned.then_some(BatchAction::Remove),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Selection {
    All,
    Remove,
    Done,
}
pub fn batch_bar(
    ctx: Memo<impl ControlContext>,
    batch: Batch,
    owned: bool,
    transfer: impl IntoElement,
    press: impl Fn(Selection) + Copy + 'static,
) -> View {
    flow()
        .child(button(
            ctx,
            None,
            if batch.all() {
                "取消全选"
            } else {
                "全选已加载"
            },
            ButtonVariant::Ghost,
            || false,
            move || batch.all(),
            move || !batch.busy && batch.loaded > 0,
            move || press(Selection::All),
        ))
        .child(
            text(format!("已选 {} 项", batch.selected))
                .text_size(move || px(ctx.get().controls().typography.meta))
                .text_color(tokens::MUTED),
        )
        .child(transfer)
        .child(owned.then(|| {
            button(
                ctx,
                None,
                "移除",
                ButtonVariant::Destructive,
                || false,
                || false,
                move || batch.can_change(),
                move || press(Selection::Remove),
            )
        }))
        .child(button(
            ctx,
            None,
            "完成",
            ButtonVariant::Ghost,
            || false,
            || false,
            move || !batch.busy,
            move || press(Selection::Done),
        ))
}

pub fn reorder(
    ctx: Memo<impl ControlContext>,
    allowed: [bool; 2],
    press: impl Fn(bool) + Copy + 'static,
) -> View {
    flow().children(["上移", "下移"].into_iter().enumerate().map(|(i, name)| {
        button(
            ctx,
            None,
            name,
            ButtonVariant::Outlined,
            || false,
            || false,
            move || allowed[i],
            move || press(i == 1),
        )
    }))
}

pub fn category_header(
    ctx: Memo<impl ControlContext>,
    title: &'static str,
    options: &[(&'static str, bool)],
    s: f32,
    enabled: bool,
    press: impl Fn(usize) + Copy + 'static,
) -> View {
    flow()
        .child(heading(title.into(), None, s))
        .children(
            options
                .iter()
                .copied()
                .enumerate()
                .map(|(i, (label, active))| {
                    button(
                        ctx,
                        None,
                        label,
                        ButtonVariant::Ghost,
                        || false,
                        move || active,
                        move || enabled,
                        move || press(i),
                    )
                }),
        )
}

#[derive(PartialEq)]
pub enum PanelMode {
    Editor {
        locked: bool,
        public: bool,
        cover: Option<String>,
        clear: bool,
    },
    Order(bool),
    Share,
}
#[derive(Clone, Copy)]
pub enum PanelAction {
    Choose,
    Clear,
    Close,
    Folder(FolderAction),
    Order,
    Share,
}
impl PanelMode {
    pub fn render(
        &self,
        ctx: Memo<impl ControlContext>,
        busy: bool,
        title: impl IntoElement,
        intro: impl IntoElement,
        press: impl Fn(PanelAction) + Copy + 'static,
    ) -> View {
        use PanelAction as A;
        let control = move |label: &'static str, primary: bool, action: PanelAction| {
            button(
                ctx,
                None,
                label,
                if primary {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                || false,
                || false,
                move || !busy,
                move || press(action),
            )
        };
        let close = control("取消", false, A::Close);
        match self {
            Self::Editor {
                locked,
                public,
                cover,
                clear,
            } => {
                let public = *public;
                let fields = flow()
                    .child(title)
                    .child((!*locked).then_some(intro))
                    .child((!*locked).then(|| control("选择封面", false, A::Choose)))
                    .child(cover.clone().map(|name| {
                        text(name)
                            .text_size(px(13.))
                            .text_color(tokens::MUTED)
                            .number_of_lines(1)
                    }))
                    .child((!*locked && *clear).then(|| control("移除封面", false, A::Clear)));
                folder_form(
                    ctx,
                    fields,
                    close,
                    move || public,
                    move || busy,
                    || true,
                    move |a| press(A::Folder(a)),
                )
            }
            Self::Order(videos) => flow()
                .child(control(
                    if *videos {
                        "保存视频顺序"
                    } else {
                        "保存收藏夹顺序"
                    },
                    true,
                    A::Order,
                ))
                .child(close),
            Self::Share => flow()
                .child(title)
                .child(control("发布动态", true, A::Share))
                .child(close),
        }
    }
}

#[derive(PartialEq)]
pub struct OrderCard {
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
}
impl OrderCard {
    pub fn render(&self, scale: f32) -> View {
        use crate::library_list::{Layout, Media};
        let media = Media {
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            timestamp: None,
            duration: None,
            progress: None,
            progress_label: None,
            selected: None,
            layout: Layout::List,
        };
        let cover = view().size_full().items_center().justify_center().child(
            if let Some(url) = &self.cover {
                image(nsh_core::element::ImageSrc::from(url.clone()))
                    .size_full()
                    .object_fit(ResizeMode::Cover)
                    .into_element()
            } else {
                icon(SAVE, 22. * scale, || tokens::MUTED.rgba()).into_element()
            },
        );
        view()
            .w_full()
            .min_w_0()
            .h(px(94. * scale))
            .child(media.render(scale, cover, view().absolute()))
    }
}
