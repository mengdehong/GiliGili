use std::sync::{Arc, Mutex};
use gpui_kit::{
    App, AppContext, Context,
    component::WindowExt,
    Entity, EntityInputHandler, Focusable, Window,
    base::input::{InlineToken, InputContent},
};
use nsh_platform_gpui::AppView;
use nsh_core::{JsonValue, prelude::*};
use ui_core::{snapshot::Load, services::CurrentSettings, shortcuts::SEND_COMMENT_SHORTCUT};
use ui_kit::ui::{keycaps::shortcut_keycaps, picture_input::PictureInput};
use ui_nsh_widgets::{
    composer::{self, Event, Tools},
    emote_picker::{self, Choice, Pack, Selection as Pick},
    tokens::ControlStyle,
};
use super::{
    CommentsView,
    compose::{Composer, Destination, Editor, Picker, SendOrigin, Emotes, MAX_PICTURES},
    surface,
};
use app_core::comments::{EmoteChoice, EmoteSize};

const REASONS: &[(u32, &str)] = &[
    (9, "违法违规"),
    (2, "色情"),
    (10, "低俗"),
    (12, "赌博诈骗"),
    (23, "违法信息外链"),
    (19, "涉政谣言"),
    (22, "虚假不实信息"),
    (20, "涉社会事件谣言"),
    (7, "人身攻击"),
    (15, "侵犯隐私"),
    (1, "垃圾广告"),
    (4, "引战"),
    (5, "剧透"),
    (3, "刷屏"),
    (8, "视频不相关"),
    (18, "违规抽奖"),
    (17, "青少年不良信息"),
    (0, "其他"),
];
#[derive(Default, Clone, PartialEq)]
struct Options {
    tools: Tools,
    busy: bool,
    target: Option<String>,
    report: Option<(u64, bool)>,
    users: composer::Users,
    show_users: bool,
    panel: Option<emote_picker::Panel>,
}

#[derive(Clone)]
pub(super) struct Settings {
    options: Arc<Mutex<Options>>,
    pub(super) theme: ui_kit::ui::nsh_host::DesktopTheme,
}

impl Settings {
    fn new(window: &Window, palette: ui_kit::ui::Palette) -> Self {
        Self {
            options: Default::default(),
            theme: ui_kit::ui::nsh_host::DesktopTheme::new(palette, ui_kit::ui::scale(window)),
        }
    }
}

