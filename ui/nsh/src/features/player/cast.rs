use std::sync::atomic::{AtomicBool, Ordering};

use nsh_client::cast::{self, ActiveSession, Device, Protocol};

use super::*;
use crate::kit::controls::{ButtonVariant, button};
use crate::kit::sheet::{SheetConfig, adaptive_sheet, styled_row};

#[derive(Clone)]
enum Discovery {
    Idle,
    Searching,
    Found(Vec<Device>),
    Failed(String),
}

#[derive(Clone, Copy)]
pub(super) struct CastState {
    protocol: Signal<Protocol>,
    discovery: Signal<Discovery>,
    active: Signal<Option<ActiveSession>>,
    busy: Signal<bool>,
    paused: Signal<bool>,
    volume: Signal<u8>,
    remote_position: Stored<f64>,
    message: Signal<Option<String>>,
    pending_cancel: Stored<Option<Arc<AtomicBool>>>,
    search_task: Task,
    control_task: Task,
}

impl CastState {
    pub(super) fn new() -> Self {
        Self {
            protocol: signal(Protocol::Dlna),
            discovery: signal_with(Discovery::Idle, SignalEquals::Never),
            active: signal_with(None, SignalEquals::Never),
            busy: signal(false),
            paused: signal(false),
            volume: signal(50),
            remote_position: stored(0.),
            message: signal(None),
            pending_cancel: stored(None),
            search_task: Task::new(),
            control_task: Task::new(),
        }
    }
}

fn protocol_label(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Dlna => "DLNA",
        Protocol::Chromecast => "Chromecast",
    }
}

impl Player {
    pub(super) fn can_cast(self) -> bool {
        self.shell.caps.cast
            && self.offline.is_none()
            && !self.audio_only()
            && !self.access.get_untracked().is_limited()
            && !self.detail.get().video.interactive
    }

    pub(super) fn open_cast(self) {
        if !self.can_cast() {
            self.message("当前视频暂不支持投屏");
            return;
        }
        self.set_surface(PlayerSurface::Cast);
        let protocol = self.cast.protocol.get_untracked();
        if matches!(
            self.cast.discovery.get_untracked(),
            Discovery::Idle | Discovery::Failed(_)
        ) {
            self.discover_cast(protocol);
        }
    }

    pub(super) fn close_cast(self) {
        if self.surface.get_untracked() == PlayerSurface::Cast {
            self.set_surface(PlayerSurface::None);
            self.reveal();
        }
    }

    fn discover_cast(self, protocol: Protocol) {
        self.cast.protocol.set(protocol);
        self.cast.discovery.set(Discovery::Searching);
        self.cast.message.set(None);
        let client = self.shell.client.get();
        self.cast.search_task.start(async move {
            let result = client
                .read(Priority::Interactive, move |app| {
                    Ok(cast::discover(app, protocol))
                })
                .await;
            let state = match result {
                Ok(Ok(devices)) => Discovery::Found(devices),
                Ok(Err(error)) => Discovery::Failed(error),
                Err(_) => Discovery::Failed("无法搜索局域网设备，请重试。".into()),
            };
            self.cast.discovery.set(state);
        });
    }

    fn start_cast(self, device: Device) {
        if self.cast.busy.get_untracked() {
            return;
        }
        if self
            .cast
            .active
            .with_untracked(|active| active.as_ref().is_some_and(|s| *s.device() == device))
        {
            return;
        }
        let target = self.with_catalog(|playback| {
            let playback = playback?;
            cast::Target::from_playback(&self.detail.get(), &self.active_clip(), playback)
        });
        let Some(target) = target else {
            self.cast.message.set(Some("当前视频暂不支持投屏".into()));
            return;
        };
        let position = self.position() as f64 / 1000.;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cast.pending_cancel.replace(Some(cancel.clone()));
        self.cast.busy.set(true);
        self.cast
            .message
            .set(Some(format!("正在连接 {}…", device.name)));
        let client = self.shell.client.get();
        self.cast.control_task.start(async move {
            let canceled = cancel.clone();
            let started = client
                .read(Priority::Interactive, move |app| {
                    let result = cast::start(app, &target, device, position);
                    if canceled.load(Ordering::Relaxed) {
                        if let Ok(session) = result {
                            let _ = session.stop();
                        }
                        return Ok(Err("投屏已取消。".into()));
                    }
                    Ok(result)
                })
                .await;
            let previous = match started {
                Ok(Ok(session)) => {
                    let next = ActiveSession::new(session);
                    let prev = self.cast.active.get_untracked();
                    self.cast.active.set(Some(next));
                    self.cast.paused.set(false);
                    self.cast.remote_position.replace(position);
                    self.command("pause", Value::Null);
                    self.cast.message.set(None);
                    prev
                }
                Ok(Err(error)) => {
                    self.cast.message.set(Some(format!("投屏失败：{error}")));
                    None
                }
                Err(_) => {
                    self.cast.message.set(Some("投屏失败，请重试。".into()));
                    None
                }
            };
            if let Some(prev) = previous {
                let _ = client
                    .read(Priority::Background, move |_| {
                        let _ = prev.stop();
                        Ok(())
                    })
                    .await;
            }
            self.cast.pending_cancel.replace(None);
            self.cast.busy.set(false);
        });
    }

