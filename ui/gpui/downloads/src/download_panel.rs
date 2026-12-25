use ui_core::network::{Priority, ReadExecutor};
use std::collections::BTreeSet;

use app_core::{
    RequestError,
    accounts::Identity,
    download::{Catalog, EpisodeIndex, Picker, Quality, Source, Streams},
    offline::Kind,
};
use gpui_kit::{
    App, Context, Entity, Subscription, Window, Task,
    base::input::{InputEvent, InputState},
    component::WindowExt,
    prelude::*,
};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use ui_nsh_widgets::downloads::{Episode as EpisodeRow, Picker as Model, PickerAction as Action, Selector};

use ui_core::{actions::ShowOffline, services::application, snapshot::Read};
use ui_kit::ui::{self, Palette};

use crate::downloads;

struct EpisodeAvailability {
    available: BTreeSet<EpisodeIndex>,
    count: usize,
    can_select_all: bool,
}

impl EpisodeAvailability {
    fn load(picker: &Picker, kind: Kind, cx: &App) -> Result<Self, String> {
        let available = available(picker.catalog(), kind, cx)?;
        let mut result = Self { available, count: 0, can_select_all: false };
        result.update(picker);
        Ok(result)
    }

    fn update(&mut self, picker: &Picker) {
        self.count = picker.selected().intersection(&self.available).count();
        self.can_select_all = picker
            .visible()
            .iter()
            .any(|id| self.available.contains(id) && !picker.selected().contains(id));
    }
}

struct Selection {
    picker: Picker,
    availability: Result<EpisodeAvailability, String>,
    reference: EpisodeIndex,
    streams: Read<AvailableStreams>,
    video: Option<u32>,
    audio: Option<u32>,
}

struct AvailableStreams {
    account: Identity,
    streams: Streams,
}

pub struct DownloadPanel {
    source: Source,
    origin: Origin,
    selection: Read<Selection>,
    query: Entity<InputState>,
    _query_events: Subscription,
    host: Option<Host>,
    events: async_channel::Sender<Action>,
    _dispatch: Task<()>,
    _queue_events: Subscription,
    play_info: bool,
    kind: Kind,
    notice: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Playback,
    Comments,
}

impl DownloadPanel {
    pub fn new(source: Source, origin: Origin, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("搜集数或标题"));
        let query_events = cx.subscribe(&query, |panel, query, event, cx| {
            if matches!(event, InputEvent::Change)
                && let Read::Ready(selection) = &mut panel.selection
                && selection.picker.filter(&query.read(cx).value())
            {
                if let Ok(availability) = &mut selection.availability {
                    availability.update(&selection.picker);
                }
                cx.notify();
            }
        });
        let (events, receiver) = async_channel::bounded(32);
        let dispatch = cx.spawn_in(window, async move |this, cx| {
            while let Ok(action) = receiver.recv().await {
                if this
                    .update_in(cx, |panel, window, cx| panel.handle(action, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut panel = Self {
            source,
            origin,
            selection: Read::Idle,
            query,
            _query_events: query_events,
            host: None,
            events,
            _dispatch: dispatch,
            _queue_events: cx.observe(&downloads::global(cx), |panel, _, cx| {
                panel.refresh_availability(cx);
            }),
            play_info: true,
            kind: Kind::Video,
            notice: None,
        };
        panel.load(cx);
        panel
    }

    fn refresh_availability(&mut self, cx: &mut Context<Self>) {
        if let Read::Ready(selection) = &mut self.selection {
            selection.availability = EpisodeAvailability::load(&selection.picker, self.kind, cx);
            cx.notify();
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        let api = application(cx);
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let account = api.playback_account()?;
                    api.downloads().download_catalog(&source, account.cookie.as_ref())
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.selection = result
                    .map(|catalog| {
                        let reference = catalog.selected;
                        let picker = Picker::new(catalog);

                        Selection {
                            availability: EpisodeAvailability::load(&picker, panel.kind, cx),
                            picker,
                            reference,
                            streams: Read::Idle,
                            video: None,
                            audio: None,
                        }
                    })
                    .into();
                panel.load_qualities(cx);
                cx.notify();
            });
        });
        self.selection = Read::Loading { _task: task };
        cx.notify();
    }

    fn load_qualities(&mut self, cx: &mut Context<Self>) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        let reference = selection.reference;
        let candidates = std::iter::once(reference)
            .chain(
                selection
                    .picker
                    .selected()
                    .iter()
                    .copied()
                    .filter(|&index| index != reference),
            )
            .filter_map(|index| {
                selection
                    .picker
                    .catalog()
                    .episode(index)
                    .cloned()
                    .map(|episode| (index, episode))
            })
            .collect::<Vec<_>>();
        let api = application(cx);
        let task = cx.spawn(async move |this, cx| {
            let executor = cx.background_executor();
            let mut selected = reference;
            let account_api = api.clone();
            let result = match executor.spawn(async move { account_api.playback_account() }).await {
                Ok(account) => {
                    let identity = account.uid.map_or(Identity::Guest, Identity::Saved);
                    let mut result =
                        Err(RequestError::Unavailable("所选分集没有可缓存的视频流。".into()));
                    for (index, episode) in candidates {
                        let api = api.clone();
                        let cookie = account.cookie.clone();
                        result = executor
                            .spawn_read(Priority::Interactive, async move {
                                api.downloads().download_streams(&episode, 127, cookie.as_ref())
                            })
                            .await;
                        if result.is_ok() {
                            selected = index;
                            break;
                        }
                    }
                    result.map(|streams| AvailableStreams { account: identity, streams })
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |panel, cx| {
                if let Read::Ready(selection) = &mut panel.selection {
                    if let Ok(available) = &result {
                        selection.reference = selected;
                        selection.video = choice(&available.streams.video, selection.video);
                        selection.audio = choice(&available.streams.audio, selection.audio);
                    } else {
                        selection.video = None;
                        selection.audio = None;
                    }
                    selection.streams = result.into();
                }
                cx.notify();
            });
        });
        selection.streams = Read::Loading { _task: task };
        cx.notify();
    }

    fn change_selection(
        &mut self,
        prefer: Option<EpisodeIndex>,
        edit: impl FnOnce(&mut Picker, &BTreeSet<EpisodeIndex>) -> bool,
        cx: &mut Context<Self>,
    ) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        let Ok(availability) = &mut selection.availability else {
            return;
        };
        if !edit(&mut selection.picker, &availability.available) {
            return;
        }
        availability.update(&selection.picker);
        let available = &availability.available;
        let selected = selection.picker.selected();
        if (!selected.contains(&selection.reference) || !matches!(selection.streams, Read::Ready(_)))
            && let Some(next) = prefer
                .filter(|id| selected.contains(id) && available.contains(id))
                .or_else(|| selected.intersection(available).next().copied())
        {
            selection.reference = next;
            self.load_qualities(cx);
        }
        self.notice = None;
        cx.notify();
    }

