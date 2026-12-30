use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fmt,
    str::FromStr,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkFailure {
    Offline,
    Timeout,
    Unreachable,
}

impl NetworkFailure {
    pub fn explanation(self) -> &'static str {
        match self {
            Self::Offline => "网络不可达，请检查网络连接。",
            Self::Timeout => "网络较慢，请求超时。",
            Self::Unreachable => "无法连接服务器，请检查网络或代理设置。",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Background,
    Cover,
    #[default]
    Interactive,
    Playback,
}

impl Priority {
    pub fn concurrency(self) -> usize {
        match self {
            Self::Playback => 12,
            Self::Interactive => 10,
            Self::Cover => 6,
            Self::Background => 3,
        }
    }

    pub fn page(background: bool) -> Self {
        if background {
            Self::Background
        } else {
            Self::Interactive
        }
    }
}

#[derive(Clone, Default)]
pub struct ReadContext {
    pub priority: Priority,
    scope: Option<Arc<ReadState>>,
}

thread_local! {
    static CURRENT: RefCell<ReadContext> = RefCell::default();
}

impl ReadContext {
    pub fn current() -> Self {
        CURRENT.with_borrow(Clone::clone)
    }

    pub fn for_asset() -> Self {
        let mut context = Self::current();
        if context.scope.is_none() {
            context.priority = context.priority.min(Priority::Cover);
        }
        context
    }

    pub fn notify_on_change(&self, sender: &async_channel::Sender<()>) {
        if let Some(scope) = &self.scope {
            scope.add_listener(sender);
        }
    }

    pub fn cancelled(&self) -> bool {
        self.scope.as_ref().is_some_and(|state| state.is_cancelled())
    }

    pub fn effective_priority(&self) -> Priority {
        let Some(scope) = &self.scope else {
            return self.priority;
        };
        let promotion = scope.effective_promotion();
        [Priority::Playback, Priority::Interactive, Priority::Cover]
            .into_iter()
            .find(|priority| *priority as u8 == promotion)
            .map_or(self.priority, |priority| self.priority.max(priority))
    }

    pub fn child_scope(&self) -> ReadScope {
        ReadScope(Arc::new(ReadState { parent: self.scope.clone(), ..ReadState::default() }))
    }

    pub fn run<T>(&self, read: impl FnOnce() -> T) -> T {
        struct Restore(ReadContext);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.set(std::mem::take(&mut self.0));
            }
        }
        let _restore = Restore(CURRENT.replace(self.clone()));
        read()
    }

    pub fn background<T>(read: impl FnOnce() -> T) -> T {
        Self { priority: Priority::Background, scope: None }.run(read)
    }

    pub fn shared<T>(read: impl FnOnce() -> T) -> T {
        Self { priority: Self::current().priority, scope: None }.run(read)
    }
}

#[derive(Default)]
struct ReadState {
    cancelled: AtomicBool,
    promotion: AtomicU8,
    listeners: Mutex<Vec<async_channel::Sender<()>>>,
    parent: Option<Arc<ReadState>>,
}

impl ReadState {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
            || self.parent.as_ref().is_some_and(|parent| parent.is_cancelled())
    }

    fn effective_promotion(&self) -> u8 {
        let own = self.promotion.load(Ordering::Relaxed);
        match &self.parent {
            Some(parent) => own.max(parent.effective_promotion()),
            None => own,
        }
    }

    fn add_listener(&self, sender: &async_channel::Sender<()>) {
        {
            let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
            if !listeners.iter().any(|listener| listener.same_channel(sender)) {
                listeners.push(sender.clone());
            }
        }
        if let Some(parent) = &self.parent {
            parent.add_listener(sender);
        }
    }

    fn notify(&self) {
        let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|sender| {
            !matches!(sender.try_send(()), Err(async_channel::TrySendError::Closed(_)))
        });
    }
}

#[derive(Default)]
pub struct ReadScope(Arc<ReadState>);

impl ReadScope {
    pub fn context(&self, priority: Priority) -> ReadContext {
        ReadContext { priority, scope: Some(self.0.clone()) }
    }

