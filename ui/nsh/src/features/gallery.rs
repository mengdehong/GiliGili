use super::*;
use mobile_client::rich::{
    Picture, live_photo_source, save_live_photo, save_original_image, thumbnail,
};
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use ui_nsh_widgets::gallery::{self, Lightbox, SaveKind};

static LIVE_PLAYBACK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
pub(crate) struct Gallery {
    lightbox: Lightbox,
    tv: bool,
}

impl Gallery {
    pub fn new(shell: Shell) -> Self {
        let lightbox = Lightbox::new(shell.tv, shell.keys, crate::kit::transition::overlay);
        let save_box = lightbox;
        let lightbox = lightbox
            .on_save(move |picture, kind| {
                let pending = match kind {
                    SaveKind::Original => "正在保存原图…",
                    SaveKind::LivePhoto => "正在保存实况照片…",
                };
                let finish = save_box.begin_save(pending.into());
                let client = shell.client.get();
                let url = picture.url.clone();
                let motion = picture.motion.clone();
                spawn_in(shell.owner, async move {
                    let result = match kind {
                        SaveKind::Original => {
                            client
                                .read(Priority::Background, move |app| {
                                    save_original_image(app, &url)
                                })
                                .await
                        }
                        SaveKind::LivePhoto => match motion {
                            Some(motion_url) => {
                                client
                                    .read(Priority::Background, move |app| {
                                        save_live_photo(app, &motion_url)
                                    })
                                    .await
                            }
                            None => Err(app_core::RequestError::Unavailable(
                                "当前图片不包含实况照片视频。".into(),
                            )),
                        },
                    };
                    match result {
                        Ok(saved) => {
                            let host_result = host_call(
                                "giligili.saveMedia",
                                json!({
                                    "path": saved.path.to_string_lossy(),
                                    "filename": saved.filename,
                                    "mime": saved.mime,
                                    "video": saved.is_video,
                                }),
                            )
                            .await;
                            let feedback = match host_result {
                                Ok(Value::Object(map))
                                    if map.get("ok").and_then(Value::as_bool) == Some(true) =>
                                {
                                    map.get("message")
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.trim().is_empty())
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| {
                                            if saved.is_video {
                                                "实况照片已保存到相册".into()
                                            } else {
                                                "原图已保存到相册".into()
                                            }
                                        })
                                }
                                Ok(Value::Bool(true)) => {
                                    if saved.is_video {
                                        "实况照片已保存到相册".into()
                                    } else {
                                        "原图已保存到相册".into()
                                    }
                                }
                                _ => {
                                    let opened = open_path(saved.path.clone()).await.is_ok();
                                    let label = if saved.is_video {
                                        "实况照片"
                                    } else {
                                        "原图"
                                    };
                                    if opened {
                                        format!("已保存并打开{label}：{}", saved.filename)
                                    } else {
                                        format!("已保存{label}：{}", saved.filename)
                                    }
                                }
                            };
                            finish(feedback);
                        }
                        Err(error) => {
                            finish(describe(&error));
                        }
                    }
                });
            })
            .on_live(move |motion_url, muted, stop: Rc<dyn Fn(Option<String>)>| {
                let source = signal_with(Value::Null, SignalEquals::Never);
                let video_ref = element_ref();
                let playback_id = LIVE_PLAYBACK_ID.fetch_add(1, Ordering::Relaxed);
                let client = shell.client.get();
                let stop_load = stop.clone();
                let initial_muted = muted.get_untracked();
                spawn(async move {
                    let built = client
                        .read(Priority::Interactive, move |app| {
                            Ok(live_photo_source(
                                app,
                                &motion_url,
                                playback_id,
                                initial_muted,
                            ))
                        })
                        .await;
                    match built {
                        Ok(Some(payload)) => source.set(payload),
                        _ => stop_load(Some("实况照片链接不可用".into())),
                    }
                });
                let stop_event = stop;
                native("giligili.video")
                    .test_id("gallery-live-video")
                    .element_ref(&video_ref)
                    .size_full()
                    .prop("source", source)
                    .prop("volume", move || json!(if muted.get() { 0. } else { 1. }))
                    .prop("pictureFit", || json!("contain"))
                    .prop("danmaku", || Value::Bool(false))
                    .prop("subtitles", || Value::Bool(false))
                    .on_native_event(move |event: &NativeEvent| match &*event.name {
                        "status" => {
                            if event.data.get("state").and_then(Value::as_str) == Some("ended") {
                                video_ref.command("seek", json!(0));
                                video_ref.command("play", Value::Null);
                            }
                        }
                        "error" => {
                            stop_event(Some("实况照片暂时无法播放".into()));
                        }
                        _ => {}
                    })
                    .into_element()
            });
        Self {
            lightbox,
            tv: shell.tv,
        }
    }

    pub fn show(self, pictures: Vec<Picture>, index: usize) {
        if self.tv {
            return;
        }
        self.lightbox.show(
            pictures
                .into_iter()
                .map(|p| {
                    let motion = p.motion();
                    gallery::Picture {
                        thumbnail: thumbnail(&p.url, 96),
                        url: p.url,
                        size: p.size,
                        motion,
                    }
                })
                .collect(),
            index,
        );
    }
    pub fn visible(self) -> bool {
        self.lightbox.visible()
    }
    pub fn key(self, key: &str) -> bool {
        self.lightbox.key(key)
    }
    pub fn view(self) -> impl IntoElement {
        self.lightbox.view()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::time::Duration;

    #[component]
    fn GalleryFixture() -> impl IntoElement {
        with_shell(|shell| {
            let gallery = Gallery::new(shell);
            let live_url = "https://i0.hdslb.com/bfs/new_dyn/live-test.jpg";
            let still_url = "https://i0.hdslb.com/bfs/new_dyn/still-test.jpg";
            mobile_client::rich::register_motion(
                live_url,
                &"https://i0.hdslb.com/bfs/new_dyn/live-test.mp4"
                    .parse()
                    .unwrap(),
            );
            gallery.show(
                vec![
                    Picture {
                        url: live_url.into(),
                        size: Some((800, 600)),
                    },
                    Picture {
                        url: still_url.into(),
                        size: Some((800, 600)),
                    },
                ],
                0,
            );
            view().size_full().child(gallery.view())
        })
    }

    #[test]
    fn gallery_shows_live_photo_controls_and_save_buttons_and_resets_on_page_switch()
    -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<GalleryFixture>().capabilities_json(
            r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.saveMedia"]}"#,
        );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(420.),
            height: px(760.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 420,
                    "secure_storage": false,
                    "offline_replay": true,
                    "files": private.files(),
                    "cache": private.cache()
                }),
            )
            .map_err(|_| "launch")?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for_within("id:gallery-live-toggle", Duration::from_secs(5))?;

        assert!(ui.shows("实况"));
        assert!(ui.shows("保存原图"));
        assert!(ui.shows("保存实况照片"));
        assert!(ui.screen().id("id:gallery-live-player").is_err());

        ui.press("id:gallery-live-toggle")?;
        ui.wait_for_within("id:gallery-live-player", Duration::from_secs(2))?;
        assert!(ui.shows("静态图"));
        assert!(ui.screen().id("id:gallery-live-mute").is_ok());

        ui.press("id:gallery-live-mute")?;
        ui.press("id:gallery-live-toggle")?;
        assert!(ui.screen().id("id:gallery-live-player").is_err());
        assert!(ui.shows("实况"));

        ui.press("id:gallery-live-toggle")?;
        ui.wait_for_within("id:gallery-live-player", Duration::from_secs(2))?;
        ui.press("label:下一张")?;
        assert!(ui.screen().id("id:gallery-live-player").is_err());
        assert!(ui.screen().id("id:gallery-live-toggle").is_err());
        assert!(ui.screen().id("id:gallery-save-live").is_err());
        assert!(ui.screen().id("id:gallery-save-original").is_ok());
        Ok(())
    }
}
