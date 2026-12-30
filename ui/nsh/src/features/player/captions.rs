//! Keep a named selection across qualities and related episodes. Resolved
//! indices and text are local to a part and are never written to history.
use nsh_client::captions::{
    Captions, Catalog, Choice, MAX_LOCAL_SUBTITLE_BYTES, Selected, Selection, Track, Transcript,
    parse_local_subtitle,
};
use nsh_client::preferences::{CAPTION_SCALES, CaptionPosition};
use nsh_core::picker::{FilePickRequest, PickedStatus};

use super::*;

const OFFSETS: [i32; 15] = [
    -5000, -3000, -2000, -1500, -1000, -500, -250, 0, 250, 500, 1000, 1500, 2000, 3000, 5000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Tracks,
    Settings,
    Second,
    Delay,
    Position,
    Size,
}

impl Panel {
    pub(super) fn parent(self, tv: bool) -> Option<Self> {
        match self {
            Self::Tracks => None,
            Self::Settings => Some(Self::Tracks),
            _ if tv => Some(Self::Tracks),
            _ => Some(Self::Settings),
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Tracks => "字幕",
            Self::Settings => "字幕设置",
            Self::Second => "第二字幕",
            Self::Delay => "字幕时间校正",
            Self::Position => "字幕位置",
            Self::Size => "字幕大小",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub(super) choice: Stored<Selection>,
    previous: Stored<Option<Selection>>,
    pub(super) active: Signal<Option<Selected>>,
    pub(super) content: Signal<Option<Captions>>,
    pub(super) delay: Signal<i32>,
    pub(super) position: Signal<CaptionPosition>,
    pub(super) scales: Stored<CaptionScales>,
    presentation: Signal<Presentation>,
    actions: Stored<Vec<Action>>,
    catalog: Signal<Option<Result<Arc<Catalog>, ()>>>,
    local: Stored<Vec<(Track, Arc<Transcript>)>>,
    local_count: Signal<usize>,
    lookup: Task,
    load: Task,
    import: Task,
}

impl State {
    pub(super) fn new(
        choice: Selection,
        delay: i32,
        position: CaptionPosition,
        scales: CaptionScales,
        presentation: Signal<Presentation>,
    ) -> Self {
        Self {
            choice: stored(choice),
            previous: stored(None),
            active: signal(None),
            content: signal_with(None, SignalEquals::Never),
            delay: signal(delay),
            position: signal(position),
            scales: stored(scales),
            presentation,
            actions: stored(Vec::new()),
            catalog: signal_with(None, SignalEquals::Never),
            local: stored(Vec::new()),
            local_count: signal(0),
            lookup: Task::new(),
            load: Task::new(),
            import: Task::new(),
        }
    }

    pub(super) fn scale(self) -> u16 {
        self.scales
            .get()
            .current(self.presentation.get_untracked().is_fullscreen())
    }

    pub(super) fn reset(self) {
        self.lookup.cancel();
        self.load.cancel();
        self.import.cancel();
        self.catalog.set(None);
        self.local.replace(Vec::new());
        self.local_count.set(0);
        self.active.set(None);
        self.content.set(None);
    }

    pub(super) fn ready(self) -> Option<Arc<Catalog>> {
        self.catalog.get_untracked()?.ok()
    }

    fn all_tracks(self) -> Vec<Track> {
        let mut tracks = self
            .ready()
            .map(|catalog| catalog.tracks().to_vec())
            .unwrap_or_default();
        self.local
            .with(|local| tracks.extend(local.iter().map(|(track, _)| track.clone())));
        tracks
    }

    pub(super) fn local_transcript(self, index: usize) -> Option<Arc<Transcript>> {
        let remote_len = self.ready().map_or(0, |catalog| catalog.tracks().len());
        let local_index = index.checked_sub(remote_len)?;
        self.local
            .with(|local| local.get(local_index).map(|(_, doc)| doc.clone()))
    }

    fn has_local(self) -> bool {
        self.local.with(|local| !local.is_empty())
    }

    fn options(self, panel: Panel, ctx: crate::policy::UiContext) -> Vec<(String, Action)> {
        let tv = ctx.is_tv();
        let phone = ctx.is_phone();
        let tracks = self.all_tracks();
        let failed = matches!(self.catalog.get_untracked(), Some(Err(())));
        if tracks.is_empty() && failed && tv {
            return vec![("重新读取字幕目录".into(), Action::Retry)];
        }
        let primary = self.active.get_untracked().map(|s| s.primary);
        let mut choices = vec![];
        match panel {
            Panel::Tracks => {
                if !tracks.is_empty() {
                    let label = if phone {
                        "默认".into()
                    } else {
                        primary
                            .and_then(|i| tracks.get(i))
                            .filter(|_| self.choice.get().primary == Choice::Default)
                            .map_or_else(
                                || "跟随默认设置".to_string(),
                                |t| format!("默认  ·  {}", t.title()),
                            )
                    };
                    choices.push((label, Action::Default));
                    choices.push((if phone { "关闭" } else { "关闭字幕" }.into(), Action::Off));
                    choices.extend(
                        tracks
                            .iter()
                            .enumerate()
                            .map(|(i, track)| (track.title(), Action::Primary(i))),
                    );
                } else if failed {
                    choices.push(("重新读取字幕目录".into(), Action::Retry));
                }
                if !tv && !phone {
                    choices.push(("载入本地字幕".into(), Action::LoadLocal));
                    if self.has_local() {
                        choices.push(("清除本地字幕".into(), Action::ClearLocal));
                    }
                }
                if !tracks.is_empty() && self.presentation.get_untracked() != Presentation::Theater
                {
                    choices.push(("字幕文本与搜索".into(), Action::Reader));
                }
                if phone {
                    choices.push(("导入".into(), Action::LoadLocal));
                }
                if !tracks.is_empty() {
                    if tv {
                        self.settings(&mut choices, tracks.len());
                    } else {
                        choices.push((
                            Panel::Settings.title().into(),
                            Action::Open(Panel::Settings),
                        ));
                    }
                }
            }
            Panel::Settings => {
                self.settings(&mut choices, tracks.len());
                if phone && self.has_local() {
                    choices.push(("清除本地字幕".into(), Action::ClearLocal));
                }
            }
            Panel::Second => {
                choices.push(("关闭第二字幕".into(), Action::Second(None)));
                choices.extend(
                    tracks
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| Some(*i) != primary)
                        .map(|(i, track)| (track.title(), Action::Second(Some(i)))),
                );
            }
            Panel::Delay => {
                choices.extend(
                    OFFSETS
                        .into_iter()
                        .map(|ms| (offset_label(ms), Action::Delay(ms))),
                );
            }
            Panel::Position => choices.extend(
                self.position
                    .get_untracked()
                    .choices()
                    .map(|p| (p.label().into(), Action::Position(p))),
            ),
            Panel::Size => {
                choices.extend(CAPTION_SCALES.map(|s| (format!("{s}%"), Action::Size(s))))
            }
        }
        choices
    }

    fn settings(self, choices: &mut Vec<(String, Action)>, tracks: usize) {
        if tracks > 1 {
            choices.push((Panel::Second.title().into(), Action::Open(Panel::Second)));
        }
        let offset = offset_label(self.delay.get_untracked());
        choices.push((format!("时间校正  ·  {offset}"), Action::Open(Panel::Delay)));
        choices.push((
            format!("字幕位置  ·  {}", self.position.get_untracked().label()),
            Action::Open(Panel::Position),
        ));
        choices.push((
            format!("字幕大小  ·  {}%", self.scale()),
            Action::Open(Panel::Size),
        ));
    }

    pub(super) fn entry(self, index: usize) -> (bool, bool) {
        self.actions.with(|actions| {
            let divider = index > 0 && matches!(actions.get(index), Some(Action::LoadLocal));
            let link = matches!(actions.get(index), Some(Action::Reader | Action::Open(_)));
            (divider, link)
        })
    }

    pub(super) fn trigger(self, panel: Panel) -> Option<usize> {
        self.actions
            .with(|a| a.iter().position(|v| *v == Action::Open(panel)))
    }

    pub(super) fn phone_action(
        self,
        index: usize,
    ) -> Option<(&'static str, &'static str, &'static str)> {
        self.actions.with(|actions| match actions.get(index)? {
            Action::LoadLocal => Some(("caption-import", FOLDER, "导入本地字幕")),
            Action::Reader => Some(("caption-reader", LIST, "字幕列表")),
            Action::Open(Panel::Settings) => Some(("caption-settings", SETTINGS, "字幕设置")),
            _ => None,
        })
    }

    pub(super) fn labels(self, panel: Panel, ctx: crate::policy::UiContext) -> Vec<String> {
        let (labels, actions) = self.options(panel, ctx).into_iter().unzip();
        self.actions.replace(actions);
        labels
    }

    pub(super) fn current(self, panel: Panel) -> Option<usize> {
        let action = match panel {
            Panel::Settings => return None,
            Panel::Delay => Action::Delay(self.delay.get_untracked()),
            Panel::Second => Action::Second(self.active.get_untracked().and_then(|c| c.secondary)),
            Panel::Position => Action::Position(self.position.get_untracked()),
            Panel::Size => Action::Size(self.scale()),
            Panel::Tracks => match self.choice.get().primary {
                Choice::Default => Action::Default,
                Choice::Off => Action::Off,
                Choice::Named(_) => self
                    .active
                    .get_untracked()
                    .map_or(Action::Off, |s| Action::Primary(s.primary)),
            },
        };
        self.actions.with(|a| a.iter().position(|v| *v == action))
    }
}

fn offset_label(ms: i32) -> String {
    if ms == 0 {
        return "同步".into();
    }
    let direction = if ms > 0 { "延后" } else { "提前" };
    format!("{direction} {} 秒", f64::from(ms.unsigned_abs()) / 1000.)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Default,
    Off,
    Primary(usize),
    Second(Option<usize>),
    Delay(i32),
    Reader,
    Open(Panel),
    Position(CaptionPosition),
    Size(u16),
    LoadLocal,
    ClearLocal,
    Retry,
}

impl Player {
    pub(super) fn read_tracks(self) {
        let state = self.captions;
        let detail = self.detail.get();
        let clip = self.active_clip();
        state.catalog.set(None);
        self.shell.load(
            state.lookup,
            Priority::Background,
            move |app| Catalog::open(app, &detail, clip).map(Arc::new),
            move |result| {
                state.catalog.set(Some(result.map_err(|_| ())));
                self.sync_captions(state.choice.get());
                if self.shell.family == UiFamily::Phone
                    && self.active_menu_untracked() == Some(Menu::Caption(Panel::Tracks))
                {
                    self.subtitle_menu();
                }
            },
        );
    }

