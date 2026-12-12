use super::*;
use crate::ui::sprite_preview::SpritePreview;

#[derive(Default)]
pub(super) enum Scrub {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready(SpritePreview),
    Unavailable,
}

impl Scrub {
    fn preview(&mut self) -> Option<&mut SpritePreview> {
        match self {
            Self::Ready(preview) => Some(preview),
            _ => None,
        }
    }

    pub(super) fn release(self, cx: &mut App) {
        if let Self::Ready(preview) = self {
            preview.release(cx);
        }
    }
}

impl Panel {
    pub(super) fn seek(&mut self, cx: &mut Context<Gallery>) {
        let Some(fraction) = self.fraction else { return };
        let Some(duration) = self.duration().filter(|duration| !duration.is_zero()) else {
            return;
        };
        match &mut self.scrub {
            Scrub::Idle => {
                let Some(detail) = self.detail() else { return };
                let Ok(part) = detail.part(self.cover.link.part) else {
                    return;
                };
                let (bvid, cid) = (detail.bvid.clone(), part.cid);
                let api = ui_core::services::application(cx);
                self.scrub = Scrub::Loading {
                    _task: cx.spawn(async move |view, cx| {
                        let board = cx
                            .background_executor()
                            .spawn(async move { api.timeline().video_storyboard(&bvid, cid) })
                            .await;
                        let _ = view.update(cx, |view, cx| {
                            view.panel.scrub = board.map_or(Scrub::Unavailable, |board| {
                                Scrub::Ready(SpritePreview::new(board))
                            });
                            view.panel.seek(cx);
                            cx.notify();
                        });
                    }),
                };
            }
            Scrub::Ready(preview) => {
                preview.seek(duration.as_secs_f64() * f64::from(fraction), cx, |gallery| {
                    gallery.panel.scrub.preview()
                })
            }
            Scrub::Loading { .. } | Scrub::Unavailable => {}
        }
    }

    pub(super) fn frame(&self, height: Pixels) -> Option<(gpui_kit::Div, Duration, f32)> {
        let Scrub::Ready(preview) = &self.scrub else {
            return None;
        };
        let fraction = self.fraction?;
        let position = self.duration()?.mul_f64(f64::from(fraction));
        let picture = preview.picture(position.as_secs_f64(), Some(height))?;
        Some((picture, position, fraction))
    }
}
