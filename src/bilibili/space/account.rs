use std::{
    fs::File,
    io::{Cursor, Read},
    num::NonZeroU64,
    path::Path,
};

use chrono::{Local, NaiveDate};
use image::{ImageFormat, ImageReader, Limits};
use serde::Deserialize;
use serde_json::Value;
use reqwest::{blocking::multipart::{Form, Part}, header};

use crate::bilibili::network::ResponseRead;
use super::{SpaceClient, checked, endpoint_url};
use crate::bilibili::{Envelope, RequestError, api_error, http_error, signing::sign_app_query};

const ACCOUNT_SETTINGS: &str = "https://account.bilibili.com/account/setting";
const LOGIN_DEVICES: &str = "https://passport.bilibili.com/x/safecenter/user_login_devices";
pub const SUBMISSION_URL: &str = "https://member.bilibili.com/platform/upload/video/frame";

pub struct OwnSpace(SpaceClient);

impl OwnSpace {
    pub fn new(client: SpaceClient, uid: NonZeroU64) -> Result<Self, RequestError> {
        if client.uid() != Some(uid) {
            return Err(RequestError::Unavailable(
                "请使用当前主账号打开自己的空间。".into(),
            ));
        }
        Ok(Self(client))
    }

    pub fn profile(&self) -> Result<Profile, RequestError> {
        self.0
            .get_for("/x/member/web/account", ACCOUNT_SETTINGS, &[])
    }

    pub fn save_profile(&self, fields: &ProfileFields) -> Result<(), RequestError> {
        if fields.uname.trim().is_empty() || fields.uname.chars().count() > 16 {
            return Err(invalid("昵称须为 1 到 16 个字符。"));
        }
        let mut form = vec![
            ("uname", fields.uname.as_str()),
            ("usersign", fields.sign.as_deref().unwrap_or_default()),
            ("sex", fields.sex.label()),
            ("source", "profile_web"),
        ];
        if let Some(date) = fields.birthday.as_deref().filter(|date| !date.is_empty()) {
            let parsed = NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .ok()
                .filter(|parsed| parsed.format("%Y-%m-%d").to_string() == date);
            if parsed.is_none_or(|date| date > Local::now().date_naive()) {
                return Err(invalid("请输入有效的出生日期，格式为 YYYY-MM-DD。"));
            }
            form.push(("birthday", date));
        }

        let response: Envelope<ProfileUpdate> = self.post_account("/x/member/web/update", &form)?;
        if let Some(update) = checked(response)? {
            if update.code == 40014 && !update.name_list.is_empty() {
                return Err(invalid(&format!(
                    "该昵称暂不可用。可选昵称：{}",
                    update.name_list.join("、")
                )));
            }
            if update.code != 0 {
                return Err(api_error(update.code, update.message));
            }
        }
        Ok(())
    }

