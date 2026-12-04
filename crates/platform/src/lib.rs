pub mod desktop;
pub mod media_session;
#[cfg(target_os = "linux")]
pub mod notification;
pub mod updates;
pub mod web_login;
pub mod webview;

pub const APP_NAME: &str = "GiliGili";

const APP_ID: &str = "giligili";
