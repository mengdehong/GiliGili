use std::{
    io::{self, Read, Write},
    time::{SystemTime, UNIX_EPOCH},
};

use app_core::accounts::auth::{CaptchaChallenge, CaptchaProof, geetest_parameter};
use async_process::Stdio;
use futures_util::io::AsyncWriteExt;
use serde::{Deserialize, Serialize};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::WindowBuilder,
};
use uuid::Uuid;
use wry::{NewWindowResponse, PermissionResponse, WebViewBuilder};

use super::{Entry, RESULT_ERROR, WEBVIEW_ERROR, WEBVIEW_VERSION_ERROR, spawn_window};

const PAGE_ERROR: i32 = 14;
const MESSAGE_LIMIT: usize = 4096;
const PAGE_URL: &str = "about:blank";

#[derive(Deserialize, Serialize)]
struct Answer {
    geetest_challenge: String,
    geetest_validate: String,
    geetest_seccode: String,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum CaptchaEvent {
    Solved { answer: Answer },
    Cancelled,
    Failed,
}

#[derive(Deserialize)]
struct PageMessage {
    nonce: String,
    #[serde(flatten)]
    event: CaptchaEvent,
}

pub async fn verify_captcha(challenge: CaptchaChallenge) -> Result<Option<CaptchaProof>, String> {
    let args = serde_json::to_vec(&(challenge.gt(), challenge.challenge()))
        .map_err(|_| "验证参数无效。".to_owned())?;
    let mut child = spawn_window(Entry::Captcha, Stdio::piped())?;
    let mut input = child.stdin.take().ok_or("无法写入验证窗口。")?;
    input
        .write_all(&args)
        .await
        .map_err(|_| "无法写入验证窗口。")?;
    drop(input);
    let output = child.output().await.map_err(|_| "无法读取验证码结果。")?;
    match output.status.code() {
        Some(0) if output.stdout.is_empty() => Ok(None),
        Some(0) if output.stdout.len() <= MESSAGE_LIMIT => {
            let answer: Answer =
                serde_json::from_slice(&output.stdout).map_err(|_| "验证结果格式无效。")?;
            challenge
                .solve(
                    answer.geetest_challenge,
                    answer.geetest_validate,
                    answer.geetest_seccode,
                )
                .map(Some)
                .map_err(|error| error.to_string())
        }
        Some(WEBVIEW_ERROR) => Err("无法打开极验窗口。请确认系统网页视图可用。".into()),
        Some(WEBVIEW_VERSION_ERROR) => Err("极验窗口需要较新的 Microsoft Edge WebView2。".into()),
        Some(PAGE_ERROR) => Err("极验加载失败，请重试。".into()),
        _ => Err("无法读取验证码结果，请重试。".into()),
    }
}

pub(super) fn run_window() -> i32 {
    let Ok((gt, challenge)) =
        serde_json::from_reader::<_, (String, String)>(io::stdin().take(1024))
    else {
        return RESULT_ERROR;
    };
    if !geetest_parameter(&gt) || !geetest_parameter(&challenge) {
        return RESULT_ERROR;
    }
    let Ok(mut events) =
        std::panic::catch_unwind(|| EventLoopBuilder::<CaptchaEvent>::with_user_event().build())
    else {
        return WEBVIEW_ERROR;
    };
    let Ok(window) = WindowBuilder::new()
        .with_title("哔哩哔哩安全验证")
        .with_inner_size(LogicalSize::new(460, 560))
        .build(&events)
    else {
        return WEBVIEW_ERROR;
    };
    let proxy = events.create_proxy();
    let nonce = Uuid::new_v4().simple().to_string();
    let builder = WebViewBuilder::new()
        .with_html(captcha_page(&gt, &challenge, &nonce))
        .with_incognito(true)
        .with_devtools(false)
        .with_general_autofill_enabled(false)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_navigation_handler(|destination| destination == PAGE_URL)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |request| {
            if request.uri() != PAGE_URL || request.body().len() > MESSAGE_LIMIT {
                return;
            }
            if let Ok(message) = serde_json::from_str::<PageMessage>(request.body())
                && message.nonce == nonce
            {
                let _ = proxy.send_event(message.event);
            }
        });
    let Ok(_webview) = crate::webview::build(&window, builder) else {
        return WEBVIEW_ERROR;
    };

    events.run_return(|event, _, control_flow| {
        if matches!(*control_flow, ControlFlow::ExitWithCode(_)) {
            return;
        }
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested | WindowEvent::Destroyed,
                ..
            }
            | Event::UserEvent(CaptchaEvent::Cancelled) => *control_flow = ControlFlow::Exit,
            Event::UserEvent(CaptchaEvent::Failed) => {
                *control_flow = ControlFlow::ExitWithCode(PAGE_ERROR);
            }
            Event::UserEvent(CaptchaEvent::Solved { answer }) => {
                let mut stdout = io::stdout().lock();
                *control_flow = if serde_json::to_writer(&mut stdout, &answer).is_ok()
                    && stdout.flush().is_ok()
                {
                    ControlFlow::Exit
                } else {
                    ControlFlow::ExitWithCode(RESULT_ERROR)
                };
            }
            _ => {}
        }
    })
}

fn captcha_page(gt: &str, challenge: &str, nonce: &str) -> String {
    let callback_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        r#"<!doctype html>
<html lang="zh-CN">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline' https://*.geetest.com; connect-src https://*.geetest.com; style-src 'unsafe-inline' https://*.geetest.com; img-src data: blob: https://*.geetest.com; font-src https://*.geetest.com; frame-src https://*.geetest.com; base-uri 'none'; form-action 'none'">
<title>哔哩哔哩安全验证</title>
<style>body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; font: 16px system-ui, sans-serif; }}</style>
<p id="status">正在加载安全验证…</p>
<script>
const send = (event, answer) => window.ipc.postMessage(JSON.stringify({{nonce: "{nonce}", event, answer}}));
const fail = () => send("failed");
const timer = setTimeout(fail, 20000);
let config;
let captcha;
function start() {{
    if (!config || typeof Geetest !== "function" || captcha) return;
    try {{
        captcha = Geetest(Object.assign({{gt: "{gt}", challenge: "{challenge}", offline: false, new_captcha: true, product: "bind", width: "100%", https: true, protocol: "https://"}}, config));
        captcha.onSuccess(() => send("solved", captcha.getValidate()));
        captcha.onError(fail);
        captcha.onClose(() => send("cancelled"));
        captcha.onReady(() => {{
            clearTimeout(timer);
            document.getElementById("status").textContent = "请完成安全验证";
            captcha.verify();
        }});
    }} catch (_) {{
        fail();
    }}
}}
function geetest_{callback_id}(response) {{
    if (!response || response.status !== "success") return fail();
    config = response.data;
    start();
}}
</script>
<script src="https://static.geetest.com/static/js/fullpage.0.0.0.js" onload="start()" onerror="fail()"></script>
<script src="https://api.geetest.com/gettype.php?gt={gt}&amp;callback=geetest_{callback_id}" onerror="fail()"></script>
</html>"#
    )
}
