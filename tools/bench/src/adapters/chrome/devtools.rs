use super::cookies::Cookies;
use crate::platform::macos::{interrupted, native::host_clock_ns};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::Command,
    thread,
    time::{Duration, Instant},
};

const IO_TIMEOUT: Duration = Duration::from_millis(200);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

pub struct Browser {
    channel: BufReader<UnixStream>,
    sequence: u64,
}

#[derive(Clone)]
pub struct Page(String);

#[derive(Deserialize)]
struct Target {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "targetId")]
    id: String,
    url: String,
}

#[derive(Debug, Deserialize)]
pub struct VideoState {
    pub time: f64,
    pub paused: bool,
    #[serde(default)]
    pub seeking: bool,
    pub width: u32,
    pub height: u32,
    pub quality: Option<u16>,
    pub buffered_ahead: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Default)]
pub struct WebAccount {
    pub logged_in: Option<bool>,
    pub premium: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct QualityOption {
    pub code: u16,
    pub disabled: bool,
    pub premium: bool,
}

impl Browser {
    pub fn prepare(command: &mut Command) -> Result<Self> {
        let (parent, child) = UnixStream::pair()?;
        parent.set_read_timeout(Some(IO_TIMEOUT))?;
        parent.set_write_timeout(Some(IO_TIMEOUT))?;
        let channel = unsafe { libc::fcntl(child.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
        if channel < 0 {
            return Err(io::Error::last_os_error()).context("reserve Chrome DevTools descriptors");
        }
        let channel = unsafe { OwnedFd::from_raw_fd(channel) };
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(channel.as_raw_fd(), 3) < 0 || libc::dup2(channel.as_raw_fd(), 4) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(Self { channel: BufReader::new(parent), sequence: 0 })
    }

    pub fn page(&mut self, initial_url: &str) -> Result<Page> {
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        loop {
            let response = self.request(None, "Target.getTargets", json!({}))?;
            let targets: Vec<Target> = serde_json::from_value(response["targetInfos"].clone())
                .map_err(|_| anyhow::anyhow!("invalid Chrome target list"))?;
            if let Some(target) = targets
                .into_iter()
                .find(|t| t.kind == "page" && matches_page(&t.url, initial_url))
            {
                return self.attach(&target.id);
            }
            ensure!(Instant::now() < deadline, "Chrome did not open the expected initial page");
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn active_player_page(&mut self) -> Result<Page> {
        let deadline = Instant::now() + NAVIGATION_TIMEOUT;
        let mut candidates = Vec::<(String, Page)>::new();
        loop {
            let response = self.request(None, "Target.getTargets", json!({}))?;
            let targets: Vec<Target> = serde_json::from_value(response["targetInfos"].clone())
                .map_err(|_| anyhow::anyhow!("invalid DevTools target list"))?;
            candidates.retain(|(id, _)| targets.iter().any(|target| target.id == *id));
            for target in targets
                .into_iter()
                .filter(|target| matches!(target.kind.as_str(), "page" | "webview"))
            {
                if !candidates.iter().any(|(id, _)| id == &target.id)
                    && let Ok(page) = self.attach(&target.id)
                {
                    candidates.push((target.id, page));
                }
            }
            for (_, page) in &candidates {
                if self.evaluate(page, "Boolean(document.querySelector('.bpx-player-ctrl-quality') && [...document.querySelectorAll('video')].some(v => v.videoWidth && v.videoHeight))", false, false).ok().and_then(|value| value.as_bool()) == Some(true) {
                    return Ok(Page(page.0.clone()));
                }
            }
            ensure!(Instant::now() < deadline, "official client did not expose its video page");
            thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn desktop_logged_in(&mut self, page: &Page) -> Result<Option<bool>> {
        let value = self.evaluate(page, r#"(() => {
            for (const root of document.querySelectorAll('[data-v-app], #app')) {
                const account = root.__vue_app__?.config.globalProperties.$pinia?.state.value.UserInfoStore?.userInfo;
                if (typeof account?.isLogin === 'boolean') return account.isLogin;
            }
            return null;
        })()"#, false, false)?;
        Ok(value.as_bool())
    }

    pub fn open_desktop_video(&mut self, bvid: &str, title: &str) -> Result<()> {
        let bvid = serde_json::to_string(bvid)?;
        let title = serde_json::to_string(title)?;
        let search = format!(
            r#"(() => {{
            const options = Array.from(document.querySelectorAll('input'));
            const input = options.find(i => i.getClientRects().length && (i.closest('.header_search--input, .header_search--ipt, .page_searchbox--input') || /搜索|search/i.test(i.placeholder)));
            if (!input) return false;
            input.focus();
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, {bvid});
            input.dispatchEvent(new Event('input', {{ bubbles: true }}));
            return true;
        }})()"#
        );
        let targets = self.request(None, "Target.getTargets", json!({}))?;
        let targets: Vec<Target> = serde_json::from_value(targets["targetInfos"].clone())
            .map_err(|_| anyhow::anyhow!("invalid DevTools target list"))?;
        let mut search_page = None;
        for target in targets.into_iter().filter(|t| t.kind == "page") {
            if let Ok(page) = self.attach(&target.id)
                && self.evaluate(&page, &search, true, false)?.as_bool() == Some(true)
            {
                search_page = Some(page);
                break;
            }
        }
        let page = search_page.context("official client search control did not appear")?;
        thread::sleep(Duration::from_millis(220));
        for kind in ["keyDown", "keyUp"] {
            self.request(
                Some(&page),
                "Input.dispatchKeyEvent",
                json!({
                    "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13
                }),
            )?;
        }
        let pick = format!(
            r#"(() => {{
            const normalize = text => text?.replace(/\s+/g, ' ').trim();
            const title = normalize({title});
            const body = document.querySelector('.app_search--content, .search-page-wrapper') || document.body;
            const all = Array.from(body.querySelectorAll('a[href], [title], h2, h3, h4, p, span'));
            const visible = el => el.getClientRects().length && el.getBoundingClientRect().width > 0;
            const exact = all.find(el => visible(el) && el.matches('a[href]') && el.getAttribute('href')?.includes({bvid}));
            const titled = all.find(el => visible(el) && (normalize(el.title) === title || normalize(el.textContent) === title));
            const node = exact || (titled && (titled.closest('a, button, [role=button], .app_video--rec-card') || titled));
            if (!node) return false;
            node.click();
            return true;
        }})()"#
        );
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if self.evaluate(&page, &pick, true, false)?.as_bool() == Some(true) {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "official client search did not expose the exact BV result"
            );
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn attach(&mut self, target: &str) -> Result<Page> {
        let answer =
            self.request(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }))?;
        Ok(Page(
            answer["sessionId"]
                .as_str()
                .context("missing DevTools page session")?
                .into(),
        ))
    }

    pub fn open_with_cookies(&mut self, url: &str, cookies: &Cookies) -> Result<()> {
        let url = super::startup_url(Some(url), true)?;
        let page = self.page("about:blank")?;
        self.request(Some(&page), "Network.setCookies", json!({ "cookies": cookies.entries() }))
            .map_err(|_| anyhow::anyhow!("Chrome could not import the supplied Bilibili cookies"))?;
        self.navigate(&page, url.as_str())?;
        Ok(())
    }

    pub fn navigate(&mut self, page: &Page, url: &str) -> Result<u64> {
        let method = "Page.navigate";
        let (id, t0) = self.send(Some(page), method, json!({ "url": url }))?;
        let answer = self.receive(id, method, NAVIGATION_TIMEOUT)?;
        ensure!(
            answer["errorText"].is_null() && answer["isDownload"].as_bool() != Some(true),
            "Chrome navigation failed"
        );
        Ok(t0)
    }

    pub fn video_state(&mut self, page: &Page, attempt_play: bool) -> Result<Option<VideoState>> {
        let action = if attempt_play {
            "if (v.paused) v.play().catch(() => {});"
        } else {
            ""
        };
        let expression = format!(
            r#"(() => {{
            const videos = Array.from(document.querySelectorAll('#bilibili-player video, .bpx-player-video-wrap video'));
            const area = v => v.getClientRects().length ? v.clientWidth * v.clientHeight : 0;
            const v = videos.sort((a, b) => area(b) - area(a) || Number(a.paused) - Number(b.paused))[0] || document.querySelector('video');
            if (!v) return null;
            {action}
            if (!v.videoWidth || !v.videoHeight) return null;
            const item = document.querySelector('.bpx-player-ctrl-quality-menu-item.bpx-state-active');
            const value = Number(item?.dataset.value);
            let ahead = 0;
            for (let i = 0; i < v.buffered.length; i++) {{
                if (v.buffered.start(i) <= v.currentTime && v.currentTime <= v.buffered.end(i)) {{
                    ahead = v.buffered.end(i) - v.currentTime;
                    break;
                }}
            }}
            return {{ time: v.currentTime, paused: v.paused, seeking: v.seeking, width: v.videoWidth, height: v.videoHeight,
                quality: Number.isInteger(value) && value > 0 && value < 256 ? value : null, buffered_ahead: ahead }};
        }})()"#
        );
        let answer = self.evaluate(page, &expression, attempt_play, false)?;
        serde_json::from_value(answer)
            .map_err(|_| anyhow::anyhow!("invalid Chrome playback observation"))
    }

    pub(crate) fn click_point(&mut self, page: &Page, x: f64, y: f64) -> Result<()> {
        self.request(
            Some(page),
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y }),
        )?;
        for event in ["mousePressed", "mouseReleased"] {
            self.request(
                Some(page),
                "Input.dispatchMouseEvent",
                json!({
                    "type": event, "x": x, "y": y, "button": "left", "clickCount": 1
                }),
            )?;
        }
        Ok(())
    }

    fn reveal_quality_menu(&mut self, page: &Page) -> Result<bool> {
        let point = self.evaluate(
            page,
            r#"(() => {
            const rect = document.querySelector('.bpx-player-ctrl-quality')?.getBoundingClientRect();
            if (!rect || rect.width < 1 || rect.height < 1) return null;
            return [rect.x + rect.width / 2, rect.y + rect.height / 2];
        })()"#,
            false,
            false,
        )?;
        let Ok([x, y]) = serde_json::from_value::<[f64; 2]>(point) else {
            return Ok(false);
        };
        self.request(
            Some(page),
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y }),
        )?;
        Ok(true)
    }

    pub fn quality_options(&mut self, page: &Page) -> Result<Vec<QualityOption>> {
        self.reveal_quality_menu(page)?;
        let options = self.evaluate(page, r#"(() => {
            return Array.from(document.querySelectorAll('.bpx-player-ctrl-quality-menu-item[data-value]'), option => ({
                code: Number(option.dataset.value),
                disabled: option.matches('[aria-disabled=true], .bpx-state-disabled') ||
                    Boolean(option.querySelector('.bpx-player-ctrl-quality-badge-needlogin')),
                premium: Boolean(option.querySelector('.bpx-player-ctrl-quality-badge-bigvip')),
            })).filter(option => Number.isInteger(option.code) && option.code > 0 && option.code < 256);
        })()"#, false, false)?;
        serde_json::from_value(options)
            .map_err(|_| anyhow::anyhow!("invalid Chrome quality menu observation"))
    }

    pub fn select_quality(&mut self, page: &Page, code: u16) -> Result<bool> {
        self.reveal_quality_menu(page)?;
        let option = format!(".bpx-player-ctrl-quality-menu-item[data-value=\"{code}\"]");
        let option = serde_json::to_string(&option)?;
        let locate = format!(
            r#"(() => {{
            const option = document.querySelector({option});
            if (!option || option.matches('[aria-disabled=true], .bpx-state-disabled') ||
                option.querySelector('.bpx-player-ctrl-quality-badge-needlogin')) return null;
            const r = option.getBoundingClientRect();
            const x = r.x + r.width / 2, y = r.y + r.height / 2;
            return r.width > 0 && r.height > 0 && option.contains(document.elementFromPoint(x, y)) ? [x, y] : null;
        }})()"#
        );
        for _ in 0..6 {
            if let Ok([x, y]) =
                serde_json::from_value::<[f64; 2]>(self.evaluate(page, &locate, false, false)?)
            {
                for kind in ["mousePressed", "mouseReleased"] {
                    self.request(
                        Some(page),
                        "Input.dispatchMouseEvent",
                        json!({
                            "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1
                        }),
                    )?;
                }
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(80));
        }
        let expression = format!(
            r#"(() => {{
            const option = document.querySelector({option});
            if (!option || option.matches('[aria-disabled=true], .bpx-state-disabled') ||
                option.querySelector('.bpx-player-ctrl-quality-badge-needlogin')) return false;
            if (option.classList.contains('bpx-state-active')) return true;
            option.click();
            return true;
        }})()"#
        );
        for _ in 0..8 {
            if self.evaluate(page, &expression, true, false)?.as_bool() == Some(true) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(90));
        }
        Ok(false)
    }

    pub fn page_ready(&mut self, page: &Page) -> Result<bool> {
        let value = self.evaluate(page, "document.readyState !== 'loading' && document.body !== null && location.protocol === 'https:'", false, false)?;
        Ok(value.as_bool() == Some(true))
    }

    pub fn web_logged_in(&mut self, page: &Page) -> Result<Option<bool>> {
        Ok(self.web_account(page)?.logged_in)
    }

    pub fn web_account(&mut self, page: &Page) -> Result<WebAccount> {
        let value = self.evaluate(page, r#"(async () => {
            if (location.origin !== 'https://www.bilibili.com') return {};
            try {
                const response = await fetch('https://api.bilibili.com/x/web-interface/nav', {
                    credentials: 'include', cache: 'no-store', signal: AbortSignal.timeout(2500)
                });
                const answer = await response.json();
                if (typeof answer?.data?.isLogin === 'boolean') {
                    const vip = answer.data.vip?.status ?? answer.data.vipStatus;
                    return { logged_in: answer.data.isLogin, premium: typeof vip === 'number' ? vip === 1 : null };
                }
                if (answer?.code === -101) return { logged_in: false };
            } catch {}
            if (document.querySelector('.header-login-entry, .login-entry')) return { logged_in: false };
            return {};
        })()"#, false, true)?;
        serde_json::from_value(value).map_err(|_| anyhow::anyhow!("invalid Chrome login observation"))
    }

    pub fn fullscreen_video(&mut self, page: &Page) -> Result<()> {
        let activated = self.evaluate(
            page,
            r#"(async () => {
                const decoded = [...document.querySelectorAll('video')]
                    .filter(video => video.videoWidth > 0);
                const video = decoded.find(video => !video.paused) ?? decoded[0];
                if (!video) return false;
                await video.requestFullscreen();
                return document.fullscreenElement === video;
            })()"#,
            true,
            true,
        )?;
        ensure!(activated.as_bool() == Some(true), "Chrome did not enter video fullscreen");
        Ok(())
    }

    pub(crate) fn evaluate(
        &mut self,
        page: &Page,
        expression: &str,
        gesture: bool,
        await_promise: bool,
    ) -> Result<Value> {
        let mut answer = self.request(Some(page), "Runtime.evaluate", json!({
            "expression": expression, "returnByValue": true, "userGesture": gesture, "awaitPromise": await_promise
        }))?;
        ensure!(answer["exceptionDetails"].is_null(), "Chrome page observation failed");
        Ok(answer["result"]["value"].take())
    }

    pub fn request_close(&mut self) -> Result<()> {
        self.send(None, "Browser.close", json!({})).map(|_| ())
    }

    fn send(&mut self, page: Option<&Page>, method: &str, params: Value) -> Result<(u64, u64)> {
        self.sequence += 1;
        let mut message = json!({ "id": self.sequence, "method": method, "params": params });
        if let Some(page) = page {
            message["sessionId"] = json!(page.0);
        }
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        let sent_at = host_clock_ns();
        self.channel
            .get_mut()
            .write_all(&bytes)
            .with_context(|| format!("send Chrome {method}"))?;
        Ok((self.sequence, sent_at))
    }

    fn request(&mut self, page: Option<&Page>, method: &str, params: Value) -> Result<Value> {
        let (id, _) = self.send(page, method, params)?;
        self.receive(id, method, REQUEST_TIMEOUT)
    }

    fn receive(&mut self, id: u64, method: &str, timeout: Duration) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        let mut bytes = Vec::new();
        loop {
            ensure!(!interrupted(), "benchmark interrupted");
            ensure!(Instant::now() < deadline, "Chrome {method} timed out");
            let data = match self.channel.fill_buf() {
                Ok(data) => data,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(error) => return Err(error).with_context(|| format!("read Chrome {method}")),
            };
            ensure!(!data.is_empty(), "Chrome DevTools pipe closed during {method}");
            let separator = data.iter().position(|&b| b == 0);
            let length = separator.unwrap_or(data.len());
            ensure!(bytes.len() + length <= MAX_MESSAGE_BYTES, "Chrome response is too large");
            bytes.extend_from_slice(&data[..length]);
            self.channel.consume(length + usize::from(separator.is_some()));
            if separator.is_some() {
                let mut response: Value =
                    serde_json::from_slice(&bytes).context("decode Chrome response")?;
                bytes.clear();
                if response["id"].as_u64() == Some(id) {
                    ensure!(
                        response["error"].is_null(),
                        "Chrome {method} rejected ({})",
                        response["error"]["code"].as_i64().unwrap_or_default()
                    );
                    return Ok(response["result"].take());
                }
            }
        }
    }
}

