use futures_executor::block_on;
use image::{ImageFormat, Rgba, RgbaImage};
use mobile_client::{
    Client, backup,
    preferences::{
        Preferences,
        appearance::{EDGE, Import, Source},
    },
};
use std::{fs, io::Cursor};

fn image(width: u32, color: [u8; 4]) -> image::ImageResult<Vec<u8>> {
    let mut data = Cursor::new(Vec::new());
    RgbaImage::from_pixel(width, 4, Rgba(color)).write_to(&mut data, ImageFormat::Png)?;
    Ok(data.into_inner())
}

#[test]
fn wallpaper_import_rejects_large_invalid_files_and_handles_transparency() -> image::ImageResult<()>
{
    assert!(Import::wallpaper(&[]).is_err());
    assert!(Import::wallpaper(&[1, 2, 3]).is_err());
    assert!(Import::wallpaper(&image(EDGE + 1, [0; 4])?).is_err());
    assert!(Import::font(b"broken", |_| true).is_err());
    assert!(Import::font(b"OTTOjunk", |_| false).is_err());
    Ok(())
}

#[test]
fn private_files_survive_failed_replacement_and_are_excluded_from_backups() -> image::ImageResult<()>
{
    let private = tempfile::tempdir().unwrap();
    let files = private.path().join("files");
    let settings = files.join("giligili/settings/settings.json");
    let client = block_on(Client::open(files, private.path().join("cache"), false)).unwrap();
    let base = client.preferences();
    let first = Import::wallpaper(&image(16, [0, 128, 255, 255])?)
        .unwrap()
        .0;
    let transparent = image(20, [0, 0, 0, 0])?;
    let second = || Import::wallpaper(&transparent).unwrap().0;
    let mut prefs = block_on(client.install_visual(base.clone(), first)).unwrap();
    let id = prefs.visuals.wallpaper().unwrap();
    assert_eq!(block_on(client.wallpaper(id)).unwrap().width, 16);
    assert_eq!(prefs.visuals.seed(), Some([0, 128, 255]));
    assert!(block_on(client.install_visual(base.clone(), second())).is_err());
    let before = fs::read(&settings).unwrap();
    fs::write(&settings, b"broken").unwrap();
    assert!(block_on(client.install_visual(prefs.clone(), second())).is_err());
    assert_eq!(block_on(client.wallpaper(id)).unwrap().width, 16);
    fs::write(&settings, before).unwrap();
    let mut followed = prefs.clone();
    followed.appearance.source = Source::Wallpaper;
    block_on(client.update_preferences(prefs, followed.clone())).unwrap();
    let saved = backup::export(&followed).unwrap();
    assert!(!saved.contains("visuals"));
    assert!(!saved.contains("wallpaper-a.bin"));
    let restored = backup::restore(saved.as_bytes(), &base).unwrap();
    assert!(restored.visuals.wallpaper().is_none());
    assert_eq!(restored.appearance.source, Source::Preset);
    prefs = block_on(client.install_visual(followed, second())).unwrap();
    assert!(block_on(client.wallpaper(id)).is_err());
    let next = prefs.visuals.wallpaper().unwrap();
    assert_eq!(prefs.visuals.seed(), None);
    assert_eq!(prefs.appearance.source, Source::Preset);
    assert_eq!(Preferences::load().unwrap().visuals, prefs.visuals);
    block_on(client.update_preferences(prefs.clone(), backup::reset(&prefs))).unwrap();
    assert!(block_on(client.wallpaper(next)).is_err());
    assert!(client.preferences().visuals.wallpaper().is_none());
    Ok(())
}
