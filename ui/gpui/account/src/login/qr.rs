use image::RgbaImage;
use ui_core::qr;

pub(super) const BLUE: u32 = 0x52b2ff;
pub(super) const SIZE: u32 = 204;

pub(super) fn render(link: &str) -> Option<RgbaImage> {
    let code = qr::render(link, qr::Size::Large)?;
    RgbaImage::from_raw(code.side, code.side, code.rgba)
}
