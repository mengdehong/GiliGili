use std::{num::NonZeroU64, sync::OnceLock};

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{Datelike, Timelike};
use reqwest::{blocking::Response, header};
use rsa::{PublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
use serde::Deserialize;
use url::{Url, form_urlencoded};
use uuid::Uuid;

use app_core::accounts::auth::native::{
    Attempt, CaptchaChallenge, CaptchaProof, NativeLogin, PasswordCredentials, PhoneChallenge,
    PhoneVerification, SmsCode, SmsRequest, Step, Ticket,
};
use super::{
    Api, AppCookies, AppToken, AuthError, Session, auth_envelope, checked_response, decode_data,
    https_url, platform_error, read_data, sign_app_query,
};

const PASSPORT: &str = "https://passport.bilibili.com";
const ANDROID_HD: &str = "android_hd";
const BUILD: &str = "2001100";
const USER_AGENT: &str = "Mozilla/5.0 BiliDroid/2.0.1 (bbcallen@gmail.com) os/android model/android_hd mobi_app/android_hd build/2001100 channel/master innerVer/2001100 osVer/15 network/2";
const PHONE_CHECK: &str = "loginTelCheck";

impl NativeLogin for Api {
    fn start(&self, attempt: Attempt, proof: Option<CaptchaProof>) -> Result<Step, AuthError> {
        match attempt {
            Attempt::Password(credentials) => self.password_login(credentials, proof.as_ref()),
            Attempt::Sms(request) => self.send_sms(request, proof.as_ref()),
            Attempt::Confirm(phone) => match proof {
                None => Ok(Step::Captcha(self.register_phone_captcha()?, Attempt::Confirm(phone))),
                Some(proof) => self
                    .send_password_login_code(phone, &proof)
                    .map(|ticket| Step::Sent(Ticket::Confirm(ticket))),
            },
        }
    }

    fn verify(&self, ticket: &Ticket, code: &SmsCode) -> Result<Session, AuthError> {
        match ticket {
            Ticket::Confirm(ticket) => self.verify_password_login_code(ticket, code),
            Ticket::Sms { request, key } => {
                let mut response = self.passport_post(
                    "/x/passport-login/login/sms",
                    sms_fields(request).chain([("captcha_key", key.as_str()), ("code", code.as_str())]),
                    None,
                )?;
                let login: LoginResponse = read_data(&mut response)?;
                self.verify_app_login(login.token_info, login.cookie_info)
            }
        }
    }
}

fn sms_fields(request: &SmsRequest) -> impl Iterator<Item = (&'static str, &str)> {
    [
        ("cid", request.country()),
        ("tel", request.number()),
        ("login_session_id", request.id()),
        ("channel", "bili"),
        ("build", BUILD),
        ("buvid", &app_device().buvid),
        ("mobi_app", ANDROID_HD),
        ("platform", "android"),
        ("statistics", STATISTICS),
    ]
    .into_iter()
}

const STATISTICS: &str = r#"{"appId":5,"platform":3,"version":"2.0.1","abtest":""}"#;

impl Api {
    fn send_sms(&self, request: SmsRequest, captcha: Option<&CaptchaProof>) -> Result<Step, AuthError> {
        let mut response = self.passport_post(
            "/x/passport-login/sms/send",
            sms_fields(&request).chain(captcha.into_iter().flat_map(captcha_fields)),
            None,
        )?;
        let envelope = auth_envelope(&mut response)?;
        match envelope.code {
            0 | -105 => {
                let data: SmsReply = decode_data(envelope.data.as_deref())?;
                data.into_step(request, envelope.code)
            }
            code => Err(platform_error(code)),
        }
    }

    fn password_login(
        &self,
        credentials: PasswordCredentials,
        captcha: Option<&CaptchaProof>,
    ) -> Result<Step, AuthError> {
        let key: WebKey = self.passport_get("/x/passport-login/web/key", &[])?;
        if !valid_token(&key.hash) {
            return Err(AuthError::InvalidResponse);
        }
        let public_key =
            PublicKey::from_public_key_pem(&key.key).map_err(|_| AuthError::InvalidResponse)?;
        if !(128..=512).contains(&public_key.size()) {
            return Err(AuthError::InvalidResponse);
        }
        if credentials.password().len() + key.hash.len() > public_key.size() - 11 {
            return Err(AuthError::PasswordTooLong);
        }
        let encrypted_password =
            encrypt(&public_key, &format!("{}{}", key.hash, credentials.password()))?;
        let random = Uuid::new_v4().simple().to_string();
        let device_token = encrypt(&public_key, &random[..16])?;
        let device_token: String = form_urlencoded::byte_serialize(device_token.as_bytes()).collect();
        let device = app_device();
        let fields = [
            ("bili_local_id", device.id.as_str()),
            ("build", BUILD),
            ("buvid", &device.buvid),
            ("c_locale", "zh_CN"),
            ("channel", "master"),
            ("device", "phone"),
            ("device_id", &device.id),
            ("disable_rcmd", "0"),
            ("dt", &device_token),
            ("from_pv", "main.homepage.avatar-nologin.all.click"),
            ("from_url", "bilibili%3A%2F%2Fpegasus%2Fpromo"),
            ("local_id", &device.buvid),
            ("mobi_app", ANDROID_HD),
            ("password", &encrypted_password),
            ("permission", "ALL"),
            ("platform", "android"),
            ("s_locale", "zh_CN"),
            ("statistics", STATISTICS),
            ("username", credentials.account()),
        ];
        let mut response = self.passport_post(
            "/x/passport-login/oauth2/login",
            fields.into_iter().chain(captcha.into_iter().flat_map(captcha_fields)),
            None,
        )?;
        let envelope = auth_envelope(&mut response)?;
        let data = envelope.data.as_deref();
        match envelope.code {
            0 => match decode_data::<LoginStatus>(data)?.status {
                0 => {
                    let login: LoginResponse = decode_data(data)?;
                    self.verify_app_login(login.token_info, login.cookie_info)
                        .map(Step::SignedIn)
                }
                2 => self
                    .phone_challenge(passport_url(decode_data::<ChallengeUrl>(data)?.url.as_str())?)
                    .map(Step::Phone),
                _ => Err(AuthError::InvalidResponse),
            },
            -105 => {
                let challenge: ChallengeUrl = decode_data(data)?;
                Ok(Step::Captcha(challenge.parse()?, Attempt::Password(credentials)))
            }
            -629 => Err(AuthError::IncorrectCredentials),
            code => Err(platform_error(code)),
        }
    }

    fn phone_challenge(&self, url: Url) -> Result<PhoneChallenge, AuthError> {
        if url.path() != "/h5-app/passport/risk/verify" {
            return Err(AuthError::InvalidResponse);
        }
        let [temporary_token, request_id, source] =
            required_query(&url, ["tmp_token", "request_id", "source"])?;
        let status: PhoneInfo =
            self.passport_get("/x/safecenter/user/info", &[("tmp_code", &temporary_token)])?;
        let account = status.account_info;
        if !account.tel_verify {
            return Err(AuthError::PhoneUnavailable);
        }
        let masked_number = account
            .hide_tel
            .filter(|number| {
                (1..=64).contains(&number.len())
                    && number.contains('*')
                    && !number.chars().any(char::is_control)
            })
            .ok_or(AuthError::InvalidResponse)?;
        Ok(PhoneChallenge {
            url,
            temporary_token,
            request_id,
            source,
            masked_number,
            uid: account.mid.ok_or(AuthError::InvalidResponse)?,
        })
    }

    fn register_phone_captcha(&self) -> Result<CaptchaChallenge, AuthError> {
        let response = self
            .transport
            .post(format!("{PASSPORT}/x/safecenter/captcha/pre"))
            .header(header::ACCEPT, "application/json")
            .send_form([] as [(&str, &str); 0]);
        let data: CaptchaRegistration = read_data(&mut checked_response(response)?)?;
        CaptchaChallenge::parse(data.gee_gt, data.gee_challenge, data.recaptcha_token)
    }

    fn send_password_login_code(
        &self,
        phone: PhoneChallenge,
        captcha: &CaptchaProof,
    ) -> Result<PhoneVerification, AuthError> {
        let fields = [
            ("disable_rcmd", "0"),
            ("sms_type", PHONE_CHECK),
            ("tmp_code", phone.temporary_token.as_str()),
        ];
        let data: SentCode = read_data(&mut self.passport_post(
            "/x/safecenter/common/sms/send",
            fields.into_iter().chain(captcha_fields(captcha)),
            Some(&phone.url),
        )?)?;
        if !valid_token(&data.captcha_key) {
            return Err(AuthError::InvalidResponse);
        }
        Ok(PhoneVerification { phone, captcha_key: data.captcha_key })
    }

    fn verify_password_login_code(
        &self,
        verification: &PhoneVerification,
        code: &SmsCode,
    ) -> Result<Session, AuthError> {
        let phone = &verification.phone;
        let data: AuthorizationCode = read_data(&mut self.passport_post(
            "/x/safecenter/login/tel/verify",
            [
                ("type", PHONE_CHECK),
                ("code", code.as_str()),
                ("tmp_code", &phone.temporary_token),
                ("request_id", &phone.request_id),
                ("source", &phone.source),
                ("captcha_key", &verification.captcha_key),
            ],
            Some(&phone.url),
        )?)?;
        if !valid_token(&data.code) {
            return Err(AuthError::InvalidResponse);
        }
        let device = app_device();
        let data: LoginResponse = read_data(&mut self.passport_post(
            "/x/passport-login/oauth2/access_token",
            [
                ("build", BUILD),
                ("buvid", &device.buvid),
                ("code", &data.code),
                ("disable_rcmd", "0"),
                ("grant_type", "authorization_code"),
                ("local_id", &device.buvid),
                ("mobi_app", ANDROID_HD),
                ("platform", "android"),
            ],
            None,
        )?)?;
        if data.token_info.mid != phone.uid {
            return Err(AuthError::AccountChanged);
        }
        self.verify_app_login(data.token_info, data.cookie_info)
    }

    fn passport_get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, AuthError> {
        let response = self
            .transport
            .get(format!("{PASSPORT}{path}"))
            .no_redirect()
            .independent()
            .no_retry()
            .query_pairs(query.iter().copied())
            .header(header::ACCEPT, "application/json")
            .call();
        read_data(&mut checked_response(response)?)
    }

    fn passport_post<'a>(
        &self,
        path: &str,
        fields: impl IntoIterator<Item = (&'static str, &'a str)>,
        referer: Option<&Url>,
    ) -> Result<Response, AuthError> {
        let params = sign_app_query(fields).map_err(|_| AuthError::InvalidResponse)?;
        let mut request = self
            .transport
            .post(format!("{PASSPORT}{path}"))
            .header(header::ACCEPT, "application/json");
        if let Some(referer) = referer {
            let mut referer = header::HeaderValue::from_str(referer.as_str())
                .map_err(|_| AuthError::InvalidResponse)?;
            referer.set_sensitive(true);
            request = request.header(header::REFERER, referer);
        } else {
            request = request
                .header(header::USER_AGENT, USER_AGENT)
                .header("app-key", ANDROID_HD)
                .header("env", "prod")
                .header("buvid", &app_device().buvid);
        }
        checked_response(request.send_form(params))
    }
}

