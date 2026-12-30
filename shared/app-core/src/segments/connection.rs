use std::{fmt, time::Duration};

use media_core::time::Instant;

use url::Url;

use crate::RequestError;

pub const LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);
const COOLDOWN: Duration = Duration::from_secs(10 * 60);
const FAILURES_TO_BLOCK: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionError {
    Timeout,
    Unreachable,
    UnsupportedResponse,
    HttpStatus(u16),
    InvalidAddress,
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("空降助手服务器连接超时。"),
            Self::Unreachable => f.write_str("无法连接空降助手服务器。"),
            Self::UnsupportedResponse => f.write_str("服务器未返回受支持的空降助手数据。"),
            Self::HttpStatus(status) => write!(f, "空降助手服务器返回 HTTP {status}。"),
            Self::InvalidAddress => f.write_str("空降助手服务器地址无效。"),
        }
    }
}

impl std::error::Error for ConnectionError {}

impl From<ConnectionError> for RequestError {
    fn from(error: ConnectionError) -> Self {
        let message = error.to_string();
        match error {
            ConnectionError::Timeout
            | ConnectionError::Unreachable
            | ConnectionError::HttpStatus(408 | 429 | 500..=599) => Self::Retryable(message),
            ConnectionError::UnsupportedResponse => Self::InvalidResponse(message),
            ConnectionError::HttpStatus(_) | ConnectionError::InvalidAddress => {
                Self::Unavailable(message)
            }
        }
    }
}

#[derive(Debug)]
pub struct Attempt(AttemptKind);

#[derive(Debug)]
enum AttemptKind {
    Lookup(u64),
    Probe(u64),
}

#[derive(Default)]
pub struct Connection {
    server: Option<Url>,
    lookup_generation: u64,
    probe_generation: u64,
    state: State,
}

enum State {
    Ready {
        failures: u8,
        issue: Option<ConnectionError>,
    },
    Blocked {
        issue: ConnectionError,
        until: Instant,
        lease_until: Option<Instant>,
    },
}

impl Default for State {
    fn default() -> Self {
        Self::Ready { failures: 0, issue: None }
    }
}

impl Connection {
    pub fn set_server(&mut self, server: Option<Url>) {
        if self.server != server {
            self.server = server;
            self.lookup_generation += 1;
            self.probe_generation += 1;
            self.state = State::default();
        }
    }