    pub(super) fn toggle_captions(self) {
        let state = self.captions;
        let tracks = state.all_tracks();
        if tracks.is_empty() {
            self.subtitle_menu();
            return;
        }
        if state.active.get_untracked().is_some() {
            state.previous.replace(Some(state.choice.get()));
            self.sync_captions(Selection {
                primary: Choice::Off,
                secondary: None,
            });
            self.message("字幕已关闭");
        } else {
            let prefs = self.shell.preferences.get_untracked();
            let mut choice = state.previous.get().unwrap_or_default();
            if choice
                .resolve(&tracks, prefs.subtitle_policy, self.silent_untracked())
                .is_none()
            {
                choice = Selection {
                    primary: Choice::Named(tracks[0].clone()),
                    secondary: None,
                };
            }
            self.sync_captions(choice);
        }
    }

    pub(super) fn subtitle_menu(self) {
        if !self.shell.tv {
            self.show_menu(Menu::Caption(Panel::Tracks));
            return;
        }
        match self.captions.catalog.get_untracked() {
            None => self.message("正在读取字幕目录"),
            Some(Ok(catalog)) if catalog.tracks().is_empty() => {
                self.message(if let Some(local) = self.detail.get().local() {
                    local.missing_subtitles_message()
                } else {
                    "本视频暂无可用字幕"
                })
            }
            _ => self.show_menu(Menu::Caption(Panel::Tracks)),
        }
    }

