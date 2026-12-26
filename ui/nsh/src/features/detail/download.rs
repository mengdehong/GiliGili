//! A single overlay handles taps, D-pad, keyboard and the platform IME.
//! The player stays mounted and paused. Only a confirmed batch is written.
use super::*;
use crate::picker::{Choice, Picker};
use mobile_client::downloads::{Field, MAX_BATCH, Selection};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PanelFocus {
    Back,
    Mode,
    Find,
    Retry,
    Setting(usize),
    Row(usize),
    Command(usize),
}

const COMMIT: PanelFocus = PanelFocus::Command(3);

fn step(
    at: PanelFocus,
    key: &str,
    n: usize,
    find: bool,
    anchor: usize,
    audio: bool,
    columns: usize,
) -> PanelFocus {
    use PanelFocus::*;
    let last = if audio { 1 } else { 3 };
    let row = if n > 0 {
        Row(anchor.min(n - 1))
    } else {
        COMMIT
    };
    match (at, key) {
        (Back, "right" | "tab") => Mode,
        (Mode, "right" | "tab") if find => Find,
        (Mode, "left" | "shiftTab") => Back,
        (Mode, "down") => Setting(1),
        (Find, "left" | "shiftTab") => Mode,
        (Back, "down") | (Mode | Find, "tab") => Setting(0),
        (Find, "down") => Setting(last),
        (Back, "shiftTab") => COMMIT,
        (Retry, "up" | "left" | "shiftTab") => Back,
        (Setting(i), "up") if i > 1 && find => Find,
        (Setting(0), "up" | "left") => Back,
        (Setting(_), "up") => Mode,
        (Setting(0), "shiftTab") => {
            if find {
                Find
            } else {
                Mode
            }
        }
        (Setting(i), "left" | "shiftTab") => Setting(i.saturating_sub(1)),
        (Setting(i), "right" | "tab") if i < last => Setting(i + 1),
        (Setting(_), "down") => row,
        (Setting(_), "tab") => {
            if n > 0 {
                Row(0)
            } else {
                Command(0)
            }
        }
        (Row(i), "left") if !i.is_multiple_of(columns) => Row(i - 1),
        (Row(i), "right") if !(i + 1).is_multiple_of(columns) && i + 1 < n => Row(i + 1),
        (Row(i), "up") if i < columns => Setting(1),
        (Row(_), "left") => Setting(1),
        (Row(0), "shiftTab") => Setting(last),
        (Row(i), "shiftTab") => Row(i.saturating_sub(1)),
        (Row(i), "up") => Row(i - columns),
        (Row(i), "pageUp") => Row(i.saturating_sub(6 * columns)),
        (Row(i), "tab") if i + 1 < n => Row(i + 1),
        (Row(i), "down") if i / columns + 1 < n.div_ceil(columns) => Row((i + columns).min(n - 1)),
        (Row(i), "pageDown") if i + 1 < n => Row((i + 6 * columns).min(n - 1)),
        (Row(_), "tab") => Command(0),
        (Row(_), "down" | "right" | "pageDown") => COMMIT,
        (Command(_), "up") => {
            if n > 0 {
                row
            } else {
                Setting(1)
            }
        }
        (Command(0), "shiftTab") => {
            if n > 0 {
                Row(n - 1)
            } else {
                Setting(last)
            }
        }
        (Command(i), "left" | "shiftTab") => Command(i.saturating_sub(1)),
        (Command(i), "right" | "tab") if i < 3 => Command(i + 1),
        (Command(_), "tab") => Back,
        _ => at,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Choices(Field),
    Find,
    Confirm,
}

#[derive(Clone, Copy)]
struct Panel {
    detail: Details,
    selection: Stored<Option<Selection>>,
    revision: Signal<u32>,
    query: Signal<String>,
    filter: Signal<String>,
    picker: Picker,
    dialog: Signal<Option<Dialog>>,
    message: Signal<String>,
    error: Signal<Option<String>>,
    focus: Signal<PanelFocus>,
    anchor: Stored<usize>,
    list: ElementRef,
    request: Task,
    reveal: Task,
    committing: Signal<bool>,
}

pub(super) fn page(detail: Details) -> View {
    let panel = Panel {
        detail,
        selection: stored(None),
        revision: signal(0),
        query: signal(String::new()),
        filter: signal(String::new()),
        picker: Picker::for_shell(detail.shell),
        dialog: signal(None),
        message: signal(String::new()),
        error: signal(None),
        focus: signal(PanelFocus::Back),
        anchor: stored(0),
        list: element_ref(),
        request: Task::new(),
        reveal: Task::new(),
        committing: signal(false),
    };
    on_back_press(move || {
        panel.back();
        true
    });
    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            panel.key(key);
        }
    });
    effect(move || {
        if lifecycle() == Lifecycle::Background && !panel.committing.get_untracked() {
            panel.close();
        }
    });
    panel.load();
    panel.view()
}

