use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use app_core::{Application, image_url};
use gpui_kit::{Context, PathPromptOptions};
use tempfile::NamedTempFile;
use url::Url;

use super::Gallery;

pub(super) enum Save {
    Image(String),
    Video(Url),
    All(Vec<String>),
}

#[derive(Default)]
pub(super) enum SaveStatus {
    #[default]
    Ready,
    Pending,
    Finished(String),
}

impl SaveStatus {
    pub(super) fn pending(&self) -> bool {
        matches!(self, Self::Pending)
    }

    pub(super) fn message(&self) -> Option<&str> {
        match self {
            Self::Ready => None,
            Self::Pending => Some("正在保存…"),
            Self::Finished(message) => Some(message),
        }
    }
}

impl Gallery {
    pub(super) fn save(&mut self, save: Save, cx: &mut Context<Self>) {
        if self.saving.pending() {
            return;
        }
        let api = crate::application(cx);
        self.saving = SaveStatus::Pending;
        cx.notify();
        cx.spawn(async move |gallery, cx| {
            let path = if let Save::All(_) = &save {
                cx.update(|cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some("选择保存图片的目录".into()),
                    })
                })
                .await
                .map(|result| result.map(|paths| paths.and_then(|paths| paths.into_iter().next())))
            } else {
                let directory = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(std::env::temp_dir);
                let name = match &save {
                    Save::Image(url) => filename(url, "bilibili-image.jpg"),
                    Save::Video(url) => filename(url.as_str(), "live-photo.mp4"),
                    Save::All(_) => unreachable!(),
                };
                cx.update(|cx| cx.prompt_for_new_path(&directory, Some(&name)))
                    .await
            };
            let status = match path {
                Ok(Ok(Some(path))) => {
                    let message = cx
                        .background_executor()
                        .spawn(async move {
                            match save.write(&api, &path) {
                                Ok(message) => message,
                                Err(error) => format!("保存失败。{error}"),
                            }
                        })
                        .await;
                    SaveStatus::Finished(message)
                }
                Ok(Err(error)) => SaveStatus::Finished(format!("无法打开保存对话框。{error}")),
                _ => SaveStatus::Ready,
            };
            let _ = gallery.update(cx, |gallery, cx| {
                gallery.saving = status;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Save {
    fn write(self, api: &Application, path: &Path) -> Result<String, String> {
        match self {
            Self::Image(url) => {
                let mut temp = temporary_file(path)?;
                write_image(api, &url, &mut temp)?;
                temp.persist(path).map_err(|error| error.to_string())?;
                Ok("已保存图片。".into())
            }
            Self::Video(url) => {
                let mut temp = temporary_file(path)?;
                api.catalog().write_live_photo(&url, &mut temp)
                    .map_err(|error| error.to_string())?;
                temp.persist(path).map_err(|error| error.to_string())?;
                Ok("已保存 Live Photo 视频。".into())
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
                    None => format!("已保存 {saved} 张图片。"),
                    Some(error) => format!("已保存 {saved}/{total} 张图片。{error}"),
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
    let bytes = api.catalog().original_cover(url).map_err(|error| error.to_string())?;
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