fn encrypt(key: &PublicKey, value: &str) -> Result<String, AuthError> {
    key.pkcs1v15_encrypt(value.as_bytes())
        .map(|bytes| STANDARD.encode(bytes))
        .map_err(|_| AuthError::InvalidResponse)
}

fn captcha_fields(captcha: &CaptchaProof) -> [(&'static str, &str); 4] {
    [
        ("gee_challenge", captcha.challenge()),
        ("gee_seccode", captcha.seccode()),
        ("gee_validate", captcha.validate()),
        ("recaptcha_token", captcha.token()),
    ]
}

fn passport_url(value: &str) -> Result<Url, AuthError> {
    https_url(value)
        .filter(|url| {
            url.host_str() == Some("passport.bilibili.com")
                && url.port().is_none()
                && url.fragment().is_none()
        })
        .ok_or(AuthError::InvalidResponse)
}

fn required_query<const N: usize>(url: &Url, keys: [&str; N]) -> Result<[String; N], AuthError> {
    let mut fields = [const { None }; N];
    for (key, value) in url.query_pairs() {
        if let Some(index) = keys.iter().position(|name| *name == key) {
            if fields[index].is_some() || !valid_token(&value) {
                return Err(AuthError::InvalidResponse);
            }
            fields[index] = Some(value.into_owned());
        }
    }
    if fields.iter().any(Option::is_none) {
        return Err(AuthError::InvalidResponse);
    }
    Ok(fields.map(Option::unwrap_or_default))
}

fn valid_token(value: &str) -> bool {
    (1..=1024).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_graphic())
}