impl Panel {
    fn load(self) {
        let p = self.detail.player;
        let Some(preferred) = p.download_quality() else {
            self.fail("当前内容暂时不能下载".into());
            return;
        };
        let client = self.detail.shell.client.get();
        let Some(queue) = client.downloads() else {
            self.fail("离线存储暂时无法使用".into());
            return;
        };
        let part = p.part.get_untracked();
        let detail = self.detail.data.get();
        self.error.set(None);
        self.focus.set(PanelFocus::Back);
        self.detail.shell.load(
            self.request,
            Priority::Interactive,
            move |_| queue.selection(&detail, part, preferred),
            move |result| match result {
                Ok(selection) => {
                    self.selection.replace(Some(selection));
                    self.revision.update(|n| *n = n.saturating_add(1));
                    self.reveal_current();
                }
                Err(e) => {
                    log::warn!("download choices: {}", e.diagnostic());
                    self.fail(match e {
                        RequestError::Unavailable(_) => {
                            "此分集没有可用的离线版本，请检查观看权限。".into()
                        }
                        _ => describe(&e),
                    });
                }
            },
        );
    }

    fn fail(self, error: String) {
        self.error.set(Some(error));
        self.focus.set(PanelFocus::Retry);
    }

    fn read<T>(self, f: impl FnOnce(&Selection) -> T) -> Option<T> {
        self.revision.get();
        self.selection.with(|s| s.as_ref().map(f))
    }

    fn edit<T>(self, f: impl FnOnce(&mut Selection) -> T) -> Option<T> {
        let result = self.selection.with(|s| s.as_mut().map(f));
        self.message.set(String::new());
        self.revision.update(|n| *n = n.saturating_add(1));
        result
    }

    fn close(self) {
        dismiss_keyboard();
        self.detail.player.downloading.set(false);
    }

    fn back(self) {
        if self.committing.get_untracked() {
            return;
        }
        if self.dialog.get_untracked().is_some() {
            self.dialog.set(None);
            dismiss_keyboard();
        } else {
            self.close();
        }
    }

    fn set_focus(self, point: PanelFocus) {
        self.focus.set(point);
        if let PanelFocus::Row(index) = point {
            self.anchor.replace(index);
            self.list
                .scroll_to_index(index as u32, Percentage(0.42), px(0.), false);
        }
    }

    fn reveal_current(self) {
        self.reveal.start(async move {
            next_frame().await;
            if self.read(Selection::visible).unwrap_or_default() == 0 {
                self.focus.set(PanelFocus::Find);
            } else {
                let selected = self
                    .read(Selection::current_index)
                    .flatten()
                    .unwrap_or_default();
                self.set_focus(PanelFocus::Row(selected));
            }
        });
    }

    fn key(self, key: &str) {
        self.detail.shell.note_key_event(key);
        if self.committing.get_untracked() {
            return;
        }
        if key == "back" {
            self.back();
            return;
        }
        match self.dialog.get_untracked() {
            Some(Dialog::Find) => {
                if matches!(key, "ok" | "down") {
                    self.filter(&self.query.get_untracked());
                }
                return;
            }
            Some(dialog) => {
                self.picker
                    .key(key, || self.back(), |i| self.choose(dialog, i));
                return;
            }
            None => {}
        }
        let focus = self.focus.get_untracked();
        if self.selection.with(|s| s.is_none()) {
            match (key, focus) {
                ("ok", PanelFocus::Retry) => self.load(),
                ("ok", PanelFocus::Back) => self.close(),
                ("up" | "left", _) => self.set_focus(PanelFocus::Back),
                ("down" | "right", _) if self.error.get_untracked().is_some() => {
                    self.set_focus(PanelFocus::Retry)
                }
                _ => {}
            }
            return;
        }
        if key == "ok" {
            self.activate(focus, false);
            return;
        }
        if key == "menu" && matches!(focus, PanelFocus::Row(_)) {
            self.activate(focus, true);
            return;
        }
        let find = self.read(Selection::searchable).unwrap_or_default();
        if key == "search" && find {
            self.activate(PanelFocus::Find, false);
            return;
        }
        let next = step(
            focus,
            key,
            self.read(Selection::visible).unwrap_or_default(),
            find,
            self.anchor.get(),
            self.audio_only(),
            self.columns(),
        );
        if next != focus {
            self.set_focus(next);
        }
    }

