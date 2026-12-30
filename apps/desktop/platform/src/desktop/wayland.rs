use std::error::Error;

use gpui_kit::{AnyWindowHandle, App, AsyncApp, AsyncWindowContext, Global, Window};
use tokio::sync::watch;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_registry::{Event, WlRegistry},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
    self, Capability, ExtBackgroundEffectManagerV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

pub(super) fn border_only() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("niri") || name.eq_ignore_ascii_case("Hyprland"))
    }) || std::env::var_os("NIRI_SOCKET").is_some()
        || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

#[derive(Clone, Copy, Default)]
pub struct WaylandCapabilities {
    pub activation: bool,
    pub layer_shell_on_demand: bool,
    pub background_blur: bool,
}

impl Global for WaylandCapabilities {}

impl WaylandCapabilities {
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    fn detect() -> Result<Self, Box<dyn Error>> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Probe>(&connection)?;
        let (activation, layer_shell_on_demand, kde_blur, ext_blur_advertised) =
            globals.contents().with_list(|list| {
                let supports = |name: &str, version| {
                    list.iter()
                        .any(|global| global.interface == name && global.version >= version)
                };
                (
                    supports(XdgActivationV1::interface().name, 1),
                    supports("zwlr_layer_shell_v1", 4),
                    supports("org_kde_kwin_blur_manager", 1),
                    supports(ExtBackgroundEffectManagerV1::interface().name, 1),
                )
            });
        let background_blur = if ext_blur_advertised {
            let mut probe = Probe::default();
            if let Ok(manager) =
                globals.bind::<ExtBackgroundEffectManagerV1, _, _>(&queue.handle(), 1..=1, ())
            {
                let _ = queue.roundtrip(&mut probe);
                manager.destroy();
                let _ = connection.flush();
                probe.ext_blur.unwrap_or(true)
            } else {
                kde_blur
            }
        } else {
            kde_blur
        };
        globals.destroy();
        Ok(Self { activation, layer_shell_on_demand, background_blur })
    }

    pub(super) fn init(cx: &mut App) {
        if cx.compositor_name() != "Wayland" {
            return;
        }
        let detection = cx
            .background_executor()
            .spawn(async { Self::detect().map_err(|error| error.to_string()) });
        cx.spawn(async move |cx| match detection.await {
            Ok(capabilities) => cx.update(|cx| {
                cx.set_global(capabilities);
                cx.refresh_windows();
            }),
            Err(error) => eprintln!("无法检测 Wayland 窗口协议：{error}"),
        })
        .detach();
    }
}

#[derive(Default)]
struct Probe {
    ext_blur: Option<bool>,
}

impl Dispatch<WlRegistry, GlobalListContents> for Probe {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for Probe {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.ext_blur = Some(flags.into_result().is_ok_and(|c| c.contains(Capability::Blur)));
        }
    }
}
delegate_noop!(Probe: ignore XdgActivationV1);

pub(super) fn activate(window: &Window, token: String) -> Result<(), Box<dyn Error>> {
    let display = window.display_handle()?;
    let surface = HasWindowHandle::window_handle(window)?;
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (display.as_raw(), surface.as_raw())
    else {
        return Err("当前窗口未使用 Wayland".into());
    };
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast())? };
    let surface = WlSurface::from_id(&connection, id)?;
    let (globals, queue) = registry_queue_init::<Probe>(&connection)?;
    let activation = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ());
    globals.destroy();
    let activation = activation?;
    activation.activate(token, &surface);
    activation.destroy();
    connection.flush()?;
    Ok(())
}

struct MainWindow {
    handle: watch::Sender<Option<AnyWindowHandle>>,
    show: fn(&mut App),
}

impl Global for MainWindow {}

pub(super) fn sync_main(handle: Option<AnyWindowHandle>, show: fn(&mut App), cx: &mut App) {
    if let Some(main) = cx.try_global::<MainWindow>() {
        main.handle.send_replace(handle);
    } else if handle.is_some() {
        cx.set_global(MainWindow { handle: watch::Sender::new(handle), show });
    }
}

pub struct WaylandOwner {
    handle: watch::Receiver<Option<AnyWindowHandle>>,
    show: fn(&mut App),
}

impl WaylandOwner {
    pub fn for_window(window: &Window, cx: &App) -> Option<Self> {
        let main = cx.try_global::<MainWindow>()?;
        (*main.handle.borrow() == Some(window.window_handle()))
            .then(|| Self { handle: main.handle.subscribe(), show: main.show })
    }

    pub fn is_detached(&self) -> bool {
        self.handle.borrow().is_none()
    }

    pub fn reveal(&self, cx: &AsyncApp) {
        if self.is_detached() {
            cx.update(self.show);
        }
    }

    pub async fn reattach(&mut self, cx: &mut AsyncWindowContext) {
        if !self.handle.has_changed().unwrap_or(false) {
            return;
        }
        let Ok(handle) = self.handle.wait_for(Option::is_some).await.map(|value| *value) else {
            return;
        };
        if let Some(handle) = handle
            && let Ok(current) = handle.update(cx, |_, window, cx| window.to_async(cx))
        {
            *cx = current;
        }
    }
}
