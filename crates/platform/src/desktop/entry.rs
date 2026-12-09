use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use gio::glib::{KeyFile, KeyFileFlags};

use crate::{APP_ID, APP_NAME};

pub(super) fn desktop_entry_path(file_name: &str) -> io::Result<PathBuf> {
    let data = dirs::data_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到应用数据目录"))?;
    Ok(data.join("applications").join(file_name))
}

pub(super) fn write_desktop_entry(
    file_name: &str,
    arguments: &str,
    mime_types: &str,
) -> io::Result<PathBuf> {
    let executable = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
        .map_or_else(env::current_exe, Ok)?;
    let contents = desktop_entry(&executable, arguments, mime_types)?;
    let path = desktop_entry_path(file_name)?;
    let applications = path.parent().expect("desktop entry directory");
    fs::create_dir_all(applications)?;
    let mut entry = tempfile::NamedTempFile::new_in(applications)?;
    entry.write_all(contents.as_bytes())?;
    entry.persist(&path)?;
    Ok(path)
}

fn desktop_entry(executable: &Path, arguments: &str, mime_types: &str) -> io::Result<String> {
    let executable = executable
        .to_str()
        .filter(|path| !path.contains(['=', '\n', '\r']))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "应用路径无法写入桌面入口"))?;
    let mut command = String::new();
    for ch in executable.chars() {
        match ch {
            '\\' => command.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                command.push_str(r"\\");
                command.push(ch);
            }
            '%' => command.push_str("%%"),
            '\t' => command.push_str(r"\t"),
            ch => command.push(ch),
        }
    }
    if executable
        .bytes()
        .any(|byte| b" \t\"'\\><~|&;$*?#()`".contains(&byte))
    {
        command = format!("\"{command}\"");
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nExec={command} {arguments}\nMimeType={mime_types}\nStartupWMClass={APP_ID}\nStartupNotify=true\nNoDisplay=true\n",
    ))
}

pub(super) fn remove_appimage_entry(
    file_name: &str,
    arguments: &str,
    mime_types: &str,
    images: &[&Path],
) -> io::Result<()> {
    let path = desktop_entry_path(file_name)?;
    let Some(entry) = owned_entry(&path, arguments, mime_types, images)? else {
        return Ok(());
    };
    let mut mimeapps = Vec::new();
    if let Some(config) = dirs::config_dir() {
        mimeapps.push(config.join("mimeapps.list"));
    }
    if let Some(applications) = path.parent() {
        mimeapps.push(applications.join("mimeapps.list"));
    }
    for list in mimeapps {
        remove_mime_references(&list, file_name)?;
    }
    if owned_entry(&path, arguments, mime_types, images)?.as_ref() == Some(&entry) {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn owned_entry(
    path: &Path,
    arguments: &str,
    mime_types: &str,
    images: &[&Path],
) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    let contents = match fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(images
        .iter()
        .any(|image| {
            desktop_entry(image, arguments, mime_types)
                .is_ok_and(|expected| expected.as_bytes() == contents)
        })
        .then_some(contents))
}

fn remove_mime_references(path: &Path, desktop_id: &str) -> io::Result<()> {
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let original = fs::read_to_string(&path)?;
    let keyfile = KeyFile::new();
    keyfile
        .load_from_data(
            &original,
            KeyFileFlags::KEEP_COMMENTS | KeyFileFlags::KEEP_TRANSLATIONS,
        )
        .map_err(io::Error::other)?;
    let mut changed = false;
    for group in [
        "Default Applications",
        "Added Associations",
        "Removed Associations",
    ] {
        if !keyfile.has_group(group) {
            continue;
        }
        for key in keyfile.keys(group).map_err(io::Error::other)?.iter() {
            let value = keyfile.value(group, key).map_err(io::Error::other)?;
            let mut escaped = false;
            let remaining = value
                .split_inclusive(|ch| {
                    let separator = ch == ';' && !escaped;
                    escaped = ch == '\\' && !escaped;
                    separator
                })
                .filter(|entry| entry.strip_suffix(';').unwrap_or(entry) != desktop_id)
                .collect::<String>();
            if remaining == value.as_str() {
                continue;
            }
            changed = true;
            if remaining.is_empty() {
                keyfile.remove_key(group, key).map_err(io::Error::other)?;
            } else {
                keyfile.set_value(group, key, &remaining);
            }
        }
    }

    if changed {
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::other("找不到文件关联目录"))?;
        let mut updated = tempfile::NamedTempFile::new_in(dir)?;
        updated.write_all(keyfile.to_data().as_bytes())?;
        updated
            .as_file()
            .set_permissions(fs::metadata(&path)?.permissions())?;
        if fs::read_to_string(&path)? != original {
            return Err(io::Error::other("文件关联已变更，请重试卸载。"));
        }
        updated.persist(&path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_claims_generated_entry_for_the_current_image() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let current = dir.path().join("GiliGili 100%.AppImage");
        let other = dir.path().join("other.AppImage");
        let path = dir.path().join("giligili.desktop");
        let args = "%u";
        let types = "x-scheme-handler/bilibili;";
        fs::write(&path, desktop_entry(&other, args, types)?)?;
        assert!(owned_entry(&path, args, types, &[&current])?.is_none());

        let generated = desktop_entry(&current, args, types)?;
        fs::write(&path, format!("{generated}Icon=custom\n"))?;
        assert!(owned_entry(&path, args, types, &[&current])?.is_none());
        fs::write(&path, generated)?;
        assert!(owned_entry(&path, args, types, &[&current])?.is_some());
        Ok(())
    }

    #[test]
    fn removes_only_the_desktop_id_from_user_mime_lists() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mimeapps.list");
        fs::write(
            &path,
            "[Default Applications]\nx-scheme-handler/bilibili=giligili.desktop;other.desktop;\ntext/plain=editor.desktop;\n\
             [Added Associations]\nx-scheme-handler/bilibili=other\\;giligili.desktop;giligili.desktop\n\
             [Removed Associations]\nx-scheme-handler/bilibili=giligili.desktop;\n",
        )?;
        remove_mime_references(&path, "giligili.desktop")?;

        let contents = fs::read_to_string(&path)?;
        let list = KeyFile::new();
        list.load_from_data(&contents, KeyFileFlags::NONE)
            .map_err(io::Error::other)?;
        let value = |group, key| list.value(group, key).map_err(io::Error::other);
        assert_eq!(
            value("Default Applications", "x-scheme-handler/bilibili")?,
            "other.desktop;"
        );
        assert_eq!(
            value("Default Applications", "text/plain")?,
            "editor.desktop;"
        );
        assert_eq!(
            value("Added Associations", "x-scheme-handler/bilibili")?,
            "other\\;giligili.desktop;"
        );
        assert!(value("Removed Associations", "x-scheme-handler/bilibili").is_err());
        Ok(())
    }
}
