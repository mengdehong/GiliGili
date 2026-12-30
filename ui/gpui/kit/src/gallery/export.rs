use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use app_core::{Application, image_url};
use gpui_kit::{App, AsyncWindowContext, Context, Image, PathPromptOptions, Window, component::WindowExt};
use url::Url;

use crate::ui::export::{self, ExportKind};

pub(super) enum Save {
    Cover { name: String, image: Arc<Image>, prompt: bool },
    Original { name: String, image: Arc<Image>, prompt: bool },
    Video(Url),
    All(Vec<String>),
}

#[derive(Default)]
pub(super) enum SaveStatus {
    #[default]
    Ready,
    Pending,
    Saved(PathBuf),
    Incomplete(String),
}

impl SaveStatus {
    pub(super) fn pending(&self) -> bool {
        matches!(self, Self::Pending)
    }

    pub(super) fn message(&self) -> Option<&str> {
        match self {
            Self::Ready | Self::Saved(_) => None,
            Self::Pending => Some("正在保存…"),
            Self::Incomplete(message) => Some(message),
        }
    }
}

enum Saved {
    Cover(PathBuf),
    File(&'static str, PathBuf),
    All(usize, PathBuf),
}

impl Save {
    pub(super) fn start<T: 'static>(
        self,
        window: &Window,
        cx: &mut Context<T>,
        finish: impl FnOnce(&mut T, SaveStatus, &mut Context<T>) + 'static,
    ) {
        let gallery = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = self.run(cx).await;
                let _ = cx.update(|window, cx| {
                    let status = match result {
                        Ok(Some(Saved::Cover(path))) => SaveStatus::Saved(path),
                        Ok(Some(Saved::File(label, path))) => {
                            export::notify_saved(label, &path, window, cx);
                            SaveStatus::Ready
                        }
                        Ok(Some(Saved::All(total, path))) => {
                            window.push_notification(
                                format!("已保存 {total} 张图片到 {}", path.display()),
                                cx,
                            );
                            SaveStatus::Ready
                        }
                        Ok(None) => SaveStatus::Ready,
                        Err(error) => SaveStatus::Incomplete(format!("保存失败。{error}")),
                    };
                    let _ = gallery.update(cx, |gallery, cx| {
                        finish(gallery, status, cx);
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    async fn run(self, cx: &mut AsyncWindowContext) -> Result<Option<Saved>, String> {
        let cover = matches!(self, Self::Cover { .. });
        match self {
            Self::Cover { name, image, prompt } | Self::Original { name, image, prompt } => {
                let kind = if cover {
                    ExportKind::Cover
                } else {
                    ExportKind::Gallery
                };
                let path = export::save_file(kind, name, prompt, cx, move |file| {
                    file.write_all(image.bytes()).map_err(|error| error.to_string())
                })
                .await?;
                Ok(path.map(|path| {
                    if cover {
                        Saved::Cover(path)
                    } else {
                        Saved::File("原图", path)
                    }
                }))
            }
            Self::Video(url) => {
                let api = cx
                    .update(|_, cx| ui_core::services::application(cx))
                    .map_err(|error| error.to_string())?;
                let name = filename(url.as_str(), "实况.mp4");
                let path = export::save_file(ExportKind::Gallery, name, true, cx, move |file| {
                    api.catalog()
                        .write_live_photo(&url, file)
                        .map_err(|error| error.to_string())
                })
                .await?;
                Ok(path.map(|path| Saved::File("Live Photo 视频", path)))
            }
            Self::All(urls) => {
                let (api, prompt) = cx
                    .update(|_, cx| {
                        let prompt = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some("选择保存图片的目录".into()),
                        });
                        (ui_core::services::application(cx), prompt)
                    })
                    .map_err(|error| error.to_string())?;
                let paths = prompt
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| format!("无法打开保存对话框。{error}"))?;
                let Some(directory) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move { save_all(&api, &urls, &directory).map(Some) })
                    .await
            }
        }
    }

    pub(super) fn download(url: String, prompt: bool, window: &Window, cx: &App) {
        let api = ui_core::services::application(cx);
        window
            .spawn(cx, async move |cx| {
                let name = filename(&url, "图集.jpg");
                let result = export::save_file(ExportKind::Gallery, name, prompt, cx, move |file| {
                    write_image(&api, &url, file)
                })
                .await;
                let _ = cx.update(|window, cx| match result {
                    Ok(Some(path)) => export::notify_saved("原图", &path, window, cx),
                    Err(error) => window.push_notification(format!("保存失败。{error}"), cx),
                    Ok(None) => {}
                });
            })
            .detach();
    }
}

fn save_all(api: &Application, urls: &[String], directory: &Path) -> Result<Saved, String> {
    let mut saved = 0;
    let mut failure = None;
    for url in urls {
        let name = filename(url, "bilibili-image.jpg");
        match export::save_unique(directory, &name, |file| write_image(api, url, file)) {
            Ok(_) => saved += 1,
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    match failure {
        None => Ok(Saved::All(saved, directory.to_path_buf())),
        Some(error) => Err(format!("已保存 {saved}/{} 张图片。{error}", urls.len())),
    }
}

fn write_image(api: &Application, url: &str, file: &mut File) -> Result<(), String> {
    let bytes = api.catalog().original_cover(url).map_err(|error| error.to_string())?;
    image::guess_format(&bytes).map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())
}

pub(super) fn filename(address: &str, default: &str) -> String {
    image_url(address)
        .and_then(|url| {
            let name = url.path_segments()?.next_back()?.split('@').next()?;
            let (stem, extension) = name.rsplit_once('.')?;
            if stem.is_empty()
                || !(1..=10).contains(&extension.len())
                || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            {
                return None;
            }
            let stem: String = stem
                .chars()
                .take(100)
                .map(|character| {
                    if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                        character
                    } else {
                        '_'
                    }
                })
                .collect();
            Some(format!("{stem}.{extension}"))
        })
        .unwrap_or_else(|| default.to_owned())
}