    pub fn promote(&self, priority: Priority) {
        if self.0.promotion.fetch_max(priority as u8, Ordering::Relaxed) < priority as u8 {
            self.0.notify();
        }
    }

    pub fn cancel(&self) {
        if !self.0.cancelled.swap(true, Ordering::Relaxed) {
            self.0.notify();
        }
    }
}

impl Drop for ReadScope {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct NetworkPrefs {
    pub proxy: ProxyMode,
    pub http2: bool,
    pub retry_count: u8,
    pub retry_delay_ms: u64,
    pub cache_max_bytes: u64,
}

impl NetworkPrefs {
    pub const MAX_RETRY_COUNT: u8 = 8;
    pub const MAX_RETRY_DELAY_MS: u64 = 1_000;
    pub const DEFAULT_CACHE_BYTES: u64 = 512 * 1024 * 1024;
    pub const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
}

impl Default for NetworkPrefs {
    fn default() -> Self {
        Self {
            proxy: ProxyMode::System,
            http2: true,
            retry_count: 2,
            retry_delay_ms: 500,
            cache_max_bytes: Self::DEFAULT_CACHE_BYTES,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "Option<String>", into = "Option<String>")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Manual(ProxyUrl),
}

impl TryFrom<Option<String>> for ProxyMode {
    type Error = &'static str;

    fn try_from(value: Option<String>) -> Result<Self, Self::Error> {
        match value.as_deref() {
            None => Ok(Self::System),
            Some("direct") => Ok(Self::Direct),
            Some(endpoint) => endpoint.parse().map(Self::Manual),
        }
    }
}

impl From<ProxyMode> for Option<String> {
    fn from(mode: ProxyMode) -> Self {
        match mode {
            ProxyMode::System => None,
            ProxyMode::Direct => Some("direct".into()),
            ProxyMode::Manual(url) => Some(url.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProxyUrl(Url);

impl TryFrom<String> for ProxyUrl {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<ProxyUrl> for String {
    fn from(proxy: ProxyUrl) -> Self {
        proxy.to_string()
    }
}

impl FromStr for ProxyUrl {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        const ERROR: &str = "请输入有效的 HTTP 或 SOCKS5 代理地址和端口。";
        let input = input.trim();
        let (scheme, address) = input.split_once("://").unwrap_or(("http", input));
        if !matches!(scheme, "http" | "socks5" | "socks5h") {
            return Err(ERROR);
        }
        let authority = address.strip_suffix('/').unwrap_or(address);
        let (host, port) = authority.rsplit_once(':').ok_or(ERROR)?;
        if host.is_empty()
            || host.contains(['/', '\\', '?', '#', '@', '%'])
            || host.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            || !port.bytes().all(|byte| byte.is_ascii_digit())
            || port.parse::<std::num::NonZeroU16>().is_err()
        {
            return Err(ERROR);
        }
        if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
            return Err(ERROR);
        }
        let host = url::Host::parse(host).map_err(|_| ERROR)?;
        let url = Url::parse(&format!("{scheme}://{host}:{port}")).map_err(|_| ERROR)?;
        if url.host().is_none() || url.host_str().is_some_and(|h| h.contains('%')) {
            return Err(ERROR);
        }
        Ok(Self(url))
    }
}

impl fmt::Display for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let authority = &self.0[..url::Position::AfterPort];
        if self.0.port().is_some() {
            f.write_str(authority)
        } else {
            write!(f, "{authority}:80")
        }
    }
}

impl ProxyUrl {
    pub fn as_url(&self) -> &Url {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_display_preserves_explicit_ports_and_ipv6_brackets() -> Result<(), &'static str> {
        for (input, expected) in [
            ("socks5://localhost:1080", "socks5://localhost:1080"),
            ("socks5h://[::1]:1080", "socks5h://[::1]:1080"),
            ("PROXY.example:80", "http://proxy.example:80"),
            ("http://[2001:db8::1]:80/", "http://[2001:db8::1]:80"),
            ("http://[2001:db8::1]:3128/", "http://[2001:db8::1]:3128"),
            ("socks5://测试.example:1080", "socks5://xn--0zwm56d.example:1080"),
        ] {
            let proxy: ProxyUrl = input.parse()?;
            assert_eq!(proxy.to_string(), expected);
        }
        Ok(())
    }