    fn toggle_cast_playback(self) {
        let Some(active) = self.cast.active.get_untracked() else {
            return;
        };
        if self.cast.busy.get_untracked() {
            return;
        }
        let next_paused = !self.cast.paused.get_untracked();
        self.cast.busy.set(true);
        let client = self.shell.client.get();
        self.cast.control_task.start(async move {
            let result = client
                .read(Priority::Interactive, move |_| {
                    Ok(if next_paused {
                        active.pause()
                    } else {
                        active.play()
                    })
                })
                .await;
            match result {
                Ok(Ok(())) => {
                    self.cast.paused.set(next_paused);
                    self.cast.message.set(None);
                }
                Ok(Err(error)) => self.cast.message.set(Some(error)),
                Err(_) => self.cast.message.set(Some("投屏控制失败".into())),
            }
            self.cast.busy.set(false);
        });
    }

    fn seek_cast(self, delta: f64) {
        let Some(active) = self.cast.active.get_untracked() else {
            return;
        };
        if self.cast.busy.get_untracked() {
            return;
        }
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        let current = self.cast.remote_position.get();
        let target = if duration > 0. {
            (current + delta).clamp(0., duration)
        } else {
            (current + delta).max(0.)
        };
        self.cast.busy.set(true);
        let client = self.shell.client.get();
        self.cast.control_task.start(async move {
            let result = client
                .read(Priority::Interactive, move |_| Ok(active.seek(target)))
                .await;
            match result {
                Ok(Ok(())) => {
                    self.cast.remote_position.replace(target);
                    self.cast
                        .message
                        .set(Some(format!("已跳转至 {}", clock(target as u64))));
                }
                Ok(Err(error)) => self.cast.message.set(Some(error)),
                Err(_) => self.cast.message.set(Some("投屏跳转失败".into())),
            }
            self.cast.busy.set(false);
        });
    }

    fn step_cast_volume(self, delta: i16) {
        let Some(active) = self.cast.active.get_untracked() else {
            return;
        };
        if self.cast.busy.get_untracked() {
            return;
        }
        let next = (i16::from(self.cast.volume.get_untracked()) + delta).clamp(0, 100) as u8;
        self.cast.busy.set(true);
        let client = self.shell.client.get();
        self.cast.control_task.start(async move {
            let result = client
                .read(Priority::Interactive, move |_| Ok(active.set_volume(next)))
                .await;
            match result {
                Ok(Ok(())) => {
                    self.cast.volume.set(next);
                    self.cast.message.set(Some(format!("投屏音量 {next}%")));
                }
                Ok(Err(error)) => self.cast.message.set(Some(error)),
                Err(_) => self.cast.message.set(Some("投屏音量调节失败".into())),
            }
            self.cast.busy.set(false);
        });
    }

    fn stop_cast(self) {
        if self.cast.busy.get_untracked() {
            return;
        }
        let Some(active) = self.cast.active.get_untracked() else {
            return;
        };
        self.cast.active.set(None);
        self.cast.busy.set(true);
        self.cast.message.set(Some("正在停止投屏…".into()));
        let client = self.shell.client.get();
        self.cast.control_task.start(async move {
            let result = client
                .read(Priority::Interactive, move |_| Ok(active.stop()))
                .await;
            match result {
                Ok(Ok(())) => self.cast.message.set(Some("已停止投屏".into())),
                Ok(Err(error)) => self
                    .cast
                    .message
                    .set(Some(format!("停止投屏失败：{error}"))),
                Err(_) => self.cast.message.set(None),
            }
            self.cast.busy.set(false);
        });
    }

    pub(super) fn end_cast(self) {
        self.cast.search_task.cancel();
        self.cast.control_task.cancel();
        if let Some(cancel) = self.cast.pending_cancel.replace(None) {
            cancel.store(true, Ordering::Relaxed);
        }
        self.cast.busy.set(false);
        if let Some(active) = self.cast.active.get_untracked() {
            self.cast.active.set(None);
            let client = self.shell.client.get();
            let _ = client.save(move |_| {
                let _ = active.stop();
                Ok(())
            });
        }
    }