struct AppDevice {
    id: String,
    buvid: String,
}

fn app_device() -> &'static AppDevice {
    static DEVICE: OnceLock<AppDevice> = OnceLock::new();
    DEVICE.get_or_init(|| {
        let random = Uuid::new_v4().simple().to_string();
        let buvid = format!("XY{}{}{}{}", &random[2..3], &random[12..13], &random[22..23], random)
            .to_ascii_uppercase();
        let device = Uuid::new_v4();
        let now = chrono::Local::now();
        let bcd = |number: u32| (((number / 10) << 4) | (number % 10)) as u8;
        let date = [
            bcd(now.year().div_euclid(100) as u32),
            bcd(now.year().rem_euclid(100) as u32),
            bcd(now.month()),
            bcd(now.day()),
            bcd(now.hour()),
            bcd(now.minute()),
            bcd(now.second()),
        ];
        let tail = Uuid::new_v4();
        let check = device
            .as_bytes()
            .iter()
            .copied()
            .chain(date)
            .chain(tail.as_bytes()[..8].iter().copied())
            .fold(0, u8::wrapping_add);
        let id = format!(
            "{}{}{}{check:02x}",
            device.simple(),
            now.format("%Y%m%d%H%M%S"),
            &tail.simple().to_string()[..16],
        );
        AppDevice { id, buvid }
    })
}