    pub fn upload_avatar(&self, path: &Path) -> Result<(), RequestError> {
        let csrf = self.0.csrf()?;
        let cookie = self
            .0
            .cookie
            .as_ref()
            .expect("authenticated space client has a cookie");
        let avatar = avatar_image(path)?;
        let part = Part::bytes(avatar)
            .file_name("avatar.png")
            .mime_str("image/png")
            .map_err(|error| http_error(error.into()))?;
        let form = Form::new()
            .text("dopost", "save")
            .text("DisplayRank", "10000")
            .part("face", part);
        let response: Envelope<Value> = self
            .0
            .api
            .transport
            .post(endpoint_url("/x/member/web/face/update"))
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, "https://account.bilibili.com")
            .header(header::REFERER, ACCOUNT_SETTINGS)
            .header(header::ACCEPT, "application/json")
            .query("csrf", csrf)
            .send_multipart(form)
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        checked(response).map(drop)
    }

    pub fn privacy(&self) -> Result<Vec<PrivacySetting>, RequestError> {
        #[derive(Deserialize)]
        struct Settings {
            privacy: serde_json::Map<String, Value>,
        }

        let uid = self.0.auth()?.account().mid.to_string();
        let settings: Settings = self.0.get("/x/space/setting/app", &[("mid", &uid)])?;
        Ok(PrivacyKey::ALL
            .into_iter()
            .filter_map(|key| {
                let flag = settings.privacy.get(key.field())?.as_u64()?;
                if flag > 1 {
                    return None;
                }
                Some(PrivacySetting {
                    key,
                    enabled: (flag == 1) != key.inverted(),
                })
            })
            .collect())
    }

    pub fn save_privacy(&self, settings: &[PrivacySetting]) -> Result<(), RequestError> {
        let csrf = self.0.csrf()?;
        let cookie = self
            .0
            .cookie
            .as_ref()
            .expect("authenticated space client has a cookie");
        let space = format!("{}/{}", super::SPACE, self.0.auth()?.account().mid);
        let fields = settings.iter().map(|setting| {
            let enabled = setting.enabled != setting.key.inverted();
            (setting.key.field(), if enabled { "1" } else { "0" })
        });
        let response: Envelope<Value> = self
            .0
            .api
            .transport
            .post(endpoint_url("/x/space/privacy/batch/modify"))
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, super::SPACE)
            .header(header::REFERER, space.as_str())
            .header(header::ACCEPT, "application/json")
            .query("csrf", csrf)
            .send_form(fields)
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        checked(response).map(drop)
    }

    pub fn devices(&self) -> Result<Vec<LoginDevice>, RequestError> {
        #[derive(Deserialize)]
        struct Devices {
            devices: Option<Vec<LoginDevice>>,
        }
        let session = self.0.auth()?;
        let access_key = session
            .access_key()
            .ok_or_else(|| invalid("查看登录设备需要哔哩哔哩 App 登录凭据，请使用扫码登录。"))?;
        let csrf = self.0.csrf()?;
        let buvid =
            match &self.0.buvid {
                Some(id) => id.clone(),
                None => self.0.api.random_buvid().map_err(|error| {
                    RequestError::Retryable(format!("无法获取设备标识。{error}"))
                })?,
            };
        let signed = sign_app_query([
            ("access_key", access_key),
            ("local_id", buvid.as_str()),
            ("buvid", buvid.as_str()),
            ("device_name", "android"),
            ("device_platform", "android"),
            ("csrf", csrf),
            ("mobi_app", "android_hd"),
            ("platform", "android"),
            (
                "statistics",
                r#"{"appId":5,"platform":3,"version":"2.0.1","abtest":""}"#,
            ),
        ])?;
        let query: Vec<_> = signed
            .iter()
            .map(|(&key, value)| (key, value.as_str()))
            .collect();
        let mut response: Envelope<Devices> =
            self.0
                .get_response(LOGIN_DEVICES, ACCOUNT_SETTINGS, &query, true)?;
        response.message = None;
        Ok(super::response_data(response)?.devices.unwrap_or_default())
    }

    pub fn login_history(&self) -> Result<Vec<LoginRecord>, RequestError> {
        self.log("/x/member/web/login/log")
    }

    pub fn coin_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        self.log("/x/member/web/coin/log")
    }

    pub fn experience_history(&self) -> Result<Vec<BalanceRecord>, RequestError> {
        self.log("/x/member/web/exp/log")
    }

    fn log<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, RequestError> {
        #[derive(Deserialize)]
        struct Records<T> {
            list: Option<Vec<T>>,
        }
        let records: Records<T> = self.0.get_for(
            path,
            ACCOUNT_SETTINGS,
            &[("jsonp", "jsonp"), ("web_location", "333.33")],
        )?;
        Ok(records.list.unwrap_or_default())
    }

    fn post_account<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<Envelope<T>, RequestError> {
        let csrf = self.0.csrf()?;
        let cookie = self
            .0
            .cookie
            .as_ref()
            .expect("authenticated space client has a cookie");
        self.0
            .api
            .transport
            .post(endpoint_url(path))
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, "https://account.bilibili.com")
            .header(header::REFERER, ACCOUNT_SETTINGS)
            .header(header::ACCEPT, "application/json")
            .send_form(form.iter().copied().chain([("csrf", csrf)]))
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)
    }
}

