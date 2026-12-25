use super::*;
use crate::{LiveVisit, PlaybackSurface, shutdown};
use gpui_kit::{AppContext, Entity, TestAppContext, TestDispatcher, component::Root};
use ui_core::{incognito::Incognito, services::CurrentSettings};

#[test]
fn player_chat_preserves_sidebar_replies_and_newer_drafts() {
    let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
    cx.update(gpui_kit::init);
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        cx.set_global(Incognito::Off);
        let timer = shutdown::init(window, cx);
        let id = NonZeroU64::MIN;
        let live = cx.new(|cx| {
            LiveView::restore_with_snapshot(
                LiveVisit::Open(id),
                None,
                Default::default(),
                timer,
                window,
                cx,
            )
        });
        live.update(cx, |view, cx| {
            view.chat.session.reply =
                Some((DanmakuSender { uid: id, name: "观众".into() }, ReplyTo { uid: id, id: None }));
            let mut draft = "新草稿".to_owned();
            let sent = ChatPost::Player(" 旧草稿 ".into());
            assert!(matches!(
                sent.outgoing(),
                OutgoingDanmaku::Text { message: "旧草稿", reply: None }
            ));
            view.chat_sent(sent, window, cx);
            assert!(!ui_nsh_widgets::live::clear_sent(&mut draft, " 旧草稿 "));
            assert_eq!(draft, "新草稿");
            assert!(ui_nsh_widgets::live::clear_sent(&mut draft, "新草稿"));
            assert!(draft.is_empty());
            assert!(view.chat.session.reply.is_some());
        });
    });
}

fn live_window(cx: &mut TestAppContext) -> (Entity<LiveView>, &mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Incognito::Off);
        cx.set_global(CurrentSettings(Default::default()));
    });
    let mut live = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        ui_kit::ui::theme::apply(&Default::default(), window, ".SystemUIFont", cx);
        let timer = shutdown::init(window, cx);
        let view = cx.new(|cx| {
            let mut view = LiveView::restore_with_snapshot(
                LiveVisit::Open(NonZeroU64::MIN),
                None,
                Default::default(),
                timer,
                window,
                cx,
            );
            view.surface = PlaybackSurface::Page;
            view.width = 1200.;
            view.height = 700.;
            view
        });
        live = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (live.unwrap(), cx)
}

#[test]
fn unavailable_playback_key_stops_before_text_input_but_unbound_key_passes() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut app);
    cx.update(|window, cx| {
        window.focus(&live.read(cx).focus.clone(), cx);
        assert!(window.dispatch_keystroke(gpui_kit::Keystroke::parse("c").unwrap(), cx));
        assert!(!window.dispatch_keystroke(gpui_kit::Keystroke::parse("x").unwrap(), cx));
    });
}

