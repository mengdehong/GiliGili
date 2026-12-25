//! The same actions are reachable by touching a span and by using the
//! remote's list of links. Keep the gallery outside the scrollable panel.
use mobile_client::rich::{self, Action, Picture, Prose, Run};
use nsh_core::ResizeMode;
use std::{num::NonZeroU64, rc::Rc};

use super::*;
use crate::{
    features::gallery::Gallery,
    picker::{Choice, Picker},
};
use mobile_client::catalog::Target;
use nsh_core::element::ImageSrc;
use std::sync::Arc;

type Select = Rc<dyn Fn(Action)>;
type CommentAction = (&'static str, Rc<dyn Fn()>);

#[derive(Clone)]
enum Item {
    Action(Action),
    Pictures(Vec<Picture>),
    Comment(Rc<dyn Fn()>),
}

#[derive(Clone, Copy)]
pub(super) struct Links {
    picker: Picker,
    entries: Stored<Vec<Item>>,
    opened: Signal<bool>,
    handler: Stored<Option<Select>>,
    pub gallery: Gallery,
    before_gallery: Stored<Rc<dyn Fn()>>,
    pub follow: bool,
}

impl Links {
    pub fn new(shell: Shell, follow: bool, before_gallery: impl Fn() + 'static) -> Self {
        Self {
            picker: Picker::for_shell(shell),
            entries: stored(vec![]),
            opened: signal(false),
            handler: stored(None),
            gallery: Gallery::new(shell),
            before_gallery: stored(Rc::new(before_gallery)),
            follow,
        }
    }

    pub fn bind(self, choose: impl Fn(Action) + 'static) {
        self.handler.replace(Some(Rc::new(choose)));
    }

    fn activate(self, action: Action) {
        if let Some(choose) = self.handler.get() {
            choose(action);
        }
    }

    pub fn pictures(self, images: Vec<Picture>, at: usize) {
        self.before_gallery.with(|before| before());
        self.gallery.show(images, at);
    }

    pub fn menu(
        self,
        body: &Prose,
        author: Option<(NonZeroU64, &str)>,
        pictures: &[Picture],
    ) -> bool {
        self.content_menu(&body.choices, author, pictures, None)
    }

    pub fn content_menu(
        self,
        choices: &[rich::Choice],
        author: Option<(NonZeroU64, &str)>,
        pictures: &[Picture],
        comment: Option<CommentAction>,
    ) -> bool {
        let mut entries = Vec::new();
        let mut labels = Vec::new();
        let mut add = |item, label: String, hint: &str| {
            entries.push(item);
            labels.push(Choice::new(label, hint, false));
        };
        let title = if let Some((label, open)) = comment {
            add(Item::Comment(open), label.into(), "");
            "评论操作"
        } else {
            "相关内容"
        };
        if !pictures.is_empty() {
            add(
                Item::Pictures(pictures.to_vec()),
                format!("查看图片  ·  {} 张", pictures.len()),
                "",
            );
        }
        if let Some((uid, name)) = author.filter(|_| self.follow) {
            add(
                Item::Action(Action::Open(Target::Creator(uid.into()))),
                name.to_owned(),
                "作者主页",
            );
        }
        for item in choices {
            let hint = match &item.action {
                Action::Jump(_) => "跳到视频位置",
                Action::Open(Target::Creator(_)) => "主页",
                Action::Open(Target::Social(_)) => "话题",
                Action::Open(Target::Comment(..)) => "打开评论",
                Action::Open(Target::Reading(_)) => "图文",
                Action::Open(Target::Live(_)) => "直播",
                _ => "视频",
            };
            add(Item::Action(item.action.clone()), item.label.clone(), hint);
        }
        if labels.is_empty() {
            return false;
        }
        self.entries.replace(entries);
        self.picker.set(title, labels, None);
        self.opened.set(true);
        true
    }

    fn close(self) {
        self.opened.set(false);
        self.entries.replace(vec![]);
    }

    fn choose(self, index: usize) {
        let item = self.entries.with(|options| options.get(index).cloned());
        self.close();
        match item {
            Some(Item::Comment(open)) => open(),
            Some(Item::Action(action)) => self.activate(action),
            Some(Item::Pictures(images)) => self.pictures(images, 0),
            None => {}
        }
    }

    pub fn key(self, key: &str) -> bool {
        if self.gallery.key(key) {
            return true;
        }
        if !self.opened.get_untracked() {
            return false;
        }
        self.picker.key(key, || self.close(), |i| self.choose(i));
        true
    }

    pub fn visible(self) -> bool {
        self.opened.get() || self.gallery.visible()
    }

    pub fn layer(self) -> impl IntoElement {
        when(
            move || self.visible(),
            move || {
                view()
                    .absolute()
                    .inset_0()
                    .child(when(self.opened, move || {
                        self.picker
                            .view(move || self.close(), move |i| self.choose(i))
                    }))
                    .child(self.gallery.view())
            },
        )
    }

    pub fn prose(self, body: &Prose, font: f32) -> Text {
        text("")
            .text_size(px(font))
            .line_height(px(font * 1.56))
            .text_color(PRIMARY)
            .children(body.runs.iter().map(|run| {
                match run {
                    Run::Text(s) => text(s.clone()).into_element(),
                    Run::Link(label, index) => {
                        let action = body.choices[*index].action.clone();
                        text(label.clone())
                            .text_color(ACCENT)
                            .underline()
                            .on_press(move || self.activate(action.clone()))
                            .into_element()
                    }
                    Run::Emote {
                        source,
                        large,
                        label,
                    } => image(ImageSrc::from(source.clone()))
                        .label(label.clone())
                        .object_fit(ResizeMode::Contain)
                        .size(px(font * if *large { 1.45 } else { 1.15 }))
                        .into_element(),
                }
            }))
    }

    pub fn gallery_grid(self, sources: &[Picture], size: f32) -> View {
        let pictures = Arc::new(sources.to_vec());
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .gap(px(6.))
            .children(sources.iter().enumerate().map(move |(index, picture)| {
                let pictures = pictures.clone();
                let single = pictures.len() == 1;
                let (w, h) = if single {
                    let ratio = picture
                        .size
                        .map_or(1., |(w, h)| w as f32 / h as f32)
                        .clamp(0.72, 1.8);
                    let width = (156. * ratio).min(192.);
                    (width, width / ratio)
                } else {
                    (size, size)
                };
                let thumb = rich::thumbnail_size(
                    &picture.url,
                    (w * 3.).ceil() as u16,
                    (h * 3.).ceil() as u16,
                )
                .unwrap_or_else(|| picture.url.clone());
                let failure = signal(false);
                view()
                    .w(px(w))
                    .h(px(h))
                    .max_w_full()
                    .rounded(px(8.))
                    .bg(RAISED)
                    .overflow_hidden()
                    .role(AccessibilityRole::Button)
                    .label(format!("查看第 {} 张图片", index + 1))
                    .test_id(&format!("reply-picture-{index}"))
                    .items_center()
                    .justify_center()
                    .on_press(move || self.pictures((*pictures).clone(), index))
                    .child(
                        image(ImageSrc::from(thumb))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ResizeMode::Cover)
                            .on_error(move |_: &str| failure.set(true)),
                    )
                    .child(when(failure, || label("查看原图", 14., ACCENT)))
            }))
    }
}

