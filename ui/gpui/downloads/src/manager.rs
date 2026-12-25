use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use app_core::offline::{Entry, Key, Options, State};
use gpui_kit::{App, Context, Entity, Task, Window, prelude::*};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_core::{
    incognito::Incognito,
    services::{application, CurrentSettings},
};
use ui_kit::ui::{self, Palette, ConfirmAction};
use ui_nsh_widgets::downloads::{Command, Phase, Queue, QueueAction, RowAction, TaskRow, Transfer};
use crate::{Downloads, ProgressChanged, global};

type Rows = Arc<Mutex<Queue<Key>>>;

struct Scene {
    rows: Rows,
    send: async_channel::Sender<Command<Key>>,
}

struct Host {
    theme: ui::nsh_host::DesktopTheme,
    transport: Arc<dyn nsh_core::image::loader::Transport>,
    app: Entity<AppView>,
}

pub struct DownloadManager {
    rows: Rows,
    send: async_channel::Sender<Command<Key>>,
    host: Option<Host>,
    covers: Option<Task<()>>,
    _events: Task<()>,
    sample: Option<(Key, u64, Instant)>,
}

impl DownloadManager {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        play: impl Fn(Key, &mut Window, &mut App) + 'static,
    ) -> Self {
        let queue = global(cx);
        let (send, events) = async_channel::bounded(32);
        let dispatch = cx.spawn_in(window, async move |this, cx| {
            while let Ok(command) = events.recv().await {
                if this
                    .update_in(cx, |_, window, cx| {
                        let entity = global(cx);
                        let remove = match command {
                            Command::Queue(QueueAction::ClearCompleted) => entity
                                .read(cx)
                                .entries()
                                .unwrap_or_default()
                                .iter()
                                .filter(|e| e.state == State::Complete)
                                .map(Entry::key)
                                .collect(),
                            Command::Queue(action) => {
                                entity.update(cx, |downloads, cx| {
                                    downloads.set_paused(action == QueueAction::Pause, cx)
                                });
                                return;
                            }
                            Command::Row(key, action) => {
                                let Some(entry) = entity.read(cx).get(&key) else {
                                    return;
                                };
                                match action {
                                    RowAction::Delete => vec![key],
                                    RowAction::Folder if entry.state == State::Complete => {
                                        return cx.open_with_system(&entry.directory());
                                    }
                                    RowAction::Primary => match entry.state {
                                        State::Complete => return play(key, window, cx),
                                        State::DeleteFailed(_) => vec![key],
                                        _ => return entity.update(cx, |d, cx| d.activate(&key, cx)),
                                    },
                                    _ => return,
                                }
                            }
                        };
                        if remove.is_empty() {
                            return;
                        }
                        let answer = ui::confirm(
                            window,
                            cx,
                            format!("删除 {} 项离线缓存？", remove.len()),
                            Some("下载任务和本地文件将一并删除。".into()),
                            ConfirmAction::Danger("删除"),
                        );
                        cx.spawn(async move |_, cx| {
                            if answer.recv().await == Ok(true) {
                                cx.update(|cx| entity.update(cx, |d, cx| d.remove(remove, cx)));
                            }
                        })
                        .detach();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut view = Self {
            rows: Arc::new(Mutex::new(Queue { rows: vec![], loading: true, notice: None })),
            host: None,
            covers: None,
            _events: dispatch,
            send,
            sample: None,
        };
        cx.observe(&queue, |view, _, cx| view.reload(cx)).detach();
        cx.observe_global::<Incognito>(|view, cx| view.reload(cx)).detach();
        cx.subscribe(&queue, |view, queue, _: &ProgressChanged, cx| {
            view.progress(queue.read(cx), cx)
        })
        .detach();
        view.reload(cx);
        view
    }

    fn update(&self, cx: &App) {
        if let Some(Host { app, .. }) = &self.host {
            let _ = app.read(cx).send_host_event_now("queue", nsh_core::JsonValue::Null);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let entity = global(cx);
        let downloads = entity.read(cx);
        let remember = !cx.try_global::<Incognito>().is_some_and(|mode| mode.is_enabled());
        let entries = downloads.entries();
        let notice = downloads
            .notice
            .clone()
            .or_else(|| entries.err().filter(|_| !downloads.opening()).map(str::to_owned));
        let entries = entries.unwrap_or_default();
        let rows = entries
            .iter()
            .map(|entry| (entry.key(), row(entry, remember)))
            .collect();
        *self.rows.lock().unwrap_or_else(|e| e.into_inner()) =
            Queue { rows, loading: downloads.opening(), notice };
        self.update(cx);
        let complete = entries
            .iter()
            .filter(|entry| entry.state == State::Complete && entry.episode.cover.is_some())
            .cloned()
            .collect::<Vec<_>>();
        self.covers = None;
        if complete.is_empty() {
            return;
        }
        let app = application(cx);
        self.covers = Some(cx.spawn(async move |this, cx| {
            let covers = cx
                .background_executor()
                .spawn(async move {
                    complete
                        .iter()
                        .filter_map(|entry| {
                            Some((entry.key(), app.offline().cover(entry)?.to_str()?.to_owned()))
                        })
                        .collect::<BTreeMap<_, _>>()
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                for (key, row) in &mut view.rows.lock().unwrap_or_else(|e| e.into_inner()).rows {
                    row.cover = covers.get(key).cloned();
                }
                view.update(cx);
            });
        }));
    }

    fn progress(&mut self, downloads: &Downloads, cx: &App) {
        let now = Instant::now();
        if self
            .sample
            .as_ref()
            .is_some_and(|(_, _, at)| now.duration_since(*at) < Duration::from_millis(400))
        {
            return;
        }
        let Some(entry) = downloads
            .entries()
            .unwrap_or_default()
            .iter()
            .find(|e| e.state == State::Downloading)
        else {
            return;
        };
        let key = entry.key();
        let bytes = entry.progress.bytes;
        let speed = self
            .sample
            .replace((key.clone(), bytes, now))
            .and_then(|(last, n, at)| {
                (key == last && n <= bytes)
                    .then(|| ((bytes - n) as f64 / now.duration_since(at).as_secs_f64()) as u64)
            });
        if let Some((_, row)) = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rows
            .iter_mut()
            .find(|(k, _)| *k == key)
        {
            row.transfer.bytes = bytes;
            row.transfer.total = entry.progress.total;
            row.transfer.speed = speed;
        }
        self.update(cx);
    }
}

fn row(entry: &Entry, remember: bool) -> TaskRow {
    let e = &entry.episode;
    let mut badges = vec![format!("P{}", e.part)];
    match entry.options {
        Options::Video { video, .. } => badges.push(ui::quality::video_label(video, "视频").into()),
        Options::Audio { audio_quality } => {
            badges.push(ui::quality::audio_label(audio_quality, "音频").into())
        }
    }
    let phase = match entry.state {
        State::Complete => Phase::Complete,
        State::Downloading => Phase::Downloading,
        State::Queued => Phase::Queued,
        State::Paused => Phase::Paused,
        State::Removing => Phase::Removing,
        State::DeleteFailed(_) => Phase::DeleteFailed,
        State::Failed(_) => Phase::Failed,
    };
    TaskRow {
        title: if e.title.is_empty() || e.title == e.video_title {
            e.video_title.clone()
        } else {
            format!("{} · {}", e.video_title, e.title)
        },
        cover: None,
        badges,
        prioritize: true,
        folder: phase == Phase::Complete,
        duration: if e.duration_ms > 0 {
            ui_core::format::clock(e.duration_ms / 1000)
        } else {
            String::new()
        },
        transfer: Transfer {
            phase,
            bytes: entry.progress.bytes,
            total: entry.progress.total,
            speed: None,
            playback: remember.then_some((entry.position_ms, e.duration_ms)),
        },
    }
}

mod content {
    use super::Scene;
    use nsh_core::prelude::*;
    use ui_nsh_widgets::downloads;
    #[component]
    pub(super) fn Manager() -> impl IntoElement {
        let Some(scene) = engine_context::<Scene>() else {
            return view();
        };
        let style = ui_kit::ui::nsh_host::provide_desktop_theme();
        let source = scene.rows.clone();
        let read = move || source.lock().unwrap_or_else(|err| err.into_inner()).clone();
        let rows = signal(read());
        on_host_event("queue", move |_| rows.set(read()));
        let tx = stored(scene.send.clone());
        downloads::manager(style, rows, ui_kit::ui::format_bytes, move |command| {
            let _ = tx.with(|tx| tx.try_send(command));
        })
    }
}

impl Render for DownloadManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let scale = cx.global::<CurrentSettings>().0.scale();
        let transport = ui::nsh_host::desktop_image_transport(cx);
        if let Some(host) = &self.host
            && Arc::ptr_eq(&host.transport, &transport)
            && host.theme.sync(&host.app, palette, scale, cx).is_ok()
        {
            return host.app.clone();
        }
        let theme = ui::nsh_host::DesktopTheme::new(palette, scale);
        let scene = Scene { rows: self.rows.clone(), send: self.send.clone() };
        let app = cx.new(|cx| {
            let options = AppOptions {
                transparent: true,
                cache: CacheOptions::off(),
                context: nsh_core::element::EngineContext::default().with(scene),
                ..Default::default()
            };
            let app = theme.view(options, window, cx).hosted(window);
            app.load(nsh_platform_gpui::App::Rust(Root::of::<content::Manager>()));
            app
        });
        self.host = Some(Host { theme, transport, app: app.clone() });
        app
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{links::Bvid, offline::Kind};
    use gpui_kit::{TestAppContext, TestDispatcher};
    use std::num::NonZeroU64;

    #[test]
    fn desktop_queue_dispatches_the_visible_key_after_replacing_a_task() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let key = Key {
            bvid: Bvid::from_aid(NonZeroU64::MIN).unwrap(),
            cid: NonZeroU64::MIN,
            kind: Kind::Video,
        };
        let rows = Arc::new(Mutex::new(Queue {
            rows: vec![(key.clone(), TaskRow { title: "分集".into(), ..Default::default() })],
            loading: false,
            notice: None,
        }));
        let (send, requests) = async_channel::bounded(4);
        let (host, cx) = app.add_window_view(|window, cx| {
            let scene = Scene { rows: rows.clone(), send };
            let theme = ui::nsh_host::DesktopTheme::new(Palette::LIGHT, 1.);
            let options = AppOptions {
                context: nsh_core::element::EngineContext::default().with(scene),
                transparent: true,
                cache: CacheOptions::off(),
                ..Default::default()
            };
            let app = theme.view(options, window, cx).hosted(window);
            app.load(nsh_platform_gpui::App::Rust(Root::of::<content::Manager>()));
            app
        });
        cx.run_until_parked();
        let replacement = Key { kind: Kind::Audio, ..key };
        rows.lock().unwrap().rows[0].0 = replacement.clone();
        cx.update(|_, cx| {
            host.read(cx)
                .send_host_event_now("queue", nsh_core::JsonValue::Null)
                .unwrap()
        });
        cx.run_until_parked();
        let center = cx.update(|_, cx| {
            let mut center = None;
            host.read(cx).visit_element_bounds(|name, bounds| {
                if name == "download-0" {
                    center = Some(bounds.center())
                }
            });
            center.unwrap()
        });
        cx.simulate_mouse_move(center, None, Default::default());
        cx.simulate_click(center, Default::default());
        cx.run_until_parked();
        assert!(
            matches!(requests.try_recv(),Ok(Command::Row(key,RowAction::Primary)) if key==replacement)
        );
    }
}