#[test]
fn player_chat_switches_to_a_popup_and_restores_trigger_focus() {
    let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut cx);
    cx.update(|window, cx| {
        live.update(cx, |view, cx| {
            assert!(view.chat.player_focus.scope.is_rendered(window));
            assert!(!view.chat.player_focus.trigger.is_rendered(window));
            view.width = 560.;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        live.update(cx, |view, cx| {
            assert!(view.chat.player_focus.trigger.is_rendered(window));
            assert!(!view.chat.player_focus.scope.is_rendered(window));
            view.focus_player_chat(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        live.update(cx, |view, cx| {
            assert!(view.chat.player_focus.scope.is_rendered(window));
            assert!(view.dismiss_player(window, cx));
            assert!(view.chat.player_focus.trigger.is_focused(window));
        });
    });
}

#[test]
fn virtual_chat_keeps_the_reading_position_when_old_messages_expire() {
    use ui_nsh_widgets::live::{Tail, Message};
    let rows = |range: std::ops::Range<u64>| {
        range
            .map(|key| std::sync::Arc::new(Message { key, ..Default::default() }))
            .collect()
    };
    let mut timeline = Tail::default();
    let before = rows(0..300);
    let after = rows(10..310);
    timeline.scroll(&before, 100.);
    assert_eq!(timeline.visible(&after)[125].key, 125);
    timeline.latest();
    assert_eq!(timeline.visible(&after)[125].key, 135);
}

#[test]
fn cached_live_chat_tracks_new_messages_and_clear() {
    let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut cx);
    cx.simulate_resize(gpui_kit::size(px(1200.), px(700.)));
    let rows = (0..300)
        .map(|id| LiveDanmaku {
            text: format!("消息 {id}"),
            sender: None,
            medal: None,
            image: None,
            emotes: Vec::new(),
            id: None,
            reply_to: None,
            report: None,
        })
        .collect::<Vec<_>>();
    cx.update(|_, cx| {
        live.update(cx, |view, cx| {
            view.messages = crate::messages::Messages::restore(NonZeroU64::MIN, &rows);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let clear = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let app = live.read(cx).host.chat_app().unwrap().read(cx);
        let mut visible = Vec::new();
        app.visit_visible_text(|id, text| {
            if id == "live-message" {
                visible.push(text.to_owned())
            }
        });
        assert!(visible.iter().any(|t| t == "消息 299"), "{visible:?}");
        assert!(visible.len() < rows.len());
        let mut clear = None;
        app.visit_element_bounds(|name, bounds| {
            if name == "live-chat-clear" {
                clear = Some(bounds.center())
            }
        });
        clear.unwrap()
    });
    cx.simulate_mouse_move(clear, None, Default::default());
    cx.simulate_click(clear, Default::default());
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let mut visible = Vec::new();
        live.read(cx)
            .host
            .chat_app()
            .unwrap()
            .read(cx)
            .visit_visible_text(|id, text| {
                if id == "live-message" {
                    visible.push(text.to_owned())
                }
            });
        assert!(
            visible.is_empty(),
            "clear {clear:?}, messages retained {}, visible {}",
            live.read(cx).messages.chat(None).count(),
            visible.len()
        );
    });
}

#[test]
fn exiting_theater_with_the_keyboard_restores_the_cursor() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut app);
    cx.update(|window, cx| {
        window.activate_window();
        live.update(cx, |view, cx| {
            if !view.is_theater(window) {
                view.toggle_theater(window, cx);
            }
            window.focus(&view.focus, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(live.read(cx).is_theater(window));
        cx.set_cursor_visibility(gpui_kit::CursorVisibility::HiddenUntilMouseMoves);
    });
    cx.simulate_keystrokes("t");
    cx.update(|window, cx| {
        assert!(!live.read(cx).is_theater(window));
        assert!(cx.is_cursor_visible());
    });
}

#[test]
fn narrow_and_docked_chat_keep_the_same_composer() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut app);
    let host = cx.update(|_, cx| live.read(cx).host.chat_app().unwrap().clone());
    for width in [1200., 560., 1200.] {
        cx.simulate_resize(gpui_kit::size(px(width), px(700.)));
        cx.update(|_, cx| {
            live.update(cx, |view, cx| {
                view.width = width;
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(live.read(cx).host.chat_app().unwrap().entity_id(), host.entity_id());
            let mut field = None;
            host.read(cx).visit_element_bounds(|name, bounds| {
                if name == "live-input" {
                    field = Some(bounds)
                }
            });
            let bounds = field.unwrap();
            assert!(
                bounds.size.width > px(60.) && bounds.size.height > px(20.),
                "{width}: {bounds:?}"
            );
            assert!(bounds.left() >= px(0.) && bounds.right() <= px(width), "{width}: {bounds:?}");
            assert_eq!(bounds.left() > px(600.), width > 900.);
        });
    }
}

#[test]
fn chat_toolbar_click_keeps_playback_shortcuts() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (live, cx) = live_window(&mut app);
    cx.simulate_resize(gpui_kit::size(px(1200.), px(700.)));
    cx.run_until_parked();
    let clear = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let mut clear = None;
        window.focus(&live.read(cx).host.chat_app().unwrap().focus_handle(cx), cx);
        live.read(cx)
            .host
            .chat_app()
            .unwrap()
            .read(cx)
            .visit_element_bounds(|id, bounds| {
                if id == "live-chat-clear" {
                    clear = Some(bounds.center());
                }
            });
        clear.unwrap()
    });
    cx.simulate_click(clear, Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!ui_kit::ui::player::input::editing_input(window));
        assert!(!live.read(cx).chat_composer_focused(window, cx));
        assert!(live.read(cx).shortcut_region(window, cx));
        for key in [
            Shortcut::Fullscreen,
            Shortcut::Theater,
            Shortcut::Mute,
            Shortcut::Danmaku,
        ] {
            assert!(live.read(cx).shortcut_available(key, window, cx));
        }
        assert!(ui_kit::ui::player::input::control_shortcuts_allowed(&window.context_stack()));
        assert!(window.dispatch_keystroke(gpui_kit::Keystroke::parse("t").unwrap(), cx));
        assert!(live.read(cx).is_theater(window));
    });
}
