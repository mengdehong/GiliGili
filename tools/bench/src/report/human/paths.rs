use super::Input;
use serde_json::Value;
use std::{
    fmt::Write,
    path::{Component, Path, PathBuf},
};

fn absolute(path: &Path) -> PathBuf {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            part => clean.push(part),
        }
    }
    clean
}

fn relative(directory: &Path, path: &Path) -> String {
    let directory = absolute(directory);
    let path = absolute(path);
    let shared = directory
        .components()
        .zip(path.components())
        .take_while(|(a, b)| a == b)
        .count();
    let cross_root = shared == 0
        && (matches!(directory.components().next(), Some(Component::Prefix(_)))
            || matches!(path.components().next(), Some(Component::Prefix(_))));
    let mut parts = Vec::new();
    if !cross_root {
        parts.extend(directory.components().skip(shared).map(|_| "..".to_owned()));
    }
    let mut trailing_root = false;
    for component in path.components().skip(if cross_root { 0 } else { shared }) {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                trailing_root = false;
                parts.push("..".into());
            }
            Component::Normal(part) => {
                trailing_root = false;
                parts.push(part.to_string_lossy().into_owned());
            }
            Component::RootDir => {
                trailing_root = true;
                if parts.is_empty() {
                    parts.push(String::new());
                }
            }
            Component::Prefix(prefix) => {
                trailing_root = false;
                parts.push(prefix.as_os_str().to_string_lossy().into_owned());
            }
        }
    }
    if trailing_root {
        parts.push(String::new());
    }
    if parts.is_empty() {
        return ".".into();
    }
    parts.join("/")
}

fn contains_path_fragment(text: &str, fragment: &str) -> bool {
    if fragment.is_empty() {
        return false;
    }
    if cfg!(windows) {
        text.replace('\\', "/")
            .to_ascii_lowercase()
            .contains(&fragment.replace('\\', "/").to_ascii_lowercase())
    } else {
        text.contains(fragment)
    }
}

pub(super) fn href(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

impl Input<'_> {
    fn directory(&self) -> &Path {
        self.output.and_then(Path::parent).unwrap_or(Path::new("."))
    }

    pub(super) fn source(&self) -> String {
        relative(self.directory(), self.path)
    }

    pub(super) fn scene_link(&self) -> Option<String> {
        let path = self.path.with_file_name("report.html");
        (path.is_file() && self.output.is_none_or(|output| absolute(output) != absolute(&path)))
            .then(|| href(&relative(self.directory(), &path)))
    }

    pub(super) fn artifact(&self, path: &Path) -> String {
        let source = self.path.parent().unwrap_or(Path::new("."));
        let path = if (path.is_absolute() || path.has_root())
            && !absolute(path).starts_with(absolute(source))
        {
            let local = path
                .ancestors()
                .find(|a| a.file_name() == source.file_name() && a.file_name().is_some())
                .and_then(|dir| path.strip_prefix(dir).ok());
            local.unwrap_or(path)
        } else {
            path
        };
        relative(self.directory(), &source.join(path))
    }

    pub(super) fn rebase_evidence(&self, value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|item| self.rebase_evidence(item)),
            Value::Object(fields) => {
                for (name, field) in fields {
                    if let Value::String(text) = field
                        && matches!(
                            name.as_str(),
                            "steady_screenshot"
                                | "raw_path"
                                | "log"
                                | "recording"
                                | "toc"
                                | "path"
                                | "frame_observations"
                        )
                    {
                        *text = self.artifact(Path::new(text));
                    } else {
                        self.rebase_evidence(field);
                    }
                }
            }
            Value::String(text) => {
                let source = absolute(self.path);
                if let Some(parent) = source.parent().and_then(Path::to_str) {
                    *text = text.replace(parent, &relative(self.directory(), Path::new(parent)));
                }
                if text.contains("/Users/")
                    || text.to_ascii_lowercase().contains("\\users\\")
                    || std::env::var("HOME").is_ok_and(|home| contains_path_fragment(text, &home))
                    || std::env::home_dir()
                        .and_then(|home| home.to_str().map(str::to_owned))
                        .is_some_and(|home| contains_path_fragment(text, &home))
                {
                    *text = "本机路径已省略，详见原始结果".into();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_links_accept_a_filename_destination_or_an_archived_source() {
        let result = super::super::tests::fixture();
        let here = Input {
            result: &result,
            path: Path::new("scene/result.json"),
            output: Some(Path::new("overview.md")),
        };
        assert_eq!(here.source(), "scene/result.json");
        let archived = Input {
            result: &result,
            path: Path::new("/Users/author/archive/scene/result.json"),
            output: Some(Path::new("/Users/author/archive/verify/overview.md")),
        };
        assert_eq!(archived.source(), "../scene/result.json");
        assert_eq!(
            archived.artifact(Path::new("/Users/other/original/scene/001/steady.png")),
            "../scene/001/steady.png"
        );
        assert_eq!(href("../x (a)#1%/1.png"), "../x%20%28a%29%231%25/1.png");
    }

    #[cfg(windows)]
    #[test]
    fn windows_cross_drive_root_and_case_insensitive_redaction() {
        assert_eq!(relative(Path::new(r"C:\work\out"), Path::new(r"D:\")), "D:/");
        assert_eq!(
            relative(Path::new(r"C:\work\out"), Path::new(r"D:\scene\result.json")),
            "D:/scene/result.json"
        );
        let result = super::super::tests::fixture();
        let input = Input {
            result: &result,
            path: Path::new("scene/result.json"),
            output: Some(Path::new("overview.md")),
        };
        let mut lower = Value::String(r"c:\users\tester\archive\log.txt".into());
        input.rebase_evidence(&mut lower);
        assert_eq!(lower, Value::String("本机路径已省略，详见原始结果".into()));
        let mut api_url = Value::String("https://example.com/users/123".into());
        input.rebase_evidence(&mut api_url);
        assert_eq!(api_url, Value::String("https://example.com/users/123".into()));
    }
}