    pub fn issue(&self) -> Option<ConnectionError> {
        match self.state {
            State::Ready { issue, .. } => issue,
            State::Blocked { issue, .. } => Some(issue),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.server.is_some()
    }

    pub fn can_lookup(&self, now: Instant) -> bool {
        self.is_configured()
            && match &self.state {
                State::Ready { .. } => true,
                State::Blocked { until, lease_until, .. } => {
                    now >= *until && lease_until.is_none_or(|expiry| now >= expiry)
                }
            }
    }

    pub fn begin(&mut self, server: &Url, now: Instant) -> Option<Attempt> {
        if self.server.as_ref() != Some(server) || !self.can_lookup(now) {
            return None;
        }
        if let State::Blocked { lease_until, .. } = &mut self.state {
            *lease_until = Some(now + LOOKUP_TIMEOUT);
            self.lookup_generation += 1;
        }
        Some(Attempt(AttemptKind::Lookup(self.lookup_generation)))
    }

    pub fn begin_probe(&mut self, server: &Url) -> Option<Attempt> {
        if self.server.as_ref() != Some(server) {
            return None;
        }
        self.probe_generation += 1;
        Some(Attempt(AttemptKind::Probe(self.probe_generation)))
    }

    pub fn finish(&mut self, attempt: Attempt, result: Result<(), ConnectionError>, now: Instant) {
        let explicit = match attempt.0 {
            AttemptKind::Lookup(generation) if generation == self.lookup_generation => false,
            AttemptKind::Probe(generation) if generation == self.probe_generation => true,
            _ => return,
        };

        let Err(error) = result else {
            if explicit || matches!(self.state, State::Blocked { .. }) {
                self.lookup_generation += 1;
            }
            self.state = State::default();
            return;
        };

        if let State::Ready { failures, issue } = &mut self.state {
            *failures += 1;
            if *failures < FAILURES_TO_BLOCK {
                if explicit {
                    *issue = Some(error);
                }
                return;
            }
        }

        self.lookup_generation += 1;
        self.state = State::Blocked {
            issue: error,
            until: now + COOLDOWN,
            lease_until: None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{Connection, ConnectionError, Duration, Instant, Url};
    use ConnectionError::{Timeout, Unreachable, UnsupportedResponse};

    fn configured() -> (Connection, Url, Instant) {
        let server = Url::parse("https://sponsor.example").unwrap();
        let mut connection = Connection::default();
        connection.set_server(Some(server.clone()));
        (connection, server, Instant::now())
    }

    fn lookup(
        connection: &mut Connection,
        server: &Url,
        result: Result<(), ConnectionError>,
        now: Instant,
    ) {
        let attempt = connection.begin(server, now).unwrap();
        connection.finish(attempt, result, now);
    }

    fn block(connection: &mut Connection, server: &Url, now: Instant) {
        for _ in 0..3 {
            lookup(connection, server, Err(Timeout), now);
        }
    }

    #[test]
    fn cooldown_requires_three_consecutive_completed_failures() {
        let (mut connection, server, now) = configured();
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert_eq!(connection.issue(), None);
        lookup(&mut connection, &server, Ok(()), now);
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert_eq!(connection.issue(), None);
        let late_success = connection.begin(&server, now).unwrap();
        lookup(&mut connection, &server, Err(Unreachable), now);
        connection.finish(late_success, Ok(()), now);
        assert_eq!(connection.issue(), Some(Unreachable));
        assert!(connection.begin(&server, now + Duration::from_secs(599)).is_none());
    }

    #[test]
    fn half_open_lease_replaces_cancelled_lookup_and_rejects_late_completion() {
        let (mut connection, server, now) = configured();
        block(&mut connection, &server, now);
        let expiry = now + Duration::from_secs(600);
        assert!(!connection.can_lookup(now));
        assert!(connection.can_lookup(expiry));
        let cancelled = connection.begin(&server, expiry).unwrap();
        assert!(!connection.can_lookup(expiry));
        assert!(connection.begin(&server, expiry).is_none());
        assert!(connection.begin(&server, expiry + Duration::from_secs(2)).is_none());
        let retry_time = expiry + Duration::from_secs(3);
        let retry = connection.begin(&server, retry_time).unwrap();
        connection.finish(cancelled, Ok(()), retry_time);
        assert_eq!(connection.issue(), Some(Timeout));
        assert!(connection.begin(&server, retry_time).is_none());
        connection.finish(retry, Ok(()), retry_time);
        assert_eq!(connection.issue(), None);
        assert!(connection.begin(&server, retry_time).is_some());
    }

    #[test]
    fn failed_half_open_lookup_restarts_full_cooldown() {
        let (mut connection, server, now) = configured();
        block(&mut connection, &server, now);
        let expiry = now + Duration::from_secs(600);
        lookup(&mut connection, &server, Err(UnsupportedResponse), expiry);
        assert_eq!(connection.issue(), Some(UnsupportedResponse));
        assert!(connection.begin(&server, expiry + Duration::from_secs(599)).is_none());
        assert!(connection.begin(&server, expiry + Duration::from_secs(600)).is_some());
    }

    #[test]
    fn explicit_probe_reports_failure_and_can_recover_during_cooldown() {
        let (mut connection, server, now) = configured();
        let failed_probe = connection.begin_probe(&server).unwrap();
        connection.finish(failed_probe, Err(Unreachable), now);
        assert_eq!(connection.issue(), Some(Unreachable));
        let old_lookup = connection.begin(&server, now).unwrap();
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert!(connection.begin(&server, now).is_none());
        let successful_probe = connection.begin_probe(&server).unwrap();
        connection.finish(successful_probe, Ok(()), now);
        connection.finish(old_lookup, Err(Unreachable), now);
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert_eq!(connection.issue(), None);
        assert!(connection.begin(&server, now).is_some());
    }

    #[test]
    fn changing_server_invalidates_results_even_when_switching_back() {
        let (mut connection, server, now) = configured();
        let old_lookup = connection.begin(&server, now).unwrap();
        let old_probe = connection.begin_probe(&server).unwrap();
        let other = Url::parse("https://other.example").unwrap();
        assert!(connection.begin_probe(&other).is_none());
        assert!(connection.begin(&other, now).is_none());
        block(&mut connection, &server, now);
        connection.set_server(Some(other));
        assert_eq!(connection.issue(), None);
        connection.set_server(Some(server.clone()));
        connection.finish(old_probe, Err(Unreachable), now);
        connection.finish(old_lookup, Err(Timeout), now);
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert_eq!(connection.issue(), None);
        let lookup = connection.begin(&server, now).unwrap();
        connection.set_server(None);
        connection.finish(lookup, Err(Timeout), now);
        assert_eq!(connection.issue(), None);
        assert!(connection.begin(&server, now).is_none());
        assert!(connection.begin_probe(&server).is_none());
    }

    #[test]
    fn latest_explicit_probe_wins_and_recovery_invalidates_pending_lookups() {
        let (mut connection, server, now) = configured();
        let pending_lookup = connection.begin(&server, now).unwrap();
        let old_probe = connection.begin_probe(&server).unwrap();
        let new_probe = connection.begin_probe(&server).unwrap();
        connection.finish(new_probe, Ok(()), now);
        connection.finish(old_probe, Err(Unreachable), now);
        connection.finish(pending_lookup, Err(Timeout), now);
        for _ in 0..2 {
            lookup(&mut connection, &server, Err(Timeout), now);
        }
        assert_eq!(connection.issue(), None);
        assert!(connection.begin(&server, now).is_some());
    }
}
