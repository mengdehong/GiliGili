use std::error::Error;

use gpui_kit::Window;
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
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

struct Activation;

impl Dispatch<WlRegistry, GlobalListContents> for Activation {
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
delegate_noop!(Activation: ignore XdgActivationV1);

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
    let id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast())? };
    let surface = WlSurface::from_id(&connection, id)?;
    let (globals, queue) = registry_queue_init::<Activation>(&connection)?;
    let activation = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ());
    globals.destroy();
    let activation = activation?;
    activation.activate(token, &surface);
    activation.destroy();
    connection.flush()?;
    Ok(())
}
