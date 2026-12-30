use crate::{Client, Preferences};
use app_core::{
    RequestError,
    links::Bvid,
    network::Priority,
    segments::{self, Category, CommunitySegment, Connection, Policy, SegmentSpec, Vote},
};
use media_core::time::Instant;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::Duration,
};

const GENERATED_USER_ID_BYTES: usize = 18;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    enabled: bool,
    #[serde(deserialize_with = "segments::deserialize_server")]
    server: String,
    user_id: String,
    minimum: Duration,
    pub categories: BTreeMap<Category, Policy>,
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field(
                "user_id",
                &if self.user_id.is_empty() {
                    ""
                } else {
                    "[redacted]"
                },
            )
            .field("minimum", &self.minimum)
            .field("categories", &self.categories)
            .finish()
    }
}

impl Options {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let mut prefs = self.settings();
        prefs.set_enabled(enabled);
        self.enabled = prefs.enabled;
        self.server = prefs.server;
    }

    pub fn address(&self) -> &str {
        &self.server
    }

    pub fn set_address(&mut self, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        self.server = if value.is_empty() {
            segments::Preferences::DEFAULT_SERVER.to_owned()
        } else {
            segments::server_url(value)?;
            value.to_owned()
        };
        Ok(())
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    pub fn has_valid_user_id(&self) -> bool {
        segments::valid_user_id(&self.user_id)
    }

    pub fn masked_user_id(&self) -> String {
        let chars: Vec<char> = self.user_id.chars().collect();
        if chars.is_empty() {
            return String::new();
        }
        if chars.len() <= 12 {
            return "••••".to_owned();
        }
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    }

    pub fn set_user_id(&mut self, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        if value.is_empty() {
            self.user_id.clear();
            return Ok(());
        }
        if !segments::valid_user_id(value) {
            return Err("私人用户 ID 至少需要 30 个字符，且不能包含空白。");
        }
        self.user_id = value.to_owned();
        Ok(())
    }

    pub fn generate_user_id() -> Result<String, &'static str> {
        let mut bytes = [0u8; GENERATED_USER_ID_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| "无法生成私人用户 ID，请重试。")?;
        let mut id = String::with_capacity(GENERATED_USER_ID_BYTES * 2);
        for byte in bytes {
            use std::fmt::Write;
            let _ = write!(&mut id, "{byte:02x}");
        }
        if !segments::valid_user_id(&id) {
            return Err("无法生成私人用户 ID，请重试。");
        }
        Ok(id)
    }

    pub fn regenerate_user_id(&mut self) -> Result<&str, &'static str> {
        self.user_id = Self::generate_user_id()?;
        Ok(&self.user_id)
    }

    pub fn ensure_user_id(&mut self) -> Result<&str, &'static str> {
        if !self.has_valid_user_id() {
            self.user_id = Self::generate_user_id()?;
        }
        Ok(&self.user_id)
    }

    pub fn minimum(&self) -> f64 {
        self.minimum.as_secs_f64()
    }

    pub fn set_minimum(&mut self, value: &str) -> Result<(), &'static str> {
        self.minimum = value
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
            .ok_or("请输入有效的非负时长。")?;
        Ok(())
    }

    pub(crate) fn settings(&self) -> segments::Preferences {
        segments::Preferences {
            enabled: self.enabled,
            server: self.server.clone(),
            user_id: self.user_id.clone(),
            min_duration: self.minimum(),
            categories: self.categories.clone(),
            ..Default::default()
        }
    }

    fn endpoint(&self) -> Option<url::Url> {
        if !self.enabled
            || Category::ALL
                .iter()
                .all(|c| c.policy(&self.categories) == Policy::Disabled)
        {
            return None;
        }
        segments::server_url(self.address()).ok()
    }

    fn write_server(&self) -> Result<String, RequestError> {
        if !self.enabled {
            return Err(RequestError::Unavailable(
                "请先在设置中启用空降助手。".into(),
            ));
        }
        let address = self.address();
        let server = if address.is_empty() {
            segments::Preferences::DEFAULT_SERVER
        } else {
            address
        };
        segments::server_url(server).map_err(|reason| RequestError::Unavailable(reason.into()))?;
        Ok(server.to_owned())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub(crate) bvid: Bvid,
    pub(crate) cid: NonZeroU64,
}

