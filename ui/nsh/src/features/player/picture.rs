//! Session geometry. Keep transformed video separate from captions, input
//! and the physical orientation of the window.
use super::*;
use media_core::playback::{FITS, PictureFit};

const RESET: usize = 0;
const MIRROR: usize = 1;
const ROTATE: usize = 2;
pub(super) const FIT_START: usize = 3;

fn fit_index(fit: PictureFit) -> usize {
    FITS.iter().position(|p| p.0 == fit).unwrap_or_default()
}

impl Player {
    pub(super) fn active_picture(self) -> Picture {
        if self.shell.in_pip.get() || self.showing_story() || self.audio_only() {
            Picture::default()
        } else {
            self.picture.get()
        }
    }

    pub(in crate::features) fn inline_aspect(self) -> f32 {
        if self.audio_only() || self.showing_story() {
            return media_core::playback::ASPECT_RATIO;
        }
        let picture = self.active_picture();
        match picture.fit {
            PictureFit::FourThree => 4. / 3.,
            PictureFit::SixteenNine => 16. / 9.,
            _ if picture.rotation() % 180 == 90 => self.source_aspect.get().recip(),
            _ => self.source_aspect.get(),
        }
    }

    pub(super) fn active_fit(self) -> usize {
        fit_index(self.active_picture().fit)
    }

    pub(super) fn picture_choice(self) -> usize {
        FIT_START + fit_index(self.picture.get_untracked().fit)
    }

    pub(super) fn picture_checked(self, index: usize, selected: usize) -> bool {
        index == selected || index == MIRROR && self.picture.get().mirrored()
    }

    pub(super) fn picture_labels(self) -> Vec<String> {
        let picture = self.picture.get_untracked();
        let mut rows = vec![
            "恢复原始方向".into(),
            format!(
                "水平镜像  ·  {}",
                if picture.mirrored() {
                    "开启"
                } else {
                    "关闭"
                }
            ),
            format!("顺时针旋转 90°  ·  当前 {}°", picture.rotation()),
        ];
        rows.extend(FITS.iter().map(|&(fit, label)| {
            let hint = match fit {
                PictureFit::Auto => "完整画面",
                PictureFit::Stretch => "铺满窗口",
                PictureFit::Crop => "等比填满",
                PictureFit::Width => "贴合左右",
                PictureFit::Height => "贴合上下",
                PictureFit::Original => "1:1 像素",
                PictureFit::ScaleDown => "只缩小",
                PictureFit::FourThree | PictureFit::SixteenNine => return label.to_owned(),
            };
            format!("{label}  ·  {hint}")
        }));
        rows
    }

    pub(super) fn rotate_picture(self, clockwise: bool) {
        self.picture.update(if clockwise {
            Picture::rotate_clockwise
        } else {
            Picture::rotate_counterclockwise
        });
        self.message(format!(
            "画面旋转  ·  {}°",
            self.picture.get_untracked().rotation()
        ));
    }

    pub(super) fn choose_picture(self, index: usize) {
        match index {
            RESET => {
                self.picture.update(Picture::reset_orientation);
                self.message("已恢复原始方向");
            }
            MIRROR => {
                self.picture.update(Picture::toggle_mirror);
                self.message(if self.picture.get_untracked().mirrored() {
                    "水平镜像已开启"
                } else {
                    "水平镜像已关闭"
                });
            }
            ROTATE => self.rotate_picture(true),
            _ => {
                if let Some(&(fit, label)) = FITS.get(index - FIT_START) {
                    self.picture.update(|p| p.fit = fit);
                    self.message(format!("画面比例  ·  {label}"));
                }
            }
        }
    }
}
