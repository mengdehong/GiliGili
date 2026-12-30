use std::num::NonZeroU64;

use app_core::{
    Application,
    accounts::{
        Identity,
        auth::{
            AuthError,
            authorize::{DeviceAuthError, DeviceLoginConfirmation, DeviceLoginScene, DeviceLoginTarget},
        },
    },
};
use gpui_kit::{
    App, ClipboardEntry, Context, Div, ExternalPaths, KeyDownEvent, PathPromptOptions, Task, Window,
    assets::IconName,
    base::input::Paste,
    component::{
        Disableable, Icon, WindowExt,
        searchable_list::SearchableListItem,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
    },
    div,
    prelude::*,
    px, rgb,
};
use ui_core::{device_login, qr, services::application};
use ui_kit::ui::{self, DialogSize, Palette};

use super::{AccountOption, SettingsChoice, button, muted};

const ACCOUNT_HEIGHT: f32 = 52.;
const INPUT_GAP: f32 = 14.;
const TILE_HEIGHT: f32 = 112.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrSource {
    Clipboard,
    Image,
}

impl QrSource {
    pub const ALL: [Self; 2] = [Self::Clipboard, Self::Image];

    pub(super) fn label_with_shortcut(self, cx: &App) -> String {
        match self {
            Self::Clipboard => {
                let shortcut = if cx.platform_info().is_mac() {
                    "⌘V"
                } else {
                    "Ctrl+V"
                };
                format!("{}  {shortcut}", self.label())
            }
            Self::Image => self.label().into(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clipboard => "粘贴二维码",
            Self::Image => "选择图片…",
        }
    }
}

pub(super) fn paste_key(event: &KeyDownEvent, cx: &App) -> bool {
    let key = &event.keystroke;
    key.key == "v" && key.modifiers.secondary(cx) && key.modifiers.number_of_modifiers() == 1
}

enum Stage {
    Input,
    Inspecting,
    Ready(DeviceLoginScene),
    Submitting(DeviceLoginScene),
}

impl Stage {
    fn is_busy(&self) -> bool {
        matches!(self, Self::Inspecting | Self::Submitting(_))
    }

    fn scene(&self) -> Option<&DeviceLoginScene> {
        match self {
            Self::Ready(scene) | Self::Submitting(scene) => Some(scene),
            Self::Input | Self::Inspecting => None,
        }
    }
}

pub(super) fn open(
    accounts: Vec<AccountOption>,
    main: Identity,
    selected: NonZeroU64,
    source: Option<QrSource>,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog_view = cx.new(|_| AuthorizeDevice {
        stage: Stage::Input,
        accounts,
        main,
        selected,
        transient: false,
        environment: None,
        error: None,
        work: None,
    });
    match source {
        Some(QrSource::Image) => {
            let prompt = choose_image(cx);
            window
                .spawn(cx, async move |cx| {
                    if let Some(path) = prompt.await {
                        let _ = cx.update(|window, cx| {
                            dialog_view.update(cx, |this, cx| {
                                this.decode_image(move || std::fs::read(path).ok(), cx)
                            });
                            show(dialog_view, window, cx);
                        });
                    }
                })
                .detach();
            return;
        }
        Some(QrSource::Clipboard) => dialog_view.update(cx, |this, cx| this.read_clipboard(cx)),
        None => {}
    }
    show(dialog_view, window, cx);
}

fn choose_image(cx: &mut App) -> impl Future<Output = Option<std::path::PathBuf>> + use<> {
    let prompt = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("选择登录二维码图片".into()),
    });
    async move {
        let Ok(Ok(Some(paths))) = prompt.await else {
            return None;
        };
        paths.into_iter().next()
    }
}