    pub(in crate::features) fn captions_available(self) -> bool {
        if self.captions.local_count.get() > 0 {
            return true;
        }
        self.captions
            .catalog
            .with(|cat| matches!(cat, Some(Ok(c)) if !c.tracks().is_empty()))
    }

    pub(in crate::features) fn captions_loading(self) -> bool {
        self.captions.catalog.with(Option::is_none)
    }

    pub(in crate::features) fn open_subtitle_menu(self) {
        self.subtitle_menu();
    }

    pub(in crate::features) fn show_transcript(self) {
        if let Some(open) = self.open_subtitles.get()
            && open()
        {
            self.ensure_sidebar_transcript();
            return;
        }
        let state = self.captions;
        if let Some(doc) = state
            .content
            .with_untracked(|c| c.as_ref().map(|c| c.primary.clone()))
        {
            self.open_reader(doc);
        } else if let Some(doc) = state.local_transcript(0) {
            self.open_reader(doc);
        } else if let Some(catalog) = state.ready().filter(|c| !c.tracks().is_empty()) {
            self.shell.load(
                self.reader.load,
                Priority::Interactive,
                move |app| catalog.fetch(app, 0),
                move |result| match result {
                    Ok(doc) => self.open_reader(doc),
                    Err(_) => self.message("字幕未加载，请重试或更换轨道"),
                },
            );
        }
    }

