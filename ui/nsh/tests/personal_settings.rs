mod common;

use common::*;
use image::{ImageFormat, Rgba, RgbaImage};
use mobile_client::preferences::{Preferences, appearance::Source};
use nsh_core::{
    ImageData,
    picker::PickedFile,
    prelude::{Size, px},
};
use std::{io::Cursor, time::Duration};

fn file(name: &str, kind: &str, bytes: Vec<u8>) -> PickedFile {
    PickedFile::new(name, kind, ImageData::new(bytes))
}

#[test]
fn tablet_personalization_applies_immediately_and_restores_presets() -> Result<(), String> {
    let (_private, mut ui) = guest_with_device(false, false, false, true, Some(800))?;
    ui.answer_picks_myself();
    expect(&mut ui, "id:rail-settings")?;
    ui.press("id:rail-settings")?;
    ui.wait_for("id:settings-cat-1")?;
    ui.press("id:settings-cat-1")?;
    ui.wait_for("id:settings-color-source-option-0")?;
    ui.wait_for("id:settings-accent")?;
    assert!(ui.screen().id("id:settings-color-seed").is_err());
    assert!(ui.screen().id("id:settings-wallpaper-blur").is_err());
    assert!(ui.screen().id("id:settings-clear-font").is_err());
    let saved = || Preferences::load().map_err(|_| "settings");
    ui.press("id:settings-color-source")?;
    ui.press("id:setting-choice-2")?;
    ui.wait_for("text:请先选择有明显主色的壁纸")?;
    ui.press("id:settings-color-source-option-1")?;
    wait_selected(&mut ui, "id:settings-color-source-option-1")?;
    assert!(ui.screen().id("id:settings-accent").is_err());
    ui.press("id:settings-color-seed")?;
    let field = "id:settings-color-input";
    ui.type_text(field, "xyz")?;
    ui.submit(field)?;
    ui.wait_for("text:请输入六位十六进制颜色，如 #4385D9")?;
    ui.clear(field)?;
    ui.type_text(field, "#42AF8C")?;
    ui.submit(field)?;
    wait_selected(&mut ui, "id:settings-color-source-option-1")?;
    let seed = [0x42, 0xaf, 0x8c];
    let expected = ui_model::design::theme::Palette::generated(seed, true);
    ui.wait_until(
        "applied both palette and mode",
        Duration::from_secs(4),
        |s| {
            s.view_style("id:settings")
                .ok()
                .flatten()
                .and_then(|v| v.background_color)
                .is_some_and(|c| c >> 8 == expected.base.background)
        },
    )?;
    assert_eq!(saved()?.appearance.seed, Some(seed));
    ui.press("id:settings-wallpaper")?;
    ui.answer_pick(Vec::new())?;
    assert!(saved()?.visuals.wallpaper().is_none());
    ui.press("id:settings-wallpaper")?;
    ui.answer_pick(vec![file("broken.png", "image/png", vec![1, 2, 3])])?;
    ui.wait_for("text:无法读取壁纸，请选择 JPG、PNG 或 WebP 图片。")?;
    let mut png = Cursor::new(Vec::new());
    RgbaImage::from_pixel(32, 16, Rgba([65, 122, 234, 255]))
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| "encode")?;
    ui.press("id:settings-wallpaper")?;
    ui.answer_pick(vec![file("wallpaper.png", "image/png", png.into_inner())])?;
    ui.wait_for("id:settings-wallpaper >> text:更换")?;
    ui.wait_for("id:settings >> id:wallpaper-image")?;
    ui.press("id:settings-color-source")?;
    ui.press("id:setting-choice-2")?;
    wait_selected(&mut ui, "id:settings-color-source-option-2")?;
    assert_eq!(saved()?.appearance.source, Source::Wallpaper);
    for width in [320., 390., 840.] {
        ui.set_viewport(Size {
            width: px(width),
            height: px(1280.),
        })?;
        let image = ui
            .screen()
            .layout("id:settings >> id:wallpaper-image")?
            .ok_or("wallpaper")?;
        assert_eq!(image.bounds.size.width.0, width);
        for id in [
            "id:settings-color-source",
            "id:settings-wallpaper-mask",
            "id:settings-font",
        ] {
            let setting = ui.screen().layout(id)?.ok_or(id)?;
            assert!(
                !setting.clipped && setting.bounds.size.width.0 < width,
                "{id}"
            );
        }
    }
    ui.press("id:settings-effects")?;
    assert!(ui.screen().id("id:settings-wallpaper-blur").is_err());
    ui.press("id:settings-effects")?;
    ui.wait_for("id:settings-wallpaper-blur")?;
    ui.press("id:settings-wallpaper-blur")?;
    ui.press("id:setting-choice-0")?;
    ui.wait_for("id:settings-wallpaper-blur >> text:关闭")?;
    ui.press("id:settings-wallpaper-chrome")?;
    ui.press("id:setting-choice-0")?;
    ui.wait_for("id:settings-wallpaper-chrome >> text:70%")?;
    assert_eq!(saved()?.appearance.backdrop.chrome, 70);
    ui.press("id:settings-font")?;
    ui.answer_pick(vec![file("broken.ttf", "font/ttf", b"invalid".to_vec())])?;
    ui.wait_for("text:请选择 24 MiB 以内的有效 TTF 或 OTF 字体。")?;
    assert!(saved()?.visuals.font().is_none());
    ui.press("id:settings-clear-wallpaper")?;
    key(&mut ui, "ok")?;
    assert!(saved()?.visuals.wallpaper().is_some());
    ui.press("id:settings-clear-wallpaper")?;
    key(&mut ui, "right")?;
    key(&mut ui, "ok")?;
    wait_selected(&mut ui, "id:settings-color-source-option-0")?;
    ui.wait_for("id:settings-accent")?;
    assert!(ui.screen().id("id:wallpaper-image").is_err());
    assert!(ui.screen().id("id:settings-wallpaper-blur").is_err());
    assert!(saved()?.visuals.wallpaper().is_none());
    Ok(())
}
