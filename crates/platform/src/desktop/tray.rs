use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use async_channel::Sender;
use gpui_kit::{App, Task};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

use super::{Desktop, DesktopView};
use crate::APP_NAME;

#[cfg(target_os = "linux")]
const TRAY_RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

enum Event {
    Toggle,
    Show,
    Quit,
    #[cfg(target_os = "linux")]
    TrayGone,
}

pub(super) fn start<T: DesktopView>(cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        let (sender, receiver) = async_channel::unbounded();
        let online = Arc::new(AtomicBool::new(false));
        let _tray = loop {
            match create(sender.clone(), online.clone()).await {
                Ok(tray) => break tray,
                #[cfg(target_os = "linux")]
                Err(ksni::Error::Watcher(_) | ksni::Error::WontShow) => {
                    cx.background_executor().timer(TRAY_RETRY_INTERVAL).await;
                }
                Err(error) => {
                    eprintln!("无法显示托盘图标：{error}");
                    return;
                }
            }
        };
        drop(sender);
        cx.update(|cx| cx.global_mut::<Desktop<T>>().tray_online = Some(online));
        while let Ok(event) = receiver.recv().await {
            cx.update(|cx| match event {
                Event::Toggle => Desktop::<T>::toggle(cx),
                Event::Show => Desktop::<T>::show(cx),
                Event::Quit => cx.quit(),
                #[cfg(target_os = "linux")]
                Event::TrayGone => {
                    if cx.global::<Desktop<T>>().window.is_none() {
                        Desktop::<T>::show(cx);
                    }
                }
            });
        }
    })
}

fn icon_rgba(size: u32) -> Vec<u8> {
    let svg = include_bytes!("../../assets/logo-tray.svg");
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default())
        .expect("embedded tray logo must be valid SVG");
    let mut pixmap = Pixmap::new(size, size).expect("tray icon dimensions must be valid");
    let view = tree.size();
    let transform = Transform::from_scale(size as f32 / view.width(), size as f32 / view.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut pixels = pixmap.take();
    if !cfg!(target_os = "macos") {
        for pixel in pixels.chunks_exact_mut(4) {
            if pixel[3] != 0 {
                pixel[..3].copy_from_slice(&[131, 139, 149]);
            }
        }
    }
    pixels
}

#[cfg(target_os = "linux")]
struct Tray {
    sender: Sender<Event>,
    online: Arc<AtomicBool>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::APP_ID.into()
    }

    fn title(&self) -> String {
        APP_NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 32].into_iter().map(|size| {
            let mut data = icon_rgba(size);
            for pixel in data.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            ksni::Icon { width: size as i32, height: size as i32, data }
        }).collect()
    }

    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.sender.try_send(Event::Toggle);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;

        vec![
            StandardItem {
                label: "显示窗口".into(),
                activate: Box::new(|tray: &mut Tray| {
                    let _ = tray.sender.try_send(Event::Show);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "退出 GiliGili".into(),
                activate: Box::new(|tray: &mut Tray| {
                    let _ = tray.sender.try_send(Event::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }

    fn watcher_online(&self) {
        self.online.store(true, Ordering::Release);
    }

    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        if self.online.swap(false, Ordering::AcqRel) {
            let _ = self.sender.try_send(Event::TrayGone);
        }
        true
    }
}

#[cfg(target_os = "linux")]
async fn create(
    sender: Sender<Event>,
    online: Arc<AtomicBool>,
) -> Result<ksni::Handle<Tray>, ksni::Error> {
    use ksni::TrayMethods as _;

    online.store(true, Ordering::Release);
    Tray { sender, online }.spawn().await
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
async fn create(
    sender: Sender<Event>,
    online: Arc<AtomicBool>,
) -> Result<tray_icon::TrayIcon, Box<dyn std::error::Error>> {
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    let builder = TrayIconBuilder::new();
    #[cfg(target_os = "macos")]
    let builder =
        builder.with_icon_templated(Icon::from_rgba_with_scale(icon_rgba(32), 32, 32, 2.)?);
    #[cfg(target_os = "windows")]
    let builder = {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
        let size = if unsafe { GetSystemMetrics(SM_CXSMICON) } > 16 {
            32
        } else {
            16
        };
        builder.with_icon(Icon::from_rgba(icon_rgba(size), size, size)?)
    };
    let menu = Menu::new();
    let show = MenuItem::new("显示窗口", true, None);
    let quit = MenuItem::new("退出 GiliGili", true, None);
    menu.append_items(&[&show, &quit])?;

    let tray = builder
        .with_tooltip(APP_NAME)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;
    let show_id = show.id().clone();
    let quit_id = quit.id().clone();
    let menu_sender = sender.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == show_id {
            let _ = menu_sender.try_send(Event::Show);
        } else if event.id == quit_id {
            let _ = menu_sender.try_send(Event::Quit);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = sender.try_send(Event::Toggle);
        }
    }));
    online.store(true, Ordering::Release);
    Ok(tray)
}
