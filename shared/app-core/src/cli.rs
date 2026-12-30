use std::{
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use url::Url;

use crate::{
    article::ArticleSource,
    links::{LinkTarget, PageLink, VideoLink, number},
    pgc::SeasonLink,
};

pub const ENV_MODE: &str = "GILIGILI_MODE";
pub const ENV_WEB_TOKEN: &str = "GILIGILI_WEB_TOKEN";
pub const OPEN_FILE_FLAG: &str = "--open-file";
pub const ROOT_URI: &str = "bilibili://root";
pub const DEFAULT_WEB_HOST: &str = "127.0.0.1";
pub const DEFAULT_WEB_PORT: u16 = 8787;
pub const MAX_URI_BYTES: usize = 32 * 1024;
pub const MAX_PATH_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchMode {
    Gui,
    Tui,
    Web,
}

impl LaunchMode {
    pub const ALL: [Self; 3] = [Self::Gui, Self::Tui, Self::Web];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gui => "gui",
            Self::Tui => "tui",
            Self::Web => "web",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gui => "桌面端",
            Self::Tui => "终端版",
            Self::Web => "网页版",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "gui" => Some(Self::Gui),
            "tui" => Some(Self::Tui),
            "web" => Some(Self::Web),
            _ => None,
        }
    }
}

impl fmt::Display for LaunchMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DefaultLaunchMode {
    #[default]
    Auto,
    Fixed(LaunchMode),
}

impl DefaultLaunchMode {
    pub const ALL: [Self; 4] = [
        Self::Auto,
        Self::Fixed(LaunchMode::Gui),
        Self::Fixed(LaunchMode::Tui),
        Self::Fixed(LaunchMode::Web),
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fixed(mode) => mode.as_str(),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Fixed(mode) => mode.label(),
        }
    }

    pub const fn fixed(self) -> Option<LaunchMode> {
        match self {
            Self::Auto => None,
            Self::Fixed(mode) => Some(mode),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        if normalized == "auto" {
            return Some(Self::Auto);
        }
        LaunchMode::parse(&normalized).map(Self::Fixed)
    }
}