    fn activate(self, point: PanelFocus, range: bool) {
        if self.dialog.get_untracked().is_some() || self.committing.get_untracked() {
            return;
        }
        self.focus.set(point);
        match point {
            PanelFocus::Back => self.close(),
            PanelFocus::Retry => self.load(),
            PanelFocus::Mode => {
                if let Some(Err(message)) = self.edit(Selection::toggle_kind) {
                    self.message.set(message.into());
                }
            }
            PanelFocus::Find => {
                self.query.set(self.filter.get_untracked());
                self.dialog.set(Some(Dialog::Find));
            }
            PanelFocus::Row(index) => {
                self.anchor.replace(index);
                if self
                    .read(|s| s.item(index))
                    .flatten()
                    .is_some_and(|item| !item.available)
                {
                    self.message.set("已在离线列表中，请从离线页管理。".into());
                } else {
                    self.edit(|s| s.toggle(index, range));
                }
            }
            PanelFocus::Setting(0) => self.options(Field::Group),
            PanelFocus::Setting(1) if self.audio_only() => self.options(Field::Audio),
            PanelFocus::Setting(1) => self.options(Field::Quality),
            PanelFocus::Setting(2) => self.options(Field::Audio),
            PanelFocus::Setting(3) => {
                self.edit(Selection::toggle_info);
            }
            PanelFocus::Command(0) => {
                self.edit(Selection::select_all);
            }
            PanelFocus::Command(1) => {
                if self.edit(Selection::only_current) == Some(true) {
                    self.filter.set(String::new());
                    self.reveal_current();
                } else {
                    self.message.set("当前分集已在离线列表中。".into());
                }
            }
            PanelFocus::Command(2) => {
                self.edit(Selection::clear);
            }
            COMMIT => self.confirm(),
            _ => {}
        }
    }

    fn options(self, field: Field) {
        let Some((labels, index)) = self.read(|s| s.choices(field)) else {
            return;
        };
        let title = match field {
            Field::Quality => "离线画质",
            Field::Audio => "离线音轨",
            Field::Group => "选择分组",
        };
        if labels.len() <= 1 {
            self.message.set(
                match field {
                    Field::Quality => "当前仅有一种可下载画质",
                    Field::Audio if labels.is_empty() => "音频已包含在视频内",
                    Field::Audio => "当前仅有一条可下载音轨",
                    Field::Group => "当前只有一个分组",
                }
                .into(),
            );
            return;
        }
        self.picker.set(
            title,
            labels
                .into_iter()
                .enumerate()
                .map(|(i, label)| Choice::new(label, "", index == i))
                .collect(),
            None,
        );
        self.dialog.set(Some(Dialog::Choices(field)));
    }

    fn choose(self, dialog: Dialog, index: usize) {
        self.dialog.set(None);
        match dialog {
            Dialog::Choices(field) => {
                self.edit(|s| {
                    s.choose(field, index);
                    if field == Field::Group {
                        s.filter("");
                    }
                });
                if field == Field::Group {
                    self.filter.set(String::new());
                    self.reveal_current();
                }
            }
            Dialog::Confirm if index == 1 => self.commit(),
            _ => {}
        }
    }

    fn filter(self, term: &str) {
        self.dialog.set(None);
        dismiss_keyboard();
        self.filter.set(term.trim().to_owned());
        self.edit(|s| s.filter(term));
        self.reveal_current();
    }

