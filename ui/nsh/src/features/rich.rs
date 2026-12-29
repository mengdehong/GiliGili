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
pub(super) type CommentAction = (Choice, Rc<dyn Fn()>);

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
    shell: Shell,
    tv: bool,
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
            shell,
            tv: shell.tv,
        }
    }

    pub fn bind(self, choose: impl Fn(Action) + 'static) {
        self.handler.replace(Some(Rc::new(choose)));
    }

    fn activate(self, action: Action) {
        if let Action::Web(url) = action {
            if !self.tv {
                self.shell
                    .open_web(crate::features::web::WebRequest::link(url));
            }
            return;
        }
        if let Some(choose) = self.handler.get() {
            choose(action);
        }
    }

    pub fn pictures(self, images: Vec<Picture>, at: usize) {
        if self.tv {
            return;
        }
        self.before_gallery.with(|before| before());
        self.gallery.show(images, at);
    }

    pub fn menu(
        self,
        body: &Prose,
        author: Option<(NonZeroU64, &str)>,
        pictures: &[Picture],
    ) -> bool {
        self.content_menu(&body.choices, author, pictures, None, Vec::new())
    }

    pub fn content_menu(
        self,
        choices: &[rich::Choice],
        author: Option<(NonZeroU64, &str)>,
        pictures: &[Picture],
        comment: Option<CommentAction>,
        extra: Vec<CommentAction>,
    ) -> bool {
        let mut entries = Vec::new();
        let mut labels = Vec::new();
        use crate::theme::icons;
        let mut add = |item, choice| {
            entries.push(item);
            labels.push(choice);
        };
        let title = if comment.is_some() || !extra.is_empty() {
            "评论操作"
        } else {
            "相关内容"
        };
        if let Some((label, open)) = comment {
            add(Item::Comment(open), label);
        }
        if !self.tv && !pictures.is_empty() {
            add(
                Item::Pictures(pictures.to_vec()),
                Choice::new(format!("查看图片  ·  {} 张", pictures.len()), "", false)
                    .icon(icons::MEDIA_IMAGE),
            );
        }
        if let Some((uid, name)) = author.filter(|_| self.follow) {
            add(
                Item::Action(Action::Open(Target::Creator(uid.into()))),
                Choice::new(name, "作者主页", false).icon(icons::PROFILE),
            );
        }
        for item in choices {
            if self.tv
                && matches!(
                    &item.action,
                    Action::Open(Target::Reading(_) | Target::Social(_) | Target::Note(_))
                        | Action::Web(_)
                )
            {
                continue;
            }
            let (hint, icon) = match &item.action {
                Action::Jump(_) => ("跳到视频位置", icons::CLOCK),
                Action::Search(_) => ("搜索", icons::SEARCH),
                Action::Web(_) => ("网页链接", icons::EXTERNAL),
                Action::Open(Target::Creator(_)) => ("主页", icons::PROFILE),
                Action::Open(Target::Social(_)) => ("话题", icons::SOCIAL),
                Action::Open(Target::Comment(..)) => ("打开评论", icons::COMMENT),
                Action::Open(Target::Reading(_)) => ("图文", icons::EDIT),
                Action::Open(Target::Live(_)) => ("直播", icons::LIVE),
                _ => ("视频", icons::PLAY),
            };
            add(
                Item::Action(item.action.clone()),
                Choice::new(item.label.clone(), hint, false).icon(icon),
            );
        }
        for (label, action) in extra {
            add(Item::Comment(action), label);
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
        use ui_nsh_widgets::rich_text::{self, Run as Span};
        let mut runs = Vec::with_capacity(body.runs.len());
        for run in &body.runs {
            match run {
                Run::Text(s) if !self.tv && self.follow && s.contains("cv") => {
                    runs.extend(rich_text::references(s, |label| {
                        let id = label.strip_prefix("cv")?.parse().ok()?;
                        Some(Action::Open(Target::Reading(
                            app_core::article::ArticleSource::Read(id).into(),
                        )))
                    }))
                }
                Run::Text(s) => runs.push(Span::Plain(s.clone())),
                Run::Link {
                    label,
                    icon: link_icon,
                    index,
                } => runs.push(body.choices.get(*index).map_or_else(
                    || Span::Plain(label.clone()),
                    |item| {
                        if self.tv
                            && matches!(
                                &item.action,
                                Action::Open(
                                    Target::Reading(_) | Target::Social(_) | Target::Note(_)
                                ) | Action::Web(_)
                            )
                        {
                            Span::Plain(label.clone())
                        } else {
                            let icon = link_icon.map(|icon| match icon {
                                rich::LinkIcon::Search => rich_text::LinkIcon::Search,
                                rich::LinkIcon::Link => rich_text::LinkIcon::Link,
                                rich::LinkIcon::Video => rich_text::LinkIcon::Video,
                                rich::LinkIcon::Comment => rich_text::LinkIcon::Comment,
                            });
                            Span::link_with_icon(label, icon, item.action.clone())
                        }
                    },
                )),
                Run::Emote {
                    source,
                    large,
                    label,
                } => runs.push(Span::Emote {
                    source: source.clone(),
                    large: *large,
                    label: label.clone(),
                }),
            }
        }
        rich_text::paragraph(runs, font, false, move |action| self.activate(action))
            .text_color(PRIMARY)
    }

    pub fn gallery_grid(self, sources: &[Picture], size: f32) -> View {
        if self.tv {
            return view();
        }
        use ui_nsh_widgets::comments::{pictures, thumbnail_size};
        let originals = Arc::new(sources.to_vec());
        pictures(
            sources.iter().map(|picture| {
                let (w, h) = thumbnail_size(sources.len() == 1, picture.size, size);
                let thumb = rich::thumbnail_size(
                    &picture.url,
                    (w * 3.).ceil() as u16,
                    (h * 3.).ceil() as u16,
                )
                .unwrap_or_else(|| picture.url.clone());
                (thumb, (w, h), picture.badge())
            }),
            move |index| self.pictures((*originals).clone(), index),
        )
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
    let gap = px(4.);
    let mut grid = view().w_full().max_w(px(432.)).flex_col().gap(gap);
    for (row_index, chunk) in sources[..sources.len().min(limit)]
        .chunks(columns)
        .enumerate()
    {
        let mut row = view().w_full().flex_row().gap(gap);
        for (col, picture) in chunk.iter().enumerate() {
            let index = row_index * columns + col;

            let raw_ratio = if columns == 1 {
                picture
                    .size
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map_or(1., |(w, h)| w as f32 / h as f32)
            } else {
                1.
            };
            let tall = columns == 1 && raw_ratio < 0.5;
            let ratio = if tall { 0.75 } else { raw_ratio };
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
                    .rounded(px(tokens::radius::SM))
                    .border_1()
                    .border_color(tokens::hairline_strong)
                    .role(AccessibilityRole::Button)
                    .label(format!("查看第 {} 张图片", index + 1))
                    .on_press(move || activate(index))
                    .child(preview_image(
                        source.unwrap_or_else(|| picture.url.clone()),
                        columns == 1 && !tall,
                    ))
                    .children((tall && columns == 1).then(|| {
                        view()
                            .absolute()
                            .right(px(5.))
                            .bottom(px(5.))
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(3.))
                            .bg(rgb(0).opacity(0.72))
                            .child(text("长图").text_size(px(11.)).text_color(rgb(0xffffff)))
                    }))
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