    fn change_scope(
        &mut self,
        edit: impl FnOnce(&mut Picker) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        if !edit(&mut selection.picker) {
            return;
        }
        if let Ok(availability) = &mut selection.availability {
            availability.update(&selection.picker);
        }

        self.query.update(cx, |query, cx| query.set_value("", window, cx));
        self.notice = None;
        cx.notify();
    }

    fn enqueue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        let Read::Ready(streams) = &selection.streams else {
            return;
        };
        let account = streams.account;
        let Some(options) = self.kind.options(selection.video, selection.audio, self.play_info) else {
            return;
        };
        let Ok(available) = available(selection.picker.catalog(), self.kind, cx) else {
            return;
        };
        let episodes = selection
            .picker
            .selected()
            .iter()
            .filter(|index| available.contains(index))
            .filter_map(|&index| selection.picker.catalog().episode(index))
            .cloned()
            .collect::<Vec<_>>();
        if episodes.is_empty() {
            return;
        }
        self.notice = None;
        match downloads::global(cx).update(cx, |queue, cx| queue.enqueue(episodes, options, account, cx))
        {
            Ok(0) => window.push_notification("所选分集已在离线缓存中。", cx),
            Ok(count) => {
                selection.picker.clear();
                self.refresh_availability(cx);
                window.push_notification(format!("已将 {count} 集加入下载队列。"), cx);
            }
            Err(error) => self.notice = Some(format!("无法加入下载队列。{error}")),
        }
        cx.notify();
    }

    fn handle(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Retry => self.load(cx),
            Action::RetryStreams => self.load_qualities(cx),
            Action::Manager => window.dispatch_action(Box::new(ShowOffline), cx),
            Action::AudioOnly(audio) => {
                self.kind = if audio { Kind::Audio } else { Kind::Video };
                self.notice = None;
                self.refresh_availability(cx);
            }
            Action::Subtitles(enabled) => self.play_info = enabled,
            Action::Scope(scope) => self.change_scope(
                |picker| match scope {
                    None => picker.show_parts(),
                    Some(index) => picker.show_group(index),
                },
                window,
                cx,
            ),
            Action::Check(index, checked, extend) => {
                let Read::Ready(selection) = &self.selection else {
                    return;
                };
                if let Some(id) = selection.picker.visible().iter().copied().find(|id| id.get() == index)
                {
                    self.change_selection(
                        Some(id),
                        |picker, available| picker.check(id, checked, extend, available),
                        cx,
                    );
                }
            }
            Action::Current => self.change_selection(None, Picker::only_current, cx),
            Action::All => self.change_selection(None, Picker::check_visible, cx),
            Action::Clear => self.change_selection(None, |picker, _| picker.clear(), cx),
            Action::Confirm => self.enqueue(window, cx),
            Action::Video(id) | Action::Audio(id) => {
                if let Read::Ready(selection) = &mut self.selection
                    && let Read::Ready(available) = &selection.streams
                {
                    let (choices, selected) = if matches!(action, Action::Video(_)) {
                        (&available.streams.video, &mut selection.video)
                    } else {
                        (&available.streams.audio, &mut selection.audio)
                    };
                    if choices.iter().any(|q| q.id == id) {
                        *selected = Some(id);
                    }
                }
            }
            Action::Codec(_) => return,
        }
        cx.notify();
    }

    fn model(&self) -> Model {
        let mut model = Model::default();
        let selection = match &self.selection {
            Read::Ready(selection) => selection,
            Read::Failed(e) => {
                model.error = Some(e.to_string());
                return model;
            }
            _ => {
                model.loading = true;
                return model;
            }
        };
        let availability = match &selection.availability {
            Ok(value) => value,
            Err(error) => {
                model.error = Some(error.clone());
                return model;
            }
        };
        let picker = &selection.picker;
        let catalog = picker.catalog();
        model.audio_only = self.kind == Kind::Audio;
        model.subtitles = self.play_info;
        model.selected = availability.count;
        model.can_clear = !picker.selected().is_empty();
        model.notice = self.notice.clone();
        match &selection.streams {
            Read::Ready(available) => {
                let streams = &available.streams;
                if !model.audio_only {
                    model.streams.push(quality_selector(
                        Kind::Video,
                        &streams.video,
                        selection.video,
                        "无可用画质",
                    ));
                }
                model.streams.push(quality_selector(
                    Kind::Audio,
                    &streams.audio,
                    selection.audio,
                    if model.audio_only {
                        "无独立音轨"
                    } else {
                        "随视频流"
                    },
                ));
                model.can_confirm = availability.count > 0
                    && self
                        .kind
                        .options(selection.video, selection.audio, self.play_info)
                        .is_some();
                if model.can_confirm {
                    model.estimate = estimate(selection, streams, availability, self.kind)
                        .map(|bytes| format!("预计 {}", ui::format_bytes(bytes)));
                }
            }
            Read::Failed(error) => model.streams_error = Some(error.to_string()),
            _ => {}
        }
        if catalog.parts.len() > 1 || !catalog.groups.is_empty() {
            let mut options = Vec::new();
            if picker.has_parts() {
                options.push((
                    format!("当前分 P ({})", catalog.parts.len()),
                    picker.in_parts(),
                    Action::Scope(None),
                ));
            }
            options.extend(catalog.groups.iter().enumerate().map(|(index, group)| {
                (
                    format!("{} ({})", group.title, group.episodes.len()),
                    !picker.in_parts() && picker.group() == Some(index),
                    Action::Scope(Some(index)),
                )
            }));
            let label = options
                .iter()
                .find(|o| o.1)
                .map_or_else(|| "分集".to_owned(), |o| o.0.clone());
            model.scope = Some(Selector { label, options });
            model.search = picker.needs_search();
            model.current = availability
                .available
                .contains(&catalog.selected)
                .then_some(catalog.selected.get());
            model.reveal = Some(
                picker
                    .visible()
                    .iter()
                    .position(|id| *id == catalog.selected)
                    .unwrap_or(0),
            );
            model.episodes = picker
                .visible()
                .iter()
                .filter_map(|&id| {
                    let episode = catalog.episode(id)?;
                    let available = availability.available.contains(&id);
                    let mut title = if episode.title.is_empty() {
                        episode.video_title.clone()
                    } else {
                        episode.title.clone()
                    };
                    if !available {
                        title.push_str(" · 已添加");
                    }
                    if self.origin == Origin::Playback && id == catalog.selected {
                        title.push_str(" · 播放中");
                    }
                    Some(EpisodeRow {
                        id: id.get(),
                        title,
                        available,
                        selected: available && picker.selected().contains(&id),
                    })
                })
                .collect();
        }
        model
    }
}

