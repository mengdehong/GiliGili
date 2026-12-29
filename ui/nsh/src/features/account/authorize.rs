use std::num::NonZeroU64;

use crate::picker::{Choice, Picker};
use app_core::accounts::Purpose;
use mobile_client::account::{self, AuthorizeError, AuthorizeScene, AuthorizeTarget};
use nsh_core::{
    element::{clipboard_image, clipboard_text, host_call_with},
    host_channel::HostCallOptions,
};
use ui_model::device_login;
use ui_nsh_widgets::{
    controls::{ButtonVariant, button, check_button},
    icons,
    sheet::{modal_backdrop, option_row},
};

use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum AuthorizeStage {
    Entry,
    Scanning,
    Inspecting,
    Ready(AuthorizeScene),
    Submitting(AuthorizeScene),
}

impl AuthorizeStage {
    pub(super) fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Scanning | Self::Inspecting | Self::Submitting(_)
        )
    }

    fn scene(&self) -> Option<&AuthorizeScene> {
        match self {
            Self::Ready(scene) | Self::Submitting(scene) => Some(scene),
            Self::Entry | Self::Scanning | Self::Inspecting => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Authorize {
    pub(super) stage: Signal<AuthorizeStage>,
    selected_account: Signal<Option<NonZeroU64>>,
    transient: Signal<bool>,
    env_index: Signal<Option<usize>>,
    error: Signal<String>,
    pub(super) picking: Signal<bool>,
    picker: Picker,
    feedback: Option<Signal<String>>,
    avatar: Signal<Option<String>>,
    profile: Task,
    work: Task,
}

impl Authorize {
    pub(super) fn new(shell: Shell, feedback: Option<Signal<String>>) -> Self {
        Self {
            stage: signal(AuthorizeStage::Entry),
            selected_account: signal(None),
            transient: signal(false),
            env_index: signal(None),
            error: signal(String::new()),
            picking: signal(false),
            picker: Picker::for_shell(shell),
            feedback,
            avatar: signal(None),
            profile: Task::new(),
            work: Task::new(),
        }
    }

    pub(super) fn is_busy(self) -> bool {
        self.stage.with(AuthorizeStage::is_busy)
    }

    pub(super) fn reset(self) {
        self.work.cancel();
        self.stage.set(AuthorizeStage::Entry);
        self.transient.set(false);
        self.env_index.set(None);
        self.error.set(String::new());
        self.picking.set(false);
        self.profile.cancel();
        self.avatar.set(None);
    }
}

fn action_slot(button: View) -> View {
    button
        .flex_1()
        .min_w_0()
        .min_h(px(tokens::MIN_TOUCH_TARGET))
}

impl AccountPage {
    pub(super) fn can_authorize_device(self) -> bool {
        !self.shell.tv && (self.shell.qr_scan || self.shell.clipboard)
    }

    fn default_authorize_account(self) -> Option<NonZeroU64> {
        self.snapshot.with(|saved| {
            let saved = saved.as_ref()?;
            device_login::default_account(&saved.accounts, saved.selected[Purpose::Main.index()].1)
        })
    }

    pub(super) fn begin_authorize(self) {
        let Some(default_mid) = self
            .default_authorize_account()
            .filter(|_| self.can_authorize_device())
        else {
            let mut error = self.message.get_untracked();
            if error.is_empty() {
                error = "无法扫码授权，请检查登录状态".into();
            }
            self.authorize.feedback.unwrap_or(self.message).set(error);
            if self.from_prompt.replace(false) {
                self.close.get()();
            }
            return;
        };
        self.stop_qr();
        self.authorize.reset();
        self.select_authorizer(default_mid);
        self.message.set(String::new());
        self.mode.set(AccountMode::Authorize);
        if self.shell.qr_scan {
            self.scan_device_qr();
        }
    }

    pub(super) fn cancel_authorize(self) {
        let cancel_job = self.authorize.stage.with_untracked(|stage| {
            let scene = stage.scene()?;
            let mid = self.authorize.selected_account.get_untracked()?;
            scene.checked.then(|| (mid, scene.target.clone()))
        });
        if let Some((mid, target)) = cancel_job {
            self.fire_cancel_device_login(mid, target);
        }
        self.authorize.reset();
        self.mode.set(AccountMode::Directory { remove: None });
        if self.from_prompt.replace(false) {
            (self.close.get())();
            return;
        }
        self.focus.set(2);
    }

    fn fire_cancel_device_login(self, mid: NonZeroU64, target: AuthorizeTarget) {
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let _ = client
                    .read(Priority::Interactive, move |app| {
                        let _ = account::cancel_device_login(app, mid, &target);
                        Ok(())
                    })
                    .await;
            });
        });
    }

    fn scan_device_qr(self) {
        if !self.shell.qr_scan {
            return;
        }
        self.authorize.work.cancel();
        self.authorize.error.set(String::new());
        self.authorize.stage.set(AuthorizeStage::Scanning);
        self.authorize.work.start(async move {
            let result = host_call_with(
                "giligili.scanQr",
                Value::Null,
                HostCallOptions::default().timeout(Duration::ZERO),
            )
            .await;
            match result {
                Ok(Value::String(raw)) => self.accept_scanned_text(&raw),
                Ok(Value::Object(action))
                    if action.get("paste") == Some(&Value::Bool(true)) && self.shell.clipboard =>
                {
                    self.paste_device_qr()
                }
                Ok(Value::Null) => self.cancel_authorize(),
                _ => {
                    self.authorize.stage.set(AuthorizeStage::Entry);
                    self.authorize.error.set("无法扫码，请重试".into());
                }
            }
        });
    }

    fn paste_device_qr(self) {
        if !self.shell.clipboard {
            return;
        }
        let client = self.shell.client.get();
        self.authorize.error.set(String::new());
        self.authorize.stage.set(AuthorizeStage::Inspecting);
        self.authorize.work.start(async move {
            let text = clipboard_text().await;
            if let Ok(target) = account::parse_device_login(&text) {
                self.accept_target(target);
                return;
            }
            if let Some(image) = clipboard_image().await {
                let url = image.url.to_string();
                let decoded = client
                    .read_local(move |_| {
                        Ok(nsh_core::image::decode_data_uri(&url)
                            .ok()
                            .and_then(|(_, bytes)| account::decode_qr_image_bytes(&bytes)))
                    })
                    .await;
                match decoded {
                    Ok(Some(raw)) => return self.accept_scanned_text(&raw),
                    Ok(None) => self.authorize.error.set(device_login::INVALID.into()),
                    Err(error) => self.authorize.error.set(message(&error)),
                }
            } else {
                self.authorize.error.set("请先复制登录二维码或链接".into());
            }
            self.authorize.stage.set(AuthorizeStage::Entry);
        });
    }

    fn accept_scanned_text(self, raw: &str) {
        match account::parse_device_login(raw) {
            Ok(target) => self.accept_target(target),
            Err(error) => {
                self.authorize.stage.set(AuthorizeStage::Entry);
                self.authorize.error.set(device_login::error(error));
            }
        }
    }

    fn accept_target(self, target: AuthorizeTarget) {
        if let Some(mid) = self.authorize.selected_account.get_untracked() {
            self.inspect_device(mid, target);
        } else {
            self.cancel_authorize();
        }
    }

    fn inspect_device(self, mid: NonZeroU64, target: AuthorizeTarget) {
        self.authorize.error.set(String::new());
        self.authorize.transient.set(false);
        self.authorize.env_index.set(None);
        self.authorize.stage.set(AuthorizeStage::Inspecting);
        self.shell.load(
            self.authorize.work,
            Priority::Interactive,
            move |app| {
                account::inspect_device_login(app, mid, &target)
                    .map_err(|error| RequestError::Unavailable(device_login::error(error)))
            },
            move |result| match result {
                Ok(scene) => {
                    self.authorize.stage.set(AuthorizeStage::Ready(scene));
                }
                Err(error) => {
                    self.authorize.stage.set(AuthorizeStage::Entry);
                    self.authorize.error.set(message(&error));
                }
            },
        );
    }

    fn select_authorizer(self, mid: NonZeroU64) {
        let auth = self.authorize;
        auth.selected_account.set(Some(mid));
        auth.avatar.set(None);
        auth.error.set(String::new());
        self.shell.load(
            auth.profile,
            Priority::Background,
            move |app| app.account_summary(mid).map(|profile| profile.avatar),
            move |result| auth.avatar.set(result.ok().flatten()),
        );
    }

    fn open_authorize_picker(self) {
        let auth = self.authorize;
        if auth.is_busy() {
            return;
        }
        self.shell.note_touch_input();
        let current = auth.selected_account.get_untracked();
        self.snapshot.with(|saved| {
            if let Some(saved) = saved {
                let choices = saved
                    .accounts
                    .iter()
                    .map(|account| {
                        Choice::new(account.name.clone(), "", current == Some(account.mid))
                    })
                    .collect();
                auth.picker.set("切换账号", choices, None);
                auth.picking.set(true);
            }
        });
    }

    pub(super) fn authorize_picker(self) -> View {
        self.authorize.picker.view(
            move || self.authorize.picking.set(false),
            move |index| self.switch_authorize_account(index),
        )
    }

    pub(super) fn authorize_picker_key(self, key: &str) {
        self.authorize.picker.key(
            key,
            move || self.authorize.picking.set(false),
            move |index| self.switch_authorize_account(index),
        );
    }

    fn switch_authorize_account(self, index: usize) {
        self.authorize.picking.set(false);
        let Some(next_mid) = self
            .snapshot
            .with(|saved| Some(saved.as_ref()?.accounts.get(index)?.mid))
        else {
            return;
        };
        let current = self.authorize.selected_account.get_untracked();
        if current == Some(next_mid) || self.authorize.is_busy() {
            return;
        }
        let target = self.authorize.stage.with_untracked(|stage| {
            stage
                .scene()
                .map(|scene| (scene.checked, scene.target.clone()))
        });
        self.select_authorizer(next_mid);
        if let Some((checked, target)) = target {
            if checked && let Some(prev_mid) = current {
                self.fire_cancel_device_login(prev_mid, target.clone());
            }
            if target.is_web() {
                self.inspect_device(next_mid, target);
            }
        }
    }

    fn submit_authorize(self) {
        let Some((scene, mid)) = self.authorize.stage.with_untracked(|stage| {
            let AuthorizeStage::Ready(scene) = stage else {
                return None;
            };
            let mid = self.authorize.selected_account.get_untracked()?;
            Some((scene.clone(), mid))
        }) else {
            return;
        };
        let Some(decision) = scene.confirmation(
            self.authorize.env_index.get_untracked(),
            self.authorize.transient.get_untracked(),
        ) else {
            return;
        };
        let target = scene.target.clone();
        self.authorize.error.set(String::new());
        self.authorize
            .stage
            .set(AuthorizeStage::Submitting(scene.clone()));
        self.shell.load(
            self.authorize.work,
            Priority::Interactive,
            move |app| Ok(account::confirm_device_login(app, mid, &target, &decision)),
            move |result| {
                let auth = self.authorize;
                let error = match result {
                    Ok(Ok(())) => {
                        auth.reset();
                        self.mode.set(AccountMode::Directory { remove: None });
                        if self.from_prompt.replace(false) {
                            if let Some(feedback) = auth.feedback {
                                feedback.set("已授权登录".into());
                            }
                            self.close.get()();
                        } else {
                            self.message.set("已授权登录".into());
                            self.focus.set(2);
                        }
                        return;
                    }
                    Ok(Err(AuthorizeError::Expired)) => {
                        auth.stage.set(AuthorizeStage::Entry);
                        auth.error.set(device_login::error(AuthorizeError::Expired));
                        return;
                    }
                    Ok(Err(error)) => device_login::error(error),
                    Err(error) => message(&error),
                };
                auth.error.set(error);
                auth.stage.set(AuthorizeStage::Ready(scene));
            },
        );
    }

    pub(super) fn authorize_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        modal_backdrop(rgb(tokens::player::SCRIM).opacity(0.65), move || {
            self.shell.note_touch_input();
            self.leave();
        })
        .pt(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
        .pb(move || px(ctx.get().overscan_padding().bottom + tokens::space::SM))
        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::LG))
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
        .items_center()
        .justify_center()
        .accessibility_elements_hidden(move || self.authorize.picking.get())
        .child(
            view()
                .test_id("authorize-dialog")
                .map(crate::kit::transition::dialog(ctx))
                .on_press(|| {})
                .w_full()
                .max_w(px(360.))
                .max_h(move || px((ctx.get().content_height() - 2. * tokens::space::SM).max(0.)))
                .rounded(px(tokens::radius::XL))
                .bg(tokens::POPOVER)
                .border_1()
                .border_color(tokens::hairline)
                .overflow_hidden()
                .child(dynamic(move || self.authorize_card())),
        )
    }

    fn authorize_card(self) -> View {
        let ctx = self.shell.ui_ctx;
        let auth = self.authorize;
        let stage = auth.stage.get();
        let scene = stage.scene();
        let busy = stage.is_busy();
        let verify = scene.is_some_and(|s| s.requires_phone_verification);
        let title = match stage {
            AuthorizeStage::Scanning => "正在打开相机…",
            AuthorizeStage::Inspecting => "正在识别…",
            _ => scene.map_or(device_login::TITLE, device_login::title),
        };
        let mut body = view()
            .w_full()
            .items_center()
            .gap(px(tokens::space::MD))
            .pt(px(tokens::space::XL))
            .pb(px(tokens::space::LG))
            .child(
                text(title)
                    .test_id("authorize-title")
                    .w_full()
                    .text_center()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).page_title))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK),
            );
        if scene.is_some() || !busy {
            body = body.child(self.authorizer(!verify && !busy));
        }
        if let Some(scene) = scene
            && let Some(details) = device_login::details(scene)
        {
            body = body.child(
                text(details)
                    .test_id("authorize-details")
                    .w_full()
                    .text_center()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(if scene.location_diff {
                        tokens::status::DANGER
                    } else {
                        tokens::MUTED
                    }),
            );
        }
        let error = auth.error.get();
        if !error.is_empty() {
            body = body.child(
                text(error)
                    .w_full()
                    .text_center()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::status::DANGER),
            );
        }
        if let Some(scene) = scene
            && !verify
            && (!scene.environments.is_empty() || scene.supports_transient)
        {
            body = body.child(self.authorize_options(scene, busy));
        }
        let actions = match scene {
            Some(scene) => Some(self.authorize_actions(scene, busy)),
            None if !busy => Some(self.authorize_inputs()),
            _ => None,
        };
        view()
            .w_full()
            .min_h_0()
            .flex_shrink(1.)
            .px(px(tokens::space::LG))
            .child(scroll().flex_shrink(1.).min_h_0().child(body))
            .child(actions.map(|actions| actions.flex_none().mb(px(tokens::space::LG))))
    }

    fn authorizer(self, enabled: bool) -> View {
        let auth = self.authorize;
        let ctx = self.shell.ui_ctx;
        let mid = auth.selected_account.get();
        let Some((name, multiple)) = self.snapshot.with(|saved| {
            let accounts = &saved.as_ref()?.accounts;
            let current = accounts.iter().find(|a| Some(a.mid) == mid)?;
            Some((current.name.clone(), accounts.len() > 1))
        }) else {
            return view();
        };
        view()
            .w_full()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(dynamic(move || {
                crate::kit::media::avatar(auth.avatar.get().as_deref(), 48.).into_element()
            }))
            .child(
                view()
                    .max_w(Percentage(1.))
                    .flex_row()
                    .justify_center()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(
                        text(name.clone())
                            .min_w_0()
                            .flex_shrink(1.)
                            .number_of_lines(1)
                            .text_center()
                            .text_color(tokens::INK)
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).body),
                            ),
                    )
                    .children(
                        (multiple && enabled).then(|| {
                            icons::icon(icons::CHEVRON_DOWN, 16., || tokens::MUTED.rgba())
                        }),
                    ),
            )
            .when(multiple && enabled, |row| {
                row.test_id("authorize-account")
                    .role(AccessibilityRole::Button)
                    .label(format!("切换账号，当前为{name}"))
                    .rounded(px(tokens::radius::SM))
                    .active(|style| style.bg(tokens::PRESSED))
                    .on_press(move || self.open_authorize_picker())
            })
    }

    fn authorize_inputs(self) -> View {
        let ctx = self.shell.ui_ctx;
        let can_scan = self.shell.qr_scan;
        view()
            .w_full()
            .flex_row()
            .gap(px(tokens::space::SM))
            .children(self.shell.clipboard.then(|| {
                button(
                    ctx,
                    None,
                    "粘贴二维码",
                    if can_scan {
                        ButtonVariant::Outlined
                    } else {
                        ButtonVariant::Primary
                    },
                    || false,
                    || false,
                    move || !self.authorize.is_busy(),
                    move || {
                        self.shell.note_touch_input();
                        self.paste_device_qr();
                    },
                )
                .map(action_slot)
                .test_id("authorize-paste")
            }))
            .children(can_scan.then(|| {
                button(
                    ctx,
                    Some(icons::SCAN_LINE),
                    "扫码",
                    ButtonVariant::Primary,
                    || false,
                    || false,
                    move || !self.authorize.is_busy(),
                    move || {
                        self.shell.note_touch_input();
                        self.scan_device_qr();
                    },
                )
                .map(action_slot)
                .test_id("authorize-scan")
            }))
    }

    fn authorize_options(self, scene: &AuthorizeScene, submitting: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let auth = self.authorize;
        let mut root = view().w_full().items_center().gap(px(tokens::space::SM));
        if !scene.environments.is_empty() {
            root = root.child(
                text("登录环境")
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED),
            );
            for (index, option) in scene.environments.iter().enumerate() {
                root = root.child(option_row(
                    ctx,
                    None,
                    option.description.clone(),
                    "",
                    || false,
                    move || auth.env_index.get() == Some(index),
                    false,
                    move || !submitting,
                    move || {
                        self.shell.note_touch_input();
                        auth.env_index.set(Some(index));
                        auth.error.set(String::new());
                    },
                ));
            }
        }
        if scene.supports_transient {
            root = root.child(check_button(
                ctx,
                device_login::SHORT_LOGIN,
                || false,
                move || auth.transient.get(),
                move || !submitting,
                move || {
                    self.shell.note_touch_input();
                    auth.transient.set(!auth.transient.get_untracked());
                },
            ));
        }
        root
    }

    fn authorize_actions(self, scene: &AuthorizeScene, submitting: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let auth = self.authorize;
        let remote = scene.location_diff;
        let verify = scene.requires_phone_verification;
        let needs_env = !scene.environments.is_empty();
        view()
            .w_full()
            .flex_row()
            .gap(px(tokens::space::SM))
            .child(
                button(
                    ctx,
                    None,
                    if verify { "关闭" } else { "取消" },
                    if remote && !verify {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outlined
                    },
                    || false,
                    || false,
                    move || !submitting,
                    move || {
                        self.shell.note_touch_input();
                        self.cancel_authorize();
                    },
                )
                .map(action_slot)
                .test_id("authorize-cancel"),
            )
            .children((!verify).then(|| {
                button(
                    ctx,
                    None,
                    device_login::confirm_label(remote, submitting),
                    if remote {
                        ButtonVariant::Outlined
                    } else {
                        ButtonVariant::Primary
                    },
                    || false,
                    || false,
                    move || !submitting && (!needs_env || auth.env_index.get().is_some()),
                    move || {
                        self.shell.note_touch_input();
                        self.submit_authorize();
                    },
                )
                .map(action_slot)
                .test_id("authorize-confirm")
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::accounts::{Account, LoginMethod};
    use serde_json::json;

    #[component]
    fn Authorization() -> impl IntoElement {
        crate::with_shell(|shell| test_page(shell, false))
    }

    #[component]
    fn Confirmation() -> impl IntoElement {
        crate::with_shell(|shell| test_page(shell, true))
    }

    fn test_page(shell: Shell, confirm: bool) -> View {
        let page = account_page(
            shell,
            None,
            None,
            Entry::Directory,
            None,
            stored(Rc::new(|| {})),
        );
        let first = NonZeroU64::MIN;
        let second = NonZeroU64::new(2).unwrap();
        page.snapshot.replace(Some(AccountSnapshot {
            accounts: [("主账号", first), ("另一个账号", second)]
                .map(|(name, mid)| Account {
                    mid,
                    name: name.into(),
                    method: LoginMethod::App,
                })
                .to_vec(),
            selected: Purpose::ALL.map(|purpose| (purpose, Identity::Saved(first))),
        }));
        if confirm {
            page.mode.set(AccountMode::Authorize);
            page.authorize.selected_account.set(Some(first));
            page.authorize
                .stage
                .set(AuthorizeStage::Ready(AuthorizeScene {
                    target: AuthorizeTarget::parse(concat!(
                        "https://account.bilibili.com/h5/account-h5/auth/scan-web?",
                        "qrcode_key=0123456789abcdef0123456789abcdef"
                    ))
                    .unwrap(),
                    app_title: Some("Mac".into()),
                    location: Some("上海".into()),
                    location_diff: true,
                    supports_transient: true,
                    environments: vec![account::AuthorizeEnvironment {
                        key: "public".into(),
                        description: "公共设备".into(),
                    }],
                    requires_phone_verification: false,
                    checked: false,
                }));
        } else {
            page.begin_authorize();
        }
        view().size_full().child(page.authorize_view()).child(when(
            move || page.authorize.picking.get(),
            move || page.authorize_picker(),
        ))
    }

    fn start(dir: &std::path::Path, confirm: bool) -> Result<nsh_testing::Headless, String> {
        let root = if confirm {
            nsh_testing::windowed_root::<Confirmation>()
        } else {
            nsh_testing::windowed_root::<Authorization>()
        };
        let root = root.capabilities_json(
            r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.scanQr"]}"#,
        );
        let mut cfg = nsh_engine::EngineConfig::new(root);
        cfg.clipboard = Some(std::sync::Arc::new(
            nsh_core::clipboard::MemoryClipboard::new(None),
        ));
        cfg.environment.os = nsh_core::platform::Os::Android;
        cfg.viewport = Size {
            width: px(320.),
            height: px(600.),
        };
        cfg.support_dir = Some(dir.join("runtime"));
        cfg.data_dir = Some(dir.join("state"));
        cfg.host.send("giligili.environment", json!({
            "tv": false, "smallest_width_dp": 320, "secure_storage": false, "clipboard": true, "qr_scan": true,
            "files": crate::fixture_storage().join("files"), "cache": crate::fixture_storage().join("cache")
        }))?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host.handle("giligili.scanQr", |call| {
            call.resolve(json!({"paste": true}))
        });
        let mut ui = nsh_testing::Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        Ok(ui)
    }

    #[test]
    fn confirmation_is_centered_and_actions_stay_visible() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut ui = start(dir.path(), true)?;
        ui.wait_for("id:authorize-confirm")?;
        assert!(ui.shows("确认登录"));
        assert!(ui.shows("仍允许登录"));
        for (width, height) in [(320., 600.), (632., 1390.), (690., 280.)] {
            ui.set_viewport(Size {
                width: px(width),
                height: px(height),
            })?;
            let bounds = |id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
            let cancel = bounds("id:authorize-cancel");
            let confirm = bounds("id:authorize-confirm");
            assert_eq!(cancel.size, confirm.size);
            assert!(cancel.size.height >= px(tokens::MIN_TOUCH_TARGET));
            assert_eq!(cancel.origin.y, confirm.origin.y);
            assert!((cancel.origin.x.0 + confirm.right().0 - width).abs() <= 1.);
            let dialog = bounds("id:authorize-dialog");
            let title = bounds("id:authorize-title");
            let account = bounds("id:authorize-account");
            let details = bounds("id:authorize-details");
            assert!(title.bottom() <= account.origin.y && account.bottom() <= details.origin.y);
            assert!((title.origin.x.0 + title.right().0 - width).abs() <= 1.);
            assert!(dialog.size.width <= px(360.));
            assert!(cancel.origin.y > title.bottom());
            assert!(
                (dialog.origin.y.0 + dialog.bottom().0 - height).abs() <= 1.,
                "{dialog:?}"
            );
            assert!(cancel.bottom() <= px(height) && cancel.origin.y >= px(0.));
        }
        Ok(())
    }

    #[test]
    fn scanner_paste_can_retry_and_switch_accounts_on_a_narrow_phone() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut ui = start(dir.path(), false)?;
        ui.wait_for("text:请先复制登录二维码或链接")?;
        ui.press("id:authorize-account")?;
        ui.wait_for("text:切换账号")?;
        ui.press("text:另一个账号")?;
        ui.wait_for_gone("text:切换账号", Duration::from_secs(2))?;
        assert!(ui.shows("另一个账号"));
        assert!(!ui.shows("请先复制登录二维码或链接"));
        ui.press("id:authorize-paste")?;
        ui.wait_for("text:请先复制登录二维码或链接")?;
        assert!(ui.screen().id("id:authorize-confirm").is_err());
        Ok(())
    }
}