impl fmt::Display for DefaultLaunchMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for DefaultLaunchMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DefaultLaunchMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).ok_or_else(|| {
            serde::de::Error::custom(format!("未知默认启动模式：{value}，应为 auto、gui、tui 或 web"))
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliConfig {
    pub default_mode: DefaultLaunchMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTopic {
    Root,
    Gui,
    Tui,
    Web,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultAction {
    Show,
    Set(LaunchMode),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiGraphics {
    Kitty,
    Blocks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiOptions {
    pub graphics: Option<TuiGraphics>,
    pub fps: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebOptions {
    pub host: String,
    pub port: u16,
    pub open: bool,
}

impl Default for WebOptions {
    fn default() -> Self {
        Self {
            host: DEFAULT_WEB_HOST.to_owned(),
            port: DEFAULT_WEB_PORT,
            open: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchSelection {
    Default,
    Gui,
    Tui(TuiOptions),
    Web(WebOptions),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Launch {
        selection: LaunchSelection,
        target: Vec<OsString>,
    },
    OpenFile(OsString),
    Default(DefaultAction),
    Help(HelpTopic),
    Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    LocalVideo(PathBuf),
    Link(LinkTarget),
    Search(String),
}

impl LaunchTarget {
    pub fn to_link_target(&self) -> Option<LinkTarget> {
        match self {
            Self::LocalVideo(_) => None,
            Self::Link(link) => Some(link.clone()),
            Self::Search(keyword) => Some(LinkTarget::Page(PageLink::search_url(keyword))),
        }
    }

    pub fn to_url_string(&self) -> Option<String> {
        match self {
            Self::LocalVideo(_) => None,
            Self::Link(LinkTarget::Video(video)) => Some(video.to_url().to_string()),
            Self::Link(LinkTarget::VideoComment(video, anchor)) => {
                Some(anchor.url(&video.to_url()).to_string())
            }
            Self::Link(LinkTarget::Page(url) | LinkTarget::Short(url)) => Some(url.to_string()),
            Self::Search(keyword) => Some(PageLink::search_url(keyword).to_string()),
        }
    }

    pub fn to_tui_arg(&self) -> OsString {
        match self {
            Self::LocalVideo(path) => path.as_os_str().to_owned(),
            Self::Search(keyword) => OsString::from(keyword),
            Self::Link(_) => OsString::from(self.to_url_string().unwrap_or_default()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliError {
    message: String,
}

impl CliError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Environment {
    pub has_gui: bool,
    pub is_tty: bool,
    pub is_ssh: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AvailableFrontends {
    pub gui: bool,
    pub tui: bool,
    pub web: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeSource {
    Subcommand,
    Env,
    DefaultConfig,
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedMode {
    pub mode: LaunchMode,
    pub source: ModeSource,
}

pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command, CliError> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Command::Launch {
            selection: LaunchSelection::Default,
            target: Vec::new(),
        });
    };

    if first == OPEN_FILE_FLAG {
        let Some(path) = args.next().filter(|value| !value.is_empty()) else {
            return Err(CliError::new("请指定一个本地视频文件"));
        };
        if args.next().is_some() {
            return Err(CliError::new("请指定一个本地视频文件"));
        }
        return Ok(Command::OpenFile(path));
    }

    if let Some(word) = first.to_str() {
        match word {
            "-h" | "--help" => return Ok(Command::Help(HelpTopic::Root)),
            "-V" | "--version" => return Ok(Command::Version),
            "--" => {
                return Ok(Command::Launch {
                    selection: LaunchSelection::Default,
                    target: args.collect(),
                });
            }
            "gui" => return parse_gui(args),
            "tui" => return parse_tui(args),
            "web" => return parse_web(args),
            "default" => return parse_default(args),
            _ if word.starts_with('-') => {
                return Err(CliError::new(format!("未知选项：{word}，使用 gili --help 查看帮助")));
            }
            _ => {}
        }
    }

    let mut target = vec![first];
    target.extend(args);
    Ok(Command::Launch { selection: LaunchSelection::Default, target })
}

fn parse_gui(args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let mut options = true;
    let mut target = Vec::new();
    for arg in args {
        if options && let Some(word) = arg.to_str() {
            match word {
                "--" => {
                    options = false;
                    continue;
                }
                "-h" | "--help" => return Ok(Command::Help(HelpTopic::Gui)),
                _ if word.starts_with('-') => {
                    return Err(CliError::new(format!(
                        "未知选项：{word}，使用 gili gui --help 查看帮助"
                    )));
                }
                _ => {}
            }
        }
        target.push(arg);
    }
    Ok(Command::Launch { selection: LaunchSelection::Gui, target })
}

fn parse_tui(args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let mut options = true;
    let mut tui = TuiOptions::default();
    let mut target = Vec::new();
    for arg in args {
        if options && let Some(word) = arg.to_str() {
            match word {
                "--" => {
                    options = false;
                    continue;
                }
                "-h" | "--help" => return Ok(Command::Help(HelpTopic::Tui)),
                "--kitty" => {
                    tui.graphics = Some(TuiGraphics::Kitty);
                    continue;
                }
                "--blocks" => {
                    tui.graphics = Some(TuiGraphics::Blocks);
                    continue;
                }
                "--fps" => {
                    tui.fps = true;
                    continue;
                }
                _ if word.starts_with('-') => {
                    return Err(CliError::new(format!(
                        "未知选项：{word}，使用 gili tui --help 查看帮助"
                    )));
                }
                _ => {}
            }
        }
        target.push(arg);
    }
    Ok(Command::Launch { selection: LaunchSelection::Tui(tui), target })
}

fn parse_web(mut args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let mut options = true;
    let mut web = WebOptions::default();
    let mut target = Vec::new();
    while let Some(arg) = args.next() {
        if options && let Some(word) = arg.to_str() {
            if word == "--" {
                options = false;
                continue;
            }
            if matches!(word, "-h" | "--help") {
                return Ok(Command::Help(HelpTopic::Web));
            }
            if word == "--no-open" {
                web.open = false;
                continue;
            }
            if word == "--host" {
                let value = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .ok_or_else(|| CliError::new("选项 --host 需要指定监听地址"))?;
                web.host = validate_host(&value)?;
                continue;
            }
            if let Some(value) = word.strip_prefix("--host=") {
                web.host = validate_host(value)?;
                continue;
            }
            if word == "--port" {
                let value = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .ok_or_else(|| CliError::new("选项 --port 需要指定端口号"))?;
                web.port = parse_port(&value)?;
                continue;
            }
            if let Some(value) = word.strip_prefix("--port=") {
                web.port = parse_port(value)?;
                continue;
            }
            if word.starts_with('-') {
                return Err(CliError::new(format!("未知选项：{word}，使用 gili web --help 查看帮助")));
            }
        }
        target.push(arg);
    }
    Ok(Command::Launch { selection: LaunchSelection::Web(web), target })
}

fn parse_default(mut args: impl Iterator<Item = OsString>) -> Result<Command, CliError> {
    let Some(first) = args.next() else {
        return Ok(Command::Default(DefaultAction::Show));
    };
    if args.next().is_some() {
        return Err(CliError::new("用法：gili default [gui | tui | web | --reset]"));
    }
    let Some(word) = first.to_str() else {
        return Err(CliError::new("用法：gili default [gui | tui | web | --reset]"));
    };
    match word {
        "-h" | "--help" => Ok(Command::Help(HelpTopic::Default)),
        "--reset" => Ok(Command::Default(DefaultAction::Reset)),
        _ if word.eq_ignore_ascii_case("auto") => Ok(Command::Default(DefaultAction::Reset)),
        _ => LaunchMode::parse(word)
            .map(|mode| Command::Default(DefaultAction::Set(mode)))
            .ok_or_else(|| {
                CliError::new(format!(
                    "无效默认模式：{word}，可选 gui、tui、web，或使用 --reset 恢复自动"
                ))
            }),
    }
}

fn validate_host(value: &str) -> Result<String, CliError> {
    let host = value.trim();
    if host.is_empty()
        || host
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(CliError::new(format!("无效监听地址：{value}")));
    }
    Ok(host.to_owned())
}

fn parse_port(value: &str) -> Result<u16, CliError> {
    match value.trim().parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(CliError::new(format!("无效端口号：{value}，应为 1-65535"))),
    }
}

pub fn resolve_mode(
    selection: &LaunchSelection,
    env_mode: Option<&str>,
    saved_default: DefaultLaunchMode,
    environment: Environment,
    frontends: AvailableFrontends,
) -> Result<ResolvedMode, CliError> {
    let (desired, source) = match selection {
        LaunchSelection::Gui => (DefaultLaunchMode::Fixed(LaunchMode::Gui), ModeSource::Subcommand),
        LaunchSelection::Tui(_) => (DefaultLaunchMode::Fixed(LaunchMode::Tui), ModeSource::Subcommand),
        LaunchSelection::Web(_) => (DefaultLaunchMode::Fixed(LaunchMode::Web), ModeSource::Subcommand),
        LaunchSelection::Default => {
            if let Some(raw) = env_mode.map(str::trim).filter(|value| !value.is_empty()) {
                let parsed = DefaultLaunchMode::parse(raw).ok_or_else(|| {
                    CliError::new(format!(
                        "环境变量 {ENV_MODE} 无效：{raw}，仅支持 auto、gui、tui 或 web"
                    ))
                })?;
                (parsed, ModeSource::Env)
            } else {
                match saved_default {
                    DefaultLaunchMode::Fixed(mode) => {
                        (DefaultLaunchMode::Fixed(mode), ModeSource::DefaultConfig)
                    }
                    DefaultLaunchMode::Auto => (DefaultLaunchMode::Auto, ModeSource::Auto),
                }
            }
        }
    };

    match desired {
        DefaultLaunchMode::Auto => resolve_auto(source, environment, frontends),
        DefaultLaunchMode::Fixed(LaunchMode::Gui) => {
            if !frontends.gui {
                return Err(CliError::new("未安装桌面端，可改用 gili tui 或 gili web"));
            }
            if !environment.has_gui {
                return Err(CliError::new("当前没有可用的图形会话，请改用 gili tui 或 gili web"));
            }
            Ok(ResolvedMode { mode: LaunchMode::Gui, source })
        }
        DefaultLaunchMode::Fixed(LaunchMode::Tui) => {
            if !frontends.tui {
                return Err(CliError::new(
                    "未安装终端版（找不到 giligili-tui），可改用 gili gui 或 gili web",
                ));
            }
            if !environment.is_tty {
                return Err(CliError::new("请在交互式终端中启动终端版，或改用 gili gui / gili web"));
            }
            Ok(ResolvedMode { mode: LaunchMode::Tui, source })
        }
        DefaultLaunchMode::Fixed(LaunchMode::Web) => {
            if !frontends.web {
                return Err(CliError::new(
                    "未安装网页版服务端（找不到 giligili-web），可改用 gili gui 或 gili tui",
                ));
            }
            Ok(ResolvedMode { mode: LaunchMode::Web, source })
        }
    }
}

fn resolve_auto(
    source: ModeSource,
    environment: Environment,
    frontends: AvailableFrontends,
) -> Result<ResolvedMode, CliError> {
    if environment.is_ssh {
        if environment.is_tty && frontends.tui {
            return Ok(ResolvedMode { mode: LaunchMode::Tui, source });
        }
        if environment.has_gui && frontends.gui {
            return Ok(ResolvedMode { mode: LaunchMode::Gui, source });
        }
    } else {
        if environment.has_gui && frontends.gui {
            return Ok(ResolvedMode { mode: LaunchMode::Gui, source });
        }
        if environment.is_tty && frontends.tui {
            return Ok(ResolvedMode { mode: LaunchMode::Tui, source });
        }
    }

    if frontends.web {
        Err(CliError::new("当前环境无法启动桌面端或终端版，请使用 gili web 启动网页版"))
    } else if environment.is_ssh && environment.is_tty && !frontends.tui {
        Err(CliError::new(
            "当前为 SSH 会话且未安装终端版（找不到 giligili-tui），请安装终端版或使用 gili web",
        ))
    } else {
        Err(CliError::new(
            "当前环境无法启动桌面端或终端版，请检查图形环境、交互终端或使用 gili web",
        ))
    }
}

pub fn parse_file_url(uri: &str) -> Result<PathBuf, CliError> {
    let invalid = || CliError::new("无法识别本地文件 URL");
    let authority = uri
        .split_once("://")
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(authority, _)| authority)
        .ok_or_else(invalid)?;
    if (!authority.is_empty() && !authority.eq_ignore_ascii_case("localhost"))
        || uri.len() > MAX_URI_BYTES
        || uri
            .bytes()
            .any(|byte| byte.is_ascii_control() || matches!(byte, b' ' | b'\\'))
        || uri.as_bytes().iter().enumerate().any(|(i, byte)| {
            *byte == b'%'
                && !uri.as_bytes().get(i + 1..i + 3).is_some_and(|escape| {
                    escape.iter().all(u8::is_ascii_hexdigit) && !escape.eq_ignore_ascii_case(b"2f")
                })
        })
    {
        return Err(invalid());
    }
    let url = Url::parse(uri).map_err(|_| invalid())?;
    if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = url.to_file_path().map_err(|()| invalid())?;
        validate_local_path_syntax(&path)?;
        Ok(path)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = url;
        Err(invalid())
    }
}

pub fn validate_local_path_syntax(path: &Path) -> Result<(), CliError> {
    if !path.is_absolute()
        || !path
            .to_str()
            .is_some_and(|s| s.len() <= MAX_PATH_BYTES && !s.contains('\0'))
    {
        return Err(CliError::new("播放器无法识别此本地路径"));
    }
    Ok(())
}

pub fn parse_bilibili_link(uri: &str) -> Option<LinkTarget> {
    let uri = uri.trim();
    if uri.is_empty() || uri.len() > MAX_URI_BYTES {
        return None;
    }
    if uri
        .split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("bilibili"))
    {
        let normalized = if let Some((route, query)) = uri.split_once('?')
            && query.contains(' ')
        {
            format!("{route}?{}", query.replace(' ', "%20"))
        } else {
            uri.to_owned()
        };
        return LinkTarget::parse_app_url(&normalized);
    }
    parse_prefixed_id(uri).or_else(|| LinkTarget::parse(uri))
}

fn parse_prefixed_id(input: &str) -> Option<LinkTarget> {
    if let Some(video) = VideoLink::parse(input) {
        return Some(LinkTarget::Video(video));
    }
    let (prefix, digits) = input.split_at_checked(2)?;
    let id = number(digits)?;
    if prefix.eq_ignore_ascii_case("ep") {
        return LinkTarget::from_web(&SeasonLink::Episode(id).address());
    }
    if prefix.eq_ignore_ascii_case("ss") {
        return LinkTarget::from_web(&SeasonLink::Season(id).address());
    }
    if prefix.eq_ignore_ascii_case("md") {
        return LinkTarget::from_web(&SeasonLink::Media(id).address());
    }
    if prefix.eq_ignore_ascii_case("cv") {
        return Some(LinkTarget::Page(ArticleSource::Read(id).url()));
    }
    None
}

pub fn resolve_target(
    args: &[OsString],
    cwd: &Path,
    home: Option<&Path>,
    file_exists: impl Fn(&Path) -> bool,
) -> Result<Option<LaunchTarget>, CliError> {
    if args.is_empty() {
        return Ok(None);
    }
    if args.len() == 1 {
        let raw = &args[0];
        if let Some(text) = raw.to_str() {
            let trimmed = text.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(ROOT_URI) {
                return Ok(None);
            }
            if trimmed
                .split_once(':')
                .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("file"))
            {
                let path = parse_file_url(trimmed)?;
                if !file_exists(&path) {
                    return Err(CliError::new(format!("找不到本地文件：{}", path.display())));
                }
                return Ok(Some(LaunchTarget::LocalVideo(path)));
            }
            let local_candidate = expand_path(Path::new(raw), cwd, home);
            if file_exists(&local_candidate) {
                validate_local_path_syntax(&local_candidate)?;
                return Ok(Some(LaunchTarget::LocalVideo(local_candidate)));
            }
            if looks_like_path(text) {
                return Err(CliError::new(format!("找不到本地文件：{text}")));
            }
            if trimmed
                .split_once("://")
                .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("bilibili"))
            {
                return parse_bilibili_link(trimmed)
                    .map(|link| Some(LaunchTarget::Link(link)))
                    .ok_or_else(|| CliError::new("无法识别哔哩哔哩深度链接"));
            }
            if trimmed.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
            }) {
                return LinkTarget::from_web(trimmed)
                    .map(|link| Some(LaunchTarget::Link(link)))
                    .ok_or_else(|| {
                        CliError::new(
                            "不支持的链接，请输入哔哩哔哩链接、BV/av/ep/ss 编号、本地视频或搜索关键词",
                        )
                    });
            }
            if let Some(link) = parse_bilibili_link(trimmed) {
                return Ok(Some(LaunchTarget::Link(link)));
            }
            return Ok(Some(LaunchTarget::Search(trimmed.to_owned())));
        }

        let local_candidate = expand_path(Path::new(raw), cwd, home);
        if file_exists(&local_candidate) {
            validate_local_path_syntax(&local_candidate)?;
            return Ok(Some(LaunchTarget::LocalVideo(local_candidate)));
        }
        return Err(CliError::new(format!("找不到本地文件：{}", raw.to_string_lossy())));
    }

    let mut words = Vec::with_capacity(args.len());
    for arg in args {
        let Some(text) = arg.to_str() else {
            return Err(CliError::new("搜索关键词包含无效字符"));
        };
        words.push(text);
    }
    let query = words.join(" ");
    let query = query.trim();
    if query.is_empty() {
        Ok(None)
    } else {
        Ok(Some(LaunchTarget::Search(query.to_owned())))
    }
}

fn expand_path(path: &Path, cwd: &Path, home: Option<&Path>) -> PathBuf {
    let raw = if let (Some(home), Some(text)) = (home, path.to_str()) {
        if text == "~" {
            home.to_path_buf()
        } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
            home.join(rest)
        } else if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        }
    } else if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    normalize_path(&raw)
}

fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(component.as_os_str());
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}

fn looks_like_path(text: &str) -> bool {
    if matches!(text, "." | ".." | "~") {
        return true;
    }
    if text.starts_with("./")
        || text.starts_with("../")
        || text.starts_with(".\\")
        || text.starts_with("..\\")
        || text.starts_with("~/")
        || text.starts_with("~\\")
        || text.starts_with("\\\\")
    {
        return true;
    }
    if text.starts_with('/') && !text.starts_with("//") {
        return true;
    }
    let bytes = text.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

pub fn help_text(topic: HelpTopic) -> &'static str {
    match topic {
        HelpTopic::Root => {
            "\
GiliGili · 哔哩哔哩客户端

用法:
  gili [目标...]                  按默认启动模式打开（初始 auto）
  gili gui [目标...]              启动桌面端
  gili tui [选项] [目标...]       启动终端版
  gili web [选项] [目标...]       启动个人/家庭网页服务端
  gili default [gui|tui|web]      查看或设置默认启动模式

目标:
  自动识别本地视频文件、BV/av/ep/ss/cv 编号、B 站链接或搜索关键词。
  使用 -- 可将与命令同名的词按目标处理，例如 gili -- web。

选项:
  -h, --help                      显示帮助信息
  -V, --version                   显示版本号"
        }
        HelpTopic::Gui => {
            "\
启动 GiliGili 桌面端

用法:
  gili gui [目标...]

目标:
  本地视频文件、BV/av/ep/ss/cv 编号、B 站链接或搜索关键词。

选项:
  -h, --help                      显示帮助信息"
        }
        HelpTopic::Tui => {
            "\
启动 GiliGili 终端版

用法:
  gili tui [选项] [目标...]

选项:
  --kitty                         强制启用 Kitty 图形协议
  --blocks                        使用真彩色半块字符模式
  --fps                           显示画面分辨率与帧率
  -h, --help                      显示帮助信息"
        }
        HelpTopic::Web => {
            "\
启动 GiliGili 个人/家庭网页服务端

用法:
  gili web [选项] [目标...]

选项:
  --host <地址>                   监听地址，默认 127.0.0.1（局域网共享用 0.0.0.0）
  --port <端口>                   监听端口，默认 8787
  --no-open                       仅启动服务，不自动打开浏览器
  -h, --help                      显示帮助信息

说明:
  局域网访问口令通过应用设置或环境变量 GILIGILI_WEB_TOKEN 配置。"
        }
        HelpTopic::Default => {
            "\
查看或设置终端默认启动模式

用法:
  gili default                    查看当前默认模式与实际生效端
  gili default <gui|tui|web>      锁定默认启动模式
  gili default --reset            清除锁定，恢复自动选择（auto）

选项:
  --reset                         恢复为自动选择（也兼容 gili default auto）
  -h, --help                      显示帮助信息

说明:
  仅影响终端命令 gili / giligili，不影响桌面图标、文件关联与 bilibili:// 链接。
  进阶用法：可通过环境变量 GILIGILI_MODE=auto|gui|tui|web 临时覆盖。"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_root_and_subcommands() {
        assert_eq!(
            parse_args(os(&[])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Default,
                target: Vec::new(),
            })
        );
        assert_eq!(parse_args(os(&["-h"])).ok(), Some(Command::Help(HelpTopic::Root)));
        assert_eq!(parse_args(os(&["--version"])).ok(), Some(Command::Version));
        assert_eq!(
            parse_args(os(&["gui", "BV1GJ411x7h7"])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Gui,
                target: os(&["BV1GJ411x7h7"]),
            })
        );
        assert_eq!(
            parse_args(os(&["tui", "--blocks", "--fps", "影视飓风"])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Tui(TuiOptions {
                    graphics: Some(TuiGraphics::Blocks),
                    fps: true,
                }),
                target: os(&["影视飓风"]),
            })
        );
        assert_eq!(
            parse_args(os(&["web", "--host", "0.0.0.0", "--port=9000", "--no-open"])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Web(WebOptions {
                    host: "0.0.0.0".to_owned(),
                    port: 9000,
                    open: false,
                }),
                target: Vec::new(),
            })
        );
        assert_eq!(parse_args(os(&["default"])).ok(), Some(Command::Default(DefaultAction::Show)));
        assert_eq!(
            parse_args(os(&["default", "tui"])).ok(),
            Some(Command::Default(DefaultAction::Set(LaunchMode::Tui)))
        );
        assert_eq!(
            parse_args(os(&["default", "--reset"])).ok(),
            Some(Command::Default(DefaultAction::Reset))
        );
        assert_eq!(
            parse_args(os(&["default", "auto"])).ok(),
            Some(Command::Default(DefaultAction::Reset))
        );
    }

    #[test]
    fn double_dash_escapes_subcommand_names_and_flags() {
        assert_eq!(
            parse_args(os(&["--", "web"])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Default,
                target: os(&["web"]),
            })
        );
        assert_eq!(
            parse_args(os(&["tui", "--", "--fps"])).ok(),
            Some(Command::Launch {
                selection: LaunchSelection::Tui(TuiOptions::default()),
                target: os(&["--fps"]),
            })
        );
        assert!(parse_args(os(&["--unknown"])).is_err());
        assert!(parse_args(os(&["web", "--port", "0"])).is_err());
        assert!(parse_args(os(&["web", "--port", "70000"])).is_err());
        assert!(parse_args(os(&["default", "gui", "extra"])).is_err());
    }

    #[test]
    fn open_file_flag_stays_dedicated_and_validated() {
        assert_eq!(
            parse_args(os(&["--open-file", "clip %20.mp4"])).ok(),
            Some(Command::OpenFile(OsString::from("clip %20.mp4")))
        );
        assert!(parse_args(os(&["--open-file"])).is_err());
        assert!(parse_args(os(&["--open-file", "a", "b"])).is_err());
    }

    #[test]
    fn resolves_modes_with_strict_explicit_and_adaptive_auto() {
        let all = AvailableFrontends { gui: true, tui: true, web: true };
        let desktop_only = AvailableFrontends { gui: true, tui: false, web: false };
        let local_desktop = Environment { has_gui: true, is_tty: true, is_ssh: false };
        let ssh_tty = Environment { has_gui: false, is_tty: true, is_ssh: true };
        let ssh_x11 = Environment { has_gui: true, is_tty: true, is_ssh: true };
        let headless_pipe = Environment { has_gui: false, is_tty: false, is_ssh: true };

        assert_eq!(
            resolve_mode(&LaunchSelection::Default, None, DefaultLaunchMode::Auto, local_desktop, all)
                .ok(),
            Some(ResolvedMode { mode: LaunchMode::Gui, source: ModeSource::Auto })
        );
        assert_eq!(
            resolve_mode(&LaunchSelection::Default, None, DefaultLaunchMode::Auto, ssh_tty, all).ok(),
            Some(ResolvedMode { mode: LaunchMode::Tui, source: ModeSource::Auto })
        );
        assert_eq!(
            resolve_mode(&LaunchSelection::Default, None, DefaultLaunchMode::Auto, ssh_x11, all).ok(),
            Some(ResolvedMode { mode: LaunchMode::Tui, source: ModeSource::Auto })
        );
        assert_eq!(
            resolve_mode(
                &LaunchSelection::Default,
                None,
                DefaultLaunchMode::Auto,
                ssh_x11,
                desktop_only
            )
            .ok(),
            Some(ResolvedMode { mode: LaunchMode::Gui, source: ModeSource::Auto })
        );
        assert!(
            resolve_mode(&LaunchSelection::Default, None, DefaultLaunchMode::Auto, headless_pipe, all)
                .is_err()
        );
        assert!(
            resolve_mode(
                &LaunchSelection::Default,
                None,
                DefaultLaunchMode::Fixed(LaunchMode::Gui),
                ssh_tty,
                all
            )
            .is_err()
        );
        assert_eq!(
            resolve_mode(
                &LaunchSelection::Default,
                Some("web"),
                DefaultLaunchMode::Fixed(LaunchMode::Gui),
                headless_pipe,
                all
            )
            .ok(),
            Some(ResolvedMode { mode: LaunchMode::Web, source: ModeSource::Env })
        );
        assert_eq!(
            resolve_mode(
                &LaunchSelection::Gui,
                Some("tui"),
                DefaultLaunchMode::Fixed(LaunchMode::Web),
                local_desktop,
                all
            )
            .ok(),
            Some(ResolvedMode {
                mode: LaunchMode::Gui,
                source: ModeSource::Subcommand
            })
        );
        assert!(
            resolve_mode(
                &LaunchSelection::Default,
                Some("invalid"),
                DefaultLaunchMode::Auto,
                local_desktop,
                all
            )
            .is_err()
        );
    }

    #[test]
    fn resolves_local_files_links_ids_and_search_targets() {
        let cwd = Path::new("/work");
        let home = Path::new("/home/user");
        let existing =
            |path: &Path| path == Path::new("/work/demo.mp4") || path == Path::new("/tmp/a.mkv");

        assert_eq!(resolve_target(&os(&[]), cwd, Some(home), existing).ok(), Some(None));
        assert_eq!(
            resolve_target(&os(&["bilibili://root"]), cwd, Some(home), existing).ok(),
            Some(None)
        );
        assert_eq!(
            resolve_target(&os(&["./demo.mp4"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::LocalVideo(PathBuf::from("/work/demo.mp4"))))
        );
        assert!(resolve_target(&os(&["./missing.mp4"]), cwd, Some(home), existing).is_err());
        assert!(resolve_target(&os(&["~/missing.mp4"]), cwd, Some(home), existing).is_err());
        assert!(matches!(
            resolve_target(&os(&["BV1GJ411x7h7"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::Link(LinkTarget::Video(_))))
        ));
        assert!(matches!(
            resolve_target(&os(&["ep12345"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::Link(LinkTarget::Page(url)))) if url.path() == "/bangumi/play/ep12345"
        ));
        assert!(matches!(
            resolve_target(&os(&["ss9876"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::Link(LinkTarget::Page(url)))) if url.path() == "/bangumi/play/ss9876"
        ));
        assert!(matches!(
            resolve_target(&os(&["https://b23.tv/abc123"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::Link(LinkTarget::Short(_))))
        ));
        assert!(resolve_target(&os(&["https://example.com/foo"]), cwd, Some(home), existing).is_err());
        assert!(resolve_target(&os(&["bilibili://invalid/foo"]), cwd, Some(home), existing).is_err());
        assert_eq!(
            resolve_target(&os(&["影视飓风", "4K"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::Search("影视飓风 4K".to_owned())))
        );
        assert_eq!(
            resolve_target(&os(&["file:///tmp/a.mkv"]), cwd, Some(home), existing).ok(),
            Some(Some(LaunchTarget::LocalVideo(PathBuf::from("/tmp/a.mkv"))))
        );
    }

    #[test]
    fn round_trips_cli_config_json() {
        for mode in DefaultLaunchMode::ALL {
            let config = CliConfig { default_mode: mode };
            let encoded = serde_json::to_string(&config).ok();
            let decoded = encoded
                .as_deref()
                .and_then(|raw| serde_json::from_str::<CliConfig>(raw).ok());
            assert_eq!(decoded, Some(config));
        }
    }
}
