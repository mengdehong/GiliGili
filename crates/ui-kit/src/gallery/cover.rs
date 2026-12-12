mod render;
mod scrub;

use scrub::Scrub;

use std::{rc::Rc, time::Duration};

use app_core::{
    VideoDetail,
    accounts::Purpose,
    links::{Bvid, CommentAnchor, SpaceLink, VideoId, VideoLink},
    original_image_url,
};
use gpui_kit::{
    App, ClipboardItem, Context, Entity, KeyDownEvent, MouseButton, Pixels, Point, Task, Window,
    prelude::*,
};
use ui_core::{
    accounts::{AccountChanges, VideoIdentity},
    actions::OpenSpace,
    snapshot::Read,
};

use super::{
    lightbox::Load, Lightbox, Save, CloseGallery, Gallery, VideoCardAction, VideoCreator,
    video_card::PlayCard,
};
use crate::ui::feedback::Feedback;

const HOLD: Duration = Duration::from_millis(500);
const HOLD_SLOP: f64 = 6.;

#[derive(Clone, PartialEq)]
pub struct VideoCover {
    link: VideoLink,
    pub(super) anchor: Option<CommentAnchor>,
    pub(super) play: Option<Entity<Rc<PlayCard>>>,
    title: String,
    url: String,
    creator: Option<VideoCreator>,
    pub(super) duration: Option<Duration>,
    pub(super) views: Option<u64>,
    pub(super) danmaku: Option<u64>,
    pub(super) in_watch_later: bool,
}

impl VideoCover {
    pub(super) fn new(
        link: &VideoLink,
        title: &str,
        cover: Option<&str>,
        creator: Option<VideoCreator>,
    ) -> Option<Self> {
        Some(Self {
            link: link.clone(),
            anchor: None,
            play: None,
            title: title.to_owned(),
            url: original_image_url(cover?)?.to_string(),
            creator,
            duration: None,
            views: None,
            danmaku: None,
            in_watch_later: false,
        })
    }

    fn bvid(&self) -> Option<Bvid> {
        match &self.link.id {
            VideoId::Bv(id) => Some(id.clone()),
            VideoId::Av(id) => Bvid::from_aid(*id),
        }
    }
}

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub enum CoverActivation {
    Open(VideoCover),
    Hold(VideoCover, Point<Pixels>),
}

pub struct CoverPress {
    origin: Point<Pixels>,
    _task: Task<()>,
}

impl CoverPress {
    pub fn start<T: 'static>(
        cover: VideoCover,
        origin: Point<Pixels>,
        window: &Window,
        cx: &mut Context<T>,
        complete: impl FnOnce(&mut T, Option<VideoCover>, &mut Window, &mut Context<T>) + 'static,
    ) -> Self {
        let task = cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = view.update_in(cx, |view, window, cx| {
                let confirmed = window.is_window_active()
                    && (window.mouse_position() - origin).magnitude() <= HOLD_SLOP;
                complete(view, confirmed.then_some(cover), window, cx);
            });
        });
        Self { origin, _task: task }
    }

    pub fn should_cancel(&self, event: &gpui_kit::MouseMoveEvent) -> bool {
        event.pressed_button != Some(MouseButton::Left)
            || (event.position - self.origin).magnitude() > HOLD_SLOP
    }
}

pub(super) struct Panel {
    cover: VideoCover,
    detail: Read<VideoDetail>,
    image: Load,
    scrub: Scrub,
    fraction: Option<f32>,
    later: Later,
    copied: Option<(CopyKind, Entity<Feedback>)>,
    copying: Option<Task<()>>,
    copy_failed: bool,
}

struct Later {
    revision: u64,
    added: bool,
    pending: bool,
    error: Option<String>,
}

impl Later {
    fn new(added: bool, cx: &App) -> Self {
        Self {
            revision: AccountChanges::revision(cx, Purpose::Main),
            added,
            pending: false,
            error: None,
        }
    }
}

impl Panel {
    pub(super) fn new(cover: VideoCover, cx: &mut Context<Gallery>) -> Self {
        let later = Later::new(cover.in_watch_later, cx);
        let image = Self::fetch_image(&cover.url, cx);
        let mut panel = Self {
            image,
            scrub: Scrub::Idle,
            fraction: None,
            cover,
            detail: Read::Idle,
            later,
            copied: None,
            copying: None,
            copy_failed: false,
        };
        panel.fetch_detail(cx);
        panel
    }

