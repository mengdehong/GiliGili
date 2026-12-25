use std::num::NonZeroU64;

use url::Url;

use super::{AuthError, Session};

pub struct PasswordCredentials {
    account: String,
    password: String,
}

impl PasswordCredentials {
    pub fn parse(account: &str, password: &str) -> Result<Self, AuthError> {
        let account = account.trim();
        let valid_account = account.len() <= 254
            && !account.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            && match account.split_once('@') {
                Some((name, domain)) => !name.is_empty() && !domain.is_empty() && !domain.contains('@'),
                None => {
                    let digits = account.strip_prefix('+').unwrap_or(account);
                    (5..=15).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
                }
            };
        if !valid_account {
            return Err(AuthError::InvalidAccount);
        }
        if password.is_empty() || password.chars().any(char::is_control) {
            return Err(AuthError::InvalidPassword);
        }
        Ok(Self {
            account: account.to_owned(),
            password: password.to_owned(),
        })
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn password(&self) -> &str {
        &self.password
    }
}

pub trait NativeLogin {
    fn start(&self, attempt: Attempt, proof: Option<CaptchaProof>) -> Result<Step, AuthError>;
    fn verify(&self, ticket: &Ticket, code: &SmsCode) -> Result<Session, AuthError>;
}

pub enum Attempt {
    Sms(SmsRequest),
    Password(PasswordCredentials),
    Confirm(PhoneChallenge),
}

pub enum Step {
    SignedIn(Session),
    Captcha(CaptchaChallenge, Attempt),
    Phone(PhoneChallenge),
    Sent(Ticket),
}

#[derive(Clone)]
pub struct SmsRequest {
    country: String,
    number: String,
    id: String,
}

impl SmsRequest {
    pub fn new(country: &str, number: &str) -> Result<Self, AuthError> {
        let country = country.trim().strip_prefix('+').unwrap_or(country.trim());
        let number = number.trim();
        if !(1..=3).contains(&country.len())
            || country.starts_with('0')
            || !(5..=15).contains(&number.len())
            || country.len() + number.len() > 15
            || !country.bytes().chain(number.bytes()).all(|b| b.is_ascii_digit())
            || (country == "86" && (number.len() != 11 || !number.starts_with('1')))
        {
            return Err(AuthError::InvalidPhone);
        }
        Ok(Self {
            country: country.into(),
            number: number.into(),
            id: uuid::Uuid::new_v4().simple().to_string(),
        })
    }

    pub fn country(&self) -> &str {
        &self.country
    }

    pub fn number(&self) -> &str {
        &self.number
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Clone)]
pub enum Ticket {
    Sms { request: SmsRequest, key: String },
    Confirm(PhoneVerification),
}

pub struct CaptchaChallenge {
    gt: String,
    challenge: String,
    token: String,
}

impl CaptchaChallenge {
    pub fn parse(gt: String, challenge: String, token: String) -> Result<Self, AuthError> {
        if !geetest_parameter(&gt) || !geetest_parameter(&challenge) || !proof_value(&token) {
            return Err(AuthError::InvalidResponse);
        }
        Ok(Self { gt, challenge, token })
    }

    pub fn gt(&self) -> &str {
        &self.gt
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }

    pub fn solve(
        self,
        challenge: String,
        validate: String,
        seccode: String,
    ) -> Result<CaptchaProof, AuthError> {
        if !geetest_parameter(&challenge) || !proof_value(&validate) || !proof_value(&seccode) {
            return Err(AuthError::InvalidResponse);
        }
        Ok(CaptchaProof { challenge, validate, seccode, token: self.token })
    }
}

fn geetest_parameter(value: &str) -> bool {
    (1..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn proof_value(value: &str) -> bool {
    (1..=1024).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_graphic())
}

pub struct CaptchaProof {
    challenge: String,
    validate: String,
    seccode: String,
    token: String,
}

impl CaptchaProof {
    pub fn challenge(&self) -> &str {
        &self.challenge
    }

    pub fn validate(&self) -> &str {
        &self.validate
    }

    pub fn seccode(&self) -> &str {
        &self.seccode
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

#[derive(Clone)]
pub struct PhoneChallenge {
    pub url: Url,
    pub temporary_token: String,
    pub request_id: String,
    pub source: String,
    pub masked_number: String,
    pub uid: NonZeroU64,
}

#[derive(Clone)]
pub struct PhoneVerification {
    pub phone: PhoneChallenge,
    pub captcha_key: String,
}

pub struct SmsCode(String);

impl SmsCode {
    pub fn parse(code: &str) -> Result<Self, AuthError> {
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(AuthError::InvalidSmsCode);
        }
        Ok(Self(code.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sms_binds_each_attempt_to_one_number_and_session() {
        let a = SmsRequest::new("+86", "13600000000").unwrap();
        let b = SmsRequest::new("86", "13600000000").unwrap();
        assert_ne!(a.id(), b.id());
        assert_eq!(a.id(), a.clone().id());
        for (country, tel) in [
            ("++86", "13600000000"),
            ("86", "123"),
            ("0", "1234567"),
            ("1", "1234x56"),
        ] {
            assert!(SmsRequest::new(country, tel).is_err());
        }
    }

    #[test]
    fn password_login_validates_identifiers_without_changing_passwords() {
        for account in ["user", "mail@", "x@y@z", "x @y", "+1a234", "1234"] {
            assert!(matches!(
                PasswordCredentials::parse(account, "password"),
                Err(AuthError::InvalidAccount)
            ));
        }
        let email = PasswordCredentials::parse(" user@example.com ", "  密码 ").unwrap();
        assert_eq!(email.account(), "user@example.com");
        assert_eq!(email.password(), "  密码 ");
        assert!(PasswordCredentials::parse("+8613600000000", "password").is_ok());
        assert_eq!(SmsCode::parse(" 001234 ").unwrap().as_str(), "001234");
    }
}