fn stream_bytes(video: Option<&Quality>, audio: Option<&Quality>) -> Option<u64> {
    if video.is_some_and(|q| q.tracks.is_empty()) || audio.is_some_and(|q| q.tracks.is_empty()) {
        return None;
    }
    video
        .into_iter()
        .flat_map(|q| &q.tracks)
        .chain(audio.and_then(|q| q.tracks.first()))
        .try_fold(0u64, |n, track| n.checked_add(track.size.filter(|size| *size > 0)?))
        .filter(|n| *n > 0)
}

fn estimate(
    selection: &Selection,
    streams: &Streams,
    availability: &EpisodeAvailability,
    kind: Kind,
) -> Option<u64> {
    let video = if kind == Kind::Video {
        Some(streams.video.iter().find(|q| Some(q.id) == selection.video)?)
    } else {
        None
    };
    let audio = match selection.audio {
        Some(id) => Some(streams.audio.iter().find(|q| q.id == id)?),
        None => streams.audio.first(),
    };
    let bytes = stream_bytes(video, audio)?;
    let picker = &selection.picker;
    let mut selected = picker.selected().intersection(&availability.available);
    if availability.count == 1
        && picker.selected().contains(&selection.reference)
        && availability.available.contains(&selection.reference)
    {
        return Some(bytes);
    }
    let duration = selected.try_fold(0u64, |acc, &id| {
        let ms = picker.catalog().episode(id)?.duration_ms;
        (ms > 0).then_some(())?;
        acc.checked_add(ms)
    })?;
    let estimate = (bytes as u128 * duration as u128).checked_div(streams.duration_ms as u128)?;
    u64::try_from(estimate).ok()
}

