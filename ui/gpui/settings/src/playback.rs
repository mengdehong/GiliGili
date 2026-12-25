use ui_core::services::DataWork;

use app_core::{history::PlaybackSettings, system_media::MediaTrackButtons};
use gpui_kit::{
    AnyElement, Context, Div, Window,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rems,
};
use media_core::playback::{DEFAULT_RATES, HoldRate, PlayerOptions, Volume};

use ui_core::playlist::END_BEHAVIORS;

use crate::{
    LocalHistory, SettingsView,
    preferences::media::{MediaPrefs, PlaybackLayout, PlaybackLayouts, SystemMedia},
    ui::{self, Palette, player::rate_label},
};

use crate::ui::settings::{
    CONTROL_HEIGHT, CONTROL_RADIUS, SettingRow, action_flow, control_border, row_inset, hint,
};

use super::{
    Card,
    watching::{Detail, WatchRows},
    Form, Row, Control,
    controls::{numeric_input, removable_chip},
};

pub(super) const SPEED: &str = "倍速";
pub(super) const MINI_PLAYER: &str = "迷你小窗";
pub(super) const HOME_MINI: &str = "返回首页续播";
pub(super) const SCROLL_MINI: &str = "滚动时悬浮";
const CUSTOM_RATE_TITLE: &str = "自定义倍速";

const LAYOUT_TITLE: &str = "默认播放布局";
const LAYOUTS: [PlaybackLayout; 2] = [PlaybackLayout::Standard, PlaybackLayout::Theater];

fn layout_choice(layout: PlaybackLayout) -> (PlaybackLayout, &'static str) {
    let label = match layout {
        PlaybackLayout::Standard => "标准",
        PlaybackLayout::Theater => "影院",
    };
    (layout, label)
}

type LayoutField = fn(&mut PlaybackLayouts) -> &mut PlaybackLayout;
const LAYOUT_FIELDS: [(&str, &str, LayoutField); 3] = [
    ("video-layout", "视频", |layouts| &mut layouts.video),
    ("bangumi-layout", "番剧", |layouts| &mut layouts.bangumi),
    ("live-layout", "直播", |layouts| &mut layouts.live),
];

pub(super) fn matches_layout(title: &str, query: &str) -> bool {
    title == LAYOUT_TITLE
        && (LAYOUT_FIELDS.iter().any(|(_, label, _)| label.contains(query))
            || LAYOUTS
                .into_iter()
                .any(|layout| layout_choice(layout).1.contains(query))
            || ["番剧与影视", "默认播放模式", "影院模式", "标准模式"]
                .iter()
                .any(|label| label.contains(query)))
}

type PlayerFlag = fn(&mut PlayerOptions) -> &mut bool;

type MediaFlag = fn(&mut MediaPrefs) -> &mut bool;

fn mini_player_controls<V: 'static>(
    media: &MediaPrefs,
    cx: &Context<V>,
    toggle: fn(&mut V, MediaFlag, &mut Window, &mut Context<V>),
) -> Form {
    let mut form = Form::default();
    let mut row = Row::new(
        MINI_PLAYER,
        Control::Checks(vec![
            (HOME_MINI, media.home_mini_player),
            (SCROLL_MINI, media.scroll_mini_player),
        ]),
    );
    row.help = "返回首页时可在小窗继续播放视频或直播，关闭续播会停止当前小窗播放。滚动时，视频移出一半后悬浮，滚回视频时收起。";
    form.bind(row, cx, move |view, i, window, cx| {
        let field: MediaFlag = if i == 0 {
            |m| &mut m.home_mini_player
        } else {
            |m| &mut m.scroll_mini_player
        };
        toggle(view, field, window, cx);
    });
    form
}

const PRIVATE: &str = "隐藏封面与标题";
const BUTTONS: &str = "媒体键「上一曲 / 下一曲」";
fn system_media_children(options: SystemMedia) -> Option<[Row; 2]> {
    if !options.enabled {
        return None;
    }
    let mut privacy = Row::new(PRIVATE, Control::Toggle(options.hide_metadata));
    privacy.nested = true;
    let mut behavior = Row::new(
        BUTTONS,
        Control::Choice {
            labels: vec!["切换选集".into(), "快进快退".into()],
            selected: Some(usize::from(options.track_buttons == MediaTrackButtons::Seek)),
        },
    );
    behavior.nested = true;
    behavior.help = "没有播放队列时自动转为快进快退";
    Some([privacy, behavior])
}