#[derive(Deserialize)]
struct WebKey {
    hash: String,
    key: String,
}

#[derive(Deserialize)]
struct LoginStatus {
    status: i32,
}

#[derive(Deserialize)]
struct LoginResponse {
    token_info: AppToken,
    #[serde(deserialize_with = "login_cookies")]
    cookie_info: AppCookies,
}

fn login_cookies<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<AppCookies, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Wire {
        Info(AppCookies),
        List(Vec<super::AppCookie>),
    }
    Ok(match Wire::deserialize(deserializer)? {
        Wire::Info(info) => info,
        Wire::List(cookies) => AppCookies { cookies },
    })
}

#[derive(Deserialize)]
struct ChallengeUrl {
    #[serde(alias = "recaptcha_url")]
    url: String,
}

impl ChallengeUrl {
    fn parse(self) -> Result<CaptchaChallenge, AuthError> {
        let url = passport_url(&self.url)?;
        let [gt, challenge, token] =
            required_query(&url, ["gee_gt", "gee_challenge", "recaptcha_token"])?;
        CaptchaChallenge::parse(gt, challenge, token)
    }
}

#[derive(Deserialize)]
struct SmsReply {
    captcha_key: Option<String>,
    #[serde(alias = "url")]
    recaptcha_url: Option<String>,
}

impl SmsReply {
    fn into_step(self, request: SmsRequest, code: i32) -> Result<Step, AuthError> {
        if let Some(url) = self.recaptcha_url.filter(|url| !url.is_empty()) {
            return Ok(Step::Captcha(ChallengeUrl { url }.parse()?, Attempt::Sms(request)));
        }
        let key = self
            .captcha_key
            .filter(|key| code == 0 && valid_token(key))
            .ok_or(AuthError::InvalidResponse)?;
        Ok(Step::Sent(Ticket::Sms { request, key }))
    }
}

#[derive(Deserialize)]
struct PhoneInfo {
    account_info: PhoneAccount,
}

#[derive(Deserialize)]
struct PhoneAccount {
    hide_tel: Option<String>,
    tel_verify: bool,
    mid: Option<NonZeroU64>,
}

#[derive(Deserialize)]
struct CaptchaRegistration {
    gee_gt: String,
    gee_challenge: String,
    recaptcha_token: String,
}

#[derive(Deserialize)]
struct SentCode {
    captcha_key: String,
}

#[derive(Deserialize)]
struct AuthorizationCode {
    code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sms_challenge_and_ticket_keep_the_original_login_session() {
        let request = SmsRequest::new("86", "13600000000").unwrap();
        let original = request.clone();
        let reply: SmsReply = serde_json::from_str(r#"{"recaptcha_url":"https://passport.bilibili.com/verify?gee_gt=g&gee_challenge=c&recaptcha_token=t","captcha_key":""}"#).unwrap();
        let Step::Captcha(captcha, Attempt::Sms(request)) = reply.into_step(request, -105).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(captcha.gt(), "g");
        let reply: SmsReply =
            serde_json::from_str(r#"{"captcha_key":"example","recaptcha_url":""}"#).unwrap();
        let Step::Sent(Ticket::Sms { request, key }) = reply.into_step(request, 0).unwrap() else {
            unreachable!()
        };
        assert_eq!(key, "example");
        assert!(sms_fields(&request).eq(sms_fields(&original)));
    }

    #[test]
    fn native_login_accepts_both_cookie_envelopes_and_checks_identity_shape() {
        for body in [
            r#"{"token_info":{"mid":"42","access_token":"test"},"cookie_info":[{"name":"SESSDATA","value":"test"}]}"#,
            r#"{"token_info":{"mid":42,"access_token":"test"},"cookie_info":{"cookies":[{"name":"SESSDATA","value":"test"}]}}"#,
        ] {
            let reply: LoginResponse = serde_json::from_str(body).unwrap();
            assert_eq!(reply.token_info.mid.get(), 42);
            assert_eq!(reply.cookie_info.cookies.len(), 1);
            assert!(serde_json::from_str::<LoginResponse>(&body.replace("42", "0")).is_err());
        }
    }

    #[test]
    fn challenge_rejects_untrusted_or_duplicate_parameters() {
        for url in [
            "https://example.test/?gee_gt=g&gee_challenge=c&recaptcha_token=t",
            "https://passport.bilibili.com/?gee_gt=g&gee_challenge=c&recaptcha_token=t&gee_gt=d",
            "https://passport.bilibili.com/?gee_gt=g&gee_challenge=%22&recaptcha_token=t",
        ] {
            assert!(ChallengeUrl { url: url.into() }.parse().is_err());
        }
    }
}