    fn load_local_subtitle(self) {
        let state = self.captions;
        let client = self.shell.client.get();
        state.import.start(async move {
            let request = FilePickRequest::default()
                .max_size(MAX_LOCAL_SUBTITLE_BYTES as u64)
                .filter(FileFilter::new(
                    "字幕文件",
                    ["vtt", "srt", "ass", "ssa", "json", "bcc", "subtitle"],
                ));
            let Some(file) = pick_files(request).await.into_iter().next() else {
                return;
            };
            if file.status != PickedStatus::Read {
                self.message("请选择 4 MiB 以内的可读字幕文件");
                return;
            }
            let name = file.name.clone();
            let result = client
                .read_local(move |app| parse_local_subtitle(app, &name, file.data.bytes()))
                .await;
            match result {
                Ok((track, doc)) => {
                    state.local.with(|local| {
                        local.retain(|(existing, _)| existing != &track);
                        local.push((track.clone(), doc));
                        state.local_count.set(local.len());
                    });
                    let mut choice = state.choice.get();
                    choice.primary = Choice::Named(track.clone());
                    if choice.secondary.as_ref() == Some(&track) {
                        choice.secondary = None;
                    }
                    self.sync_captions(choice);
                    self.message(format!("已载入本地字幕：{}", track.label));
                }
                Err(error) => self.message(describe(&error)),
            }
        });
    }

    fn clear_local_subtitles(self) {
        let state = self.captions;
        if !state.has_local() {
            return;
        }
        state.local.replace(Vec::new());
        state.local_count.set(0);
        let mut choice = state.choice.get();
        if matches!(&choice.primary, Choice::Named(track) if track.local) {
            choice.primary = Choice::Default;
        }
        if choice.secondary.as_ref().is_some_and(|track| track.local) {
            choice.secondary = None;
        }
        state.active.set(None);
        state.content.set(None);
        self.sync_captions(choice);
        self.message("已清除本地字幕");
    }

