mod local;
mod video;

use std::{
    borrow::Cow,
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Once},
};

use giligili_demo::{COVER_COUNT, DEFAULT_MEDIA_BASE_URL, DemoBackend};
use gpui::ApplicationHandle;
use gpui_platform_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use crate::{local::WebLocalData, video::WebVideoBackend};

pub(crate) const VIRTUAL_MEDIA_BASE: &str = "https://demo.giligili.invalid/demo-media";

static FONT_PLEX_REGULAR: &[u8] = include_bytes!("../fonts/IBMPlexSans-Regular-Subset.ttf");
static FONT_PLEX_SEMIBOLD: &[u8] = include_bytes!("../fonts/IBMPlexSans-SemiBold-Subset.ttf");
static FONT_CJK_SYMBOLS: &[u8] = include_bytes!("../fonts/NotoSansCJKsc-Symbols-Subset.ttf");

static CLOCK_INIT: Once = Once::new();

thread_local! {
    static ACTIVE_HANDLE: RefCell<Option<ApplicationHandle>> = const { RefCell::new(None) };
}

fn browser_now_ms() -> f64 {
    let millis = web_sys::window()
        .and_then(|window| window.performance())
        .map_or_else(js_sys::Date::now, |perf| perf.now());
    if millis.is_finite() && millis > 0.0 {
        millis
    } else {
        0.0
    }
}

fn browser_unix_ms() -> f64 {
    let millis = js_sys::Date::now();
    if millis.is_finite() && millis > 0.0 {
        millis
    } else {
        0.0
    }
}

fn ensure_browser_clock() {
    CLOCK_INIT.call_once(|| {
        media_core::time::set_clock(browser_now_ms, browser_unix_ms);
    });
}

fn bundled_fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        Cow::Borrowed(FONT_PLEX_REGULAR),
        Cow::Borrowed(FONT_PLEX_SEMIBOLD),
        Cow::Borrowed(FONT_CJK_SYMBOLS),
    ]
}

async fn fetch_binary(url: &str) -> Option<Arc<[u8]>> {
    let window = web_sys::window()?;
    let response_val = JsFuture::from(window.fetch_with_str(url)).await.ok()?;
    let response: web_sys::Response = response_val.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let buffer_val = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
    let bytes = js_sys::Uint8Array::new(&buffer_val).to_vec();
    (!bytes.is_empty()).then(|| Arc::from(bytes))
}

async fn preload_demo_covers(demo: &DemoBackend, media_base_url: &str) {
    let base = media_base_url.trim_end_matches('/');
    let (done_tx, done_rx) = async_channel::bounded(COVER_COUNT);
    for index in 0..COVER_COUNT {
        let url = format!("{base}/covers/{index}.webp");
        let demo = demo.clone();
        let done_tx = done_tx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(bytes) = fetch_binary(&url).await {
                demo.register_cover_index(index, bytes);
            }
            let _ = done_tx.send(()).await;
        });
    }
    drop(done_tx);
    while done_rx.recv().await.is_ok() {}
}

fn parse_backend_preference(backend: Option<&str>) -> WebBackendPreference {
    match backend {
        Some("webgpu") => WebBackendPreference::WebGpu,
        Some("webgl" | "webgl2") => WebBackendPreference::WebGl,
        _ => WebBackendPreference::Auto,
    }
}

fn parse_initial_dark(theme: Option<&str>) -> Option<bool> {
    match theme {
        Some("dark") => Some(true),
        Some("light") => Some(false),
        _ => None,
    }
}

#[wasm_bindgen]
pub fn boot_gpui_app(
    media_base_url: Option<String>,
    theme: Option<String>,
    backend: Option<String>,
) -> js_sys::Promise {
    ensure_browser_clock();
    gpui_platform_web::init_logging();

    let resolved_media_base = media_base_url
        .map(|raw| raw.trim().to_owned())
        .filter(|trimmed| !trimmed.is_empty())
        .unwrap_or_else(|| DEFAULT_MEDIA_BASE_URL.to_owned());
    let initial_dark = parse_initial_dark(theme.as_deref());
    let backend_pref = parse_backend_preference(backend.as_deref());

    future_to_promise(async move {
        let demo = DemoBackend::with_media_base_url(VIRTUAL_MEDIA_BASE);
        preload_demo_covers(&demo, &resolved_media_base).await;

        let platform = WebPlatform::new_with_backend_and_font_fallback(
            false,
            backend_pref,
            CanvasFontFallback::EmojiAndCjk,
        );
        let http_client = Arc::new(platform.fetch_http_client());
        let app = gpui::Application::with_platform(Rc::new(platform)).with_http_client(http_client);

        let (ready_tx, ready_rx) = async_channel::bounded(1);
        let video_media_base = resolved_media_base.clone();
        let handle = app_ui::run_web(
            app,
            bundled_fonts(),
            initial_dark,
            WebLocalData::default(),
            move |_api| WebVideoBackend::new(video_media_base),
            move |_network| Ok(demo.application()),
            move |_window, _cx| {
                let _ = ready_tx.try_send(());
            },
        );

        ACTIVE_HANDLE.with(|slot| {
            *slot.borrow_mut() = Some(handle);
        });

        let _ = ready_rx.recv().await;
        Ok(JsValue::TRUE)
    })
}

#[wasm_bindgen]
pub fn set_gpui_theme(dark: bool) -> bool {
    ACTIVE_HANDLE.with(|slot| {
        let borrow = slot.borrow();
        let Some(handle) = borrow.as_ref() else {
            return false;
        };
        handle.update(|cx| {
            app_ui::set_web_theme(dark, cx);
        });
        true
    })
}

#[wasm_bindgen]
pub fn dispose_gpui_app() {
    ACTIVE_HANDLE.with(|slot| {
        let _ = slot.borrow_mut().take();
    });
}
