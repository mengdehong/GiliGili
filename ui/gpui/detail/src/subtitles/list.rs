mod chapters;

use std::{fs::File, io::Read as _, sync::Arc, time::Duration};
use chapters::{Row, Sections};

use app_core::{
    RequestError,
    links::{VideoId, VideoLink},
};
use gpui_kit::{
    Anchor, App, ClipboardItem, Context, Div, ElementId, Entity, FontWeight, HighlightStyle,
    ListAlignment, ListOffset, ListState, Subscription, Window,
    assets::IconName,
    base::{
        actions::Cancel,
        input::{Enter as InputEnter, Escape as InputEscape, InputEvent, InputState},
    },
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    },
    div, list,
    prelude::*,
    px, rgb,
};
use media_core::{
    playback::SubtitleFile,
    subtitles::{Transcript, TranscriptFormat},
};
use regex::{Regex, RegexBuilder};
use ui_core::{
    shortcuts::SidebarCommand,
    snapshot::{Load, Read},
};
use ui_kit::ui::{
    self,
    feedback::{self, Feedback},
    page::{self, RowActions},
    player::{self, SIDEBAR_COLUMN_GAP, SIDEBAR_ROW_HEIGHT, sidebar_tool_button, sidebar_toolbar},
    scroll_latch::{NestedListRouting, ScrollFrame},
};

use super::{DetailView, Selection, TrackId, TrackLoad};
use crate::{SidebarTab, chrome::ControlPanel, timestamp};

pub(super) struct SubtitleList {
    pub(super) track: TrackId,
    data: Read<Arc<Transcript>>,
    input: Entity<InputState>,
    _events: Subscription,
    scroll: ListState,
    typography: ui::ListTypography,
    sections: Sections,
    chapter: Option<usize>,
    position: Option<PlaybackLine>,
    cursor: Option<Row>,
    follow: bool,
    search_button: gpui_kit::FocusHandle,
    searching: bool,
    search: Read<Matches>,
    copied: Option<Entity<Feedback>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlaybackLine {
    index: usize,
    active: bool,
}

impl PlaybackLine {
    fn at(data: &Transcript, time: Duration) -> Option<Self> {
        if let Some(index) = data.current(time) {
            return Some(Self { index, active: true });
        }
        let cues = data.cues();
        let next = cues.partition_point(|cue| cue.start() <= time);
        (!cues.is_empty()).then_some(Self { index: next.saturating_sub(1), active: false })
    }
}

struct Matches {
    pattern: Regex,
    rows: Vec<usize>,
    selected: usize,
}

impl Matches {
    fn find(data: &Transcript, query: &str) -> Result<Self, RequestError> {
        let pattern = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
            .map_err(|_| RequestError::Unavailable("关键词过长".into()))?;
        let rows = data
            .cues()
            .iter()
            .enumerate()
            .filter_map(|(index, cue)| pattern.is_match(cue.text()).then_some(index))
            .collect();
        Ok(Self { pattern, rows, selected: 0 })
    }

    fn step(&mut self, backwards: bool) -> Option<usize> {
        let len = self.rows.len();
        if len == 0 {
            return None;
        }
        self.selected = if backwards {
            self.selected + len - 1
        } else {
            self.selected + 1
        } % len;
        Some(self.rows[self.selected])
    }
}

fn read_transcript(file: SubtitleFile) -> Result<Arc<Transcript>, RequestError> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let path = file.path();
    let format = match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("ass" | "ssa") => TranscriptFormat::SubStation,
        Some("srt") => TranscriptFormat::Srt,
        _ => TranscriptFormat::WebVtt,
    };
    let mut source = String::new();
    File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut source))
        .map_err(|error| RequestError::Unavailable(format!("无法读取字幕文本。{error}")))?;
    if source.len() as u64 > LIMIT {
        return Err(RequestError::Unavailable("字幕超过列表可读取的 16 MiB".into()));
    }
    Transcript::parse(&source, format)
        .map(Arc::new)
        .map_err(|message| RequestError::InvalidResponse(message.into()))
}

