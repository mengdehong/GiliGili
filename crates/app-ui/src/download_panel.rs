use std::collections::BTreeSet;

use app_core::offline::{Kind, Options};
use app_core::{
    RequestError, comments,
    download::{Catalog, Source, Streams},
};
use gpui_kit::{
    Context, Div, FontWeight, Window,
    component::{
        Disableable, Selectable, WindowExt,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    rems, rgb,
};

use crate::{
    ShowOffline, downloads,
    ui::{self, Palette, Read},
};

struct Selection {
    catalog: Catalog,
    episodes: BTreeSet<usize>,
    reference: usize,
    streams: Read<Streams>,
    video: Option<u32>,
    audio: Option<u32>,
}

impl Selection {
    fn options(&self, kind: Kind, play_info: bool) -> Option<Options> {
        match kind {
            Kind::Video => self.video.map(|video| Options::Video {
                video,
                audio: self.audio,
                play_info,
            }),
            Kind::Audio => self.audio.map(|audio_quality| Options::Audio { audio_quality }),
        }
    }
}

pub struct DownloadPanel {
    source: Source,
    selection: Read<Selection>,
    play_info: bool,
    kind: Kind,
    notice: Option<String>,
}

impl DownloadPanel {
    pub fn new(source: Source, cx: &mut Context<Self>) -> Self {
        let mut panel = Self {
            source,
            selection: Read::Idle,
            play_info: true,
            kind: Kind::Video,
            notice: None,
        };
        panel.load(cx);
        panel
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        let api = crate::application(cx);
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let account = api.playback_account()?;
                    api.downloads().download_catalog(&source, account.cookie.as_ref())
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.selection = result
                    .map(|catalog| {
                        let reference = catalog.selected;
                        Selection {
                            catalog,
                            episodes: BTreeSet::from([reference]),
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
                    .episodes
                    .iter()
                    .copied()
                    .filter(|&index| index != reference),
            )
            .filter_map(|index| {
                selection
                    .catalog
                    .episodes
                    .get(index)
                    .cloned()
                    .map(|episode| (index, episode))
            })
            .collect::<Vec<_>>();
        let api = crate::application(cx);
        let task = cx.spawn(async move |this, cx| {
            let executor = cx.background_executor();
            let mut selected = reference;
            let account_api = api.clone();
            let result = match executor.spawn(async move { account_api.playback_account() }).await {
                Ok(account) => {
                    let mut result = Err(RequestError::Unavailable(
                        "所选分集没有可缓存的视频流。".into(),
                    ));
                    for (index, episode) in candidates {
                        let api = api.clone();
                        let cookie = account.cookie.clone();
                        result = executor
                            .spawn(
                                async move { api.downloads().download_streams(&episode, 127, cookie.as_ref()) },
                            )
                            .await;
                        if result.is_ok() {
                            selected = index;
                            break;
                        }
                    }
                    result
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |panel, cx| {
                if let Read::Ready(selection) = &mut panel.selection {
                    if let Ok(streams) = &result {
                        selection.reference = selected;
                        selection.video = choice(&streams.video, selection.video);
                        selection.audio = choice(&streams.audio, selection.audio);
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

    fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        let added = !selection.episodes.remove(&index);
        if added {
            selection.episodes.insert(index);
        }
        if added && !matches!(selection.streams, Read::Ready(_)) {
            selection.reference = index;
            self.load_qualities(cx);
        } else if !selection.episodes.contains(&selection.reference)
            && let Some(&next) = selection.episodes.first()
        {
            selection.reference = next;
            self.load_qualities(cx);
        }
        self.notice = None;
        cx.notify();
    }

    fn select(&mut self, indices: BTreeSet<usize>, cx: &mut Context<Self>) {
        if let Read::Ready(selection) = &mut self.selection {
            selection.episodes = indices;
            if (!selection.episodes.contains(&selection.reference)
                || !matches!(selection.streams, Read::Ready(_)))
                && let Some(&first) = selection.episodes.first()
            {
                selection.reference = first;
                self.load_qualities(cx);
            }
        }
        self.notice = None;
        cx.notify();
    }

    fn enqueue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Read::Ready(selection) = &mut self.selection else {
            return;
        };
        let Some(options) = selection.options(self.kind, self.play_info) else { return };
        let episodes = selection
            .episodes
            .iter()
            .filter_map(|&index| selection.catalog.episodes.get(index))
            .cloned()
            .collect();
        self.notice = None;
        match downloads::global(cx).update(cx, |queue, cx| queue.enqueue(episodes, options, cx)) {
            Ok(0) => window.push_notification("所选分集已在离线缓存中。", cx),
            Ok(count) => {
                selection.episodes.clear();
                window.push_notification(format!("已将 {count} 集加入下载队列。"), cx);
            }
            Err(error) => self.notice = Some(format!("无法加入下载队列。{error}")),
        }
        cx.notify();
    }

    fn ready(&self, selection: &Selection, palette: Palette, cx: &Context<Self>) -> Div {
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let entries = match queue.entries() {
            Ok(entries) => entries,
            Err(message) if queue.opening() => return ui::notice(palette, message, None),
            Err(_) => &[],
        };
        let available = selection
            .catalog
            .episodes
            .iter()
            .enumerate()
            .filter_map(|(index, episode)| {
                (!entries.iter().any(|entry| {
                    entry.options.kind() == self.kind
                        && entry.episode.bvid == episode.bvid
                        && entry.episode.cid == episode.cid
                }))
                .then_some(index)
            })
            .collect::<BTreeSet<_>>();
        let count = selection.episodes.intersection(&available).count();
        let all = available.clone();
        let reference = selection.catalog.selected;
        let can_queue = count > 0
            && selection.options(self.kind, self.play_info).is_some()
            && matches!(selection.streams, Read::Ready(_));
        let qualities = match &selection.streams {
            Read::Idle | Read::Loading { .. } => div().text_sm().child("正在读取可用画质和音质…"),
            Read::Failed(error) => flow()
                .child(div().text_sm().child(error.to_string()))
                .child(
                    Button::new("reload-cache-formats")
                        .label("重试画质读取")
                        .on_click(cx.listener(|panel, _, _, cx| panel.load_qualities(cx))),
                ),
            Read::Ready(streams) => div()
                .flex()
                .flex_col()
                .gap_2()
                .when(self.kind == Kind::Video, |panel| {
                    panel.child(flow().child(div().text_sm().child("画质")).children(
                        streams.video.iter().map(|quality| {
                            let id = quality.id;
                            Button::new(("cache-video-quality", id as usize))
                                .label(quality.label.clone())
                                .selected(selection.video == Some(id))
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    if let Read::Ready(selection) = &mut panel.selection {
                                        selection.video = Some(id);
                                    }
                                    cx.notify();
                                }))
                        }),
                    ))
                })
                .child(
                    flow()
                        .child(div().text_sm().child("音质"))
                        .when(streams.audio.is_empty(), |row| {
                            row.child(div().text_sm().child(match self.kind {
                                Kind::Video => "随视频流",
                                Kind::Audio => "此分集没有独立音轨",
                            }))
                        })
                        .children(streams.audio.iter().map(|quality| {
                            let id = quality.id;
                            Button::new(("cache-audio-quality", id as usize))
                                .label(quality.label.clone())
                                .selected(selection.audio == Some(id))
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    if let Read::Ready(selection) = &mut panel.selection {
                                        selection.audio = Some(id);
                                    }
                                    cx.notify();
                                }))
                        })),
                ),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                flow().child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(selection.catalog.title.clone()),
                ),
            )
            .child(flow().children(
                [(Kind::Video, "视频"), (Kind::Audio, "仅音频")].map(|(kind, label)| {
                    Button::new(("cache-kind", kind as usize))
                        .label(label)
                        .selected(self.kind == kind)
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            if panel.kind != kind {
                                panel.kind = kind;
                                panel.select(BTreeSet::from([reference]), cx);
                            }
                        }))
                }),
            ))
            .child(qualities)
            .child(
                flow()
                    .child(
                        Button::new("cache-current")
                            .label("仅当前集")
                            .disabled(!available.contains(&reference))
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.select(BTreeSet::from([reference]), cx)
                            })),
                    )
                    .child(
                        Button::new("cache-all")
                            .label("全选")
                            .disabled(all.is_empty())
                            .on_click(
                                cx.listener(move |panel, _, _, cx| panel.select(all.clone(), cx)),
                            ),
                    )
                    .child(
                        Button::new("cache-none")
                            .label("取消选择")
                            .disabled(count == 0)
                            .on_click(
                                cx.listener(|panel, _, _, cx| panel.select(BTreeSet::new(), cx)),
                            ),
                    ),
            )
            .child(
                ui::nested_vertical_scroll(div().id("cache-episode-picker"))
                    .max_h(rems(13.))
                    .child(
                        flow().children(selection.catalog.episodes.iter().enumerate().map(
                            |(index, episode)| {
                                let enabled = available.contains(&index);
                                let title = if episode.title.is_empty() {
                                    format!("第 {} 集", index + 1)
                                } else {
                                    episode.title.clone()
                                };
                                Button::new(("cache-episode", index))
                                    .label(if enabled {
                                        title
                                    } else {
                                        format!("{title} · 已添加")
                                    })
                                    .selected(enabled && selection.episodes.contains(&index))
                                    .disabled(!enabled)
                                    .on_click(
                                        cx.listener(move |panel, _, _, cx| panel.toggle(index, cx)),
                                    )
                            },
                        )),
                    ),
            )
            .child(
                flow()
                    .when(self.kind == Kind::Video, |actions| actions.child(
                        Button::new("cache-play-info")
                            .label("缓存字幕和分段信息")
                            .selected(self.play_info)
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.play_info = !panel.play_info;
                                cx.notify();
                            })),
                    ))
                    .child(
                        Button::new("enqueue-cache")
                            .primary()
                            .disabled(!can_queue)
                            .label(match self.kind {
                                Kind::Video => format!("缓存所选 · {count} 集"),
                                Kind::Audio => format!("下载音频 · {count} 集"),
                            })
                            .on_click(
                                cx.listener(|panel, _, window, cx| panel.enqueue(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("view-offline-cache")
                            .ghost()
                            .label("查看离线缓存")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ShowOffline), cx)
                            }),
                    ),
            )
            .children(self.notice.as_ref().map(|notice| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(notice.clone())
            }))
    }
}

impl Render for DownloadPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        div()
            .rounded_lg()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .p_4()
            .child(match &self.selection {
                Read::Ready(selection) => self.ready(selection, palette, cx),
                Read::Idle | Read::Loading { .. } => ui::notice(palette, "正在读取缓存分集…", None),
                Read::Failed(error) => {
                    ui::notice(palette, "无法读取缓存分集", Some(&error.to_string())).child(
                        Button::new("retry-download-catalog")
                            .label("重试")
                            .on_click(cx.listener(|panel, _, _, cx| panel.load(cx))),
                    )
                }
            })
    }
}

pub fn bangumi_source(source: comments::Source) -> Option<Source> {
    match source {
        comments::Source::Episode(id) => Some(Source::Episode(id)),
        comments::Source::Season(id) => Some(Source::Season(id)),
        comments::Source::Media(id) => Some(Source::Media(id)),
        _ => None,
    }
}

fn choice(
    qualities: &[app_core::download::Quality],
    previous: Option<u32>,
) -> Option<u32> {
    previous
        .filter(|id| qualities.iter().any(|quality| quality.id == *id))
        .or_else(|| qualities.first().map(|quality| quality.id))
}

fn flow() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}