impl SettingsView {
    pub(super) fn playback_rows(&self, rows: &mut WatchRows, palette: Palette, cx: &Context<Self>) {
        let store = cx.global::<LocalHistory>().store();
        let options = store
            .as_ref()
            .map_err(|error| error.clone())
            .and_then(|store| store.player_options().map_err(|error| error.to_string()));
        if rows.shows(crate::Section::Subtitles) {
            match &options {
                Ok(options) => self.subtitle_rows(rows, options.subtitles, palette, cx),
                Err(error) => rows.add(
                    (
                        Card::Subtitles,
                        "播放器偏好",
                        "",
                        ui::notice(palette, "无法读取播放器偏好", Some(error)).into_any_element(),
                    ),
                    cx,
                ),
            }
        }
        if !rows.shows(crate::Section::Playback) {
            return;
        }
        let card = Card::PlaybackBehavior;
        let mut form = Form::default();
        if rows.matches(card, LAYOUT_TITLE) {
            let mut layouts = self.settings.media.layouts;
            form.pickers(
                LAYOUT_TITLE,
                "下次打开播放页时生效",
                LAYOUT_FIELDS.map(|(_, label, field)| (label, *field(&mut layouts))),
                |_| {
                    LAYOUTS
                        .map(layout_choice)
                        .map(|(layout, label)| (layout, label.to_owned()))
                        .to_vec()
                },
                cx,
                |view, i, layout, window, cx| {
                    let field = LAYOUT_FIELDS[i].2;
                    view.edit_settings(window, cx, |s| *field(&mut s.media.layouts) = layout);
                },
            );
        }
        let playback_settings =
            store.and_then(|store| store.playback_settings().map_err(|error| error.to_string()));
        if let Ok(options) = &options {
            let autoplay = "进入详情页自动播放";
            if rows.matches(card, autoplay) {
                form.bind(
                    crate::Row::new(autoplay, crate::Control::Toggle(options.autoplay)),
                    cx,
                    |view, i, _, cx| {
                        view.edit_player_options(cx, |o| o.autoplay = i != 0);
                    },
                );
            }
            if rows.matches(card, "播完后")
                && let Some(current) =
                    END_BEHAVIORS.iter().copied().find(|(v, _)| *v == options.end_behavior)
            {
                form.picker("播完后", "", END_BEHAVIORS, current, cx, |view, value, _, cx| {
                    view.edit_player_options(cx, |o| o.end_behavior = value);
                });
            }
        }
        if rows.matches(card, MINI_PLAYER) {
            form.append(mini_player_controls(&self.settings.media, cx, |view, field, window, cx| {
                view.edit_settings(window, cx, |s| {
                    let value = field(&mut s.media);
                    *value = !*value;
                });
            }));
        }
        rows.form(card, "playback-options", form);
        if let Ok(options) = &options {
            self.speed_rows(rows, options, cx);
        }
        let seek = "单次快进 / 快退";
        if rows.matches(card, seek) {
            match playback_settings {
                Ok(settings) => {
                    let mut form = Form::default();
                    form.choice(
                        seek,
                        "双击画面两侧与快进、快退快捷键共用",
                        [(5, "5 秒"), (10, "10 秒"), (15, "15 秒")],
                        settings.seek_seconds,
                        cx,
                        |view, value, _, cx| view.save_seek_seconds(value, cx),
                    );
                    rows.form(card, "seek", form);
                }
                Err(error) => rows.add(
                    (
                        card,
                        seek,
                        "",
                        ui::notice(palette, "无法读取快进 / 快退设置", Some(&error)).into_any_element(),
                    ),
                    cx,
                ),
            }
        }
        if let Err(error) = &options {
            rows.add(
                (
                    card,
                    "播放器偏好",
                    "",
                    ui::notice(palette, "无法读取播放器偏好", Some(error)).into_any_element(),
                ),
                cx,
            );
        }
        rows.interaction_details(|| self.interaction_rows(options.as_ref().ok(), cx), cx);
    }

