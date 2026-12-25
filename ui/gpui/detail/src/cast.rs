use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use app_core::{
    cast::{Device, Protocol, Session},
    streams::VideoQuality,
};
use gpui_kit::{
    Context, Div, Task, Window,
    component::{Disableable, button::Button},
    div,
    prelude::*,
    px, rgb, rgba,
};

use ui_core::services::application;
use ui_kit::ui;

use super::{Command, DetailView, Load, Playback};

#[derive(Default)]
pub(super) struct Cast {
    discovery: Option<(Protocol, Discovery)>,
    session: Option<Session>,
    pending: Option<Arc<AtomicBool>>,
    message: Option<String>,
}

enum Discovery {
    Searching { _task: Task<()> },
    Found(Vec<Device>),
    Failed(String),
}

fn protocol_label(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Dlna => "DLNA 投屏",
        Protocol::Chromecast => "Chromecast",
    }
}

impl DetailView {
    pub(super) fn cast_buttons(&self, cx: &Context<Self>) -> [Button; 2] {
        [Protocol::Dlna, Protocol::Chromecast].map(|protocol| {
            let label = protocol_label(protocol);
            let active = self
                .cast
                .session
                .as_ref()
                .is_some_and(|session| session.device().protocol() == protocol);
            ui::button(label, label, active).on_click(cx.listener(move |view, _, _, cx| {
                view.close_control_panel();
                view.discover_devices(protocol, cx);
            }))
        })
    }