    #[test]
    fn cache_limit_defaults_only_when_missing() {
        let prefs: NetworkPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.cache_max_bytes, 512 * 1024 * 1024);
        for limit in [0, 256 * 1024 * 1024] {
            let saved = serde_json::json!({ "cache_max_bytes": limit });
            assert_eq!(serde_json::from_value::<NetworkPrefs>(saved).unwrap().cache_max_bytes, limit);
        }
    }

    #[test]
    fn proxy_modes_preserve_existing_settings() {
        for (json, mode) in [
            ("{}", ProxyMode::System),
            (r#"{"proxy":null}"#, ProxyMode::System),
            (r#"{"proxy":"direct"}"#, ProxyMode::Direct),
            (
                r#"{"proxy":"http://127.0.0.1:7890"}"#,
                ProxyMode::Manual("127.0.0.1:7890".parse().unwrap()),
            ),
        ] {
            let prefs: NetworkPrefs = serde_json::from_str(json).unwrap();
            assert_eq!(prefs.proxy, mode);
            let saved = serde_json::to_string(&prefs).unwrap();
            assert_eq!(serde_json::from_str::<NetworkPrefs>(&saved).unwrap().proxy, mode);
        }
        for invalid in [
            "socks5://host",
            "socks4://host:80",
            "http://user@host:80",
            "host:0",
            "socks5://\u{e}:1",
            "socks5://foo<bar:1080",
            "socks5://127.0.0.1:+1080",
        ] {
            assert!(invalid.parse::<ProxyUrl>().is_err(), "{invalid:?}");
        }
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        fn priority_strategy() -> impl Strategy<Value = Priority> {
            prop_oneof![
                Just(Priority::Background),
                Just(Priority::Cover),
                Just(Priority::Interactive),
                Just(Priority::Playback),
            ]
        }

        fn proxy_input_strategy() -> impl Strategy<Value = String> {
            let scheme = prop_oneof![
                Just(""),
                Just("http://"),
                Just("https://"),
                Just("socks5://"),
                Just("socks5h://"),
                Just("socks4://"),
                Just("ftp://"),
            ];
            let userinfo = prop_oneof![Just(""), Just("user@"), Just("u:p@")];
            let host = prop_oneof![
                Just("localhost"),
                Just("proxy.example.com"),
                Just("127.0.0.1"),
                Just("[::1]"),
                Just("[2001:db8::1]"),
                Just("::1"),
                Just(""),
                Just("a/b"),
                Just("a?b"),
                Just("a#b"),
                Just("a%20b"),
            ];
            let port = prop_oneof![
                Just(""),
                Just(":0"),
                Just(":80"),
                Just(":443"),
                Just(":1080"),
                Just(":65535"),
                Just(":65536"),
                Just(":-1"),
                Just(":abc"),
            ];
            let tail = prop_oneof![Just(""), Just("/"), Just("/path")];
            prop_oneof![
                (scheme, userinfo, host, port, tail)
                    .prop_map(|(s, u, h, p, t)| format!("{s}{u}{h}{p}{t}")),
                (
                    prop_oneof![Just("http"), Just("socks5"), Just("socks5h")],
                    ".{1,12}",
                    1u16..=u16::MAX,
                )
                    .prop_map(|(s, h, p)| format!("{s}://{h}:{p}")),
                ".*",
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn proxy_url_enforces_invariants_and_round_trips(input in proxy_input_strategy()) {
                if let Ok(proxy) = input.parse::<ProxyUrl>() {
                    let url = proxy.as_url();
                    prop_assert!(matches!(url.scheme(), "http" | "socks5" | "socks5h"));
                    prop_assert!(url.username().is_empty());
                    prop_assert!(url.password().is_none());
                    prop_assert!(url.host().is_some());
                    prop_assert!(url.port_or_known_default().is_some_and(|port| port != 0));
                    let serialized = proxy.to_string();
                    let reparsed = serialized.parse::<ProxyUrl>();
                    prop_assert_eq!(reparsed, Ok(proxy));
                }
            }

            #[test]
            fn valid_proxy_endpoints_always_round_trip(
                scheme in prop_oneof![Just("http"), Just("socks5"), Just("socks5h")],
                host in prop_oneof![
                    Just("localhost".to_owned()),
                    Just("127.0.0.1".to_owned()),
                    Just("[::1]".to_owned()),
                    "[a-z]{1,8}\\.[a-z]{2,4}",
                ],
                port in 1u16..=u16::MAX,
            ) {
                let raw = format!("{scheme}://{host}:{port}");
                let proxy: ProxyUrl = raw.parse().unwrap();
                let displayed = proxy.to_string();
                prop_assert_eq!(displayed.parse::<ProxyUrl>(), Ok(proxy.clone()));
                let mode = ProxyMode::Manual(proxy);
                let json = serde_json::to_string(&mode).unwrap();
                prop_assert_eq!(serde_json::from_str::<ProxyMode>(&json).unwrap(), mode);
            }

            #[test]
            fn read_scope_promotion_is_monotonic_and_notifies_on_changes(
                initial in priority_strategy(),
                steps in prop::collection::vec(
                    prop_oneof![
                        priority_strategy().prop_map(Some),
                        Just(None),
                    ],
                    0..=24,
                ),
            ) {
                let scope = ReadScope::default();
                let ctx = scope.context(initial);
                let (tx, rx) = async_channel::bounded(1);
                ctx.notify_on_change(&tx);
                let mut prev_effective = ctx.effective_priority();
                prop_assert_eq!(prev_effective, initial);
                let mut highest_promoted = Priority::Background;
                let mut cancelled = false;
                for step in steps {
                    match step {
                        Some(p) => {
                            let should_notify = (p as u8) > (highest_promoted as u8);
                            scope.promote(p);
                            if should_notify {
                                highest_promoted = p;
                                prop_assert!(rx.try_recv().is_ok());
                            } else {
                                prop_assert!(rx.try_recv().is_err());
                            }
                            let now_effective = ctx.effective_priority();
                            prop_assert!(now_effective >= prev_effective);
                            prop_assert_eq!(now_effective, initial.max(highest_promoted));
                            prev_effective = now_effective;
                        }
                        None => {
                            let first_cancel = !cancelled;
                            scope.cancel();
                            cancelled = true;
                            prop_assert!(ctx.cancelled());
                            prop_assert_eq!(rx.try_recv().is_ok(), first_cancel);
                        }
                    }
                }
                drop(scope);
                prop_assert!(ctx.cancelled());
            }
        }
    }

    #[test]
    fn child_scope_propagates_parent_cancellation_and_promotion_without_cancelling_parent() {
        let parent_scope = ReadScope::default();
        let parent_ctx = parent_scope.context(Priority::Background);
        let child_scope = parent_ctx.child_scope();
        let child_ctx = child_scope.context(parent_ctx.priority);
        let (tx, rx) = async_channel::bounded(4);
        child_ctx.notify_on_change(&tx);

        assert_eq!(child_ctx.effective_priority(), Priority::Background);
        parent_scope.promote(Priority::Interactive);
        assert_eq!(child_ctx.effective_priority(), Priority::Interactive);
        assert!(rx.try_recv().is_ok());

        child_scope.cancel();
        assert!(child_ctx.cancelled());
        assert!(!parent_ctx.cancelled());
        assert!(rx.try_recv().is_ok());

        let second_child_scope = parent_ctx.child_scope();
        let second_child_ctx = second_child_scope.context(parent_ctx.priority);
        let (tx2, rx2) = async_channel::bounded(4);
        second_child_ctx.notify_on_change(&tx2);
        parent_scope.cancel();
        assert!(second_child_ctx.cancelled());
        assert!(rx2.try_recv().is_ok());
    }
}
