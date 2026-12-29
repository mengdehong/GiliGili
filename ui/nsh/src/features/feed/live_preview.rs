use super::*;
use crate::kit::media::CardPreview;
use mobile_client::live;
use serde_json::json;
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq)]
struct Session {
    card: Memo<Option<NonZeroU64>>,
    room: NonZeroU64,
    id: i64,
}

#[derive(Clone, Copy)]
pub(super) struct Preview {
    session: Signal<Option<Session>>,
    ready: Signal<bool>,
    source: Signal<Value>,
    request: Task,
    pub(super) resolve: Resolver,
}

type Resolver = fn(
    &app_core::Application,
    NonZeroU64,
    &[Codec],
    bool,
) -> Result<Option<live::Source>, RequestError>;

impl Preview {
    pub(super) fn new() -> Self {
        Self {
            session: signal(None),
            ready: signal(false),
            source: signal(Value::Null),
            request: Task::new(),
            resolve: live::preview,
        }
    }

    pub(super) fn stop(self) {
        if self.session.get_untracked().is_some() {
            self.request.cancel();
            self.session.set(None);
            self.ready.set(false);
            self.source.set(Value::Null);
        }
    }

    fn status(self, event: &NativeEvent) {
        if event.name.as_ref() != "status" {
            return;
        }
        let Some(session) = self.session.get_untracked() else {
            return;
        };
        let data = &event.data;
        if data["id"] != session.id {
            return;
        }
        if data["foreground"] == false || data["phase"] == "error" || data["phase"] == "ended" {
            self.stop();
        } else if data["firstFrame"] == true {
            self.ready.set(true);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hold {
    browser: Browser,
    card: Memo<Option<NonZeroU64>>,
}

impl Hold {
    pub(super) fn new(b: Browser, room: impl Fn() -> Option<NonZeroU64> + 'static) -> Option<Self> {
        if b.shell.family != UiFamily::Phone
            || try_os() != Some(nsh_core::platform::Os::Android)
            || untracked(&room).is_none()
        {
            return None;
        }
        let hold = Self {
            browser: b,
            card: computed(room),
        };
        effect(move || {
            if let Some(session) = hold.session()
                && (hold.card.get() != Some(session.room) || !hold.available())
            {
                b.live_preview.stop();
            }
        });
        cleanup(move || hold.release());
        Some(hold)
    }

    fn session(self) -> Option<Session> {
        self.browser
            .live_preview
            .session
            .get()
            .filter(|s| s.card == self.card)
    }

    fn available(self) -> bool {
        let b = self.browser;
        lifecycle() == Lifecycle::Active
            && !b.shell.in_pip.get()
            && !b.detail.route.with(|r| r.is_open())
            && !b.covered()
            && !b.shell.web.visible()
    }

    fn release(self) {
        if untracked(|| self.session()).is_some() {
            self.browser.live_preview.stop();
        }
    }

    fn start(self) {
        let Some(room) = self.card.get_untracked() else {
            return;
        };
        if !untracked(|| self.available()) {
            return;
        }
        let b = self.browser;
        let shell = b.shell;
        shell.note_touch_input();
        let preview = b.live_preview;
        preview.stop();
        let session = Session {
            card: self.card,
            room,
            id: shell.next_session(),
        };
        preview.session.set(Some(session));
        let codecs = shell
            .preferences
            .with_untracked(|p| p.codecs(&shell.codecs.get()));
        let flv = shell.flv;
        shell.load(
            preview.request,
            Priority::Playback,
            move |app| (preview.resolve)(app, room, &codecs, flv),
            move |result| {
                if preview.session.get_untracked() != Some(session) {
                    return;
                }
                match result {
                    Ok(Some(source)) => preview.source.set(properties(shell, session.id, source)),
                    Ok(None) => preview.stop(),
                    Err(error) => {
                        log::warn!("live preview room={room}: {}", error.diagnostic());
                        preview.stop();
                    }
                }
            },
        );
    }
}

impl CardPreview for Hold {
    fn bind(&self, card: View) -> View {
        let hold = *self;
        card.long_press_delay(400.)
            .on_long_press(move || hold.start())
            .on_press_up(move || hold.release())
    }

    fn cover(&self, cover: View) -> View {
        let hold = *self;
        let preview = hold.browser.live_preview;
        let active = computed(move || hold.session().is_some());
        view()
            .w_full()
            .rounded(px(tokens::radius::SM))
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(when(
                move || active.get(),
                move || {
                    native("giligili.video")
                        .test_id("live-preview")
                        .absolute()
                        .inset_0()
                        .prop("prepareSurface", || json!(true))
                        .prop("volume", || json!(0.))
                        .prop("source", preview.source)
                        .on_native_event(move |e: &NativeEvent| preview.status(e))
                },
            ))
            .child(
                cover
                    .bind_test_id(move || {
                        format!("live-cover-{}", hold.card.get().map_or(0, NonZeroU64::get))
                    })
                    .opacity(move || -> f32 {
                        if active.get() && preview.ready.get() {
                            0.
                        } else {
                            1.
                        }
                    }),
            )
    }
}

fn properties(shell: Shell, id: i64, source: live::Source) -> Value {
    let hardware = shell.preferences.with_untracked(|p| p.hardware_decode);
    json!({
        "id": id, "video": source.urls, "audio": [], "videoMimeType": source.mime,
        "referer": source.referer, "userAgent": shell.client.get().user_agent(),
        "live": true, "playing": true, "muted": true, "systemMedia": false,
        "pauseOnDisconnect": false, "hdr": false, "superResolution": "off",
        "hardwareDecode": mobile_client::preferences::hardware_decode_wire(hardware),
    })
}