fn quality_selector(kind: Kind, qualities: &[Quality], selected: Option<u32>, empty: &str) -> Selector {
    let title = if kind == Kind::Video { "画质" } else { "音质" };
    let value = qualities
        .iter()
        .find(|q| Some(q.id) == selected)
        .map_or(empty, |q| quality_text(kind, q).0);
    let options = qualities
        .iter()
        .map(|quality| {
            let (name, detail) = quality_text(kind, quality);
            let label = detail.map_or_else(|| name.to_owned(), |value| format!("{name} · {value}"));
            (
                label,
                Some(quality.id) == selected,
                if kind == Kind::Video {
                    Action::Video(quality.id)
                } else {
                    Action::Audio(quality.id)
                },
            )
        })
        .collect();
    Selector { label: format!("{title} · {value}"), options }
}

struct Search(Entity<InputState>);

impl NativeComponent for Search {
    fn set_prop(&mut self, _: &str, _: Option<&nsh_core::JsonValue>, _: &mut Window, _: &mut App) {}
    fn render(&mut self, _: &mut Window, cx: &mut App) -> Option<gpui_kit::AnyElement> {
        Some(ui::page::search_input(&self.0, cx).w_full().into_any_element())
    }
}

struct Host {
    app: Entity<AppView>,
    scene: Scene,
}

#[derive(Clone)]
struct Scene {
    model: Arc<Mutex<Model>>,
    events: async_channel::Sender<Action>,
    palette: Palette,
    scale: f32,
}

pub(crate) mod content {
    use nsh_core::prelude::*;
    use ui_nsh_widgets::{
        downloads,
        library_list::desktop_style,
        tokens::{UiPalette, provide_palette},
    };
    use super::Scene;

    pub(crate) fn theme(p: super::Palette) {
        provide_palette(computed(move || UiPalette {
            surface: rgb(p.surface),
            popover: rgb(p.popover),
            ink: rgb(p.ink),
            muted: rgb(p.muted),
            border: rgb(p.border),
            hover: rgb(p.hover),
            selection: rgb(p.selection),
            accent: rgb(p.accent),
            ..Default::default()
        }));
    }

    #[component]
    pub(super) fn Panel() -> impl IntoElement {
        let Some(scene) = engine_context::<Scene>() else {
            return view();
        };
        let p = scene.palette;
        let scale = scene.scale;
        theme(p);
        let source = scene.model.clone();
        let read = move || source.lock().unwrap_or_else(|err| err.into_inner()).clone();
        let state = signal(read());
        on_host_event("picker", move |_| state.set(read()));
        let events = stored(scene.events.clone());
        downloads::picker(
            computed(move || desktop_style(scale)),
            state,
            move || {
                view()
                    .w(px(144. * scale))
                    .h(px(30. * scale))
                    .child(native("episode-search").size_full())
            },
            move |event| {
                let _ = events.with(|tx| tx.try_send(event));
            },
        )
    }
}