fn matches_page(observed: &str, expected: &str) -> bool {
    if observed == expected {
        return true;
    }
    let (Ok(observed), Ok(expected)) = (url::Url::parse(observed), url::Url::parse(expected)) else {
        return false;
    };
    observed.origin() == expected.origin()
        && observed.path().trim_end_matches('/') == expected.path().trim_end_matches('/')
        && expected
            .query_pairs()
            .all(|pair| observed.query_pairs().any(|candidate| pair == candidate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    #[test]
    fn imports_cookies_before_opening_the_measured_website() -> Result<()> {
        let (client, server) = UnixStream::pair()?;
        let worker = thread::spawn(move || -> Result<()> {
            let mut channel = BufReader::new(server);
            for (index, (method, response)) in [
                (
                    "Target.getTargets",
                    json!({"targetInfos":[{"targetId":"setup","type":"page","url":"about:blank"}]}),
                ),
                ("Target.attachToTarget", json!({"sessionId":"private"})),
                ("Network.setCookies", json!({})),
                ("Page.navigate", json!({"frameId":"website"})),
            ]
            .into_iter()
            .enumerate()
            {
                let mut bytes = Vec::new();
                channel.read_until(0, &mut bytes)?;
                assert_eq!(bytes.pop(), Some(0));
                let request: Value = serde_json::from_slice(&bytes)?;
                assert_eq!(request["method"], method);
                if index == 2 {
                    assert_eq!(request["sessionId"], "private");
                    assert_eq!(request["params"]["cookies"][0]["domain"], ".bilibili.com");
                    assert_eq!(request["params"]["cookies"][0]["value"], "synthetic");
                } else if index == 3 {
                    assert_eq!(request["params"]["url"], super::super::HOME_PAGE);
                }
                serde_json::to_writer(
                    channel.get_mut(),
                    &json!({"id":request["id"],"result":response}),
                )?;
                channel.get_mut().write_all(&[0])?;
            }
            Ok(())
        });
        let mut file = tempfile::NamedTempFile::new()?;
        file.write_all(b"Cookie: fixture=synthetic")?;
        let cookies = Cookies::read(file.path())?;
        client.set_read_timeout(Some(IO_TIMEOUT))?;
        let mut browser = Browser { channel: BufReader::new(client), sequence: 0 };
        browser.open_with_cookies(super::super::HOME_PAGE, &cookies)?;
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("protocol test worker failed"))??;
        Ok(())
    }
}