fn show(dialog_view: gpui_kit::Entity<AuthorizeDevice>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let on_close = dialog_view.downgrade();
        let stage = &dialog_view.read(cx).stage;
        let submitting = matches!(stage, Stage::Submitting(_));
        let title = stage.scene().map_or(device_login::TITLE, device_login::title);
        ui::dialog(dialog, window, DialogSize::Small)
            .p(px(16.))
            .when(stage.scene().is_none(), |dialog| {
                dialog
                    .max_w(ui::rem(320.).to_pixels(window.rem_size()))
                    .p(ui::rem(18.))
                    .rounded(ui::rem(10.))
            })
            .title(title)
            .close_button(matches!(stage, Stage::Input | Stage::Inspecting))
            .overlay_closable(!submitting)
            .on_cancel(move |_, _, _| !submitting)
            .on_ok(|_, _, _| false)
            .child(dialog_view.clone())
            .on_close(move |_, _, cx| {
                let _ = on_close.update(cx, |view, cx| view.cancel_pending(cx));
            })
    });
}

#[derive(Clone, PartialEq, Eq)]
struct Authorizer {
    account: AccountOption,
    main: bool,
}

impl Authorizer {
    fn content(&self) -> Div {
        let palette = self.account.palette;
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(super::avatar(self.account.avatar_url.as_ref(), px(30.), palette))
            .child(div().min_w_0().truncate().child(self.account.name.clone()))
            .children(
                self.main
                    .then(|| ui::badge(palette, "主账号", Some(palette.author_badge), true)),
            )
    }
}

impl SearchableListItem for Authorizer {
    type Value = Identity;

    fn title(&self) -> gpui_kit::SharedString {
        self.account.name.clone()
    }

    fn value(&self) -> &Identity {
        &self.account.identity
    }

    fn display_title(&self) -> Option<gpui_kit::AnyElement> {
        Some(self.content().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.account.content()
    }
}

struct AuthorizeDevice {
    stage: Stage,
    accounts: Vec<AccountOption>,
    main: Identity,
    selected: NonZeroU64,
    transient: bool,
    environment: Option<usize>,
    error: Option<String>,
    work: Option<Task<()>>,
}

impl AuthorizeDevice {
    fn cancel_pending(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        let cancel_job = self.stage.scene().and_then(|scene| {
            let mid = self.selected;
            scene.checked.then(|| (mid, scene.target.clone()))
        });
        self.stage = Stage::Input;
        if let Some((mid, target)) = cancel_job {
            let api = application(cx);
            cx.background_executor()
                .spawn(async move {
                    let _ = cancel_device_login(&api, mid, &target);
                })
                .detach();
        }
    }

