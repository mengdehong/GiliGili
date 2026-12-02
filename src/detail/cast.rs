use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use giligili::bilibili::streams::{Media, VideoQuality};
use gpui_kit::{
    Context, Div, Stateful, Task, Window,
    component::{Disableable, button::Button},
    div,
    prelude::*,
    px, rgb, rgba,
};

use crate::{account_view::playback_account, chromecast, dlna, ui};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Dlna,
    Chromecast,
}

impl Protocol {
    fn label(self) -> &'static str {
        match self {
            Self::Dlna => "DLNA 投屏",
            Self::Chromecast => "Chromecast",
        }
    }

    fn discover(self) -> Result<Vec<Device>, String> {
        match self {
            Self::Dlna => {
                dlna::discover().map(|devices| devices.into_iter().map(Device::Dlna).collect())
            }
            Self::Chromecast => chromecast::discover()
                .map(|devices| devices.into_iter().map(Device::Chromecast).collect()),
        }
    }
}

#[derive(Clone)]
enum Device {
    Dlna(dlna::Device),
    Chromecast(oxicast::DeviceInfo),
}

impl Device {
    fn label(&self) -> (&str, std::net::IpAddr) {
        match self {
            Self::Dlna(device) => (&device.name, device.address),
            Self::Chromecast(device) => (&device.name, device.ip),
        }
    }

    fn matches(&self, session: &Session) -> bool {
        match (self, session) {
            (Self::Dlna(device), Session::Dlna(session)) => device == session.device(),
            (Self::Chromecast(device), Session::Chromecast(session)) => {
                (device.ip, device.port) == (session.device.ip, session.device.port)
            }
            _ => false,
        }
    }

    fn start(self, media: Media, title: &str, position: f64) -> Result<Session, String> {
        match self {
            Self::Dlna(device) => dlna::Session::start(device, media, title).map(Session::Dlna),
            Self::Chromecast(device) => {
                chromecast::Session::start(device, media, title, position).map(Session::Chromecast)
            }
        }
    }
}

enum Session {
    Dlna(dlna::Session),
    Chromecast(chromecast::Session),
}

impl Session {
    fn receiver(&self) -> (Protocol, &str) {
        match self {
            Self::Dlna(session) => (Protocol::Dlna, &session.device().name),
            Self::Chromecast(session) => (Protocol::Chromecast, &session.device.name),
        }
    }

    fn stop(self) -> Result<(), String> {
        match self {
            Self::Dlna(session) => session.stop(),
            Self::Chromecast(session) => session.stop(),
        }
    }
}

impl DetailView {
    pub(super) fn cast_buttons(&self, cx: &Context<Self>) -> [Stateful<Div>; 2] {
        [Protocol::Dlna, Protocol::Chromecast].map(|protocol| {
            let label = protocol.label();
            let active = self
                .cast
                .session
                .as_ref()
                .is_some_and(|session| session.receiver().0 == protocol);
            ui::button(self.palette, label, label, active)
                .on_click(cx.listener(move |view, _, _, cx| view.discover_devices(protocol, cx)))
        })
    }

    fn discover_devices(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        if matches!(self.cast.discovery, Some((active, Discovery::Searching { .. })) if active == protocol)
        {
            return;
        }
        self.cast.discovery = Some((
            protocol,
            Discovery::Searching {
                _task: cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_spawn(async move { protocol.discover() })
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
        if self.cast.pending.is_some()
            || self
                .cast
                .session
                .as_ref()
                .is_some_and(|session| device.matches(session))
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
        let episode = self
            .season
            .as_ref()
            .and_then(|season| season.playback_episode());
        let quality = self
            .media
            .quality()
            .unwrap_or(VideoQuality::default().code());
        let api = self.api.clone();
        let position = match &self.playback {
            Playback::Active { status, .. } if status.position.is_finite() => {
                status.position.max(0.)
            }
            _ => 0.,
        };
        let pending = Arc::new(AtomicBool::new(false));
        self.cast.pending = Some(pending.clone());
        self.cast.message = Some(format!("正在连接 {}…", device.label().0));
        cx.spawn(async move |view, cx| {
            let canceled = pending.clone();
            let result = cx
                .background_spawn(async move {
                    let account = playback_account().map_err(|error| error.to_string())?;
                    let media = api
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
                view.cast.message = match unclaimed.take().unwrap() {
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
        if self.cast.pending.is_some() {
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
        let Cast {
            pending, session, ..
        } = std::mem::take(&mut self.cast);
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
        let palette = self.palette;
        let busy = self.cast.pending.is_some();
        let (protocol, discovery) = self.cast.discovery.as_ref()?;
        let protocol = *protocol;
        let selected = self.cast.session.as_ref();
        let status = |text: &str| {
            div()
                .px_2()
                .py_3()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(text.to_owned())
        };
        let devices = match discovery {
            Discovery::Searching { .. } => {
                status(&format!("正在搜索 {} 设备…", protocol.label())).into_any_element()
            }
            Discovery::Failed(error) => status(error).into_any_element(),
            Discovery::Found(devices) if devices.is_empty() => {
                status(&format!("未找到 {} 设备", protocol.label())).into_any_element()
            }
            Discovery::Found(devices) => div()
                .id("cast-devices")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(216.))
                .overflow_y_scroll()
                .children(devices.iter().enumerate().map(|(index, device)| {
                    let active = selected.is_some_and(|session| device.matches(session));
                    let (name, address) = device.label();
                    let label = format!("{name} · {address}");
                    let device = device.clone();
                    Button::new(("cast-device", index))
                        .label(label)
                        .disabled(busy || active)
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.start_cast(device.clone(), cx)),
                        )
                }))
                .into_any_element(),
        };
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
                        .flex()
                        .flex_col()
                        .gap_2()
                        .w_full()
                        .max_w(px(400.))
                        .rounded_lg()
                        .p_3()
                        .bg(rgb(palette.surface))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child(protocol.label()),
                                )
                                .child(
                                    Button::new("refresh-cast-devices")
                                        .label("重新搜索")
                                        .disabled(matches!(discovery, Discovery::Searching { .. }))
                                        .on_click(cx.listener(
                                            move |view, _, _: &mut Window, cx| {
                                                view.discover_devices(protocol, cx)
                                            },
                                        )),
                                )
                                .child(ui::button(palette, "close-cast", "关闭", false).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.close_cast_panel();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(devices)
                        .children(selected.map(|session| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .child(format!("正在投屏到 {}", session.receiver().1)),
                                )
                                .child(
                                    Button::new("stop-cast")
                                        .label("停止投屏")
                                        .disabled(busy)
                                        .on_click(cx.listener(|view, _, _, cx| view.stop_cast(cx))),
                                )
                        }))
                        .children(self.cast.message.as_deref().map(status)),
                ),
        )
    }
}