#[derive(Deserialize)]
pub struct Profile {
    #[serde(flatten)]
    pub fields: ProfileFields,
    pub face: Option<String>,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
pub struct ProfileFields {
    pub uname: String,
    pub sign: Option<String>,
    pub birthday: Option<String>,
    #[serde(default)]
    pub sex: Sex,
}

#[derive(Deserialize)]
struct ProfileUpdate {
    #[serde(default)]
    code: i32,
    message: Option<String>,
    #[serde(default)]
    name_list: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
pub enum Sex {
    #[serde(rename = "男")]
    Male,
    #[serde(rename = "女")]
    Female,
    #[serde(other)]
    #[default]
    Private,
}

impl Sex {
    pub const ALL: [Self; 3] = [Self::Private, Self::Male, Self::Female];

    pub fn label(self) -> &'static str {
        match self {
            Self::Male => "男",
            Self::Female => "女",
            Self::Private => "保密",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrivacyKey {
    Favorites,
    Bangumi,
    Comic,
    Coins,
    Likes,
    Games,
    DressUp,
    Following,
    Fans,
    Medal,
    MedalWall,
    School,
    LiveReplay,
    ChargeVideo,
    LessonVideo,
}

impl PrivacyKey {
    const ALL: [Self; 15] = [
        Self::Favorites,
        Self::Bangumi,
        Self::Comic,
        Self::Coins,
        Self::Likes,
        Self::Games,
        Self::DressUp,
        Self::Following,
        Self::Fans,
        Self::Medal,
        Self::MedalWall,
        Self::School,
        Self::LiveReplay,
        Self::ChargeVideo,
        Self::LessonVideo,
    ];

    fn spec(self) -> (&'static str, &'static str, bool) {
        match self {
            Self::Favorites => ("fav_video", "公开我的收藏", false),
            Self::Bangumi => ("bangumi", "公开我的追番追剧", false),
            Self::Comic => ("comic", "公开我的追漫", false),
            Self::Coins => ("coins_video", "公开最近投币的视频", false),
            Self::Likes => ("likes_video", "公开最近点赞的视频", false),
            Self::Games => ("played_game", "公开最近玩过的游戏", false),
            Self::DressUp => ("dress_up", "公开拥有的粉丝装扮", false),
            Self::Following => ("disable_following", "公开我的关注列表", true),
            Self::Fans => ("disable_show_fans", "公开我的粉丝列表", true),
            Self::Medal => ("close_space_medal", "公开佩戴的粉丝勋章", true),
            Self::MedalWall => ("only_show_wearing", "勋章墙公开所有粉丝勋章", true),
            Self::School => ("disable_show_school", "公开学校信息", true),
            Self::LiveReplay => ("live_playback", "投稿列表展示直播回放", false),
            Self::ChargeVideo => ("charge_video", "投稿列表展示包月充电专属视频", false),
            Self::LessonVideo => ("lesson_video", "投稿列表展示课堂视频", false),
        }
    }

    pub fn field(self) -> &'static str {
        self.spec().0
    }

    pub fn label(self) -> &'static str {
        self.spec().1
    }

    fn inverted(self) -> bool {
        self.spec().2
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PrivacySetting {
    pub key: PrivacyKey,
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct LoginDevice {
    pub device_name: Option<String>,
    pub is_current_device: Option<bool>,
    pub latest_login_at: Option<String>,
    pub source: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginRecord {
    pub ip: Option<String>,
    pub time_at: Option<String>,
    pub geo: Option<String>,
}

#[derive(Deserialize)]
pub struct BalanceRecord {
    pub time: String,
    pub delta: serde_json::Number,
    pub reason: String,
}

fn invalid(message: &str) -> RequestError {
    RequestError::Unavailable(message.into())
}

fn avatar_image(path: &Path) -> Result<Vec<u8>, RequestError> {
    const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
    const AVATAR_SIZE: u32 = 512;
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| invalid("无法读取所选图片。"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("头像图片须小于 16 MB。"));
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid("无法识别所选图片。"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let avatar = reader
        .decode()
        .map_err(|_| invalid("请选择可读取的 PNG、JPEG 或 WebP 图片。"))?;
    let size = avatar.width().min(avatar.height());
    let x = (avatar.width() - size) / 2;
    let y = (avatar.height() - size) / 2;
    let output_size = size.min(AVATAR_SIZE);
    let mut output = Cursor::new(Vec::new());
    avatar
        .crop_imm(x, y, size, size)
        .thumbnail_exact(output_size, output_size)
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| invalid("无法处理所选头像。"))?;
    Ok(output.into_inner())
}
