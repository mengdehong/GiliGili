#[cfg(not(target_arch = "wasm32"))]
use std::{io, time::Duration};
use std::{cell::Cell, rc::Rc};

use async_channel::Sender;
#[cfg(not(target_arch = "wasm32"))]
use futures_util::{FutureExt as _, future::Either};
use gpui_kit::{App, Task};
#[cfg(not(target_arch = "wasm32"))]
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

#[cfg(target_os = "linux")]
use linux::NativeTray;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use muda::NativeTray;

#[cfg(not(target_arch = "wasm32"))]
const TRAY_RETRY_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, PartialEq, Eq)]
pub enum TrayCommand<A> {
    ToggleWindow,
    ShowWindow,
    HideWindow,
    Quit,
    Run(A),
}

#[derive(Clone, PartialEq, Eq)]
pub enum TrayItem<A> {
    Separator,
    Status(String),
    Item {
        label: String,
        command: TrayCommand<A>,
        checked: Option<bool>,
    },
    Submenu {
        label: String,
        items: Vec<TrayItem<A>>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct TrayContent<A> {
    pub items: Vec<TrayItem<A>>,
    pub tooltip: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<A> TrayContent<A> {
    fn tooltip(&self) -> &str {
        self.tooltip.as_deref().unwrap_or(crate::APP_NAME)
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum Event<A> {
    Command(TrayCommand<A>),
    #[cfg(windows)]
    OpenMenu,
    #[cfg(target_os = "linux")]
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SessionId(u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TrayStatus {
    #[default]
    Idle,
    Online(SessionId),
    #[cfg(not(target_arch = "wasm32"))]
    Offline(SessionId),
    #[cfg(not(target_arch = "wasm32"))]
    Failed(SessionId),
}

struct Menu<A> {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    content: TrayContent<A>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    session: SessionId,
}

#[cfg(not(target_arch = "wasm32"))]
impl<A> Menu<A> {
    fn same_session(&self, other: &Self) -> bool {
        self.session == other.session
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum SessionEnd<A> {
    Changed(Option<Menu<A>>),
    Unavailable,
    Closed,
}

#[cfg(not(target_arch = "wasm32"))]
enum SupervisorState<A> {
    Idle,
    Starting(Menu<A>),
    Online { menu: Menu<A>, tray: NativeTray<A> },
    RetryWait { menu: Menu<A>, retry: bool },
}

pub(super) struct Tray<A> {
    updates: Sender<Option<Menu<A>>>,
    next_session: u64,
    session: Option<SessionId>,
    status: Rc<Cell<TrayStatus>>,
    _task: Task<()>,
}

impl<A> Tray<A> {
    pub(super) fn update(&mut self, content: Option<TrayContent<A>>) {
        let menu = if let Some(content) = content {
            let session = *self.session.get_or_insert_with(|| {
                let id = SessionId(self.next_session);
                self.next_session = self.next_session.wrapping_add(1);
                id
            });
            Some(Menu { content, session })
        } else {
            self.session = None;
            None
        };
        let _ = self.updates.force_send(menu);
    }

    pub(super) fn current_session(&self, session: SessionId) -> bool {
        self.session == Some(session)
    }

    pub(super) fn is_requested(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn is_online(&self) -> bool {
        self.session
            .is_some_and(|session| self.status.get() == TrayStatus::Online(session))
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn start<A: Clone + Eq + Send + 'static>(
    _cx: &App,
    _dispatch: impl Fn(TrayCommand<A>, &mut App) + 'static,
    _on_status: impl Fn(SessionId, &mut App) + 'static,
) -> Tray<A> {
    let (updates, _changes) = async_channel::bounded::<Option<Menu<A>>>(1);
    Tray {
        updates,
        next_session: 1,
        session: None,
        status: Rc::new(Cell::new(TrayStatus::Idle)),
        _task: Task::ready(()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn start<A: Clone + Eq + Send + 'static>(
    cx: &App,
    dispatch: impl Fn(TrayCommand<A>, &mut App) + 'static,
    on_status: impl Fn(SessionId, &mut App) + 'static,
    #[cfg(windows)] menu_is_dark: impl Fn(&App) -> bool + 'static,
) -> Tray<A> {
    let (updates, changes) = async_channel::bounded::<Option<Menu<A>>>(1);
    let status = Rc::new(Cell::new(TrayStatus::Idle));
    let status_tx = Rc::clone(&status);
    let task = cx.spawn(async move |cx| {
        #[cfg(windows)]
        let mut hidden_tray: Option<NativeTray<A>> = None;
        let mut state = SupervisorState::Idle;
        loop {
            state = match state {
                SupervisorState::Idle => match changes.recv().await {
                    Ok(Some(menu)) => SupervisorState::Starting(menu),
                    Ok(None) => SupervisorState::Idle,
                    Err(_) => return,
                },
                SupervisorState::Starting(menu) => {
                    let native = async {
                        #[cfg(windows)]
                        if let Some(mut tray) = hidden_tray.take()
                            && tray.resume(&menu.content).await
                        {
                            return Ok(tray);
                        }
                        NativeTray::create(&menu.content).await
                    }
                    .await;
                    match native {
                        Ok(tray) => {
                            let session = menu.session;
                            status_tx.set(TrayStatus::Online(session));
                            cx.update(|cx| on_status(session, cx));
                            SupervisorState::Online { menu, tray }
                        }
                        #[cfg(target_os = "linux")]
                        Err(linux::CreateError::Native(
                            ksni::Error::Watcher(_) | ksni::Error::WontShow,
                        )) => {
                            let session = menu.session;
                            status_tx.set(TrayStatus::Failed(session));
                            cx.update(|cx| on_status(session, cx));
                            SupervisorState::RetryWait { menu, retry: true }
                        }
                        Err(error) => {
                            eprintln!("无法显示托盘图标：{error}");
                            let session = menu.session;
                            status_tx.set(TrayStatus::Failed(session));
                            cx.update(|cx| on_status(session, cx));
                            SupervisorState::RetryWait { menu, retry: cfg!(windows) }
                        }
                    }
                }
                SupervisorState::Online { mut menu, mut tray } => {
                    let end = loop {
                        futures_util::select_biased! {
                            next = changes.recv().fuse() => match next {
                                Ok(Some(next)) if menu.same_session(&next) => {
                                    if next.content != menu.content && tray.set_content(&next.content).await {
                                        menu = next;
                                    }
                                }
                                Ok(next) => break SessionEnd::Changed(next),
                                Err(_) => break SessionEnd::Closed,
                            },
                            event = tray.recv().fuse() => match event {
                                Ok(Event::Command(command)) => cx.update(|cx| dispatch(command, cx)),
                                #[cfg(windows)]
                                Ok(Event::OpenMenu) => {
                                    let dark = cx.update(|cx| menu_is_dark(cx));
                                    tray.show_menu(dark);
                                }
                                #[cfg(target_os = "linux")]
                                Ok(Event::Offline) => break SessionEnd::Unavailable,
                                Err(_) => break SessionEnd::Unavailable,
                            },
                        }
                    };
                    let session = menu.session;
                    status_tx.set(TrayStatus::Offline(session));
                    match end {
                        SessionEnd::Changed(change) => {
                            #[cfg(windows)]
                            if tray.set_visible(false) {
                                hidden_tray = Some(tray);
                            }
                            #[cfg(not(windows))]
                            tray.shutdown().await;
                            match changes.try_recv().unwrap_or(change) {
                                Some(next) => SupervisorState::Starting(next),
                                None => {
                                    status_tx.set(TrayStatus::Idle);
                                    SupervisorState::Idle
                                }
                            }
                        }
                        SessionEnd::Unavailable => {
                            cx.update(|cx| on_status(session, cx));
                            tray.shutdown().await;
                            SupervisorState::RetryWait { menu, retry: cfg!(target_os = "linux") }
                        }
                        SessionEnd::Closed => return,
                    }
                }
                SupervisorState::RetryWait { mut menu, retry } => {
                    let mut delay = if retry {
                        Either::Left(cx.background_executor().timer(TRAY_RETRY_INTERVAL))
                    } else {
                        Either::Right(std::future::pending())
                    }
                    .fuse();
                    loop {
                        futures_util::select_biased! {
                            update = changes.recv().fuse() => match update {
                                Ok(Some(next)) if menu.same_session(&next) => menu = next,
                                Ok(Some(next)) => break SupervisorState::Starting(next),
                                Ok(None) => {
                                    status_tx.set(TrayStatus::Idle);
                                    break SupervisorState::Idle;
                                }
                                Err(_) => return,
                            },
                            () = delay => break SupervisorState::Starting(menu),
                        }
                    }
                }
            };
        }
    });
    Tray {
        updates,
        next_session: 1,
        session: None,
        status,
        _task: task,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn icon_rgba(size: u32) -> io::Result<Vec<u8>> {
    let svg = include_bytes!("../../../../../assets/brand/mark.svg");
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut pixmap = Pixmap::new(size, size)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "托盘图标尺寸无效"))?;
    let bounds = tree.root().abs_layer_bounding_box();
    let side = size as f32;
    let scale = (side * 0.36).round() * 2. / bounds.height();
    let transform = Transform::from_scale(scale, scale).post_translate(
        side / 2. - (bounds.x() + bounds.width() / 2.) * scale,
        side / 2. - (bounds.y() + bounds.height() / 2.) * scale,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut pixels = pixmap.take();
    if !cfg!(target_os = "macos") {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            if pixel[3] != 0 {
                pixel[..3].copy_from_slice(&[131, 139, 149]);
            }
        }
    }
    Ok(pixels)
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        fmt, io,
        sync::{Arc, Mutex, PoisonError},
    };

    use async_channel::{Receiver, RecvError, Sender};
    use ksni::{
        Handle, Icon, MenuItem, OfflineReason, ToolTip, TrayMethods as _,
        menu::{CheckmarkItem, StandardItem, SubMenu},
    };

    use super::{Event, TrayCommand, TrayContent, TrayItem, icon_rgba};
    use crate::{APP_ID, APP_NAME};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WatcherState {
        Starting,
        Online,
        Lost,
    }

    pub(super) enum CreateError {
        Icon(io::Error),
        Native(ksni::Error),
    }

    impl fmt::Display for CreateError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Icon(error) => error.fmt(formatter),
                Self::Native(error) => error.fmt(formatter),
            }
        }
    }

    pub(super) struct NativeTray<A> {
        handle: Handle<StatusNotifier<A>>,
        events: Receiver<Selection<A>>,
        revision: u64,
    }

    impl<A: Clone + Send + 'static> NativeTray<A> {
        pub(super) async fn create(content: &TrayContent<A>) -> Result<Self, CreateError> {
            let icons = [16, 32]
                .into_iter()
                .map(make_icon)
                .collect::<io::Result<_>>()
                .map_err(CreateError::Icon)?;
            let (sender, events) = async_channel::unbounded();
            let watcher = Arc::new(Mutex::new(WatcherState::Starting));
            let handle = StatusNotifier {
                icons,
                sender,
                content: content.clone(),
                revision: 0,
                watcher: watcher.clone(),
            }
            .disable_dbus_name(crate::flatpak_id().is_some())
            .spawn()
            .await
            .map_err(CreateError::Native)?;
            let lost = {
                let mut state = watcher.lock().unwrap_or_else(PoisonError::into_inner);
                match *state {
                    WatcherState::Starting | WatcherState::Online => {
                        *state = WatcherState::Online;
                        false
                    }
                    WatcherState::Lost => true,
                }
            };
            if lost {
                handle.shutdown().await;
                return Err(CreateError::Native(ksni::Error::WontShow));
            }
            Ok(Self { handle, events, revision: 0 })
        }

        pub(super) async fn shutdown(self) {
            self.handle.shutdown().await;
        }

        pub(super) async fn recv(&self) -> Result<Event<A>, RecvError> {
            loop {
                if let Some(event) = self.events.recv().await?.into_event(self.revision) {
                    return Ok(event);
                }
            }
        }

        pub(super) async fn set_content(&mut self, content: &TrayContent<A>) -> bool {
            let revision = self.revision.wrapping_add(1);
            if self
                .handle
                .update(|tray| {
                    tray.revision = revision;
                    tray.content = content.clone();
                })
                .await
                .is_some()
            {
                self.revision = revision;
                true
            } else {
                false
            }
        }
    }

    impl<A> Drop for NativeTray<A> {
        fn drop(&mut self) {
            if !self.handle.is_closed() {
                drop(self.handle.shutdown());
            }
        }
    }

    enum Selection<A> {
        Toggle,
        Menu(u64, TrayCommand<A>),
        Offline,
    }

    impl<A> Selection<A> {
        fn into_event(self, current: u64) -> Option<Event<A>> {
            match self {
                Self::Toggle => Some(Event::Command(TrayCommand::ToggleWindow)),
                Self::Menu(_, TrayCommand::Quit) => Some(Event::Command(TrayCommand::Quit)),
                Self::Menu(revision, command) if revision == current => Some(Event::Command(command)),
                Self::Menu(..) => None,
                Self::Offline => Some(Event::Offline),
            }
        }
    }

    #[test]
    fn menu_refresh_preserves_quit_but_discards_stale_actions() {
        let quit = Selection::<()>::Menu(1, TrayCommand::Quit);
        assert!(matches!(quit.into_event(2), Some(Event::Command(TrayCommand::Quit))));
        assert!(Selection::Menu(1, TrayCommand::Run(())).into_event(2).is_none());
        assert!(matches!(
            Selection::Menu(2, TrayCommand::Run(())).into_event(2),
            Some(Event::Command(TrayCommand::Run(())))
        ));
    }

    struct StatusNotifier<A> {
        icons: Vec<Icon>,
        sender: Sender<Selection<A>>,
        content: TrayContent<A>,
        revision: u64,
        watcher: Arc<Mutex<WatcherState>>,
    }

    impl<A: Clone + Send + 'static> ksni::Tray for StatusNotifier<A> {
        fn id(&self) -> String {
            APP_ID.into()
        }

        fn title(&self) -> String {
            APP_NAME.into()
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: self.content.tooltip().into(),
                ..Default::default()
            }
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            self.icons.clone()
        }

        fn activate(&mut self, _: i32, _: i32) {
            let _ = self.sender.try_send(Selection::Toggle);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            menu_items(&self.content.items, self.revision)
        }

        fn watcher_offline(&self, _: OfflineReason) -> bool {
            *self.watcher.lock().unwrap_or_else(PoisonError::into_inner) = WatcherState::Lost;
            let _ = self.sender.try_send(Selection::Offline);
            false
        }
    }

    fn make_icon(size: u32) -> io::Result<Icon> {
        let mut data = icon_rgba(size)?;
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        Ok(Icon { width: size as i32, height: size as i32, data })
    }

    fn menu_items<A: Clone + Send + 'static>(
        items: &[TrayItem<A>],
        revision: u64,
    ) -> Vec<MenuItem<StatusNotifier<A>>> {
        items
            .iter()
            .map(|item| match item {
                TrayItem::Separator => MenuItem::Separator,
                TrayItem::Status(label) => StandardItem {
                    label: label.replace('_', "__"),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                TrayItem::Item { label, command, checked } => {
                    let label = label.replace('_', "__");
                    let command = command.clone();
                    let activate = Box::new(move |tray: &mut StatusNotifier<A>| {
                        let _ = tray.sender.try_send(Selection::Menu(revision, command.clone()));
                    });
                    match checked {
                        Some(checked) => CheckmarkItem {
                            label,
                            activate,
                            checked: *checked,
                            ..Default::default()
                        }
                        .into(),
                        None => StandardItem { label, activate, ..Default::default() }.into(),
                    }
                }
                TrayItem::Submenu { label, items } => SubMenu {
                    label: label.replace('_', "__"),
                    submenu: menu_items(items, revision),
                    ..Default::default()
                }
                .into(),
            })
            .collect()
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod muda {
    use std::{collections::HashMap, sync::Arc};

    use async_channel::{Receiver, RecvError, Sender};
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{
            self, CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuEventHandler, MenuId, MenuItem,
            PredefinedMenuItem, Submenu,
        },
    };

    use super::{Event, TrayCommand, TrayContent, TrayItem, icon_rgba};

    pub(super) struct NativeTray<A> {
        icon: TrayIcon,
        commands: HashMap<MenuId, Binding<A>>,
        events: Receiver<Selection>,
        previous_menu_handler: Option<MenuEventHandler>,
    }

    enum Selection {
        OpenMenu,
        Menu(MenuId),
        #[cfg(target_os = "windows")]
        Toggle,
    }

    struct Binding<A> {
        command: TrayCommand<A>,
        check: Option<(CheckMenuItem, bool)>,
    }

    impl<A: Clone> NativeTray<A> {
        pub(super) async fn create(
            content: &TrayContent<A>,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            let (sender, events) = async_channel::unbounded();
            let builder = TrayIconBuilder::new();
            #[cfg(target_os = "macos")]
            let builder = {
                const SIZE: u32 = 36;
                builder.with_icon_templated(Icon::from_rgba_with_scale(
                    icon_rgba(SIZE)?,
                    SIZE,
                    SIZE,
                    2.,
                )?)
            };
            #[cfg(target_os = "windows")]
            let builder = {
                use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
                let size = if unsafe { GetSystemMetrics(SM_CXSMICON) } > 16 {
                    32
                } else {
                    16
                };
                builder.with_icon(Icon::from_rgba(icon_rgba(size)?, size, size)?)
            };
            let mut commands = HashMap::new();
            let menu = make_menu(&content.items, &mut commands)?;
            let tooltip = tooltip_text(content.tooltip());
            install_click_handler();
            let icon = builder
                .with_tooltip(tooltip.as_ref())
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(false)
                .build()?;
            #[cfg(windows)]
            icon.set_tooltip(Some(tooltip.as_ref()))?;
            *CLICK_TARGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some((icon.id().clone(), sender.clone()));
            let previous_menu_handler = MenuEvent::set_event_handler(Some(Arc::new(move |event| {
                let _ = sender.try_send(Selection::Menu(event.id));
            })));
            Ok(Self { icon, commands, events, previous_menu_handler })
        }

        pub(super) async fn shutdown(self) {
            drop(self);
        }

        pub(super) async fn recv(&self) -> Result<Event<A>, RecvError> {
            loop {
                match self.events.recv().await? {
                    #[cfg(target_os = "macos")]
                    Selection::OpenMenu => self.icon.show_menu(),
                    #[cfg(windows)]
                    Selection::OpenMenu => return Ok(Event::OpenMenu),
                    Selection::Menu(id) => {
                        if let Some(binding) = self.commands.get(&id) {
                            if let Some((item, checked)) = &binding.check {
                                item.set_checked(*checked);
                            }
                            return Ok(Event::Command(binding.command.clone()));
                        }
                    }
                    #[cfg(target_os = "windows")]
                    Selection::Toggle => return Ok(Event::Command(TrayCommand::ToggleWindow)),
                }
            }
        }

        #[cfg(windows)]
        pub(super) fn show_menu(&self, dark: bool) {
            use gpui_kit::component::native_menu::apply_menu_theme;
            use windows::Win32::Foundation::HWND;

            unsafe { apply_menu_theme(HWND(self.icon.window_handle()), dark) };
            self.icon.show_menu();
        }

        #[cfg(windows)]
        pub(super) fn set_visible(&self, visible: bool) -> bool {
            match self.icon.set_visible(visible) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("无法切换托盘图标可见性：{error}");
                    false
                }
            }
        }

        #[cfg(windows)]
        pub(super) async fn resume(&mut self, content: &TrayContent<A>) -> bool {
            while self.events.try_recv().is_ok() {}
            self.set_content(content).await && self.set_visible(true)
        }

        pub(super) async fn set_content(&mut self, content: &TrayContent<A>) -> bool {
            let mut commands = HashMap::new();
            match make_menu(&content.items, &mut commands) {
                Ok(menu) => {
                    if let Err(error) =
                        self.icon.set_tooltip(Some(tooltip_text(content.tooltip()).as_ref()))
                    {
                        eprintln!("无法更新托盘提示：{error}");
                        return false;
                    }
                    self.icon.set_menu(Some(Box::new(menu)));
                    self.commands = commands;
                    true
                }
                Err(error) => {
                    eprintln!("无法更新托盘菜单：{error}");
                    false
                }
            }
        }
    }

    fn tooltip_text(text: &str) -> std::borrow::Cow<'_, str> {
        #[cfg(windows)]
        {
            const TOOLTIP_LIMIT: usize = 127;
            if text.encode_utf16().count() > TOOLTIP_LIMIT {
                let mut units = 0;
                for (index, character) in text.char_indices() {
                    units += character.len_utf16();
                    if units >= TOOLTIP_LIMIT {
                        return format!("{}…", &text[..index]).into();
                    }
                }
            }
        }
        text.into()
    }

    #[cfg(all(test, windows))]
    #[test]
    fn tooltip_preserves_windows_utf16_limit() {
        let fits = format!("{}🎞", "片".repeat(125));
        assert_eq!(tooltip_text(&fits), fits);
        assert_eq!(tooltip_text(&format!("{fits}段")), format!("{}…", "片".repeat(125)));
    }

    impl<A> Drop for NativeTray<A> {
        fn drop(&mut self) {
            MenuEvent::set_event_handler(self.previous_menu_handler.take());
            let mut target = CLICK_TARGET.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if target.as_ref().is_some_and(|(id, _)| id == self.icon.id()) {
                *target = None;
            }
        }
    }

    static CLICK_TARGET: std::sync::Mutex<Option<(tray_icon::TrayIconId, Sender<Selection>)>> =
        std::sync::Mutex::new(None);

    fn install_click_handler() {
        use tray_icon::{MouseButton, MouseButtonState};
        TrayIconEvent::set_event_handler(Some(|event| {
            let TrayIconEvent::Click { id, button, button_state, .. } = event else {
                return;
            };
            let selection = match (button, button_state) {
                #[cfg(target_os = "macos")]
                (MouseButton::Left | MouseButton::Right, MouseButtonState::Down) => Selection::OpenMenu,
                #[cfg(target_os = "windows")]
                (MouseButton::Right, MouseButtonState::Up) => Selection::OpenMenu,
                #[cfg(target_os = "windows")]
                (MouseButton::Left, MouseButtonState::Up) => Selection::Toggle,
                _ => return,
            };
            if let Some((target, sender)) = CLICK_TARGET
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                && id == *target
            {
                let _ = sender.try_send(selection);
            }
        }));
    }

    fn make_menu<A: Clone>(
        items: &[TrayItem<A>],
        commands: &mut HashMap<MenuId, Binding<A>>,
    ) -> menu::Result<Menu> {
        let menu = Menu::new();
        append_items(items, commands, &|item| menu.append(item))?;
        Ok(menu)
    }

    fn append_items<A: Clone>(
        items: &[TrayItem<A>],
        commands: &mut HashMap<MenuId, Binding<A>>,
        append: &dyn Fn(&dyn IsMenuItem) -> menu::Result<()>,
    ) -> menu::Result<()> {
        for item in items {
            match item {
                TrayItem::Separator => append(&PredefinedMenuItem::separator())?,
                TrayItem::Status(label) => {
                    append(&MenuItem::new(label.replace('&', "&&"), false, None))?
                }
                TrayItem::Item { label, command, checked } => {
                    let label = label.replace('&', "&&");
                    let (id, check) = match checked {
                        Some(checked) => {
                            let item = CheckMenuItem::new(label, true, *checked, None);
                            append(&item)?;
                            (item.id().clone(), Some((item, *checked)))
                        }
                        None => {
                            let item = MenuItem::new(label, true, None);
                            append(&item)?;
                            (item.id().clone(), None)
                        }
                    };
                    commands.insert(id, Binding { command: command.clone(), check });
                }
                TrayItem::Submenu { label, items } => {
                    let submenu = Submenu::new(label.replace('&', "&&"), true);
                    append_items(items, commands, &|item| submenu.append(item))?;
                    append(&submenu)?;
                }
            }
        }
        Ok(())
    }
}