    fn fetch_image(url: &str, cx: &mut Context<Gallery>) -> Load {
        Load::start(url.to_owned(), cx, |view, load| view.panel.image = load)
    }

    pub(super) fn release(&mut self, cx: &mut Context<Gallery>) {
        std::mem::take(&mut self.scrub).release(cx);
        if let Some(photo) = self.image.photo() {
            let image = photo.pixels.clone();
            cx.defer(move |cx| cx.drop_image(image, None));
        }
    }

    fn fetch_detail(&mut self, cx: &mut Context<Gallery>) {
        let api = ui_core::services::application(cx);
        let id = self.cover.link.id.clone();
        let task = cx.spawn(async move |gallery, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.catalog().detail(&id).and_then(|detail| {
                        if detail.matches_id(&id) {
                            Ok(detail)
                        } else {
                            Err(app_core::RequestError::InvalidResponse("视频信息不匹配。".into()))
                        }
                    })
                })
                .await;
            let _ = gallery.update(cx, |gallery, cx| {
                gallery.panel.detail = result.into();
                gallery.panel.seek(cx);
                cx.notify();
            });
        });
        self.detail = Read::Loading { _task: task };
    }

    fn detail(&self) -> Option<&VideoDetail> {
        match &self.detail {
            Read::Ready(detail) => Some(detail),
            _ => None,
        }
    }

    fn duration(&self) -> Option<Duration> {
        self.detail()
            .and_then(|detail| detail.part(self.cover.link.part).ok()?.duration)
            .or(self.cover.duration)
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum CopyKind {
    #[default]
    Link,
    Image,
    Bvid,
    Title,
    TitleAndLink,
    Markdown,
    CoverUrl,
}

impl gpui_kit::Global for CopyKind {}

impl CopyKind {
    const ALL: [Self; 7] = [
        Self::Link,
        Self::Image,
        Self::Bvid,
        Self::Title,
        Self::TitleAndLink,
        Self::Markdown,
        Self::CoverUrl,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Link => "复制链接",
            Self::Image => "复制封面图片",
            Self::Bvid => "复制 BV 号",
            Self::Title => "复制标题",
            Self::TitleAndLink => "标题与链接",
            Self::Markdown => "Markdown",
            Self::CoverUrl => "复制封面链接",
        }
    }

    fn text(self, cover: &VideoCover) -> Option<String> {
        let title = &cover.title;
        let url = || cover.link.to_url().to_string();
        Some(match self {
            Self::Link => url(),
            Self::Image => return None,
            Self::Bvid => cover.bvid()?.to_string(),
            Self::Title => title.clone(),
            Self::TitleAndLink => format!("{title}\n{}", url()),
            Self::Markdown => {
                let escaped = title
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]")
                    .replace(['\r', '\n'], " ");
                format!("[{escaped}]({})", url())
            }
            Self::CoverUrl => cover.url.clone(),
        })
    }

    fn preferred(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }
}

