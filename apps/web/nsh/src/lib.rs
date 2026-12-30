pub mod live;
mod live_sessions;
pub mod store;

use std::sync::Arc;

use app_core::{Application, Repositories};
use giligili_demo::{DEFAULT_MEDIA_BASE_URL, DemoBackend, DemoConfig};
use nsh_client::{Client, InlineExecutor, NoopDiagnostics, Runtime, preferences::Preferences};
use nsh_core::element::{Appearance, Root};
use serde_json::Value;

use crate::{live::build_live_application, store::BrowserLocalStore};

pub use giligili_demo;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn __nsh_random_fill(ptr: *mut u8, len: usize) -> i32;
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    ptr: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    if unsafe { __nsh_random_fill(ptr, len) } == 0 {
        Ok(())
    } else {
        Err(getrandom::Error::UNSUPPORTED)
    }
}

struct AppRepositories(Application);

impl Repositories for AppRepositories {
    fn accounts(&self) -> Result<Box<dyn app_core::accounts::Accounts>, String> {
        self.0.accounts()
    }

    fn history(&self) -> Result<Box<dyn app_core::history::History>, String> {
        self.0.history()
    }
}

fn string_param<'a>(params: &'a Value, keys: &[&str], fallback: &'a str) -> &'a str {
    for key in keys {
        if let Some(val) = params.get(*key).and_then(Value::as_str) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    fallback
}

pub fn build_web_client(params: &Value) -> Result<Client, String> {
    let mode = string_param(params, &["mode"], "demo");
    let is_live = mode.eq_ignore_ascii_case("live");
    let scope = string_param(
        params,
        &["storage_scope", "storageScope"],
        if is_live { "live" } else { "demo" },
    );
    let store = Arc::new(BrowserLocalStore::new(scope));

    let app = if is_live {
        let api_base = string_param(params, &["api_base_url", "apiBaseUrl"], "/bili-api");
        let media_base = string_param(params, &["media_base_url", "mediaBaseUrl"], "/bili-media");
        nsh_client::catalog::set_trusted_image_base(Some(media_base));
        build_live_application(api_base.to_owned(), media_base.to_owned(), store.clone())
    } else {
        let media_base =
            string_param(params, &["media_base_url", "mediaBaseUrl"], DEFAULT_MEDIA_BASE_URL);
        nsh_client::catalog::set_trusted_image_base(Some(media_base));
        let signed_in = params
            .get("signed_in")
            .or_else(|| params.get("signedIn"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        DemoBackend::new(DemoConfig::new(media_base).with_signed_in(signed_in)).application()
    };

    let repos = AppRepositories(app.clone());
    let mut preferences = Preferences::load_with(store.as_ref(), &repos).unwrap_or_default();
    if let Some(theme) = params.get("theme").and_then(Value::as_str) {
        use nsh_client::preferences::appearance::AppearanceMode;
        match theme.trim().to_ascii_lowercase().as_str() {
            "light" => preferences.appearance.mode = AppearanceMode::Light,
            "dark" => preferences.appearance.mode = AppearanceMode::Dark,
            "system" => preferences.appearance.mode = AppearanceMode::System,
            _ => {}
        }
    }
    Ok(Client::new(Runtime {
        executor: Arc::new(InlineExecutor::new(app.clone())),
        app,
        preferences,
        store,
        downloads: None,
        exporter: None,
        diagnostics: Arc::new(NoopDiagnostics),
        updater: None,
    }))
}

pub fn web_root() -> Root {
    ui_nsh::set_bootstrap(|req| Box::pin(async move { build_web_client(&req.params) }));
    Root::of::<ui_nsh::App>()
        .app_id("io.github.giligili.web")
        .links(ui_nsh::incoming_links())
        .appearance(Appearance::Dark)
}

#[cfg(target_arch = "wasm32")]
nsh_platform_web::rust_app!(vec![nsh_base::registry_of([])], web_root());

#[cfg(not(target_arch = "wasm32"))]
use nsh_base as _;