    fn read_clipboard(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Input) {
            return;
        }
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(target) = item.text().as_deref().and_then(DeviceLoginTarget::parse) {
                self.inspect(target, cx);
                return;
            }
            for entry in item.entries() {
                match entry {
                    ClipboardEntry::Image(image) => {
                        let bytes = image.bytes().to_vec();
                        self.decode_image(move || Some(bytes), cx);
                        return;
                    }
                    ClipboardEntry::ExternalPaths(paths) => {
                        self.drop_image(paths, cx);
                        return;
                    }
                    ClipboardEntry::String(_) => {}
                }
            }
        }
        self.error = Some("请先复制登录二维码或链接".into());
        cx.notify();
    }

    fn drop_image(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if let [path] = paths.paths() {
            let path = path.clone();
            self.decode_image(move || std::fs::read(path).ok(), cx);
        } else {
            self.error = Some("请一次选择一张图片".into());
            cx.notify();
        }
    }

    fn pick_image_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage.is_busy() {
            return;
        }
        let prompt = choose_image(cx);
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let Some(path) = prompt.await else { return };
            let _ = view.update(cx, |this, cx| {
                this.decode_image(move || std::fs::read(path).ok(), cx);
            });
        }));
    }

    fn decode_image(
        &mut self,
        read: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.stage = Stage::Inspecting;
        self.error = None;
        cx.notify();
        self.work = Some(cx.spawn(async move |view, cx| {
            let target = cx
                .background_executor()
                .spawn(async move {
                    let raw = qr::decode_image_bytes(&read()?)?;
                    DeviceLoginTarget::parse(&raw)
                })
                .await;
            let _ = view.update(cx, |this, cx| match target {
                Some(target) => this.inspect(target, cx),
                None => {
                    this.stage = Stage::Input;
                    this.error = Some(device_login::INVALID.into());
                    cx.notify();
                }
            });
        }));
    }

    fn inspect(&mut self, target: DeviceLoginTarget, cx: &mut Context<Self>) {
        let mid = self.selected;
        self.error = None;
        self.transient = false;
        self.environment = None;
        self.stage = Stage::Inspecting;
        cx.notify();
        let api = application(cx);
        self.work = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { inspect_device_login(&api, mid, &target) })
                .await;
            let _ = view.update(cx, |this, cx| {
                this.work = None;
                match result {
                    Ok(scene) => this.stage = Stage::Ready(scene),
                    Err(error) => {
                        this.stage = Stage::Input;
                        this.error = Some(device_login::error(error));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn select_account(&mut self, identity: Identity, _: &mut Window, cx: &mut Context<Self>) {
        let Identity::Saved(next) = identity else { return };
        if self.selected == next || self.stage.is_busy() {
            return;
        }
        let previous = self.selected;
        let current_scene = self.stage.scene().map(|scene| (scene.checked, scene.target.clone()));
        self.selected = next;
        self.error = None;
        if let Some((checked, target)) = current_scene {
            if checked {
                let api = application(cx);
                let cancel_target = target.clone();
                cx.background_executor()
                    .spawn(async move {
                        let _ = cancel_device_login(&api, previous, &cancel_target);
                    })
                    .detach();
            }
            if target.is_web() {
                self.inspect(target, cx);
                return;
            }
        }
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Ready(scene) = &self.stage else {
            return;
        };
        let mid = self.selected;
        let Some(decision) = scene.confirmation(self.environment, self.transient) else {
            return;
        };
        let scene = scene.clone();
        let target = scene.target.clone();
        self.error = None;
        self.stage = Stage::Submitting(scene.clone());
        cx.notify();
        let api = application(cx);
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { confirm_device_login(&api, mid, &target, &decision) })
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.work = None;
                match result {
                    Ok(()) => {
                        this.stage = Stage::Input;
                        window.close_dialog(cx);
                        window.push_notification("已授权登录", cx);
                    }
                    Err(error) => {
                        this.stage = if error == DeviceAuthError::Expired {
                            Stage::Input
                        } else {
                            Stage::Ready(scene)
                        };
                        this.error = Some(device_login::error(error));
                        cx.notify();
                    }
                }
            });
        }));
    }

    fn account(&self, fixed: bool, cx: &Context<Self>) -> Div {
        let selected = Identity::Saved(self.selected);
        let root = div().w(ui::rem(146.)).max_w_full();
        if self.accounts.len() == 1 || fixed {
            return root.children(
                self.accounts
                    .iter()
                    .find(|item| item.identity == selected)
                    .map(AccountOption::content),
            );
        }
        root.child(
            SettingsChoice::new(
                "authorize-account",
                "切换账号",
                self.accounts.clone(),
                (selected, "选择账号"),
                Self::select_account,
                cx,
            )
            .dropdown(gpui_kit::relative(1.))
            .disabled(self.stage.is_busy()),
        )
    }

    fn input_account(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let selected = Identity::Saved(self.selected);
        let row = div().debug_selector(|| "authorize-account-row".into()).w_full();
        let mut accounts = self.accounts.iter().map(|item| Authorizer {
            account: item.clone(),
            main: item.identity == self.main,
        });
        if self.accounts.len() == 1 {
            return row
                .h(ui::rem(ACCOUNT_HEIGHT))
                .flex()
                .items_center()
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(ui::rem(6.))
                .px(ui::rem(12.))
                .children(accounts.next().map(|item| item.content()));
        }
        row.child(
            SettingsChoice::new(
                "authorize-input-account",
                "切换账号",
                accounts,
                (selected, "选择账号"),
                Self::select_account,
                cx,
            )
            .dropdown(gpui_kit::relative(1.))
            .dropdown_height(ui::rem(ACCOUNT_HEIGHT)),
        )
    }

    fn source_button(source: QrSource, palette: Palette, cx: &Context<Self>) -> Button {
        let (id, selector, label, icon, tip) = match source {
            QrSource::Image => (
                "authorize-pick-image",
                "authorize-image-tile",
                "选择图片",
                IconName::Image,
                "选择登录二维码图片，也可直接拖入".to_owned(),
            ),
            QrSource::Clipboard => (
                "authorize-read-clipboard",
                "authorize-paste-tile",
                "粘贴识别",
                IconName::Clipboard,
                QrSource::Clipboard.label_with_shortcut(cx),
            ),
        };
        Button::new(id)
            .debug_selector(move || selector.into())
            .accessibility_label(label)
            .tooltip(tip)
            .flex_1()
            .min_w_0()
            .h(ui::rem(TILE_HEIGHT))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(ui::rem(12.))
                    .child(Icon::new(icon).size(ui::rem(30.)).text_color(rgb(palette.accent)))
                    .child(div().text_size(ui::rem(14.)).child(label)),
            )
            .on_click(cx.listener(move |this, _, window, cx| match source {
                QrSource::Image => this.pick_image_file(window, cx),
                QrSource::Clipboard => this.read_clipboard(cx),
            }))
    }

    fn input(&self, palette: Palette, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("authorize-input")
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(palette.selection_fill()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.drop_image(paths, cx);
            }))
            .capture_action(cx.listener(|this, _: &Paste, _, cx| {
                cx.stop_propagation();
                this.read_clipboard(cx);
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if paste_key(event, cx) {
                    cx.stop_propagation();
                    if !event.is_held {
                        this.read_clipboard(cx);
                    }
                }
            }))
            .flex()
            .flex_col()
            .gap(ui::rem(INPUT_GAP))
            .child(self.input_account(palette, cx))
            .child(
                div()
                    .flex()
                    .gap(ui::rem(12.))
                    .child(Self::source_button(QrSource::Image, palette, cx))
                    .child(Self::source_button(QrSource::Clipboard, palette, cx)),
            )
    }

    fn row(&self, fixed: bool, actions: Div, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(self.account(fixed, cx))
            .child(actions.ml_auto())
    }

    fn confirm_view(&self, scene: &DeviceLoginScene, palette: Palette, cx: &Context<Self>) -> Div {
        let busy = self.stage.is_busy();
        let verify = scene.requires_phone_verification;
        let mut root = div().flex().flex_col().gap_3();
        if let Some(details) = device_login::details(scene) {
            root = root.child(
                div()
                    .text_size(ui::rem(13.))
                    .text_color(rgb(if scene.location_diff {
                        palette.danger.ink
                    } else {
                        palette.muted
                    }))
                    .child(details),
            );
        }
        if !verify && !scene.environments.is_empty() {
            root = root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(muted(palette, "登录环境"))
                    .children(scene.environments.iter().enumerate().map(|(index, option)| {
                        button(
                            ("authorize-env", index),
                            &option.description,
                            self.environment == Some(index),
                            busy,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.environment = Some(index);
                            this.error = None;
                            cx.notify();
                        }))
                    })),
            );
        }
        if !verify && scene.supports_transient {
            root = root.child(
                Checkbox::new("authorize-transient")
                    .label(device_login::SHORT_LOGIN)
                    .checked(self.transient)
                    .disabled(busy)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.transient = *checked;
                        cx.notify();
                    })),
            );
        }
        let actions = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .child(
                Button::new("authorize-cancel")
                    .label(if verify { "关闭" } else { "取消" })
                    .when(scene.location_diff && !verify, Button::primary)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_pending(cx);
                        window.close_dialog(cx);
                    })),
            )
            .when(!verify, |actions| {
                actions.child(
                    Button::new("authorize-confirm")
                        .label(device_login::confirm_label(scene.location_diff, busy))
                        .when(!scene.location_diff, Button::primary)
                        .disabled(busy || scene.confirmation(self.environment, self.transient).is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                )
            });
        root.child(self.row(verify, actions, cx))
    }
}