impl Target {
    pub fn new(bvid: Bvid, cid: NonZeroU64) -> Self {
        Self { bvid, cid }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Service(Arc<Mutex<Connection>>);

impl Service {
    pub(crate) fn new(options: &Options) -> Self {
        let service = Self::default();
        service.configure(options);
        service
    }

    pub(crate) fn configure(&self, options: &Options) {
        self.connection().set_server(options.endpoint());
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn ensure_write_credentials_in(
    state: &Mutex<Preferences>,
    persist: impl FnOnce(&Preferences) -> Result<(), RequestError>,
) -> Result<(String, String), RequestError> {
    let current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let server = current.sponsor.write_server()?;
    if current.sponsor.has_valid_user_id() {
        return Ok((server, current.sponsor.user_id().to_owned()));
    }
    let mut next = current;
    let user_id = next
        .sponsor
        .ensure_user_id()
        .map_err(|reason| RequestError::Unavailable(reason.into()))?
        .to_owned();
    persist(&next)?;
    *state.lock().unwrap_or_else(|e| e.into_inner()) = next;
    Ok((server, user_id))
}

fn validate_submission(duration: f64, segments: &[SegmentSpec]) -> Result<(), RequestError> {
    if !duration.is_finite()
        || duration <= 0.
        || segments.is_empty()
        || segments
            .iter()
            .any(|segment| segment.behavior().times(0.)[1] > duration)
    {
        return Err(RequestError::Unavailable("请检查片段时间。".into()));
    }
    Ok(())
}

fn validate_vote_uuid(uuid: &str) -> Result<&str, RequestError> {
    let trimmed = uuid.trim();
    if trimmed.is_empty() {
        return Err(RequestError::Unavailable("片段标识无效，无法投票。".into()));
    }
    Ok(trimmed)
}

impl Client {
    async fn fetch_community_segments(
        &self,
        target: Target,
        refresh: bool,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        let Some(server) = self.preferences().sponsor.endpoint() else {
            return Ok(Vec::new());
        };
        let service = self.sponsor.clone();
        let priority = if refresh {
            Priority::Interactive
        } else {
            Priority::Background
        };
        self.read(priority, move |app| {
            let Some(attempt) = service.connection().begin(&server, Instant::now()) else {
                return Ok(Vec::new());
            };
            let response =
                app.segments()
                    .community_segments(&server, &target.bvid, target.cid, refresh);
            service.connection().finish(
                attempt,
                response.as_ref().map(|_| ()).map_err(|e| *e),
                Instant::now(),
            );
            response.map_err(Into::into)
        })
        .await
    }

    pub async fn community_segments(
        &self,
        target: Target,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        self.fetch_community_segments(target, false).await
    }

    pub async fn refresh_community_segments(
        &self,
        target: Target,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        self.fetch_community_segments(target, true).await
    }

    async fn ensure_write_credentials(&self) -> Result<(String, String), RequestError> {
        let state = self.preferences.clone();
        let store = self.store.clone();
        self.write(move |_| {
            ensure_write_credentials_in(&state, |prefs| prefs.save_to(store.as_ref()))
        })
        .await
    }

    pub async fn submit_segments(
        &self,
        target: Target,
        duration: f64,
        segments: Vec<SegmentSpec>,
    ) -> Result<(), RequestError> {
        validate_submission(duration, &segments)?;
        let (server, user_id) = self.ensure_write_credentials().await?;
        self.read(Priority::Interactive, move |app| {
            app.segments().submit_segments(
                &server,
                &user_id,
                &target.bvid,
                target.cid,
                duration,
                &segments,
            )
        })
        .await
    }

    pub async fn vote_segment(&self, uuid: String, vote: Vote) -> Result<(), RequestError> {
        let uuid = validate_vote_uuid(&uuid)?.to_owned();
        let (server, user_id) = self.ensure_write_credentials().await?;
        self.read(Priority::Interactive, move |app| {
            app.segments().vote_segment(&server, &user_id, &uuid, vote)
        })
        .await
    }

    pub async fn probe_segments(&self) -> Result<(), RequestError> {
        let prefs = self.preferences();
        let address = prefs.sponsor.address();
        let server = segments::server_url(if address.is_empty() {
            segments::Preferences::DEFAULT_SERVER
        } else {
            address
        })
        .map_err(|reason| RequestError::Unavailable(reason.into()))?;
        let service = self.sponsor.clone();
        self.read(Priority::Interactive, move |app| {
            let attempt = service.connection().begin_probe(&server);
            let response = app.segments().probe_server(&server);
            if let Some(attempt) = attempt {
                service
                    .connection()
                    .finish(attempt, response, Instant::now());
            }
            response.map_err(Into::into)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::segments::Action;

    #[test]
    fn no_requests_before_opt_in_or_after_revocation_or_disabling_all_rules() {
        let mut options = Options::default();
        assert!(options.endpoint().is_none());
        options.set_enabled(true);
        let endpoint = options.endpoint().unwrap();
        assert_eq!(options.address(), segments::Preferences::DEFAULT_SERVER);
        let service = Service::new(&options);
        assert!(
            service
                .connection()
                .begin(&endpoint, Instant::now())
                .is_some()
        );
        options.set_enabled(false);
        service.configure(&options);
        assert!(
            service
                .connection()
                .begin(&endpoint, Instant::now())
                .is_none()
        );
        options.set_enabled(true);
        options.categories = Category::ALL.map(|kind| (kind, Policy::Disabled)).into();
        assert!(options.endpoint().is_none());
    }

    #[test]
    fn custom_server_and_policy_survive_toggling_and_invalid_edits() {
        let mut options = Options::default();
        options.set_address("https://example.org/path/").unwrap();
        options.set_enabled(true);
        options.set_minimum("2.5").unwrap();
        options.categories.insert(Category::Filler, Policy::Manual);
        for input in ["NaN", "-1", "inf", ""] {
            assert!(options.set_minimum(input).is_err());
        }
        assert!(
            options
                .set_address("https://user:pass@example.org/")
                .is_err()
        );
        assert!(options.set_address("http://example.org").is_err());
        options.set_enabled(false);
        options.set_enabled(true);
        let restored: Options =
            serde_json::from_value(serde_json::to_value(&options).unwrap()).unwrap();
        let prefs = restored.settings();
        assert_eq!(prefs.server, "https://example.org/path/");
        assert_eq!(prefs.min_duration, 2.5);
        assert_eq!(prefs.for_category(Category::PoiHighlight), Policy::ShowOnly);
        assert_eq!(prefs.for_category(Category::Filler), Policy::Manual);
    }

    #[test]
    fn user_id_validates_persists_regenerates_and_is_redacted_from_debug() {
        let mut options = Options::default();
        assert!(options.user_id().is_empty());
        assert!(!options.has_valid_user_id());
        assert!(options.masked_user_id().is_empty());

        for invalid in ["short-id", "a".repeat(29).as_str(), "a".repeat(30).as_str()] {
            if invalid.len() < 30 {
                assert!(options.set_user_id(invalid).is_err());
            }
        }
        assert!(
            options
                .set_user_id(&format!("{} {}", "a".repeat(15), "b".repeat(16)))
                .is_err()
        );
        assert!(
            options
                .set_user_id(&format!("{}\n{}", "a".repeat(15), "b".repeat(16)))
                .is_err()
        );

        let generated = options.regenerate_user_id().unwrap().to_owned();
        assert_eq!(generated.len(), GENERATED_USER_ID_BYTES * 2);
        assert!(segments::valid_user_id(&generated));
        assert!(options.has_valid_user_id());
        assert!(options.masked_user_id().contains('…'));
        assert!(!options.masked_user_id().contains(&generated));

        let debug_output = format!("{options:?}");
        assert!(!debug_output.contains(&generated));
        assert!(debug_output.contains("[redacted]"));

        let restored: Options =
            serde_json::from_value(serde_json::to_value(&options).unwrap()).unwrap();
        assert_eq!(restored.user_id(), generated);
        assert_eq!(restored.settings().user_id, generated);

        let regenerated = options.regenerate_user_id().unwrap().to_owned();
        assert_ne!(regenerated, generated);
        assert!(segments::valid_user_id(&regenerated));

        let manual = "custom-sponsorblock-private-user-id-012345";
        options.set_user_id(&format!("  {manual}  ")).unwrap();
        assert_eq!(options.user_id(), manual);

        options.set_user_id("   ").unwrap();
        assert!(options.user_id().is_empty());
        assert!(!options.has_valid_user_id());
    }

    #[test]
    fn write_credentials_enforce_opt_in_auto_generate_on_demand_and_rollback_on_save_error() {
        let state = Mutex::new(Preferences::default());
        let mut writes = 0usize;
        assert!(
            ensure_write_credentials_in(&state, |_| {
                writes += 1;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(writes, 0);

        state.lock().unwrap().sponsor.set_enabled(true);
        let failed = ensure_write_credentials_in(&state, |_| {
            writes += 1;
            Err(RequestError::Retryable("disk full".into()))
        });
        assert!(failed.is_err());
        assert_eq!(writes, 1);
        assert!(state.lock().unwrap().sponsor.user_id().is_empty());

        let (server, generated) = ensure_write_credentials_in(&state, |_| {
            writes += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(server, segments::Preferences::DEFAULT_SERVER);
        assert!(segments::valid_user_id(&generated));
        assert_eq!(writes, 2);
        assert_eq!(state.lock().unwrap().sponsor.user_id(), generated);

        let (server_again, reused) = ensure_write_credentials_in(&state, |_| {
            writes += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(server_again, server);
        assert_eq!(reused, generated);
        assert_eq!(writes, 2);
    }

    #[test]
    fn submission_and_vote_validation_reject_invalid_inputs() {
        let valid = SegmentSpec::new(Category::Sponsor, Action::Skip, [10., 20.]).unwrap();
        assert!(validate_submission(120., &[valid]).is_ok());
        assert!(validate_submission(120., &[]).is_err());
        assert!(validate_submission(0., &[valid]).is_err());
        assert!(validate_submission(f64::NAN, &[valid]).is_err());
        assert!(validate_submission(15., &[valid]).is_err());

        assert!(validate_vote_uuid("   ").is_err());
        assert_eq!(validate_vote_uuid(" abc-123 ").unwrap(), "abc-123");
    }
}