    pub(super) fn cast_panel(self) -> View {
        let ctx = self.shell.ui_ctx;
        let mut config = SheetConfig::new("player-cast", "投屏").translucent();
        config.content_height = Some(420.);
        let body = view()
            .flex_1()
            .min_h_0()
            .p(px(12.))
            .gap(px(10.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .children([Protocol::Dlna, Protocol::Chromecast].map(|protocol| {
                        button(
                            ctx,
                            None,
                            protocol_label(protocol),
                            ButtonVariant::Subtle,
                            || false,
                            move || self.cast.protocol.get() == protocol,
                            move || !self.cast.busy.get(),
                            move || self.discover_cast(protocol),
                        )
                        .test_id(if protocol == Protocol::Dlna {
                            "cast-proto-dlna"
                        } else {
                            "cast-proto-chromecast"
                        })
                    }))
                    .child(view().flex_1())
                    .child(
                        button(
                            ctx,
                            None,
                            "重新搜索",
                            ButtonVariant::Ghost,
                            || false,
                            || false,
                            move || {
                                !matches!(self.cast.discovery.get(), Discovery::Searching)
                                    && !self.cast.busy.get()
                            },
                            move || self.discover_cast(self.cast.protocol.get_untracked()),
                        )
                        .test_id("cast-refresh"),
                    ),
            )
            .child(dynamic(move || {
                let active = self.cast.active.get()?;
                let name = active.device().name.clone();
                let proto = protocol_label(active.device().protocol());
                Some(
                    view()
                        .rounded(px(tokens::radius::MD))
                        .bg(move || tokens::INK.rgba().opacity(0.06))
                        .p(px(10.))
                        .gap(px(8.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(label(
                                    format!("正在投屏 · {name} ({proto})"),
                                    14.,
                                    tokens::INK,
                                ))
                                .child(
                                    button(
                                        ctx,
                                        None,
                                        "停止",
                                        ButtonVariant::Subtle,
                                        || false,
                                        || false,
                                        move || !self.cast.busy.get(),
                                        move || self.stop_cast(),
                                    )
                                    .test_id("cast-stop"),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    button(
                                        ctx,
                                        None,
                                        move || {
                                            if self.cast.paused.get() {
                                                "继续"
                                            } else {
                                                "暂停"
                                            }
                                        },
                                        ButtonVariant::Primary,
                                        || false,
                                        || false,
                                        move || !self.cast.busy.get(),
                                        move || self.toggle_cast_playback(),
                                    )
                                    .test_id("cast-toggle"),
                                )
                                .child(button(
                                    ctx,
                                    None,
                                    "−15秒",
                                    ButtonVariant::Subtle,
                                    || false,
                                    || false,
                                    move || !self.cast.busy.get(),
                                    move || self.seek_cast(-15.),
                                ))
                                .child(button(
                                    ctx,
                                    None,
                                    "+15秒",
                                    ButtonVariant::Subtle,
                                    || false,
                                    || false,
                                    move || !self.cast.busy.get(),
                                    move || self.seek_cast(15.),
                                ))
                                .child(button(
                                    ctx,
                                    None,
                                    "音量−",
                                    ButtonVariant::Subtle,
                                    || false,
                                    || false,
                                    move || !self.cast.busy.get(),
                                    move || self.step_cast_volume(-10),
                                ))
                                .child(button(
                                    ctx,
                                    None,
                                    "音量+",
                                    ButtonVariant::Subtle,
                                    || false,
                                    || false,
                                    move || !self.cast.busy.get(),
                                    move || self.step_cast_volume(10),
                                )),
                        ),
                )
            }))
            .child(dynamic(move || {
                self.cast
                    .message
                    .get()
                    .map(|msg| label(msg, 13., tokens::MUTED))
            }))
            .child(view().flex_1().min_h_0().child(dynamic(move || {
                match self.cast.discovery.get() {
                    Discovery::Idle | Discovery::Searching => label(
                        format!(
                            "正在搜索 {} 设备…",
                            protocol_label(self.cast.protocol.get())
                        ),
                        14.,
                        tokens::MUTED,
                    )
                    .into_element(),
                    Discovery::Failed(error) => label(error, 14., tokens::MUTED).into_element(),
                    Discovery::Found(devices) if devices.is_empty() => label(
                        format!("未找到 {} 设备", protocol_label(self.cast.protocol.get())),
                        14.,
                        tokens::MUTED,
                    )
                    .into_element(),
                    Discovery::Found(devices) => {
                        let devices = Arc::<[Device]>::from(devices);
                        list(devices.len(), move |at| {
                            let device = devices[at.index()].clone();
                            let title = device.name.clone();
                            let addr = device.address.to_string();
                            let cmp = stored(device.clone());
                            styled_row(
                                ctx,
                                None,
                                title,
                                addr,
                                || false,
                                move || {
                                    self.cast.active.with(|active| {
                                        active
                                            .as_ref()
                                            .is_some_and(|s| cmp.with(|d| *s.device() == *d))
                                    })
                                },
                                false,
                                move || !self.cast.busy.get(),
                                move || self.start_cast(device.clone()),
                                true,
                                false,
                            )
                            .min_h(px(40.))
                            .h(px(40.))
                            .px(px(6.))
                            .test_id(&format!("cast-device-{}", at.index()))
                        })
                        .flex_1()
                        .estimated_item_size(px(40.))
                        .into_element()
                    }
                }
            })));
        adaptive_sheet(ctx, config, move || self.close_cast(), body)
    }
}