impl Render for AuthorizeDevice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let content = match &self.stage {
            Stage::Input => self.input(palette, cx).into_any_element(),
            Stage::Inspecting => div()
                .flex()
                .h(ui::rem(ACCOUNT_HEIGHT + INPUT_GAP + TILE_HEIGHT))
                .items_center()
                .justify_center()
                .child(muted(palette, "正在识别…"))
                .into_any_element(),
            Stage::Ready(scene) | Stage::Submitting(scene) => {
                self.confirm_view(scene, palette, cx).into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(self.stage.scene().is_none(), |view| view.pt(ui::rem(16.)))
            .children(self.error.as_ref().map(|error| {
                div()
                    .debug_selector(|| "authorize-error".into())
                    .text_size(ui::rem(13.))
                    .text_color(rgb(palette.danger.ink))
                    .child(error.clone())
            }))
            .child(content)
    }
}

fn inspect_device_login(
    api: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
) -> Result<DeviceLoginScene, DeviceAuthError> {
    let (session, buvid) = saved_session(api, mid)?;
    let auth = api
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.inspect_device_login(target, &session, buvid.as_ref())
}

fn confirm_device_login(
    api: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
    decision: &DeviceLoginConfirmation,
) -> Result<(), DeviceAuthError> {
    let (session, buvid) = saved_session(api, mid)?;
    let auth = api
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.confirm_device_login(target, decision, &session, buvid.as_ref())
}