    fn confirm(self) {
        let count = self.read(Selection::count).unwrap_or_default();
        if count == 0 {
            self.message.set("请先勾选分集".into());
            return;
        }
        if count > MAX_BATCH {
            self.message
                .set(format!("每批最多下载 {MAX_BATCH} 集，请减少选择"));
            return;
        }
        let quality = self
            .read(|s| {
                if s.audio_only() {
                    format!("仅音频 · {}", s.label(Field::Audio))
                } else {
                    s.label(Field::Quality).to_owned()
                }
            })
            .unwrap_or_default();
        self.picker.set(
            format!("下载 {count} 集 · {quality}"),
            vec![
                Choice::new("取消", "", false),
                Choice::new("确认下载", "退到后台会暂停", false),
            ],
            Some(0),
        );
        self.dialog.set(Some(Dialog::Confirm));
    }

    fn commit(self) {
        let client = self.detail.shell.client.get();
        let Some(queue) = client.downloads() else {
            return;
        };
        let batch = match self.read(Selection::batch) {
            Some(Ok(batch)) => batch,
            Some(Err(reason)) => {
                self.message.set(reason.into());
                return;
            }
            None => return,
        };
        self.committing.set(true);
        self.request.start(async move {
            let result = client.write(move |_| queue.enqueue(batch)).await;
            self.committing.set(false);
            match result {
                Ok(n) => {
                    self.close();
                    self.detail.player.message(if n == 0 {
                        "所选分集已在离线列表中".to_owned()
                    } else {
                        format!("已加入 {n} 集，退到后台会暂停")
                    });
                }
                Err(e) => {
                    log::warn!("download enqueue: {}", e.diagnostic());
                    self.message.set(describe(&e));
                }
            }
        });
    }

    fn active(self, point: PanelFocus) -> bool {
        kit::focus::shows_focus(
            self.detail.shell.policy(),
            self.focus.get() == point && self.dialog.get().is_none(),
        )
    }
}

impl Panel {
    fn audio_only(self) -> bool {
        self.read(Selection::audio_only).unwrap_or_default()
    }

    fn summary(self) -> String {
        if self.committing.get() {
            return "正在加入下载队列…".into();
        }
        if !self.message.with(String::is_empty) {
            return self.message.get();
        }
        self.read(|s| {
            let size = s.current_bytes().map_or_else(String::new, |size| {
                format!("   ·   约 {:.1} MiB", size as f64 / 1048576.)
            });
            if s.count() > MAX_BATCH {
                return format!("已选 {} 集，每批最多 {MAX_BATCH} 集", s.count());
            }
            if s.count() == 0 {
                return if self.detail.shell.policy_untracked().is_siri_remote() {
                    "右移到下载按钮".into()
                } else if self.detail.shell.policy_untracked().is_remote() {
                    "菜单键连选，右移到下载按钮".into()
                } else {
                    "长按另一集可连续选择".into()
                };
            }
            format!(
                "已选 {} 集   ·   {}{size}",
                s.count(),
                clock(s.duration_ms() / 1000)
            )
        })
        .unwrap_or_default()
    }

    fn panel_width(self) -> f32 {
        let ctx = self.detail.shell.policy();
        ctx.content_width()
            .min(if ctx.is_tv() { 820. } else { 780. })
    }

    fn columns(self) -> usize {
        let ctx = self.detail.shell.policy();
        if ctx.is_phone() {
            return 1;
        }
        usize::from(ui_model::design::grid_columns(
            self.panel_width() - 16.,
            208. * ctx.rail_scale(),
            8.,
        ))
        .min(ui_model::design::EPISODE_COLUMNS)
    }

