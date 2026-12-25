//! Keep a named selection across qualities and related episodes. Resolved
//! indices and text are local to a part and are never written to history.
use mobile_client::captions::{Captions, Catalog, Choice, Selected, Selection};
use mobile_client::preferences::{CAPTION_SCALES, CaptionPosition};

use super::*;

const OFFSETS: [i32; 15] = [
    -5000, -3000, -2000, -1500, -1000, -500, -250, 0, 250, 500, 1000, 1500, 2000, 3000, 5000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Tracks,
    Second,
    Delay,
    Position,
    Size,
}

impl Panel {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Tracks => "字幕",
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
    lookup: Task,
    load: Task,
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
            lookup: Task::new(),
            load: Task::new(),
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
        self.catalog.set(None);
        self.active.set(None);
        self.content.set(None);
    }

    fn ready(self) -> Option<Arc<Catalog>> {
        self.catalog.get_untracked()?.ok()
    }

    fn options(self, panel: Panel) -> Vec<(String, Action)> {
        let Some(catalog) = self.ready() else {
            return vec![("重新读取字幕目录".into(), Action::Retry)];
        };
        let tracks = catalog.tracks();
        let primary = self.active.get_untracked().map(|s| s.primary);
        let mut choices = vec![];
        match panel {
            Panel::Tracks => {
                let label = primary
                    .and_then(|i| tracks.get(i))
                    .filter(|_| self.choice.get().primary == Choice::Default)
                    .map_or_else(
                        || "使用默认偏好".to_string(),
                        |t| format!("默认  ·  {}", t.title()),
                    );
                choices.push((label, Action::Default));
                choices.push(("关闭字幕".into(), Action::Off));
                choices.extend(
                    tracks
                        .iter()
                        .enumerate()
                        .map(|(i, track)| (track.title(), Action::Primary(i))),
                );
                choices.push(("字幕文本与搜索".into(), Action::Reader));
                if tracks.len() > 1 {
                    choices.push(("第二字幕".into(), Action::SecondMenu));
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

    pub(super) fn entry(self, index: usize) -> (bool, bool) {
        self.actions.with(|a| match a.get(index) {
            Some(Action::Reader) => (true, true),
            Some(Action::Open(_) | Action::SecondMenu) => (false, true),
            _ => (false, false),
        })
    }

    pub(super) fn labels(self, panel: Panel) -> Vec<String> {
        // Keep actions paired with the labels that were actually presented.
        // A pending track may finish loading while the user navigates here.
        let (labels, actions) = self.options(panel).into_iter().unzip();
        self.actions.replace(actions);
        labels
    }

    pub(super) fn current(self, panel: Panel) -> usize {
        let action = match panel {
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
        self.actions
            .with(|a| a.iter().position(|v| *v == action).unwrap_or(0))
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
    SecondMenu,
    Open(Panel),
    Position(CaptionPosition),
    Size(u16),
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
            },
        );
    }

    pub(super) fn toggle_captions(self) {
        let state = self.captions;
        let Some(catalog) = state.ready().filter(|c| !c.tracks().is_empty()) else {
            self.subtitle_menu();
            return;
        };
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
                .resolve(
                    catalog.tracks(),
                    prefs.subtitle_policy,
                    self.silent_untracked(),
                )
                .is_none()
            {
                choice = Selection {
                    primary: Choice::Named(catalog.tracks()[0].clone()),
                    secondary: None,
                };
            }
            self.sync_captions(choice);
        }
    }

    pub(super) fn subtitle_menu(self) {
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

    pub(in crate::features) fn show_transcript(self) {
        let state = self.captions;
        if let Some(doc) = state
            .content
            .with_untracked(|c| c.as_ref().map(|c| c.primary.clone()))
        {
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

    pub(super) fn choose_caption(self, index: usize) {
        let state = self.captions;
        let Some(action) = state.actions.with(|a| a.get(index).copied()) else {
            return;
        };
        let mut choice = state.choice.get();
        match action {
            Action::Retry => {
                self.read_tracks();
                self.message("正在重新读取字幕目录");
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
                let Some(track) = state.ready().and_then(|c| c.tracks().get(n).cloned()) else {
                    return;
                };
                choice.primary = Choice::Named(track.clone());
                if choice.secondary.as_ref() == Some(&track) {
                    choice.secondary = None;
                }
            }
            Action::Second(n) => {
                choice.secondary = n.and_then(|i| state.ready()?.tracks().get(i).cloned());
            }
            Action::SecondMenu => {
                if state.active.get_untracked().is_none() {
                    self.message("请先选择主字幕");
                } else {
                    self.show_menu(Menu::Caption(Panel::Second));
                }
                return;
            }
            Action::Open(panel) => {
                self.show_menu(Menu::Caption(panel));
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
        let Some(catalog) = state.ready() else { return };
        let prefs = self.shell.preferences.get_untracked();
        let selected = choice.resolve(
            catalog.tracks(),
            prefs.subtitle_policy,
            self.silent_untracked(),
        );
        state.load.cancel();
        if selected == state.active.get_untracked() {
            state.choice.replace(choice);
            return;
        }
        let Some(selected) = selected else {
            state.choice.replace(choice);
            state.active.set(None);
            state.content.set(None);
            self.draw_layers(self.position());
            return;
        };
        self.shell.load(
            state.load,
            Priority::Interactive,
            move |app| {
                let primary = catalog.fetch(app, selected.primary)?;
                let secondary = selected
                    .secondary
                    .map(|i| catalog.fetch(app, i))
                    .transpose();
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