    pub(super) fn choose_caption(self, index: usize) {
        let state = self.captions;
        let Some(action) = state.actions.with(|a| a.get(index).copied()) else {
            return;
        };
        if !matches!(action, Action::Open(_)) {
            self.set_surface(PlayerSurface::None);
        }
        let mut choice = state.choice.get();
        let tracks = state.all_tracks();
        match action {
            Action::Retry => {
                self.read_tracks();
                self.message("正在重新读取字幕目录");
                return;
            }
            Action::LoadLocal => {
                self.load_local_subtitle();
                return;
            }
            Action::ClearLocal => {
                self.clear_local_subtitles();
                return;
            }
            Action::Default => choice = Selection::default(),
            Action::Off => {
                choice = Selection {
                    primary: Choice::Off,
                    secondary: None,
                }
            }
            Action::Primary(n) => {
                let Some(track) = tracks.get(n).cloned() else {
                    return;
                };
                choice.primary = Choice::Named(track.clone());
                if choice.secondary.as_ref() == Some(&track) {
                    choice.secondary = None;
                }
            }
            Action::Second(n) => {
                choice.secondary = n.and_then(|i| tracks.get(i).cloned());
            }
            Action::Open(panel) => {
                if panel == Panel::Second && state.active.get_untracked().is_none() {
                    self.message("请先选择主字幕");
                } else {
                    self.show_menu(Menu::Caption(panel));
                }
                return;
            }
            Action::Position(position) => {
                state.position.set(position);
                return;
            }
            Action::Size(scale) => {
                state
                    .scales
                    .with(|scales| scales.set(self.is_fullscreen_untracked(), scale));
                self.draw_layers(self.position());
                return;
            }
            Action::Delay(ms) => {
                state.delay.set(ms);
                self.draw_layers(self.position());
                self.message(offset_label(ms));
                return;
            }
            Action::Reader => return self.show_transcript(),
        }
        self.sync_captions(choice);
    }

    pub(super) fn mute_changed(self) {
        if self.captions.choice.with(|c| c.primary == Choice::Default) {
            self.sync_captions(self.captions.choice.get());
        }
    }

    fn sync_captions(self, choice: Selection) {
        let state = self.captions;
        let tracks = state.all_tracks();
        if tracks.is_empty() && state.ready().is_none() {
            return;
        }
        let prefs = self.shell.preferences.get_untracked();
        let selected = choice.resolve(&tracks, prefs.subtitle_policy, self.silent_untracked());
        state.load.cancel();
        let Some(selected) = selected else {
            state.choice.replace(choice);
            state.active.set(None);
            state.content.set(None);
            self.draw_layers(self.position());
            return;
        };
        let primary_local = state.local_transcript(selected.primary);
        let secondary_local = selected.secondary.and_then(|i| state.local_transcript(i));
        let catalog = state.ready();
        if let Some(ref primary) = primary_local
            && (selected.secondary.is_none() || secondary_local.is_some())
        {
            if state
                .active
                .get_untracked()
                .is_some_and(|s| s.primary != selected.primary)
            {
                self.close_reader();
            }
            state.choice.replace(choice);
            state.active.set(Some(selected));
            state.content.set(Some(Captions {
                primary: primary.clone(),
                secondary: secondary_local,
            }));
            self.draw_layers(self.position());
            return;
        }
        let Some(catalog) = catalog else {
            return;
        };
        self.shell.load(
            state.load,
            Priority::Interactive,
            move |app| {
                let primary = match primary_local {
                    Some(doc) => doc,
                    None => catalog.fetch(app, selected.primary)?,
                };
                let secondary = match (selected.secondary, secondary_local) {
                    (Some(_), Some(doc)) => Ok(Some(doc)),
                    (Some(i), None) => catalog.fetch(app, i).map(Some),
                    (None, _) => Ok(None),
                };
                Ok((primary, secondary))
            },
            move |result| {
                let Ok((primary, secondary)) = result else {
                    self.message("字幕未加载，请重试或更换轨道");
                    return;
                };
                let mut actual = selected;
                let secondary = secondary.unwrap_or_else(|_| {
                    actual.secondary = None;
                    self.message("第二字幕不可用，保留主字幕");
                    None
                });
                if state
                    .active
                    .get_untracked()
                    .is_some_and(|s| s.primary != actual.primary)
                {
                    self.close_reader();
                }
                state.choice.replace(choice);
                state.active.set(Some(actual));
                state.content.set(Some(Captions { primary, secondary }));
                self.draw_layers(self.position());
            },
        );
    }
}