    pub(super) fn interaction_settings(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let options = cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| store.player_options().map_err(|e| e.to_string()));
        let [fullscreen, controls] = self.interaction_rows(options.as_ref().ok(), cx);
        let narrow = self.narrow();
        let top = match options {
            Ok(_) => fullscreen.render("fullscreen", Some("全屏"), None, narrow),
            Err(error) => ui::settings::section(
                "全屏",
                None,
                [ui::notice(palette, "无法读取播放器偏好", Some(&error))],
                cx,
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(ui::settings::SECTION_GAP)
            .child(top)
            .child(controls.render("interaction", Some("控件与窗口"), None, narrow))
    }

    fn interaction_rows(&self, options: Option<&PlayerOptions>, cx: &Context<Self>) -> [Form; 2] {
        let mut fullscreen = Form::default();
        let mut controls = Form::default();
        let flag = |form: &mut Form, title, checked, field: PlayerFlag| {
            form.bind(Row::new(title, Control::Toggle(checked)), cx, move |view, i, _, cx| {
                view.edit_player_options(cx, |options| *field(options) = i != 0);
            });
        };
        if let Some(options) = options {
            flag(
                &mut fullscreen,
                "开始播放时进入全屏",
                options.enter_fullscreen,
                |o| &mut o.enter_fullscreen,
            );
            flag(&mut fullscreen, "播放结束时退出全屏", options.exit_fullscreen, |o| {
                &mut o.exit_fullscreen
            });
            fullscreen.bind(
                Row::new(
                    "全屏附加按钮",
                    Control::Checks(vec![
                        ("互动", options.show_interactions),
                        ("截图", options.show_screenshot),
                    ]),
                ),
                cx,
                |view, i, _, cx| {
                    view.edit_player_options(cx, |o| {
                        let show = if i == 0 {
                            &mut o.show_interactions
                        } else {
                            &mut o.show_screenshot
                        };
                        *show = !*show;
                    });
                },
            );
            controls.choice(
                "控件收起时的进度条",
                "",
                ui_core::playlist::PROGRESS_STYLES.iter().copied(),
                options.progress_style,
                cx,
                |view, style, _, cx| {
                    view.edit_player_options(cx, |o| o.progress_style = style);
                },
            );
        }
        let volume = self.settings.media.volume;
        controls.step(
            "最高音量",
            volume.limit,
            Volume::LIMIT_RANGE,
            format!("{}%", volume.limit),
            cx,
            |view, next, window, cx| view.edit_settings(window, cx, |s| s.media.volume.limit = next),
        );
        controls.toggle("自动平衡视频音量", volume.balance, |s| &mut s.media.volume.balance, cx);
        controls.help("使用视频响度信息，减少切换时的音量落差");
        if let Some(options) = options {
            flag(
                &mut controls,
                "最小化时暂停，恢复窗口后继续播放（仅音频除外）",
                options.pause_hidden,
                |o| &mut o.pause_hidden,
            );
        }
        [fullscreen, controls]
    }

    pub(super) fn system_media_rows(
        &self,
        rows: &mut WatchRows,
        options: SystemMedia,
        cx: &Context<Self>,
    ) {
        const ENABLED: &str = "接入系统媒体控制";
        const DISCONNECT: &str = "音频设备断开时自动暂停";
        let card = Card::SystemMedia;
        let mut form = crate::Form::default();
        if rows.matches(card, DISCONNECT) {
            let mut row =
                crate::Row::new(DISCONNECT, crate::Control::Toggle(options.pause_on_disconnect));
            if cfg!(target_os = "linux") {
                row.enabled = false;
                row.help = "当前仅在 macOS 和 Windows 上支持断开检测";
            }
            form.bind(row, cx, |view, i, window, cx| {
                view.edit_settings(window, cx, |s| s.media.system_media.pause_on_disconnect = i != 0)
            });
        }
        let show = [ENABLED, PRIVATE, BUTTONS]
            .iter()
            .any(|title| rows.matches(card, title));
        if show {
            form.toggle(ENABLED, options.enabled, |s| &mut s.media.system_media.enabled, cx);
            form.help("在控制中心与锁屏显示播放状态，支持键盘媒体键及耳机按键控制");
        }
        if show && let Some([privacy, buttons]) = system_media_children(options) {
            form.bind(privacy, cx, |view, i, window, cx| {
                view.edit_settings(window, cx, |s| s.media.system_media.hide_metadata = i != 0)
            });
            form.bind(buttons, cx, |view, i, window, cx| {
                view.edit_settings(window, cx, |s| {
                    s.media.system_media.track_buttons = if i == 0 {
                        MediaTrackButtons::Episodes
                    } else {
                        MediaTrackButtons::Seek
                    }
                })
            });
        }
        rows.form(card, "system-media", form);
    }

    fn speed_rows(&self, rows: &mut WatchRows, options: &PlayerOptions, cx: &Context<Self>) {
        let card = Card::PlaybackBehavior;
        if !rows.matches(card, SPEED) {
            return;
        }
        let hold_label = |hold| match hold {
            HoldRate::Double => "当前倍速翻倍".into(),
            HoldRate::Fixed(rate) => rate_label(rate),
        };
        let mut form = crate::Form::default();
        form.picker(
            "默认倍速",
            "",
            options.rates.iter().map(|&r| (r, rate_label(r))),
            (options.video.rate, rate_label(options.video.rate)),
            cx,
            |view, value, _, cx| {
                view.edit_player_options(cx, |o| o.video.rate = value);
            },
        );
        form.picker(
            "长按倍速",
            "",
            std::iter::once(HoldRate::Double)
                .chain(options.rates.iter().copied().map(HoldRate::Fixed))
                .map(|v| (v, hold_label(v))),
            (options.hold_rate, hold_label(options.hold_rate)),
            cx,
            |view, value, _, cx| {
                view.edit_player_options(cx, |o| o.hold_rate = value);
            },
        );
        let direct = !rows.query.is_empty()
            && (CUSTOM_RATE_TITLE.contains(rows.query) || "恢复默认倍速列表".contains(rows.query));
        if !direct {
            rows.disclosure(&mut form, Detail::Rates, cx);
        }
        rows.form(card, "rates", form);
        if rows.matches(card, SPEED) && (direct || rows.expanded(Detail::Rates, cx)) {
            let (add, list) = self.custom_rates(options, cx);
            rows.push(
                card,
                div()
                    .id(CUSTOM_RATE_TITLE)
                    .child(
                        SettingRow::new(
                            CUSTOM_RATE_TITLE,
                            action_flow().child(add).child(Self::reset_speed_list(options, cx)),
                        )
                        .render(cx),
                    )
                    .child(row_inset().pt_0().child(list)),
            );
        }
    }

    fn reset_speed_list(options: &PlayerOptions, cx: &Context<Self>) -> AnyElement {
        Button::new("reset-speeds")
            .secondary()
            .outline()
            .small()
            .h(rems(26. / 14.))
            .icon(IconName::RotateCcw)
            .label("恢复默认")
            .disabled(options.rates == DEFAULT_RATES)
            .accessibility_label("恢复默认倍速列表")
            .on_click(cx.listener(|view, _, _, cx| {
                view.edit_player_options(cx, |o| o.rates = DEFAULT_RATES.to_vec());
            }))
            .into_any_element()
    }

    fn custom_rates(&self, options: &PlayerOptions, cx: &Context<Self>) -> (AnyElement, AnyElement) {
        let add = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                numeric_input(&self.player_rate_input, "倍", cx)
                    .w(rems(7.))
                    .accessibility_id("custom-player-rate"),
            )
            .child(
                Button::new("add-speed")
                    .secondary()
                    .outline()
                    .small()
                    .h(CONTROL_HEIGHT)
                    .label("添加")
                    .on_click(cx.listener(|view, _, window, cx| {
                        let value = view.player_rate_input.read(cx).value();
                        let Some(rate) = value
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|rate| (0.25..=4.).contains(rate))
                        else {
                            view.settings_error = Some("请输入 0.25 至 4 之间的倍速。".into());
                            cx.notify();
                            return;
                        };
                        if view.edit_player_options(cx, |o| o.rates.push((rate * 100.).round() as u16)) {
                            view.player_rate_input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                    })),
            )
            .into_any_element();
        let rates = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(hint("当前列表", cx))
            .children(options.rates.iter().copied().map(|rate| {
                let label = rate_label(rate);
                if DEFAULT_RATES.contains(&rate) {
                    div()
                        .flex()
                        .items_center()
                        .h(CONTROL_HEIGHT)
                        .px_2()
                        .rounded(CONTROL_RADIUS)
                        .border_1()
                        .border_color(control_border(cx))
                        .bg(ui::settings::control_surface(cx))
                        .text_sm()
                        .child(label)
                        .into_any_element()
                } else {
                    removable_chip(("remove-speed", usize::from(rate)), &label, format!("移除 {label}"))
                        .h(CONTROL_HEIGHT)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_player_options(cx, |o| o.rates.retain(|&choice| choice != rate));
                        }))
                        .into_any_element()
                }
            }))
            .into_any_element();
        (add, rates)
    }

    pub(super) fn edit_player_options(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut PlayerOptions),
    ) -> bool {
        if DataWork::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return false;
        }
        let result = cx.global::<LocalHistory>().update_player_options(edit);
        self.settings_error = result.err().map(|error| format!("无法保存播放设置。{error}"));
        cx.notify();
        self.settings_error.is_none()
    }

    fn save_seek_seconds(&mut self, seek_seconds: i32, cx: &mut Context<Self>) {
        if DataWork::busy(cx) {
            self.settings_error = Some("应用数据操作正在进行，请稍候。".into());
            cx.notify();
            return;
        }
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            store
                .set_playback_settings(PlaybackSettings { seek_seconds })
                .map_err(|error| error.to_string())
        });
        self.settings_error = result.err().map(|error| format!("无法保存快进 / 快退设置。{error}"));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_search_matches_content_and_mode_names_only_for_the_layout_row() {
        for query in [
            "番剧与影视",
            "默认播放模式",
            "影院模式",
            "标准",
            "视频",
            "番剧",
            "影视",
            "直播",
        ] {
            assert!(matches_layout(LAYOUT_TITLE, query));
            assert!(!matches_layout("播完后", query));
        }
    }
}