    fn view(self) -> View {
        let tv = self.detail.shell.tv;
        let pad = move || self.detail.shell.policy().overscan_padding();
        let size = if tv { 54. } else { 44. };
        let font = if tv { 19. } else { 15. };
        view()
            .absolute()
            .inset_0()
            .bg(rgb(0).opacity(0.78))
            .test_id("download-panel")
            .pt(move || px(pad().top))
            .pb(move || px(pad().bottom))
            .pl(move || px(pad().left))
            .pr(move || px(pad().right))
            .items_center()
            .justify_center()
            .child(view().absolute().inset_0().on_press(move || self.back()))
            .child(
                view()
                    .w_full()
                    .max_w(move || px(self.panel_width()))
                    .h_full()
                    .max_h(px(820.))
                    .bg(BG)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .accessibility_elements_hidden(move || self.dialog.get().is_some())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .flex_none()
                            .px(px(8.))
                            .h(px(size + 8.))
                            .bg(BAR)
                            .gap(px(8.))
                            .child(
                                crate::kit::controls::sized_icon_button(
                                    self.detail.shell.ui_ctx,
                                    BACK,
                                    "关闭下载选集",
                                    size,
                                    move || self.active(PanelFocus::Back),
                                    || false,
                                    move || self.back(),
                                )
                                .test_id("download-back"),
                            )
                            .child(
                                label(
                                    move || {
                                        let filter = self.filter.get();
                                        if filter.is_empty() {
                                            "离线下载".into()
                                        } else {
                                            format!("筛选  ·  {filter}")
                                        }
                                    },
                                    font + 2.,
                                    PRIMARY,
                                )
                                .font_weight(FontWeight::MEDIUM)
                                .flex_1(),
                            )
                            .child(when(
                                move || self.revision.get() != 0,
                                move || {
                                    self.button(PanelFocus::Mode, "download-audio-only", size, font)
                                        .flex_none()
                                        .w(px(if tv { 116. } else { 86. }))
                                },
                            ))
                            .child(when(
                                move || self.read(Selection::searchable).unwrap_or_default(),
                                move || {
                                    crate::kit::controls::sized_icon_button(
                                        self.detail.shell.ui_ctx,
                                        SEARCH,
                                        "筛选分集",
                                        size,
                                        move || self.active(PanelFocus::Find),
                                        move || !self.filter.with(String::is_empty),
                                        move || self.press(PanelFocus::Find),
                                    )
                                    .test_id("download-filter")
                                },
                            )),
                    )
                    .child(
                        when(
                            move || self.revision.get() != 0,
                            move || self.content(size, font),
                        )
                        .otherwise(move || {
                            dynamic(move || {
                                if let Some(message) = self.error.get() {
                                    Notice::Error
                                        .action(
                                            self.detail.shell.ui_ctx,
                                            message,
                                            "重试",
                                            move || self.focus.get() == PanelFocus::Retry,
                                            move || self.load(),
                                        )
                                        .test_id("download-error")
                                } else {
                                    Notice::Loading.panel(
                                        self.detail.shell.ui_ctx,
                                        "正在读取可下载分集和画质…",
                                        None,
                                    )
                                }
                            })
                        }),
                    ),
            )
            .child(dynamic(move || {
                self.dialog.get().map(|dialog| match dialog {
                    Dialog::Find => self.find(),
                    _ => self
                        .picker
                        .view(move || self.back(), move |i| self.choose(dialog, i)),
                })
            }))
    }

    fn press(self, point: PanelFocus) {
        self.detail.shell.keys.set(false);
        self.activate(point, false);
    }

    fn caption(self, point: PanelFocus) -> String {
        match point {
            PanelFocus::Mode => (if self.audio_only() {
                "仅音频 ✓"
            } else {
                "仅音频"
            })
            .into(),
            PanelFocus::Setting(index) => self
                .read(|draft| match index {
                    0 => draft.label(Field::Group).to_owned(),
                    1 if draft.audio_only() => draft.label(Field::Audio).to_owned(),
                    1 => draft.label(Field::Quality).to_owned(),
                    2 => draft.label(Field::Audio).to_owned(),
                    _ => {
                        if draft.include_info() {
                            "字幕章节 ✓".into()
                        } else {
                            "字幕章节".into()
                        }
                    }
                })
                .unwrap_or_default(),
            PanelFocus::Command(0) => "全选".into(),
            PanelFocus::Command(1) => "仅本集".into(),
            PanelFocus::Command(2) => "清空".into(),
            COMMIT => format!("下载 ({})", self.read(Selection::count).unwrap_or_default()),
            _ => String::new(),
        }
    }

    fn button(self, point: PanelFocus, id: &'static str, size: f32, font: f32) -> View {
        let title = move || self.caption(point);
        let active = move || self.active(point);
        let selected = move || {
            point == COMMIT
                || (point == PanelFocus::Mode && self.audio_only())
                || (point == PanelFocus::Setting(3)
                    && self.read(Selection::include_info).unwrap_or_default())
        };
        let button = if point == PanelFocus::Mode {
            view()
        } else {
            view().flex_1()
        };
        button
            .h(px(size))
            .rounded(px(6.))
            .px(px(3.))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .test_id(id)
            .label(title)
            .accessibility_state(move || selection(point != COMMIT && selected()))
            .border_2()
            .border_color(move || {
                if active() {
                    ACCENT.rgba()
                } else {
                    transparent()
                }
            })
            .bg(move || {
                (if active() || selected() {
                    ACTIVE
                } else {
                    RAISED
                })
                .rgba()
            })
            .hover(|v| v.bg(DIVIDER))
            .on_press(move || self.press(point))
            .child(
                label(title, font, PRIMARY)
                    .text_color(move || (if selected() { ACCENT } else { PRIMARY }).rgba()),
            )
    }

    fn content(self, size: f32, font: f32) -> View {
        let total = move || self.read(Selection::visible).unwrap_or_default();
        let tv = self.detail.shell.tv;
        let row_height = if tv { 66. } else { 59. };
        let columns = computed(move || self.columns());
        let previous = stored(columns.get_untracked());
        effect(move || {
            let count = columns.get();
            if previous.replace(count) != count
                && let PanelFocus::Row(i) = self.focus.get_untracked()
            {
                self.list
                    .scroll_to_index(i as u32, Percentage(0.42), px(0.), false);
            }
        });
        view()
            .flex_1()
            .child(
                view()
                    .flex_none()
                    .flex_row()
                    .gap(px(4.))
                    .p(px(7.))
                    .child(self.button(PanelFocus::Setting(0), "download-group", size, font - 1.))
                    .child(
                        when(
                            move || self.audio_only(),
                            move || {
                                self.button(
                                    PanelFocus::Setting(1),
                                    "download-audio",
                                    size,
                                    font - 1.,
                                )
                            },
                        )
                        .otherwise(move || {
                            [
                                self.button(
                                    PanelFocus::Setting(1),
                                    "download-quality",
                                    size,
                                    font - 1.,
                                ),
                                self.button(
                                    PanelFocus::Setting(2),
                                    "download-audio",
                                    size,
                                    font - 1.,
                                ),
                                self.button(
                                    PanelFocus::Setting(3),
                                    "download-extras",
                                    size,
                                    font - 1.,
                                ),
                            ]
                        }),
                    ),
            )
            .child(
                view()
                    .flex_1()
                    .child(
                        list(total, move |at| self.row(at, row_height, font))
                            .test_id("download-episodes")
                            .columns(move || columns.get() as u32)
                            .column_gap(px(8.))
                            .element_ref(&self.list)
                            .flex_1()
                            .estimated_item_size(px(row_height))
                            .content_padding_x(px(8.))
                            .on_scroll_drag_start(move |_: &Point<Points>| {
                                self.detail.shell.keys.set(false)
                            }),
                    )
                    .child(when(
                        move || total() == 0,
                        move || {
                            view()
                                .absolute()
                                .inset_0()
                                .items_center()
                                .justify_center()
                                .child(label("没有匹配分集，点此清除筛选", font, MUTED))
                                .role(AccessibilityRole::Button)
                                .label("清除筛选")
                                .on_press(move || self.filter(""))
                        },
                    )),
            )
            .child(
                view()
                    .flex_none()
                    .bg(BAR)
                    .p(px(8.))
                    .gap(px(7.))
                    .child(
                        label(move || self.summary(), font, MUTED)
                            .text_center()
                            .test_id("download-summary"),
                    )
                    .child(
                        view().flex_row().gap(px(4.)).child(
                            [
                                "download-all",
                                "download-current",
                                "download-clear",
                                "download-submit",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(move |(i, id)| {
                                self.button(PanelFocus::Command(i), id, size, font)
                            }),
                        ),
                    ),
            )
    }

    fn row(self, at: Position, height: f32, font: f32) -> View {
        let data = computed(move || {
            let index = at.index();
            self.read(|s| s.item(index)).flatten().map(std::rc::Rc::new)
        });
        let item = move || data.get();
        let active = move || self.active(PanelFocus::Row(at.index()));
        let chosen = move || item().is_some_and(|ep| ep.selected);
        let title = move || item().map_or_else(String::new, |ep| ep.title.clone());
        let meta = move || {
            item().map_or_else(String::new, |ep| {
                if !ep.available {
                    "已加入".into()
                } else if ep.current {
                    "当前".into()
                } else if ep.duration_ms > 0 {
                    clock(ep.duration_ms / 1000)
                } else {
                    String::new()
                }
            })
        };
        view()
            .h(px(height))
            .px(px(9.))
            .flex_row()
            .items_center()
            .gap(px(10.))
            .bind_test_id(move || format!("download-part-{}", at.index()))
            .role(AccessibilityRole::Button)
            .label(move || format!("{} {}", title(), meta()))
            .accessibility_state(move || selection(chosen()))
            .border_2()
            .rounded(px(6.))
            .border_color(move || {
                if active() {
                    ACCENT.rgba()
                } else {
                    transparent()
                }
            })
            .bg(move || {
                if active() {
                    ACTIVE.rgba()
                } else {
                    transparent()
                }
            })
            .hover(|v| v.bg(RAISED))
            .on_press(move || self.press(PanelFocus::Row(at.index())))
            .on_long_press(move || self.activate(PanelFocus::Row(at.index()), true))
            .child(
                view()
                    .size(px(font + 5.))
                    .flex_none()
                    .rounded(px(4.))
                    .border_1()
                    .bg(move || {
                        if chosen() {
                            ACCENT.rgba()
                        } else {
                            transparent()
                        }
                    })
                    .border_color(move || (if chosen() { ACCENT } else { MUTED }).rgba())
                    .items_center()
                    .justify_center()
                    .child(when(chosen, move || icon(DONE, font + 1., || BAR.rgba()))),
            )
            .child(
                text(title)
                    .number_of_lines(2)
                    .flex_1()
                    .text_size(px(font))
                    .text_color(move || {
                        (if item().is_some_and(|ep| ep.available) {
                            PRIMARY
                        } else {
                            MUTED
                        })
                        .rgba()
                    }),
            )
            .child(label(meta, font - 1., MUTED))
    }

    fn find(self) -> View {
        crate::picker::filter_dialog(
            self.detail.shell,
            self.query,
            "download-query",
            crate::picker::Prompt::Search("分集标题或序号"),
            "只筛选此分组。留空恢复全部，已勾选分集保留。",
            move || self.back(),
            move |term| self.filter(term),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_arrows_stay_in_the_column_and_keep_the_last_incomplete_row_reachable() {
        use PanelFocus::*;
        let key = |i, k| step(Row(i), k, 8, true, i, false, 3);
        assert_eq!(key(1, "up"), Setting(1));
        assert_eq!(key(1, "right"), Row(2));
        assert_eq!(key(2, "left"), Row(1));
        assert_eq!(key(2, "down"), Row(5));
        assert_eq!(key(5, "down"), Row(7));
        assert_eq!(key(7, "up"), Row(4));
        assert_eq!(key(7, "down"), COMMIT);
        assert_eq!(key(3, "left"), Setting(1));
    }

    #[test]
    fn long_list_shortcuts_keep_the_selection_anchor_and_reach_every_action() {
        use PanelFocus::*;
        let key = |at, k| step(at, k, 110, true, 85, false, 1);
        assert_eq!(key(Row(85), "right"), COMMIT);
        assert_eq!(key(COMMIT, "up"), Row(85));
        assert_eq!(key(Row(85), "left"), Setting(1));
        assert_eq!(key(Setting(1), "down"), Row(85));
        assert_eq!(key(Row(105), "pageDown"), Row(109));
        assert_eq!(key(Row(109), "pageDown"), COMMIT);
        assert_eq!(key(Setting(2), "up"), Find);
        assert_eq!(step(Setting(2), "up", 3, false, 0, false, 1), Mode);
        assert_eq!(key(Row(0), "up"), Setting(1));
        assert_eq!(key(Setting(1), "up"), Mode);
        for audio in [true, false] {
            for (n, find) in [(0, true), (3, false), (110, true)] {
                let mut focus = Back;
                let mut steps = 0;
                loop {
                    let next = step(focus, "tab", n, find, 0, audio, 3);
                    assert_eq!(step(next, "shiftTab", n, find, 0, audio, 3), focus);
                    steps += 1;
                    if next == Back {
                        break;
                    }
                    assert!(steps < 128);
                    focus = next;
                }
                assert_eq!(steps, n + if audio { 8 } else { 10 } + usize::from(find));
            }
        }
    }
}