fn align_playback(scroll: &ListState, index: usize) {
    let viewport = scroll.viewport_bounds();
    let Some(row) = scroll
        .bounds_for_item(index)
        .filter(|row| row.top() < viewport.bottom())
    else {
        scroll.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
        return;
    };
    let inset = (viewport.size.height / 3.).min((viewport.size.height - row.size.height).max(px(0.)));
    scroll.scroll_by(row.top() - viewport.top() - inset);
}

impl SubtitleList {
    fn new(track: TrackId, window: &mut Window, cx: &mut Context<DetailView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索字幕"));
        let events = cx.subscribe(&input, |view, _, event, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(list) = &mut view.subtitles.list
                && list.searching
            {
                list.search(cx);
                cx.notify();
            }
        });
        let scroll = ListState::new(0, ListAlignment::Top, px(160.));
        Self {
            track,
            data: Read::Idle,
            input,
            _events: events,
            scroll,
            typography: ui::ListTypography::new(window),
            sections: Sections::default(),
            chapter: None,
            position: None,
            cursor: None,
            follow: true,
            search_button: cx.focus_handle(),
            searching: false,
            search: Read::Idle,
            copied: None,
        }
    }

    pub(super) fn select(&mut self, track: TrackId) {
        if self.track != track {
            self.track = track;
            self.reset();
        }
    }

    pub(super) fn reset(&mut self) {
        self.data = Read::Idle;
        self.search = Read::Idle;
        self.position = None;
        self.chapter = None;
        self.sections = Sections::default();
        self.cursor = None;
        self.follow = true;
        self.copied = None;
    }

    pub(super) fn load(&mut self, file: SubtitleFile, cx: &mut Context<DetailView>) {
        if !matches!(self.data, Read::Idle) {
            return;
        }
        self.data = Read::Loading {
            _task: cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { read_transcript(file) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let position = view.playback_position();
                    let Some(list) = &mut view.subtitles.list else {
                        return;
                    };
                    list.data = result.into();
                    if let Read::Ready(data) = &list.data {
                        list.sections = Sections::new(&view.timeline.chapters, data);
                        list.scroll.reset_with_uniform_height(
                            data.cues().len() + list.sections.len(),
                            ui::rem(SIDEBAR_ROW_HEIGHT).to_pixels(list.typography.rem_size),
                        );
                        list.update_position(position);
                        list.search(cx);
                    }
                    cx.notify();
                });
            }),
        };
    }

    fn sync_sections(&mut self, chapters: &Arc<[app_core::timeline::Chapter]>) {
        let Read::Ready(data) = &self.data else { return };
        if self.sections.matches(chapters) {
            return;
        }
        let mut offset = self.scroll.logical_scroll_top();
        let top = self.sections.row(offset.item_ix);
        self.sections = Sections::new(chapters, data);
        self.scroll.reset_with_uniform_height(
            data.cues().len() + self.sections.len(),
            ui::rem(SIDEBAR_ROW_HEIGHT).to_pixels(self.typography.rem_size),
        );
        if let Row::Cue(_) = top {
            offset.item_ix = self.sections.index(top);
            self.scroll.scroll_to(offset);
        }
        self.cursor = self.cursor.filter(|row| matches!(row, Row::Cue(_)));
        self.position = None;
    }

    fn update_position(&mut self, seconds: f64) -> bool {
        let Read::Ready(data) = &self.data else {
            return false;
        };
        let Ok(time) = Duration::try_from_secs_f64(seconds) else {
            return false;
        };
        let position = PlaybackLine::at(data, time);
        let paused = self.follow && self.scroll.is_scrollbar_dragging();
        if paused {
            self.follow = false;
        }
        let chapter = self.sections.current(seconds);
        if position == self.position && self.chapter == chapter {
            return paused;
        }
        let previous = self.position.map(|_| self.playback_row());
        self.position = position;
        self.chapter = chapter;
        if self.follow && position.is_some() && previous != Some(self.playback_row()) {
            align_playback(&self.scroll, self.playback_row());
        }
        true
    }

    fn playback_row(&self) -> usize {
        let Some(line) = self.position else { return 0 };
        let cue = self.sections.index(Row::Cue(line.index));
        if !line.active
            && let Some(chapter) = self.chapter
        {
            let header = self.sections.index(Row::Chapter(chapter));
            if header > cue || line.index == 0 {
                return header;
            }
        }
        cue
    }

    fn focused_index(&self) -> usize {
        self.cursor
            .map_or_else(|| self.playback_row(), |row| self.sections.index(row))
    }

    fn reveal(&mut self, row: Row) {
        self.cursor = Some(row);
        self.follow = false;
        self.scroll.scroll_to(ListOffset {
            item_ix: self.sections.index(row),
            offset_in_item: px(0.),
        });
    }

    fn search(&mut self, cx: &mut Context<DetailView>) {
        let Read::Ready(data) = &self.data else { return };
        let query = self.input.read(cx).value().trim().to_owned();
        self.cursor = None;
        if query.is_empty() {
            self.search = Read::Idle;
            self.resume();
            return;
        }
        self.follow = false;
        let data = data.clone();
        self.search = Read::Loading {
            _task: cx.spawn(async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { Matches::find(&data, &query) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let Some(list) = &mut view.subtitles.list else {
                        return;
                    };
                    if let Ok(matches) = &result
                        && let Some(&first) = matches.rows.first()
                    {
                        list.reveal(Row::Cue(first));
                    }
                    list.search = result.into();
                    cx.notify();
                });
            }),
        };
    }

    fn resume(&mut self) {
        self.cursor = None;
        self.follow = true;
        if self.position.is_some() {
            align_playback(&self.scroll, self.playback_row());
        }
    }

    fn step(&mut self, backwards: bool) {
        if let Read::Ready(matches) = &mut self.search
            && let Some(index) = matches.step(backwards)
        {
            self.reveal(Row::Cue(index));
        }
    }
}