impl Render for DownloadPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        let model = self.model();
        if let Some(host) = &self.host
            && host.scene.palette == palette
            && host.scene.scale == scale
        {
            let mut current = host.scene.model.lock().unwrap_or_else(|err| err.into_inner());
            if *current == model {
                return host.app.clone();
            }
            *current = model.clone();
            drop(current);
            if host
                .app
                .read(cx)
                .send_host_event_now("picker", nsh_core::JsonValue::Null)
                .is_ok()
            {
                return host.app.clone();
            }
        }
        let scene = Scene {
            events: self.events.clone(),
            model: Arc::new(Mutex::new(model)),
            palette,
            scale,
        };
        let query = self.query.clone();
        let app = cx.new(|cx| {
            let options = AppOptions {
                transparent: true,
                cache: CacheOptions::off(),
                context: nsh_core::element::EngineContext::default().with(scene.clone()),
                ..Default::default()
            };
            let app = AppView::new(options, window, cx)
                .fit_content_height(window)
                .overflow_visible();
            app.register_component("episode-search", Rc::new(move |_| Box::new(Search(query.clone()))));
            app.load(nsh_platform_gpui::App::Rust(Root::of::<content::Panel>()));
            app
        });
        self.host = Some(Host { app: app.clone(), scene });
        app
    }
}

fn choice(qualities: &[Quality], previous: Option<u32>) -> Option<u32> {
    previous
        .filter(|id| qualities.iter().any(|quality| quality.id == *id))
        .or_else(|| qualities.first().map(|quality| quality.id))
}

fn quality_text(kind: Kind, quality: &Quality) -> (&str, Option<&str>) {
    let description = quality.label.as_str();
    match kind {
        Kind::Video => {
            let name = ui::quality::video_label(quality.id, description);
            (name, (!description.is_empty() && name != description).then_some(description))
        }
        Kind::Audio => (
            ui::quality::audio_label(quality.id, description),
            ui::quality::nominal_audio_bitrate(quality.id),
        ),
    }
}

fn available(catalog: &Catalog, kind: Kind, cx: &App) -> Result<BTreeSet<EpisodeIndex>, String> {
    let entity = downloads::global(cx);
    let queue = entity.read(cx);
    let entries = match queue.entries() {
        Ok(entries) => entries,
        Err(message) if queue.opening() => return Err(message.to_owned()),
        Err(_) => &[],
    };
    Ok(kind.available(catalog, entries))
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};
    use app_core::{download::Episode, links::Bvid};
    use super::*;

    #[test]
    fn filtering_changes_select_all_without_losing_hidden_selections() {
        let bvid = Bvid::from_aid(NonZeroU64::MIN).unwrap();
        let entries = (1..=100)
            .map(|part| Episode {
                bvid: bvid.clone(),
                aid: None,
                cid: NonZeroU64::new(u64::from(part)).unwrap(),
                part: NonZeroU32::new(part).unwrap(),
                episode_id: None,
                video_title: String::new(),
                title: String::new(),
                cover: None,
                duration_ms: 0,
                group: None,
            })
            .collect();
        let mut picker = Picker::new(Catalog::new(entries, vec![], (&bvid, NonZeroU64::MIN)).unwrap());
        let mut availability = EpisodeAvailability {
            available: picker.visible().iter().copied().collect(),
            count: 0,
            can_select_all: false,
        };
        assert!(picker.filter("p100"));
        availability.update(&picker);
        assert_eq!(availability.count, 1);
        assert!(availability.can_select_all);
        assert!(picker.check_visible(&availability.available));
        availability.update(&picker);
        assert_eq!(availability.count, 2);
        assert!(!availability.can_select_all);
        assert!(picker.filter(""));
        availability.update(&picker);
        assert!(availability.can_select_all);
        assert_eq!(availability.count, 2);
    }

    #[test]
    fn storage_estimate_counts_all_video_segments_and_the_downloaded_audio_track() {
        let quality = |sizes: &[Option<u64>]| Quality {
            id: 1,
            label: String::new(),
            tracks: sizes
                .iter()
                .map(|size| app_core::download::Track {
                    urls: vec![],
                    size: *size,
                    duration_ms: 0,
                    identity: String::new(),
                })
                .collect(),
        };
        let video = quality(&[Some(12), Some(30)]);
        let audio = quality(&[Some(5), Some(6)]);
        assert_eq!(stream_bytes(Some(&video), Some(&audio)), Some(47));
        assert_eq!(stream_bytes(None, Some(&audio)), Some(5));
        assert_eq!(stream_bytes(Some(&quality(&[Some(12), None])), Some(&audio)), None);
        assert_eq!(stream_bytes(Some(&quality(&[Some(u64::MAX)])), Some(&audio)), None);
    }
}