pub(super) fn mount(
    editor: Editor,
    window: &mut Window,
    cx: &mut Context<CommentsView>,
) -> (Entity<AppView>, Settings) {
    let settings = Settings::new(window, ui_kit::ui::Palette::current(window, cx));
    let model = settings.options.clone();
    let (tx, rx) = async_channel::bounded(128);
    let app = cx.new(|cx| {
        surface::mount(
            &settings.theme,
            move |style| field_view(editor, &model, &tx, style),
            window,
            cx,
        )
    });
    let id = app.entity_id();
    cx.spawn_in(window, async move |view, cx| {
        while let Ok(event) = rx.recv().await {
            if view
                .update_in(cx, |view, window, cx| {
                    if view.composers[editor].input.entity_id() == id {
                        view.editor_event(editor, event, window, cx)
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    (app, settings)
}

fn field_view(
    editor: Editor,
    model: &Arc<Mutex<Options>>,
    tx: &async_channel::Sender<Event>,
    style: Memo<ControlStyle>,
) -> View {
    let draft = composer::Draft::new();
    let reply = editor == Editor::Reply;
    let mut field = composer::Composer::new(
        draft,
        if reply {
            "写回复…".to_owned()
        } else {
            "写评论…".to_owned()
        },
    );
    field.reply = reply;
    field.desktop = true;
    let tools = field.tools;
    let trigger = field.trigger;
    let width = signal(300.);
    let users = signal(composer::Users::default());
    let show_users = signal(false);
    let report = signal(None::<(u64, bool)>);
    let panel = signal(None::<emote_picker::Panel>);
    let busy = signal(false);
    let target = signal(None::<String>);
    field.style = Some(style);
    let model = model.clone();
    on_host_event("options", move |_| {
        if let Ok(next) = model.lock() {
            tools.set(next.tools.clone());
            users.set(next.users.clone());
            show_users.set(next.show_users);
            report.set(next.report);
            panel.set(next.panel.clone());
            busy.set(next.busy);
            target.set(next.target.clone());
        }
    });
    on_host_event("focus", move |_| draft.input.focus());
    on_host_event("replace", move |value| {
        if let Some(s) = value.as_str() {
            draft.text.set(s.to_owned());
        }
    });
    let tx = stored(tx.clone());
    let act = move |event| {
        let _ = tx.with(|tx| tx.try_send(event));
    };
    field
        .render(move || target.get(), move || busy.get(), act)
        .on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0))
        .child(when(show_users, move || composer::mentions(users, act)))
        .child(dynamic(move || {
            report
                .get()
                .map(|(id, can_block)| composer::report(id, REASONS, can_block, busy, act))
        }))
        .child(dynamic(move || {
            panel.get().map(|panel| {
                let pack = match &panel {
                    emote_picker::Panel::Ready { selected, .. } => *selected,
                    _ => 0,
                };
                emote_picker::popover(
                    trigger,
                    width,
                    panel,
                    move |choice| act(Event::Pick(pack, choice)),
                    move || act(Event::CloseEmotes),
                    move || act(Event::RetryEmotes),
                )
            })
        }))
}

fn edited(old: &InputContent, text: String, pending: Option<InlineToken>) -> InputContent {
    let before = old.text().as_ref();
    if before == text {
        return old.clone();
    }
    let prefix = before
        .chars()
        .zip(text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum::<usize>();
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(text[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum::<usize>();
    let mut content = InputContent::new(text.clone());
    for span in old.tokens() {
        let range = span.range();
        let range = if range.end <= prefix {
            range
        } else if range.start >= before.len() - suffix {
            (text.len() - (before.len() - range.start))..(text.len() - (before.len() - range.end))
        } else {
            continue;
        };
        if let Ok(next) = content.clone().with_token(range, span.token().clone()) {
            content = next;
        }
    }
    if let Some(token) = pending
        && let Some(at) = text
            .match_indices(token.text().as_ref())
            .find_map(|(at, s)| (at <= prefix && at + s.len() >= prefix).then_some(at))
        && let Ok(next) = content.clone().with_token(at..at + token.text().len(), token)
    {
        content = next;
    }
    content
}

impl Composer {
    pub(super) fn focus_input(&self, window: &mut Window, cx: &mut Context<CommentsView>) {
        self.input.focus_handle(cx).focus(window, cx);
        let _ = self.input.read(cx).send_host_event_now("focus", JsonValue::Null);
    }
    pub(super) fn insert(
        &mut self,
        text: String,
        token: Option<InlineToken>,
        window: &mut Window,
        cx: &mut Context<CommentsView>,
    ) {
        self.focus_input(window, cx);
        self.pending = token;
        self.input
            .update(cx, |field, cx| field.replace_text_in_range(None, &text, window, cx));
    }
    pub(super) fn set_content(&mut self, content: InputContent, cx: &App) {
        self.pending = None;
        self.content = content;
        let _ = self
            .input
            .read(cx)
            .send_host_event_now("replace", self.content.text().to_string().into());
    }
}

fn inputs(paste: nsh_core::PasteEvent) -> Vec<PictureInput> {
    use gpui_kit::{Image, ImageFormat};
    paste
        .uris
        .iter()
        .filter_map(|uri| url::Url::parse(uri).ok()?.to_file_path().ok().map(PictureInput::File))
        .chain(paste.files.into_iter().filter_map(|file| {
            let format = match image::guess_format(&file.data).ok()? {
                image::ImageFormat::Png => ImageFormat::Png,
                image::ImageFormat::Jpeg => ImageFormat::Jpeg,
                image::ImageFormat::WebP => ImageFormat::Webp,
                _ => return None,
            };
            Some(PictureInput::Image(Image::from_bytes(format, file.data)))
        }))
        .take(MAX_PICTURES)
        .collect()
}

impl CommentsView {
    fn editor_event(
        &mut self,
        editor: Editor,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let destination = match editor {
            Editor::Main => Destination::Main,
            Editor::Reply => match self.composers.target.as_ref() {
                Some(t) => Destination::Reply(t.id),
                None => return,
            },
        };
        let report_id = self.composers.report.as_ref().map(|r| r.id.get());
        let composer = &mut self.composers[editor];
        match event {
            Event::Pick(pack, choice)
                if composer.picker == Some(Picker::Emotes) && pack == composer.emote_package =>
            {
                match choice {
                    Pick::Pack(i) => {
                        if self.composers.emotes.packages().is_some_and(|packs| i < packs.len()) {
                            self.composers[editor].emote_package = i;
                        }
                    }
                    Pick::Item(i) => {
                        if self.work.is_none()
                            && !(self.uid().is_some()
                                && matches!(self.composers.emotes, Emotes::Loading { .. }))
                            && let Some(item) = self
                                .composers
                                .emotes
                                .packages()
                                .and_then(|p| p.get(pack)?.items.get(i))
                                .cloned()
                        {
                            self.insert_emote(editor, &item, window, cx);
                        }
                    }
                }
            }
            Event::CloseEmotes if composer.picker == Some(Picker::Emotes) => {
                composer.picker = None;
            }
            Event::RetryEmotes => self.fetch_emotes(cx),
            Event::Search(term) => self.search_users(editor, term, cx),
            Event::User(id, name) => {
                if let Some(uid) = super::Id::new(id) {
                    self.insert_mention(editor, &name, uid, window, cx)
                }
            }
            Event::CancelReport => self.composers.report = None,
            Event::Block => {
                if let Some((uid, name)) = self.composers.report.as_ref().and_then(|r| r.author.clone())
                    && self.change_block(uid, Some(&name), cx)
                {
                    self.composers.report = None;
                    window.push_notification(format!("已在本地屏蔽 {name} 的评论"), cx);
                }
            }
            Event::Report(id, reason, detail) if report_id == Some(id) => {
                self.report(reason, detail, window, cx)
            }
            Event::Change(text) => {
                composer.content = edited(&composer.content, text, composer.pending.take())
            }
            Event::Composing(active) => composer.composing = active,
            Event::Focus(_) => {}
            Event::Submit(text) if !composer.composing => {
                if text != composer.content.text().as_ref() {
                    composer.content = edited(&composer.content, text, composer.pending.take());
                }
                self.send(destination, SendOrigin::Button, window, cx);
            }
            Event::CancelReply if self.work.is_none() => self.composers.cancel_reply(),
            Event::Attach => self.choose_pictures(editor, cx),
            Event::Paste(paste)
                if paste.files.is_empty() && paste.uris.is_empty() && paste.too_large.is_empty() =>
            {
                if let Some(files) = PictureInput::from_clipboard(&gpui_kit::ClipboardItem::new_string(
                    paste.text.clone(),
                )) {
                    self.paste_pictures(editor, files, cx);
                } else if !paste.text.is_empty() {
                    composer.insert(paste.text, None, window, cx);
                }
            }
            Event::Paste(paste) => {
                let files = inputs(paste);
                if files.is_empty() {
                    composer.notice = Some("请选择 PNG、JPEG 或 WebP 图片文件。".into());
                } else {
                    self.paste_pictures(editor, files, cx);
                }
            }
            Event::Remove(i)
                if self.work.is_none()
                    && composer.picture_import.is_none()
                    && i < composer.pictures.len() =>
            {
                composer.pictures.remove(i);
                composer.notice = None;
            }
            Event::Math => self.toggle_math(editor, cx),
            Event::Emotes => self.toggle_picker(editor, Picker::Emotes, window, cx),
            Event::Mention => self.toggle_picker(editor, Picker::Users, window, cx),
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn field(&self, editor: Editor, cx: &Context<Self>) -> Entity<AppView> {
        let composer = &self.composers[editor];
        let platform = cx.platform_info();
        let settings = &cx.global::<CurrentSettings>().0.shortcuts;
        let keys = settings.fixed_keys(&SEND_COMMENT_SHORTCUT).collect::<Vec<_>>();
        let hint = shortcut_keycaps(&keys, platform.os)
            .into_iter()
            .map(|caps| caps.join(if platform.is_mac() { "" } else { "+" }))
            .collect::<Vec<_>>()
            .join(" / ");
        let tools = Tools {
            emotes: Some(composer.picker == Some(Picker::Emotes)),
            mention: Some(composer.picker == Some(Picker::Users)),
            math: Some(composer.math_on()),
            forward: None,
            attach: Some(composer.picture_import.is_none() && composer.pictures.len() < MAX_PICTURES),
            images: composer
                .pictures
                .iter()
                .filter_map(|picture| {
                    let path = picture.path();
                    let url = url::Url::from_file_path(path).ok()?;
                    Some((url.to_string(), path.file_name()?.to_string_lossy().into_owned()))
                })
                .collect(),
            hint,
            hold: self.request.is_some()
                || self.thread_request.is_some()
                || composer.picture_import.is_some(),
            expanded: composer.picker.is_some() || composer.picture_import.is_some(),
        };
        let show_users = composer.picker == Some(Picker::Users);
        let mut users = composer::Users::default();
        if show_users {
            let reply = self.composers.for_editor(editor);
            let author = reply.and_then(|r| r.author);
            if let Some((r, uid)) = reply.zip(author) {
                users.matches.push((uid.get(), r.name.clone()));
            }
            match &composer.users {
                Some(Load::Loading) => users.status = Some("正在查找用户…".into()),
                Some(Load::Failed(error)) => users.status = Some(error.to_string()),
                Some(Load::Ready(items)) if items.is_empty() => {
                    users.status = Some("没有匹配的用户".into())
                }
                Some(Load::Ready(items)) => users.matches.extend(items.iter().filter_map(|item| {
                    let uid = item.uid?;
                    (Some(uid) != author).then(|| (uid.get(), item.title.clone()))
                })),
                None => {}
            }
        }
        let report = self
            .composers
            .report
            .as_ref()
            .filter(|_| editor == Editor::Main)
            .map(|r| (r.id.get(), r.author.is_some()));
        let panel = (composer.picker == Some(Picker::Emotes)).then(|| self.picker_panel(editor));
        let options = Options {
            report,
            panel,
            users,
            show_users,
            tools,
            busy: self.work.is_some(),
            target: self.composers.for_editor(editor).map(|r| r.name.clone()),
        };
        if let Ok(mut current) = composer.settings.options.lock()
            && *current != options
        {
            *current = options;
            drop(current);
            let _ = composer.input.read(cx).send_host_event_now("options", JsonValue::Null);
        }
        composer.input.clone()
    }

    fn picker_panel(&self, editor: Editor) -> emote_picker::Panel {
        let Some(packages) = self.composers.emotes.packages() else {
            return if let Emotes::Failed(error) = &self.composers.emotes {
                emote_picker::Panel::Failed(error.to_string())
            } else {
                emote_picker::Panel::Loading
            };
        };
        let selected = self.composers[editor].emote_package;
        let packs = packages
            .iter()
            .map(|p| Pack { name: p.name.clone(), cover: p.cover.clone() })
            .collect::<Vec<_>>();
        let choices = packages.get(selected).map(|p| p.items.clone()).unwrap_or_default();
        let items = choices
            .iter()
            .map(|choice| match choice {
                EmoteChoice::Image(e) => Choice::Image {
                    source: e.url.clone(),
                    label: e.label.clone(),
                    large: e.size == EmoteSize::Large,
                },
                EmoteChoice::Text(s) => Choice::Text(s.clone()),
            })
            .collect::<Vec<_>>();
        let disabled = self.work.is_some()
            || self.uid().is_some() && matches!(self.composers.emotes, Emotes::Loading { .. });
        emote_picker::Panel::Ready { packs, selected, items, disabled }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_intact_mentions_and_drop_modified_ones() {
        let token = InlineToken::new("mention:17", "@小明");
        let input = edited(&InputContent::new("你好"), "你@小明 好".into(), Some(token.clone()));
        assert_eq!(input.tokens()[0].token(), &token);
        let moved = edited(&input, "🙂你@小明 好".into(), None);
        assert_eq!(moved.tokens()[0].range(), "🙂你".len().."🙂你@小明".len());
        let changed = edited(&moved, "🙂你@小红 好".into(), None);
        assert!(changed.tokens().is_empty());
    }

    #[test]
    fn pasted_file_urls_and_image_bytes_reach_native_import() {
        let mut paste = nsh_core::PasteEvent::default();
        paste.uris.push("file:///home/user/a%20b.jpg".into());
        paste
            .files
            .push(nsh_core::PastedFile::image(vec![137, 80, 78, 71, 13, 10, 26, 10]));
        let images = inputs(paste);
        assert!(
            matches!(images.as_slice(),[PictureInput::File(path),PictureInput::Image(_)] if path.ends_with("a b.jpg"))
        );
    }
}

#[cfg(all(test, debug_assertions))]
pub(super) fn test_field(app: &mut gpui_kit::TestAppContext) {
    let (tx, rx) = async_channel::bounded(64);
    let (host, cx) = app.add_window_view(|window, cx| {
        let settings = Settings::new(window, ui_kit::ui::Palette::LIGHT);
        surface::mount(
            &settings.theme,
            move |style| field_view(Editor::Main, &settings.options, &tx, style),
            window,
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        host.focus_handle(cx).focus(window, cx);
        host.read(cx).send_host_event_now("focus", JsonValue::Null).unwrap();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("a b left");
    cx.run_until_parked();
    cx.update(|window, cx| {
        host.update(cx, |input, cx| input.replace_text_in_range(None, "[赞]", window, cx))
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("end shift-enter c enter");
    cx.run_until_parked();
    let mut sent = vec![];
    while let Ok(event) = rx.try_recv() {
        if let Event::Submit(text) = event {
            sent.push(text);
        }
    }
    assert_eq!(sent, ["a[赞]b\nc"]);
}
