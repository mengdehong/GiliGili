use crate::Client;
use app_core::{
    RequestError,
    links::Bvid,
    network::Priority,
    segments::{self, Category, CommunitySegment, Connection, Policy},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    enabled: bool,
    #[serde(deserialize_with = "segments::deserialize_server")]
    server: String,
    minimum: Duration,
    pub categories: BTreeMap<Category, Policy>,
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
}

#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub(crate) bvid: Bvid,
    pub(crate) cid: NonZeroU64,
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

impl Client {
    pub async fn community_segments(
        &self,
        target: Target,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        let Some(server) = self.preferences().sponsor.endpoint() else {
            return Ok(Vec::new());
        };
        let service = self.sponsor.clone();
        self.read(Priority::Background, move |app| {
            let Some(attempt) = service.connection().begin(&server, Instant::now()) else {
                return Ok(Vec::new());
            };
            let response =
                app.segments()
                    .community_segments(&server, &target.bvid, target.cid, false);
            service.connection().finish(
                attempt,
                response.as_ref().map(|_| ()).map_err(|e| *e),
                Instant::now(),
            );
            response.map_err(Into::into)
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
}
