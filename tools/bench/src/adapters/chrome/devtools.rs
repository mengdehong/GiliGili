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
    pub width: u32,
    pub height: u32,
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

    fn attach(&mut self, target: &str) -> Result<Page> {
        let answer =
            self.request(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }))?;
        Ok(Page(
            answer["sessionId"]
                .as_str()
                .context("missing Chrome page session")?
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
            "(() => {{ const v = document.querySelector('#bilibili-player video, .bpx-player-video-wrap video') || document.querySelector('video'); if (!v) return null; {action} if (!v.videoWidth || !v.videoHeight) return null; return {{ time: v.currentTime, paused: v.paused, width: v.videoWidth, height: v.videoHeight }}; }})()"
        );
        let answer = self.evaluate(page, &expression, attempt_play, false)?;
        serde_json::from_value(answer)
            .map_err(|_| anyhow::anyhow!("invalid Chrome playback observation"))
    }

    pub fn prefer_high_quality(&mut self, page: &Page) -> Result<()> {
        let point = self.evaluate(
            page,
            r#"(() => {
            if (location.origin !== 'https://www.bilibili.com') return null;
            const control = document.querySelector('.bpx-player-ctrl-quality');
            const r = control?.getBoundingClientRect();
            if (!r || r.width < 1 || r.height < 1) return null;
            return [r.x + r.width / 2, r.y + r.height / 2];
        })()"#,
            false,
            false,
        )?;
        let Ok([x, y]) = serde_json::from_value::<[f64; 2]>(point) else {
            return Ok(());
        };
        self.request(
            Some(page),
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y }),
        )?;
        for _ in 0..6 {
            let selected = self.evaluate(page, r#"(() => {
                const candidates = [...document.querySelectorAll('.bpx-player-ctrl-quality-menu-item')];
                const score = option => /4K|2160/i.test(option.textContent) ? 2 : /1080/i.test(option.textContent) ? 1 : 0;
                const match = candidates.filter(option => {
                    const r = option.getBoundingClientRect();
                    return score(option) > 0 && r.width > 0 && r.height > 0 && r.x >= 0 && r.y >= 0
                        && option.checkVisibility({checkOpacity: true, checkVisibilityCSS: true})
                        && !option.matches('[aria-disabled=true], .bpx-state-disabled')
                        && !option.querySelector('.bpx-player-ctrl-quality-badge-needlogin, .bpx-player-ctrl-quality-badge-bigvip');
                }).sort((a, b) => score(b) - score(a))[0];
                if (!match) return false;
                if (!match.classList.contains('bpx-state-active')) match.click();
                return true;
            })()"#, true, false)?;
            if selected.as_bool() == Some(true) {
                break;
            }
            thread::sleep(Duration::from_millis(80));
        }
        Ok(())
    }

    pub fn page_ready(&mut self, page: &Page) -> Result<bool> {
        let value = self.evaluate(page, "document.readyState !== 'loading' && document.body !== null && location.protocol === 'https:'", false, false)?;
        Ok(value.as_bool() == Some(true))
    }

    pub fn web_logged_in(&mut self, page: &Page) -> Result<Option<bool>> {
        let value = self.evaluate(
            page,
            r#"(async () => {
            if (location.origin !== 'https://www.bilibili.com') return null;
            try {
                const response = await fetch('https://api.bilibili.com/x/web-interface/nav', {
                    credentials: 'include', cache: 'no-store', signal: AbortSignal.timeout(2500)
                });
                const answer = await response.json();
                if (typeof answer?.data?.isLogin === 'boolean') return answer.data.isLogin;
                if (answer?.code === -101) return false;
            } catch {}
            if (document.querySelector('.header-login-entry, .login-entry')) return false;
            return null;
        })()"#,
            false,
            true,
        )?;
        Ok(value.as_bool())
    }

    fn evaluate(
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
