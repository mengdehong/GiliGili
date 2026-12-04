use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use app_core::{Application, image_url};
use gpui_kit::{Context, Image, PathPromptOptions, Window, component::WindowExt};
use std::sync::Arc;
use tempfile::NamedTempFile;
use url::Url;

pub(super) enum Save {
    Image(String),
    Original { name: String, image: Arc<Image> },
    Video(Url),
    All(Vec<String>),
}

#[derive(Default)]
pub(super) enum SaveStatus {
    #[default]
    Ready,
    Pending,
    Incomplete(String),
}

impl SaveStatus {
    pub(super) fn pending(&self) -> bool {
        matches!(self, Self::Pending)
    }

    pub(super) fn message(&self) -> Option<&str> {
        match self {
            Self::Ready => None,
            Self::Pending => Some("正在保存…"),
            Self::Incomplete(message) => Some(message),
        }
    }
}

impl Save {
    pub(super) fn start<T: 'static>(
        self,
        window: &Window,
        cx: &mut Context<T>,
        finish: impl FnOnce(&mut T, SaveStatus) + 'static,
    ) {
        let save = self;
        let api = crate::application(cx);
        cx.spawn_in(window, async move |gallery, cx| {
            let path = if let Save::All(_) = &save {
                let Ok(prompt) = cx.update(|_, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some("选择保存图片的目录".into()),
                    })
                }) else {
                    return;
                };
                prompt.await.map(|result| {
                    result.map(|paths| paths.and_then(|paths| paths.into_iter().next()))
                })
            } else {
                let directory = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(std::env::temp_dir);
                let name = match &save {
                    Save::Image(url) => filename(url, "bilibili-image.jpg"),
                    Save::Original { name, .. } => name.clone(),
                    Save::Video(url) => filename(url.as_str(), "live-photo.mp4"),
                    Save::All(_) => unreachable!(),
                };
                let Ok(prompt) = cx.update(|_, cx| cx.prompt_for_new_path(&directory, Some(&name)))
                else {
                    return;
                };
                prompt.await
            };
            let result = match path {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            save.write(&api, &path)
                                .map_err(|error| format!("保存失败。{error}"))
                        })
                        .await,
                ),
                Ok(Err(error)) => Some(Err(format!("无法打开保存对话框。{error}"))),
                _ => None,
            };
            let _ = gallery.update_in(cx, |gallery, window, cx| {
                let status = match result {
                    Some(Ok(SaveOutcome::Complete(message))) => {
                        window.push_notification(message, cx);
                        SaveStatus::Ready
                    }
                    Some(Ok(SaveOutcome::Partial(message)) | Err(message)) => {
                        SaveStatus::Incomplete(message)
                    }
                    None => SaveStatus::Ready,
                };
                finish(gallery, status);
                cx.notify();
            });
        })
        .detach();
    }
}

enum SaveOutcome {
    Complete(String),
    Partial(String),
}

impl Save {
    fn write(self, api: &Application, path: &Path) -> Result<SaveOutcome, String> {
        match self {
            Self::Image(url) => {
                let mut temp = temporary_file(path)?;
                write_image(api, &url, &mut temp)?;
                temp.persist(path).map_err(|error| error.to_string())?;
                Ok(SaveOutcome::Complete(format!(
                    "图片已保存到 {}",
                    path.display()
                )))
            }
            Self::Original { image, .. } => {
                let mut temp = temporary_file(path)?;
                temp.write_all(image.bytes())
                    .map_err(|error| error.to_string())?;
                temp.persist(path).map_err(|error| error.to_string())?;
                Ok(SaveOutcome::Complete(format!(
                    "原图已保存到 {}",
                    path.display()
                )))
            }
            Self::Video(url) => {
                let mut temp = temporary_file(path)?;
                api.catalog()
                    .write_live_photo(&url, &mut temp)
                    .map_err(|error| error.to_string())?;
                temp.persist(path).map_err(|error| error.to_string())?;
                Ok(SaveOutcome::Complete(format!(
                    "Live Photo 视频已保存到 {}",
                    path.display()
                )))
            }
            Self::All(urls) => {
                let total = urls.len();
                let mut saved = 0;
                let mut failure = None;
                for url in urls {
                    match save_in_directory(api, &url, path) {
                        Ok(()) => saved += 1,
                        Err(error) => {
                            failure.get_or_insert(error);
                        }
                    }
                }
                Ok(match failure {
                    None => {
                        SaveOutcome::Complete(format!("已保存 {saved} 张图片到 {}", path.display()))
                    }
                    Some(error) => {
                        SaveOutcome::Partial(format!("已保存 {saved}/{total} 张图片。{error}"))
                    }
                })
            }
        }
    }
}

pub(super) fn temporary_file(path: &Path) -> Result<NamedTempFile, String> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    NamedTempFile::new_in(directory).map_err(|error| error.to_string())
}

fn write_image(api: &Application, url: &str, file: &mut NamedTempFile) -> Result<(), String> {
    let bytes = api
        .catalog()
        .original_cover(url)
        .map_err(|error| error.to_string())?;
    image::guess_format(&bytes).map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())
}

fn save_in_directory(api: &Application, url: &str, directory: &Path) -> Result<(), String> {
    let mut temp = NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    write_image(api, url, &mut temp)?;
    let name = filename(url, "bilibili-image.jpg");
    let mut path = directory.join(&name);
    let mut suffix = 2;
    loop {
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                temp = error.file;
                path = numbered_name(directory, &name, suffix);
                suffix += 1;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn numbered_name(directory: &Path, name: &str, suffix: usize) -> PathBuf {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return directory.join(format!("{name}-{suffix}"));
    };
    directory.join(format!("{stem}-{suffix}.{extension}"))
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