impl DetailView {
    pub(crate) fn prepare_subtitle_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subtitles.list.is_none()
            && let Some(index) = self.subtitle_target().or_else(|| self.subtitles.preferred_track())
        {
            self.subtitles.list = Some(SubtitleList::new(index, window, cx));
            self.sync_subtitles(cx);
        }
        if let Some(list) = &mut self.subtitles.list {
            list.typography.update(window, &list.scroll);
            list.sync_sections(&self.timeline.chapters);
        }
        self.follow_subtitle_position();
    }

    pub(crate) fn follow_subtitle_position(&mut self) -> bool {
        if self.subtitles.list.is_none()
            || !(self.sidebar_tab == Some(SidebarTab::Subtitles)
                || self.player_subtitles_visible()
                || self.control_menu.active() == Some(ControlPanel::SubtitleList)
                || self.playback_kind().is_offline() && self.sidebar_tab.is_none())
        {
            return false;
        }
        let position = self.playback_position();
        self.subtitles
            .list
            .as_mut()
            .is_some_and(|list| list.update_position(position))
    }

    pub(crate) fn has_subtitle_rows(&self) -> bool {
        self.subtitles
            .list
            .as_ref()
            .is_some_and(|list| matches!(&list.data, Read::Ready(data) if !data.cues().is_empty()))
    }

    pub(crate) fn keyboard_subtitle_action(
        &mut self,
        command: SidebarCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = &mut self.subtitles.list else {
            return;
        };
        let Read::Ready(data) = &list.data else { return };
        if data.cues().is_empty() {
            return;
        }
        let index = list.focused_index();
        match command {
            SidebarCommand::Previous => list.reveal(list.sections.row(index.saturating_sub(1))),
            SidebarCommand::Next => {
                let last = data.cues().len() + list.sections.len() - 1;
                list.reveal(list.sections.row((index + 1).min(last)));
            }
            SidebarCommand::Open => match list.sections.row(index) {
                Row::Chapter(section) => self.jump_to_chapter(section, window, cx),
                Row::Cue(cue) => {
                    let start = data.cues()[cue].start();
                    self.seek_to_time(start, window, cx);
                }
            },
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn choose_list_track(&mut self, id: TrackId, cx: &mut Context<Self>) {
        if self.subtitles.track(id).is_none() {
            return;
        }
        if self.subtitle_target().is_some() {
            self.select_subtitle(Selection::Track(id), cx);
        } else if let Some(list) = &mut self.subtitles.list {
            list.select(id);
            self.subtitles.retry_track(id);
            self.subtitles.notice = None;
            self.sync_subtitles(cx);
            cx.notify();
        }
    }

    pub(crate) fn subtitle_popover_list(&self, scale: f32, cx: &Context<Self>) -> Div {
        let back = player::menu_row(Button::new("subtitle-list-back").label("字幕列表"), "chevron-left")
            .accessibility_label("返回字幕菜单")
            .on_click(cx.listener(|view, _, window, cx| {
                view.open_control_panel(ControlPanel::Subtitles, window, cx)
            }));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .pb_1()
                    .border_b_1()
                    .border_color(self.palette.player().panel_border())
                    .child(back),
            )
            .child(self.subtitle_list(
                Some((self.content_height * 0.55 - 118. * scale).clamp(96. * scale, 330. * scale)),
                None,
                cx,
            ))
    }

    fn list_language(&self, state: &SubtitleList, palette: ui::Palette, cx: &Context<Self>) -> Div {
        let selected = state.track;
        let Some(track) = self.subtitles.track(selected) else {
            return div();
        };
        let title = track.caption(palette).text_color(rgb(palette.ink)).text_sm();
        let limit = ui::rem(if state.sections.len() == 0 { 180. } else { 110. });
        if self.subtitles.tracks.len() == 1 {
            return title.max_w(limit);
        }
        let video = self.subtitles.video.clone();
        let owner = cx.weak_entity();
        let button = Button::new("list-subtitle-language")
            .small()
            .ghost()
            .max_w(limit)
            .px_1()
            .accessibility_label(format!("切换字幕 · {}", track.title()))
            .tooltip(format!("切换字幕 · {}", track.title()))
            .child(title)
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomCenter, move |mut menu, _, cx| {
                let Some(entity) = owner.upgrade() else {
                    return menu;
                };
                for track in &entity.read(cx).subtitles.tracks {
                    let id = track.id;
                    let owner = owner.clone();
                    let video = video.clone();
                    menu = menu.item(
                        PopupMenuItem::new(track.title()).checked(id == selected).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    if view.subtitles.video == video {
                                        view.choose_list_track(id, cx);
                                    }
                                });
                            },
                        ),
                    );
                }
                menu.max_h(px(280.)).scrollable(true)
            });
        div().flex().items_center().min_w_0().child(button)
    }

    fn subtitle_toolbar(&self, state: &SubtitleList, palette: ui::Palette, cx: &Context<Self>) -> Div {
        let enabled = self.has_subtitle_rows();
        let searching = enabled && state.searching;
        let copied = state.copied.as_ref().is_some_and(|state| state.read(cx).active());
        let copy = Button::new("subtitle-copy-all")
            .small()
            .ghost()
            .px_1()
            .icon(if copied { IconName::Check } else { IconName::Copy })
            .accessibility_label("复制完整字幕")
            .tooltip(if copied {
                "已复制完整字幕"
            } else {
                "复制完整字幕"
            })
            .disabled(!enabled)
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(list) = &mut view.subtitles.list
                    && let Read::Ready(data) = &list.data
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(data.full_text()));
                    list.copied = Some(Feedback::pulse(cx));
                    cx.notify();
                }
            }));
        let follow = ui::chip("subtitle-follow", "", state.follow, palette)
            .icon(Icon::empty().path("iconoir/list-video.svg").size(px(14.)))
            .accessibility_label("跟随播放")
            .toggled(state.follow)
            .tooltip(if state.follow {
                "暂停跟随播放"
            } else {
                "跟随播放"
            })
            .disabled(!enabled || !matches!(state.search, Read::Idle))
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(list) = &mut view.subtitles.list {
                    if list.follow {
                        list.follow = false;
                    } else {
                        list.resume();
                    }
                    cx.notify();
                }
            }));
        let (icon, label) = if searching {
            ("xmark", "退出搜索 (Esc)")
        } else {
            ("search", "搜索字幕")
        };
        let find = sidebar_tool_button("find-subtitle", icon, label)
            .track_focus(&state.search_button)
            .disabled(!enabled)
            .on_click(cx.listener(move |view, _, window, cx| {
                if searching {
                    view.close_subtitle_search(window, cx);
                } else if let Some(list) = &mut view.subtitles.list {
                    list.searching = true;
                    list.input.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }
            }));
        let choices = if searching {
            self.subtitle_search(state, palette, cx)
        } else {
            div()
                .flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(self.list_language(state, palette, cx))
                .when_some(self.chapter_picker(state, palette, cx), |row, picker| {
                    row.child(div().flex_none().w(px(1.)).h(px(14.)).bg(palette.panel_border()))
                        .child(picker)
                })
        };
        sidebar_toolbar(choices, div().child(find).child(follow).child(copy), palette)
            .w_full()
            .h(ui::browse::CONTROL_HEIGHT)
            .when(searching, |row| {
                row.capture_action(cx.listener(|view, _: &InputEscape, window, cx| {
                    cx.stop_propagation();
                    view.close_subtitle_search(window, cx);
                }))
                .on_action(
                    cx.listener(|view, _: &Cancel, window, cx| view.close_subtitle_search(window, cx)),
                )
            })
    }

    fn close_subtitle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.subtitles.list {
            list.searching = false;
            list.input.update(cx, |input, cx| input.set_value("", window, cx));
            if !matches!(list.search, Read::Idle) {
                list.search = Read::Idle;
                list.resume();
            }
            window.focus(&list.search_button, cx);
            cx.notify();
        }
    }

    fn step_subtitle_match(&mut self, backwards: bool, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.subtitles.list {
            list.step(backwards);
            cx.notify();
        }
    }

    fn subtitle_search(&self, state: &SubtitleList, palette: ui::Palette, cx: &Context<Self>) -> Div {
        let (count, found) = match &state.search {
            Read::Ready(matches) if !matches.rows.is_empty() => {
                (format!("{}/{}", matches.selected + 1, matches.rows.len()), true)
            }
            Read::Ready(_) => ("无匹配".to_owned(), false),
            Read::Loading { .. } => ("搜索中".to_owned(), false),
            Read::Failed(_) => ("关键词过长".to_owned(), false),
            Read::Idle => (String::new(), false),
        };
        let count = ui::caption(palette)
            .text_xs()
            .whitespace_nowrap()
            .font_features(ui::tabular_numbers())
            .child(count);
        let input = page::search_input(&state.input, cx)
            .w_full()
            .cleanable(false)
            .accessibility_id("subtitle-search")
            .suffix(count);
        div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(2.))
            .h(ui::browse::CONTROL_HEIGHT)
            .on_action(cx.listener(|view, action: &InputEnter, _, cx| {
                view.step_subtitle_match(action.shift, cx);
            }))
            .child(div().flex_1().min_w_0().child(input))
            .children(
                [
                    ("subtitle-prev", "chevron-up", "上一处", true),
                    ("subtitle-next", "chevron-down", "下一处", false),
                ]
                .map(|(id, icon, label, backwards)| {
                    sidebar_tool_button(id, icon, label)
                        .size(ui::rem(22.))
                        .disabled(!found)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.step_subtitle_match(backwards, cx);
                        }))
                }),
            )
    }

    pub(crate) fn subtitle_list(
        &self,
        height: Option<f32>,
        frame: Option<&ScrollFrame<ElementId>>,
        cx: &Context<Self>,
    ) -> Div {
        let Some(state) = &self.subtitles.list else {
            return ui::caption(self.palette.player()).text_sm().child("暂无字幕");
        };
        let palette = if frame.is_some() {
            self.palette
        } else {
            self.palette.player()
        };
        let panel = div()
            .when(height.is_none(), |panel| panel.flex_1().min_h_0())
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .text_sm()
            .text_color(rgb(palette.ink));
        let panel = panel.child(self.subtitle_toolbar(state, palette, cx));
        let track_load = self.subtitles.track(state.track).map(|track| &track.load);
        let data = match &state.data {
            Read::Ready(data) if !data.cues().is_empty() => data.clone(),
            Read::Ready(_) => {
                return panel.child(ui::caption(palette).px_2().text_xs().child("这条字幕没有内容"));
            }
            Read::Loading { .. } => {
                return panel.child(ui::caption(palette).px_2().text_xs().child("正在加载字幕…"));
            }
            Read::Idle if matches!(track_load, Some(TrackLoad::Loading { .. })) => {
                return panel.child(ui::caption(palette).px_2().text_xs().child("正在加载字幕…"));
            }
            Read::Failed(_) | Read::Idle => {
                let message = match (&state.data, track_load) {
                    (Read::Failed(error), _) => error.to_string(),
                    (_, Some(TrackLoad::Failed(error))) => format!("字幕加载失败。{error}"),
                    _ => self.subtitles.notice.clone().unwrap_or_else(|| "字幕加载失败".into()),
                };
                let retry = sidebar_tool_button("retry-subtitle-list", "refresh", "重试加载字幕")
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(list) = &mut view.subtitles.list {
                            let track = list.track;
                            list.reset();
                            view.subtitles.retry_track(track);
                        }
                        view.subtitles.notice = None;
                        view.sync_subtitles(cx);
                        cx.notify();
                    }));
                return panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl_2()
                        .child(ui::caption(palette).text_xs().flex_1().min_w_0().child(message))
                        .child(retry),
                );
            }
        };
        let follow = state.follow;
        let current = state.position.filter(|line| line.active).map(|line| line.index);
        let focused_index = state.focused_index();
        let cursor = state.cursor;
        let pattern = match &state.search {
            Read::Ready(matches) => Some(matches.pattern.clone()),
            _ => None,
        };
        let link = self
            .subtitles
            .video
            .as_ref()
            .filter(|_| !matches!(&self.detail, Load::Ready(video) if video.detail.interactive))
            .map(|(bvid, _)| VideoLink {
                id: VideoId::Bv(bvid.clone()),
                part: self.selected_part(),
                start: None,
            });
        let owner = cx.weak_entity();
        let time_width = crate::sidebar_time_width(data.cues().last().map(|cue| cue.start()));
        let hints = self.list_hints.clone();
        let focus = if height.is_none() {
            self.player_sidebar_focus.clone()
        } else {
            self.episodes_focus.clone()
        };
        let sections = state.sections.clone();
        let chapter = state.chapter;
        let rows = list(state.scroll.clone(), move |row_index, window, cx| {
            let item = sections.row(row_index);
            let focused = focus.is_focused(window) && focused_index == row_index;
            let row = page::interactive_row(("subtitle-row", row_index), palette)
                .group("subtitle-row")
                .relative()
                .w_full()
                .min_h(ui::rem(SIDEBAR_ROW_HEIGHT))
                .flex()
                .items_center()
                .gap(SIDEBAR_COLUMN_GAP)
                .px_2()
                .py_1()
                .text_sm()
                .border_1()
                .border_color(rgb(palette.accent).opacity(0.))
                .cursor_pointer()
                .when(follow, |row| {
                    let owner = owner.clone();
                    row.on_scroll(move |event, window, cx| {
                        if event.delta.pixel_delta(window.line_height()).y != px(0.) {
                            let _ = owner.update(cx, |view, cx| {
                                if let Some(list) = &mut view.subtitles.list
                                    && list.follow
                                {
                                    list.follow = false;
                                    cx.notify();
                                }
                            });
                        }
                    })
                })
                .when(cursor == Some(item), |row| row.bg(palette.selection_fill()))
                .when(focused, |row| {
                    row.border_color(rgb(palette.focus_ring()))
                        .children(crate::guide::sidebar_open_cap(&hints, cx))
                });
            let index = match item {
                Row::Chapter(section) => {
                    let owner = owner.clone();
                    return row
                        .child(chapters::heading(
                            sections.chapter(section),
                            chapter == Some(section),
                            palette,
                        ))
                        .on_click(move |_, window, cx| {
                            let _ =
                                owner.update(cx, |view, cx| view.jump_to_chapter(section, window, cx));
                        })
                        .into_any_element();
                }
                Row::Cue(index) => index,
            };
            let cue = &data.cues()[index];
            let start = cue.start();
            let highlights = pattern
                .iter()
                .flat_map(|pattern| pattern.find_iter(cue.text()))
                .map(|hit| {
                    (
                        hit.range(),
                        HighlightStyle {
                            background_color: Some(palette.accent_fill(0.3).into()),
                            font_weight: Some(FontWeight::BOLD),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            let seek = owner.clone();
            let line = gpui_kit::SharedString::from(cue.text().to_owned());
            let active = current == Some(index);

            let text = ui::inline_text(line.clone(), highlights, Vec::new());
            let link = link.clone().map(|mut link| {
                link.start = Some(start);
                link
            });
            let copy = line.clone();
            let actions = RowActions::in_group("subtitle-row")
                .child(copy_action(
                    ("subtitle-copy", index),
                    IconName::Copy,
                    "复制单句",
                    move || copy.to_string(),
                    window,
                    cx,
                ))
                .children(link.clone().map(|link| {
                    copy_action(
                        ("subtitle-link", index),
                        IconName::Link2,
                        "复制时间戳链接",
                        move || link.to_url().to_string(),
                        window,
                        cx,
                    )
                }));
            let time = ui::caption(palette)
                .text_xs()
                .font_features(ui::tabular_numbers())
                .when(active, |time| time.text_color(rgb(palette.accent)))
                .when(!window.last_input_was_touch(), |time| {
                    time.group_hover("subtitle-row", |time| time.invisible())
                })
                .child(timestamp(start.as_secs_f64()));
            let time = div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .w(time_width(window))
                .child(time);
            let time = if window.last_input_was_touch() {
                time.flex_col().items_start().child(actions)
            } else {
                time.child(div().absolute().left(ui::rem(-3.)).child(actions))
            };
            row.when(active, |row| {
                row.bg(palette.accent_fill(0.10)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_1()
                        .bottom_1()
                        .w(px(3.))
                        .rounded_full()
                        .bg(rgb(palette.primary_fill())),
                )
            })
            .child(time)
            .child(div().min_w_0().flex_1().line_height(ui::rem(18.)).child(text))
            .on_click(move |_, window, cx| {
                let _ = seek.update(cx, |view, cx| {
                    view.seek_to_time(start, window, cx);
                    cx.notify();
                });
            })
            .context_menu(move |menu, _, _| {
                let menu = menu
                    .item(feedback::copy_text_item("复制单句", line.to_string()).icon(IconName::Copy));
                if let Some(link) = &link {
                    menu.item(
                        feedback::copy_text_item("复制时间戳链接", link.to_url().to_string())
                            .icon(IconName::Link2),
                    )
                } else {
                    menu
                }
            })
            .into_any_element()
        })
        .w_full()
        .map(|rows| match height {
            Some(height) => rows.h(px(height)),
            None => rows.flex_1().min_h_0(),
        });
        let routing = frame.map(|frame| NestedListRouting {
            frame,
            id: SidebarTab::Subtitles.scroll_id(),
            pending: Default::default(),
            overscroll: Default::default(),
        });
        let viewport = ui::nested_list(&state.scroll, rows, &state.scroll, routing)
            .when(height.is_none(), |viewport| viewport.flex_1());
        panel.child(viewport)
    }
}

fn copy_action(
    id: (&'static str, usize),
    icon: IconName,
    label: &'static str,
    value: impl Fn() -> String + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let feedback = Feedback::for_control(id, window, cx);
    let copied = feedback.read(cx).active();
    RowActions::icon_button(id, if copied { IconName::Check } else { icon }, label)
        .size(ui::rem(20.))
        .px_0()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(value()));
            feedback.update(cx, |feedback, cx| feedback.show(cx));
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_keep_a_reading_position_without_highlighting_an_expired_line() {
        let data = Transcript::parse(
            "WEBVTT\n\n00:02.000 --> 00:03.000\n一\n\n00:24.000 --> 00:25.000\n二",
            TranscriptFormat::WebVtt,
        )
        .unwrap();
        let at = |seconds| PlaybackLine::at(&data, Duration::from_secs(seconds)).unwrap();
        assert_eq!(at(0), PlaybackLine { index: 0, active: false });
        assert_eq!(at(2), PlaybackLine { index: 0, active: true });
        assert_eq!(at(3), at(0));
        assert_eq!(at(23), at(0));
        assert_eq!(at(24), PlaybackLine { index: 1, active: true });
        assert_eq!(at(25), PlaybackLine { index: 1, active: false });
    }

    #[test]
    fn following_keeps_wrapped_cues_in_view_with_room_to_read_ahead() {
        use gpui_kit::{TestAppContext, TestDispatcher};

        struct Rows(ListState, ui::ListTypography);

        impl Render for Rows {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.1.update(window, &self.0);
                list(self.0.clone(), |index, _, _| {
                    div()
                        .h(ui::rem(if index % 3 == 0 { 64. } else { 32. }))
                        .into_any_element()
                })
                .size(px(240.))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let scroll = ListState::new(100, ListAlignment::Top, px(160.));
        let (rows, cx) =
            app.add_window_view(|window, _| Rows(scroll.clone(), ui::ListTypography::new(window)));
        for scale in [1., 2., 1.25, 0.5, 1.] {
            cx.update(|window, cx| {
                window.set_rem_size(ui::BASE_REM_SIZE * scale);
                cx.notify(rows.entity_id());
            });
            cx.run_until_parked();
            for index in [0, 1, 2, 3, 4, 5, 6, 70, 71, 20, 70, 99, 0] {
                align_playback(&scroll, index);
                cx.update(|_, cx| cx.notify(rows.entity_id()));
                cx.run_until_parked();
                let viewport = scroll.viewport_bounds();
                let row = scroll.bounds_for_item(index).unwrap();
                let height = if index % 3 == 0 { 64. } else { 32. };
                assert_eq!(row.size.height, px(height * scale));
                assert!(row.top() >= viewport.top() && row.bottom() <= viewport.bottom());
                if index < 99 {
                    assert!(row.top() - viewport.top() <= viewport.size.height / 3., "{index}");
                }
            }
        }
    }

    #[test]
    fn literal_search_cycles_matching_lines_without_changing_full_copy() {
        let data = Transcript::parse(
            "WEBVTT\n\n00:00.000 --> 00:01.000\n你好 A+B a+b\n\n00:01.000 --> 00:02.000\nAAAB\n\n00:02.000 --> 00:03.000\na+b",
            TranscriptFormat::WebVtt,
        ).unwrap();
        let mut hits = Matches::find(&data, "a+b").unwrap();
        assert_eq!(hits.rows, [0, 2]);
        assert_eq!(
            hits.pattern
                .find_iter(data.cues()[0].text())
                .map(|hit| hit.range())
                .collect::<Vec<_>>(),
            [7..10, 11..14]
        );
        assert_eq!(hits.step(true), Some(2));
        assert_eq!(hits.step(false), Some(0));
        assert_eq!(Matches::find(&data, "不存在").unwrap().step(false), None);
        assert_eq!(data.full_text(), "你好 A+B a+b\nAAAB\na+b");
    }
}