#[cfg(all(test, debug_assertions))]
pub(crate) mod interaction_tests {
    use super::*;
    use gpui_kit::{Modifiers, TestAppContext, component::Root, px};

    #[test]
    fn media_children_are_indented_and_collapse_with_the_parent() {
        let mut options = MediaPrefs::default().system_media;
        options.enabled = true;
        let rows = system_media_children(options).unwrap();
        assert!(rows.iter().all(|row| row.nested));
        assert_eq!(rows.map(|row| row.title), [PRIVATE, BUTTONS]);
        options.enabled = false;
        assert!(system_media_children(options).is_none());
    }

    #[derive(Default)]
    struct Controls(MediaPrefs);

    impl Render for Controls {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let chips = mini_player_controls(&self.0, cx, |view, field, _, cx| {
                let value = field(&mut view.0);
                *value = !*value;
                cx.notify();
            });
            div()
                .w(px(600.))
                .child(chips.render("mini", None, None, false).debug_selector(|| "mini".into()))
        }
    }

    pub(crate) fn mini_player_triggers_are_independent(
        app: &mut TestAppContext,
    ) -> Result<(), &'static str> {
        let controls = app.update(|cx| cx.new(|_| Controls::default()));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(controls.clone(), window, cx));
        crate::host::tests::draw(cx);
        let state = |view: &Controls| (view.0.home_mini_player, view.0.scroll_mini_player);
        let (home, scroll) = cx.read(|cx| state(controls.read(cx)));
        for (x, expected) in [
            (490., (!home, scroll)),
            (550., (!home, !scroll)),
            (490., (home, !scroll)),
            (550., (home, scroll)),
        ] {
            let mut point = cx.debug_bounds("mini").ok_or("mini")?.center();
            point.x = px(x);
            cx.simulate_click(point, Modifiers::default());
            crate::host::tests::draw(cx);
            assert_eq!(cx.read(|cx| state(controls.read(cx))), expected, "x={x}");
        }
        Ok(())
    }
}