impl Gallery {
    fn copy(&mut self, kind: CopyKind, cx: &mut Context<Self>) {
        self.panel.copy_failed = false;
        self.panel.copying.take();
        self.panel.copied.take();
        if kind == CopyKind::Image {
            let Some(photo) = self.panel.image.photo().cloned() else {
                return;
            };
            self.panel.copying = Some(cx.spawn(async move |gallery, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move { photo.clipboard_image() })
                    .await;
                let _ = gallery.update(cx, |gallery, cx| {
                    gallery.panel.copying.take();
                    if let Some(image) = image {
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        gallery.panel.copied = Some((kind, Feedback::pulse(cx)));
                    } else {
                        gallery.panel.copy_failed = true;
                    }
                    cx.notify();
                });
            }));
        } else if let Some(text) = kind.text(&self.panel.cover) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.panel.copied = Some((kind, Feedback::pulse(cx)));
        }
        cx.notify();
    }

    fn inspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photo) = self.panel.image.photo().cloned() else {
            return;
        };
        self.panel.fraction = None;
        self.inspection =
            Some(cx.new(|cx| Lightbox::inspect(self.panel.cover.url.clone(), photo, window, cx)));
        cx.notify();
    }

    fn save_cover(&mut self, prompt: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(photo) = self.panel.image.photo() else {
            return;
        };
        let image = photo.original.clone();
        let stem = self
            .panel
            .cover
            .bvid()
            .map_or_else(|| "bilibili".to_string(), |id| id.to_string());
        let name = format!("{stem}-cover.{}", image.format().extension());
        self.save(Save::Cover { name, image, prompt }, window, cx);
    }

    fn play(&self, window: &mut Window, cx: &mut Context<Self>) {
        let cover = &self.panel.cover;
        window.dispatch_action(Box::new(CloseGallery), cx);
        if let Some(play) = &cover.play {
            let play = play.read(cx).clone();
            window.defer(cx, move |window, cx| play(&Default::default(), window, cx));
        } else {
            window
                .dispatch_action(Box::new(VideoCardAction::Play(cover.link.clone(), cover.anchor)), cx);
        }
    }

    fn toggle_later(&mut self, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.panel.later.revision != revision {
            self.panel.later = Later::new(false, cx);
        }
        if self.panel.later.pending {
            return;
        }
        let api = ui_core::services::application(cx);
        let identity = match VideoIdentity::required(&api) {
            Ok(identity) => identity,
            Err(error) => {
                self.panel.later.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let id = self.panel.cover.link.id.clone();
        let aid = self.panel.detail().and_then(VideoDetail::aid);
        let add = !self.panel.later.added;
        self.panel.later.pending = true;
        self.panel.later.error = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.set_watch_later(&id, aid, &identity.account(), add) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let later = &mut view.panel.later;
                if later.revision == revision {
                    later.pending = false;
                    match result {
                        Ok(()) => later.added = add,
                        Err(error) => later.error = Some(error.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if modifiers.platform
            || modifiers.control
            || modifiers.alt
            || (matches!(key.key.as_str(), "enter" | "space") && !self.focus.is_focused(window))
            || ui_core::shortcuts::has_context(window, "PopupMenu")
        {
            return;
        }
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        match (key.key.as_str(), modifiers.shift) {
            ("escape" | "space", false) => window.dispatch_action(Box::new(CloseGallery), cx),
            ("enter", false) => self.play(window, cx),
            ("w", false) => self.toggle_later(cx),
            ("b", false) => self.copy(CopyKind::Bvid, cx),
            ("c", false) => self.copy(CopyKind::preferred(cx), cx),
            ("c", true) => self.copy(CopyKind::Image, cx),
            ("s", prompt) => self.save_cover(prompt, window, cx),
            ("z", false) => self.inspect(window, cx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_uses_the_original_cover_and_preserves_video_coordinates() {
        let link = VideoLink::parse("https://www.bilibili.com/video/BV1B7411m7LV?p=2&t=12.25").unwrap();
        let cover =
            VideoCover::new(&link, "标题", Some("//i0.hdslb.com/test.jpg@160w.webp"), None).unwrap();
        let url = link.to_url().to_string();
        assert_eq!(CopyKind::Link.text(&cover), Some(url.clone()));
        assert_eq!(CopyKind::TitleAndLink.text(&cover), Some(format!("标题\n{url}")));
        assert_eq!(
            CopyKind::CoverUrl.text(&cover).as_deref(),
            Some("https://i0.hdslb.com/test.jpg")
        );
        assert_eq!(CopyKind::Bvid.text(&cover).as_deref(), Some("BV1B7411m7LV"));
        assert_eq!(CopyKind::Image.text(&cover), None);
    }

    #[test]
    fn markdown_escapes_brackets_and_handles_av_links() {
        let link = VideoLink::parse("av64831882").unwrap();
        let cover =
            VideoCover::new(&link, "[PV] A\\B", Some("https://i0.hdslb.com/test.png"), None).unwrap();
        assert_eq!(
            CopyKind::Markdown.text(&cover),
            Some(format!(r"[\[PV\] A\\B]({})", link.to_url()))
        );
        assert_eq!(
            CopyKind::Bvid.text(&cover),
            Some(Bvid::from_aid(64831882.try_into().unwrap()).unwrap().to_string())
        );
    }
}