pub(super) use crate::kit::media::avatar;

pub(super) fn preview_image(url: String, single: bool) -> impl IntoElement {
    let failed = signal(false);
    view()
        .absolute()
        .inset_0()
        .bg(tokens::RAISED)
        .items_center()
        .justify_center()
        .child(
            image(ImageSrc::from(url))
                .size_full()
                .object_fit(if single {
                    ResizeMode::Contain
                } else {
                    ResizeMode::Cover
                })
                .on_error(move |_: &str| failed.set(true)),
        )
        .child(when(failed, || {
            view()
                .absolute()
                .child(icon(MEDIA_IMAGE, 24., || tokens::MUTED.rgba()))
        }))
}

pub(super) fn post_grid(
    id: &str,
    sources: &[Picture],
    limit: usize,
    activate: impl Fn(usize) + Copy + 'static,
) -> View {
    let columns = match sources.len() {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    };
    let gap = px(7.);
    let mut grid = view().w_full().max_w(px(520.)).flex_col().gap(gap);
    for (row_index, chunk) in sources[..sources.len().min(limit)]
        .chunks(columns)
        .enumerate()
    {
        let mut row = view().w_full().flex_row().gap(gap);
        for (col, picture) in chunk.iter().enumerate() {
            let index = row_index * columns + col;

            let ratio = if columns == 1 {
                picture
                    .size
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map_or(1., |(w, h)| w as f32 / h as f32)
            } else {
                1.
            };
            if columns == 1 {
                grid = grid.max_w(px((ratio * 420.).min(480.)));
            }
            let source = if columns > 1 {
                mobile_client::rich::thumbnail(&picture.url, 320)
            } else {
                rich::thumbnail_size(
                    &picture.url,
                    (ratio * 960.).clamp(1., 960.) as u16,
                    (960. / ratio).clamp(1., 960.) as u16,
                )
            };
            row = row.child(
                view()
                    .test_id(&format!("social-picture-{id}-{index}"))
                    .flex_1()
                    .min_w_0()
                    .aspect_ratio(ratio)
                    .overflow_hidden()
                    .rounded(px(8.))
                    .role(AccessibilityRole::Button)
                    .label(format!("查看第 {} 张图片", index + 1))
                    .on_press(move || activate(index))
                    .child(preview_image(
                        source.unwrap_or_else(|| picture.url.clone()),
                        columns == 1,
                    ))
                    .children((index + 1 == limit && sources.len() > limit).then(|| {
                        view()
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .bg(move || tokens::BG.rgba().opacity(0.56))
                            .child(label(
                                format!("+{}", sources.len() - limit),
                                18.,
                                tokens::INK,
                            ))
                    })),
            );
        }
        grid = grid.child(row.children((chunk.len()..columns).map(|_| view().flex_1())));
    }
    grid
}