fn cancel_device_login(
    api: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
) -> Result<(), DeviceAuthError> {
    let (session, buvid) = saved_session(api, mid)?;
    let auth = api
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.cancel_device_login(target, &session, buvid.as_ref())
}

fn saved_session(
    api: &Application,
    mid: NonZeroU64,
) -> Result<(app_core::accounts::Session, Option<app_core::accounts::Buvid>), DeviceAuthError> {
    let store = api.accounts().map_err(|_| AuthError::Expired)?;
    let session = store
        .session(mid)
        .map_err(|_| AuthError::Expired)?
        .ok_or(AuthError::Expired)?;
    let buvid = store.buvid(Identity::Saved(mid)).map_err(|_| AuthError::Expired)?;
    Ok((session, buvid))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, component::Root};

    #[test]
    fn paste_and_account_switch_work_without_an_input_field() -> Result<(), &'static str> {
        struct Host;
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Palette::DARK);
            cx.set_reduce_motion(true);
        });
        let (_, cx) = app.add_window_view(|window, cx| {
            let host = cx.new(|_| Host);
            Root::new(host, window, cx)
        });
        cx.update(|window, cx| {
            let mid = NonZeroU64::MIN;
            open(
                vec![
                    AccountOption {
                        identity: Identity::Saved(mid),
                        name: "长昵称".repeat(35).into(),
                        avatar_url: None,
                        palette: Palette::DARK,
                    },
                    AccountOption {
                        identity: Identity::Saved(NonZeroU64::new(2).unwrap()),
                        name: "小号".into(),
                        avatar_url: None,
                        palette: Palette::DARK,
                    },
                ],
                Identity::Saved(mid),
                mid,
                None,
                window,
                cx,
            );
        });
        cx.run_until_parked();
        let image = cx.debug_bounds("authorize-image-tile").ok_or("image tile")?;
        let paste = cx.debug_bounds("authorize-paste-tile").ok_or("paste tile")?;
        let account_row = cx.debug_bounds("authorize-account-row").ok_or("account row")?;
        assert_eq!(image.size, paste.size);
        assert_eq!(image.top(), paste.top());
        assert!(image.size.height >= px(100.));
        assert!(account_row.bottom() < image.top());
        assert_eq!(account_row.left(), image.left());
        assert_eq!(account_row.right(), paste.right());
        let shortcut = cx.update(|_, cx| {
            if cx.platform_info().is_mac() {
                "cmd-v"
            } else {
                "ctrl-v"
            }
        });
        cx.simulate_keystrokes(shortcut);
        cx.run_until_parked();
        assert!(cx.debug_bounds("authorize-error").is_some());
        let account = |window: &Window| {
            gpui_kit::base::test_support::snapshots(window)
                .into_iter()
                .find(|row| row.label() == Some("切换账号"))
        };
        let picker = cx.update(|window, _| account(window)).ok_or("account")?;
        cx.simulate_click(picker.bounds().center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        let selected = cx.update(|window, _| account(window)).ok_or("selected")?;
        assert_eq!(selected.value(), Some("小号"));
        assert!(cx.debug_bounds("authorize-error").is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        Ok(())
    }
}