    fn discover_devices(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        if matches!(self.cast.discovery, Some((active, Discovery::Searching { .. })) if active == protocol)
        {
            return;
        }
        let app = application(cx);
        self.cast.discovery = Some((
            protocol,
            Discovery::Searching {
                _task: cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_spawn(async move { app.casting().discover_cast_devices(protocol) })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        view.cast.discovery = Some((
                            protocol,
                            match result {
                                Ok(devices) => Discovery::Found(devices),
                                Err(error) => Discovery::Failed(error),
                            },
                        ));
                        cx.notify();
                    });
                }),
            },
        ));
        cx.notify();
    }

    fn start_cast(&mut self, device: Device, cx: &mut Context<Self>) {
        if !self.playback_kind().supports_cast()
            || self.cast.pending.is_some()
            || self
                .cast
                .session
                .as_ref()
                .is_some_and(|session| device == *session.device())
        {
            return;
        }
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let Ok(start) = video.start else { return };
        let bvid = video.detail.bvid.clone();
        let title = video.detail.title.clone();
        let cid = self.interaction.active_cid().unwrap_or(start.cid);
        let episode = self.mode.season().and_then(|season| season.playback_episode());
        let quality = self.media.quality().unwrap_or(VideoQuality::default().code());
        let app = application(cx);
        let position = match &self.playback {
            Playback::Active { status, .. } if status.position.is_finite() => status.position.max(0.),
            _ => 0.,
        };
        let pending = Arc::new(AtomicBool::new(false));
        self.cast.pending = Some(pending.clone());
        self.cast.message = Some(format!("正在连接 {}…", device.name));
        cx.spawn(async move |view, cx| {
            let canceled = pending.clone();
            let result = cx
                .background_spawn(async move {
                    let account = app.playback_account().map_err(|error| error.to_string())?;
                    let media = app
                        .casting()
                        .cast_media(&bvid, cid, episode, quality, account.cookie.as_ref())
                        .map_err(|error| error.to_string())?;
                    if canceled.load(Ordering::Relaxed) {
                        return Err("投屏已取消。".into());
                    }
                    device.start(media, &title, position)
                })
                .await;
            let mut unclaimed = Some(result);
            let mut previous = None;
            let _ = view.update(cx, |view, cx| {
                if !view
                    .cast
                    .pending
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &pending))
                {
                    return;
                }
                let Some(result) = unclaimed.take() else {
                    return;
                };
                view.cast.message = match result {
                    Ok(session) => {
                        previous = view.cast.session.replace(session);
                        if let Playback::Active { player, .. } = &view.playback {
                            player.send(Command::SetPaused(true));
                        }
                        None
                    }
                    Err(error) => Some(format!("投屏失败。{error}")),
                };
                if previous.is_none() {
                    view.cast.pending = None;
                }
                cx.notify();
            });
            if let Some(session) = previous {
                let result = cx.background_spawn(async move { session.stop() }).await;
                let _ = view.update(cx, |view, cx| view.cast_finished(&pending, result, cx));
            } else if let Some(Ok(session)) = unclaimed {
                cx.background_spawn(async move {
                    let _ = session.stop();
                })
                .detach();
            }
        })
        .detach();
        cx.notify();
    }

    fn stop_cast(&mut self, cx: &mut Context<Self>) {
        if !self.playback_kind().supports_cast() || self.cast.pending.is_some() {
            return;
        }
        let Some(session) = self.cast.session.take() else {
            return;
        };
        let pending = Arc::new(AtomicBool::new(false));
        self.cast.pending = Some(pending.clone());
        self.cast.message = Some("正在停止投屏…".into());
        cx.spawn(async move |view, cx| {
            let result = cx.background_spawn(async move { session.stop() }).await;
            let _ = view.update(cx, |view, cx| view.cast_finished(&pending, result, cx));
        })
        .detach();
        cx.notify();
    }

    fn cast_finished(
        &mut self,
        pending: &Arc<AtomicBool>,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .cast
            .pending
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, pending))
        {
            self.cast.pending = None;
            self.cast.message = result.err().map(|error| format!("停止投屏失败。{error}"));
            cx.notify();
        }
    }

    pub(super) fn end_cast(&mut self, cx: &mut Context<Self>) {
        let Cast { pending, session, .. } = std::mem::take(&mut self.cast);
        if let Some(pending) = pending {
            pending.store(true, Ordering::Relaxed);
        }
        if let Some(session) = session {
            cx.background_spawn(async move {
                let _ = session.stop();
            })
            .detach();
        }
    }

    pub(super) fn close_cast_panel(&mut self) -> bool {
        self.cast.discovery.take().is_some()
    }

    pub(super) fn cast_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let palette = self.palette.player();
        let busy = self.cast.pending.is_some();
        let (protocol, discovery) = self.cast.discovery.as_ref()?;
        let protocol = *protocol;
        let selected = self.cast.session.as_ref();
        let refresh = Button::new("refresh-cast-devices")
            .w_full()
            .label("重新搜索")
            .disabled(matches!(discovery, Discovery::Searching { .. }))
            .on_click(
                cx.listener(move |view, _, _: &mut Window, cx| view.discover_devices(protocol, cx)),
            );
        let close =
            ui::button("close-cast", "关闭", false)
                .w_full()
                .on_click(cx.listener(|view, _, _, cx| {
                    view.close_cast_panel();
                    cx.notify();
                }));
        let mut slots = vec![refresh.into_any_element(), close.into_any_element()];
        let mut count = 0;
        let status = match discovery {
            Discovery::Searching { .. } => Some(format!("正在搜索 {} 设备…", protocol_label(protocol))),
            Discovery::Failed(error) => Some(error.to_string()),
            Discovery::Found(devices) if devices.is_empty() => {
                Some(format!("未找到 {} 设备", protocol_label(protocol)))
            }
            Discovery::Found(devices) => {
                count = devices.len();
                let (items, actions) = devices
                    .iter()
                    .enumerate()
                    .map(|(index, device)| {
                        let active = selected.is_some_and(|session| device == session.device());
                        let label = format!("{} · {}", device.name, device.address);
                        let device = device.clone();
                        let action = Button::new(("cast-device", index))
                            .size_full()
                            .accessibility_label(label.clone())
                            .disabled(busy || active)
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.start_cast(device.clone(), cx)),
                            );
                        ((label, active), action.into_any_element())
                    })
                    .unzip();
                slots.push(
                    div()
                        .id("cast-devices")
                        .size_full()
                        .overflow_y_scroll()
                        .child(ui::nsh_host::Surface {
                            id: "cast-rows".into(),
                            model: DeviceRows { items, busy },
                            palette,
                            slots: actions,
                        })
                        .into_any_element(),
                );
                None
            }
        };
        if selected.is_some() {
            if count == 0 {
                slots.push(div().into_any_element());
            }
            slots.push(
                Button::new("stop-cast")
                    .label("停止投屏")
                    .w_full()
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.stop_cast(cx)))
                    .into_any_element(),
            );
        }
        let model = Picker(ui_nsh_widgets::player::CastPicker {
            protocol: protocol_label(protocol),
            status,
            devices: count,
            session: selected.map(|session| session.device().name.clone()),
            message: self.cast.message.clone(),
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .p_3()
                .bg(rgba(0x090c1390))
                .occlude()
                .child(
                    div()
                        .w_full()
                        .max_w(px(400.))
                        .rounded_lg()
                        .p_3()
                        .bg(rgb(palette.surface))
                        .child(ui::nsh_host::Surface {
                            id: "cast-picker".into(),
                            model,
                            slots,
                            palette,
                        }),
                ),
        )
    }
}
#[derive(PartialEq)]
struct Picker(ui_nsh_widgets::player::CastPicker);
impl ui::nsh_host::Widget for Picker {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        self.0
            .view(ui::nsh_host::desktop_scale(), |i| ui::nsh_host::slot(i).size_full())
    }
}

#[derive(PartialEq)]
struct DeviceRows {
    items: Vec<(String, bool)>,
    busy: bool,
}
impl ui::nsh_host::Widget for DeviceRows {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        ui_nsh_widgets::player::cast_devices(
            &self.items,
            self.busy,
            ui::nsh_host::desktop_scale(),
            |i| ui::nsh_host::slot(i).absolute().inset_0().size_full(),
        )
    }
}
