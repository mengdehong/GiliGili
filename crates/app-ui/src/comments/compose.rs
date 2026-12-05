use app_core::accounts::LoginTarget;
use std::{collections::BTreeMap, num::NonZeroU32, path::PathBuf};

use app_core::{
    RequestError,
    accounts::Purpose,
    comments::{Action, Comment, Emote, NewComment, Subject},
    history::SentComment,
    links::CommentAnchor,
    search::{Category, Filters, SearchItem},
};
use gpui_kit::{
    AppContext, Context, Entity, EntityId, FocusHandle, Focusable, PathPromptOptions, PromptLevel,
    ScrollAnchor, ScrollHandle, Subscription, Task, Window,
    base::input::{InlineToken, InputContent, InputEvent, InputState, TextareaState},
    component::WindowExt,
};

use super::{CommentCountChange, CommentsView, Id, Panel, ThreadTarget, format, scroll_to};
use crate::{LocalHistory, account_view::offer_login, ui::Load};

const MAX_PICTURES: usize = 9;
const MAX_LENGTH: usize = 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picker {
    Emotes,
    Users,
}

pub(super) struct ReplyTo {
    pub root: Id,
    id: Id,
    pub name: String,
    pub author: Option<Id>,
}

pub(super) struct Report {
    pub id: Id,
    pub author: Option<(Id, String)>,
    pub reason: Option<u32>,
}

pub(super) struct Composer {
    pub input: Entity<TextareaState>,
    pub focus: FocusHandle,
    pub user_input: Entity<InputState>,
    pub report_input: Entity<InputState>,
    pub reply: Option<ReplyTo>,
    pub paths: Vec<PathBuf>,
    pub picker: Option<Picker>,
    pub emotes: Option<Load<Vec<Emote>>>,
    pub users: Option<Load<Vec<SearchItem>>>,
    pub report: Option<Report>,
    pub picking_files: Option<Task<()>>,
    lookup: Option<Task<()>>,
    anchor: ScrollAnchor,
    formula: Option<(InputContent, InputContent)>,
    input_blurs: u64,
    _events: [Subscription; 4],
}

pub(super) enum SendOrigin {
    Button,
    Shortcut,
}

#[derive(PartialEq, Eq)]
struct ComposerFocus {
    input: EntityId,
    input_blurs: u64,
}

struct Submission {
    subject: Subject,
    input: InputContent,
    draft: NewComment,
    return_to_list: Option<ComposerFocus>,
    paths: Vec<PathBuf>,
}

impl Composer {
    pub fn new(scroll: ScrollHandle, window: &mut Window, cx: &mut Context<CommentsView>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder("写评论…")
        });
        let focus = cx.focus_handle();
        let input_focus = input.focus_handle(cx);
        let events = [
            cx.on_blur(&input_focus, window, |view, _, _| {
                view.composer.input_blurs = view.composer.input_blurs.wrapping_add(1);
            }),
            cx.on_focus_in(&focus, window, |_, _, cx| cx.notify()),
            cx.on_focus_out(&focus, window, |_, _, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => view.send(SendOrigin::Shortcut, window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
        ];
        Self {
            input,
            focus,
            user_input: cx.new(|cx| InputState::new(window, cx).placeholder("搜索用户名")),
            report_input: cx.new(|cx| InputState::new(window, cx).placeholder("补充说明")),
            reply: None,
            paths: Vec::new(),
            picker: None,
            emotes: None,
            users: None,
            report: None,
            picking_files: None,
            lookup: None,
            anchor: ScrollAnchor::for_handle(scroll),
            formula: None,
            input_blurs: 0,
            _events: events,
        }
    }

    pub fn anchor(&self) -> ScrollAnchor {
        self.anchor.clone()
    }

    pub fn reset_account(&mut self) {
        self.reply = None;
        self.report = None;
        self.picker = None;
        self.lookup.take();
        self.emotes = None;
        self.users = None;
    }

    fn active_input(&self, window: &Window, cx: &Context<CommentsView>) -> Option<ComposerFocus> {
        self.input
            .focus_handle(cx)
            .is_focused(window)
            .then_some(ComposerFocus {
                input: self.input.entity_id(),
                input_blurs: self.input_blurs,
            })
    }

    pub fn math_on(&self, cx: &Context<CommentsView>) -> bool {
        self.formula
            .as_ref()
            .is_some_and(|(_, converted)| self.input.read(cx).content() == *converted)
    }
}

impl CommentsView {
    pub(super) fn reply_to(&mut self, row: &Comment, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.reply = Some(ReplyTo {
            root: row.root.unwrap_or(row.id),
            id: row.id,
            name: row.author.name.clone(),
            author: row.author.id,
        });
        self.focus_composer(window, cx);
    }

    pub(super) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        scroll_to(&self.composer.anchor, window, cx);
        self.composer
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(super) fn toggle_picker(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.picker == Some(picker) {
            self.composer.picker = None;
            self.composer.lookup.take();
        } else {
            self.composer.picker = Some(picker);
            match picker {
                Picker::Emotes if !matches!(self.composer.emotes, Some(Load::Ready(_))) => {
                    self.fetch_emotes(cx);
                }
                Picker::Emotes => {}
                Picker::Users => self
                    .composer
                    .user_input
                    .update(cx, |input, cx| input.focus(window, cx)),
            }
        }
        cx.notify();
    }

    pub(super) fn fetch_emotes(&mut self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        let cookie = self.cookie();
        self.composer.emotes = Some(Load::Loading);
        self.composer.lookup = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.comments().comment_emotes(cookie.as_ref()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.composer.lookup.take();
                view.composer.emotes = Some(result.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn search_users(&mut self, cx: &mut Context<Self>) {
        let term = self.composer.user_input.read(cx).value().trim().to_owned();
        if term.is_empty() {
            self.composer.lookup.take();
            self.composer.users = None;
            cx.notify();
            return;
        }
        self.composer.users = Some(Load::Loading);
        let api = self.api.clone();
        let cookie = self.cookie();
        self.composer.lookup = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api.search()
                        .search(
                            &term,
                            Category::User,
                            Filters::default(),
                            NonZeroU32::MIN,
                            cookie.as_ref(),
                        )
                        .map(|page| page.items)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.composer.lookup.take();
                view.composer.users = Some(result.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn insert_emote(
        &mut self,
        emote: &Emote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_token(
            InlineToken::new("emote", emote.token.clone()),
            false,
            window,
            cx,
        );
    }

    pub(super) fn insert_mention(
        &mut self,
        name: &str,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert_token(
            InlineToken::new(format!("mention:{id}"), format!("@{name}")),
            true,
            window,
            cx,
        );
    }

    fn insert_token(
        &mut self,
        token: InlineToken,
        space: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.composer.input.update(cx, |input, cx| {
            input.replace_with_token(token, window, cx)?;
            if space {
                input.insert(" ", window, cx);
            }
            input.focus(window, cx);
            Ok::<(), gpui_kit::base::input::InlineTokenError>(())
        });
        if let Err(error) = result {
            self.notice = Some(format!("无法插入到草稿。{error}"));
        } else {
            self.composer.picker = None;
        }
        cx.notify();
    }

    pub(super) fn toggle_math(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.composer.input.read(cx).content();
        if self.composer.math_on(cx)
            && let Some((original, _)) = self.composer.formula.take()
        {
            self.composer
                .input
                .update(cx, |input, cx| input.set_value(original, window, cx));
        } else {
            let converted = convert_formula(&original);
            if converted == original {
                self.notice = Some("草稿中没有可转换的 $…$ 公式。".into());
            } else {
                self.notice = None;
                self.composer.formula = Some((original, converted.clone()));
                self.composer
                    .input
                    .update(cx, |input, cx| input.set_value(converted, window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn choose_pictures(&mut self, cx: &mut Context<Self>) {
        if self.composer.picking_files.is_some() || self.composer.paths.len() >= MAX_PICTURES {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加评论图片".into()),
        });
        self.composer.picking_files = Some(cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |view, cx| {
                view.composer.picking_files.take();
                match result {
                    Ok(Ok(Some(paths))) => {
                        let mut skipped = false;
                        for path in paths {
                            let valid =
                                path.extension()
                                    .and_then(|ext| ext.to_str())
                                    .is_some_and(|ext| {
                                        matches!(
                                            ext.to_ascii_lowercase().as_str(),
                                            "png" | "jpg" | "jpeg" | "webp"
                                        )
                                    });
                            if valid && view.composer.paths.len() < MAX_PICTURES {
                                if !view.composer.paths.contains(&path) {
                                    view.composer.paths.push(path);
                                }
                            } else {
                                skipped = true;
                            }
                        }
                        if skipped {
                            view.notice = Some("最多添加 9 张 PNG、JPEG 或 WebP 图片。".into());
                        }
                    }
                    Ok(Err(error)) => view.notice = Some(format!("无法选择图片。{error}")),
                    _ => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn send(&mut self, origin: SendOrigin, window: &mut Window, cx: &mut Context<Self>) {
        if self.request.is_some()
            || self.thread_request.is_some()
            || self.work.is_some()
            || self.composer.picking_files.is_some()
        {
            return;
        }
        if self.sync_reader(cx) {
            self.notice = Some("主账号已切换，请确认后再发送。".into());
            cx.notify();
            return;
        }
        let draft = self.composer.input.read(cx).content();
        let message = draft.text().trim();
        if message.is_empty() && self.composer.paths.is_empty() {
            self.notice = Some("请输入评论或添加图片。".into());
            cx.notify();
            return;
        }
        let message = self
            .composer
            .reply
            .as_ref()
            .filter(|reply| reply.root != reply.id)
            .map_or_else(
                || message.to_owned(),
                |reply| format!("回复 @{} : {message}", reply.name),
            );
        if message.chars().count() > MAX_LENGTH {
            self.notice = Some("评论最多 1000 个字。".into());
            cx.notify();
            return;
        }
        let Some(subject) = self.subject() else {
            return;
        };
        let mentions = draft
            .tokens()
            .iter()
            .filter_map(|span| {
                let token = span.token();
                let id = token.id().strip_prefix("mention:")?.parse().ok()?;
                Some((token.text().strip_prefix('@')?.to_owned(), id))
            })
            .collect::<BTreeMap<_, _>>();
        let reply_to = self
            .composer
            .reply
            .as_ref()
            .map(|reply| (reply.root, reply.id));
        self.send_draft(
            Submission {
                subject,
                input: draft,
                draft: NewComment {
                    message,
                    reply_to,
                    mentions,
                    pictures: Vec::new(),
                },
                paths: self.composer.paths.clone(),
                return_to_list: match origin {
                    SendOrigin::Button => None,
                    SendOrigin::Shortcut => self.composer.active_input(window, cx),
                },
            },
            window,
            cx,
        );
    }

    fn send_draft(
        &mut self,
        mut submission: Submission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.work.is_some() || self.subject() != Some(submission.subject) {
            return;
        }
        self.sync_reader(cx);
        let (account, uid) = match &self.reader {
            Ok(reader) => match (&reader.writer, self.uid()) {
                (Some(account), Some(uid)) => (account.clone(), uid),
                _ => {
                    let target = LoginTarget::for_account(Purpose::Main, self.uid());
                    offer_login(target, window, cx, move |view, window, cx| {
                        view.send_draft(submission, window, cx);
                    });
                    return;
                }
            },
            Err(error) => {
                self.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let api = self.api.clone();
        let record = self.prefs.record_sent;
        let check = self.interactions.check_visibility;
        self.notice = Some("正在发送…".into());
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let (submission, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = (|| {
                        for path in submission
                            .paths
                            .iter()
                            .skip(submission.draft.pictures.len())
                        {
                            submission
                                .draft
                                .pictures
                                .push(api.comments().upload_comment_picture(path, &account)?);
                        }
                        api.comments().post_comment(
                            submission.subject,
                            submission.draft.clone(),
                            &account,
                        )
                    })();
                    (submission, result)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work.take();
                match result {
                    Ok(row) => {
                        view.change_comment_count(
                            submission.subject,
                            CommentCountChange::Added,
                            cx,
                        );
                        if view.composer.input.read(cx).content() == submission.input
                            && view.composer.paths == submission.paths
                        {
                            view.composer
                                .input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                            view.composer.reply = None;
                            view.composer.paths.clear();
                            view.composer.formula = None;
                            view.composer.picker = None;
                        }
                        let return_to_list = submission.return_to_list.is_some_and(|focus| {
                            view.composer.active_input(window, cx) == Some(focus)
                        });
                        let Some(row) = row else {
                            if return_to_list {
                                view.focus_keyboard_list(window, cx);
                            }
                            view.notice =
                                Some("已发送评论。哔哩哔哩未返回评论详情，可刷新查看。".into());
                            cx.notify();
                            return;
                        };
                        let id = row.id;
                        let anchor = CommentAnchor { id, root: row.root };
                        view.notice = None;
                        if record {
                            let entry = SentComment {
                                id,
                                link: view.link_for(&row).to_string(),
                                message: row.message.clone(),
                                created_at: row.posted_at,
                            };
                            if let Err(error) =
                                cx.global::<LocalHistory>().store().and_then(|store| {
                                    store
                                        .record_sent_comment(uid, &entry)
                                        .map_err(|error| error.to_string())
                                })
                            {
                                view.notice = Some(format!("已发送评论。无法保存记录。{error}"));
                            }
                        }
                        if view.uid() == Some(uid)
                            && !view.show_sent_comment(row, cx)
                            && view.notice.is_none()
                        {
                            window.push_notification("已发送评论", cx);
                        }
                        if return_to_list {
                            view.keyboard.reset();
                            view.focus_keyboard_list(window, cx);
                        }
                        if check {
                            view.check_visibility(anchor, true, cx);
                        }
                    }
                    Err(RequestError::SignIn(message)) => {
                        view.notice = Some(message);
                        let target = LoginTarget::for_account(Purpose::Main, Some(uid));
                        offer_login(target, window, cx, move |view, window, cx| {
                            view.send_draft(submission, window, cx);
                        });
                    }
                    Err(error) => view.notice = Some(format!("发送失败。{error}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_sent_comment(&mut self, row: Comment, cx: &mut Context<Self>) -> bool {
        let id = row.id;
        if let Some(root) = row.root {
            self.edit_comment(root, |row| {
                row.reply_count = row.reply_count.saturating_add(1)
            });
            if let Panel::Thread(thread) = &mut self.panel
                && thread.root == root
                && let Load::Ready(replies) = &mut thread.data
            {
                if !replies.items.iter().any(|row| row.id == id) {
                    replies.items.insert(0, row);
                }
                thread.mode = super::ThreadMode::List;
                self.select(id);
            } else {
                self.open_thread(
                    super::Thread::new(root, Some(ThreadTarget::Posted(Box::new(row)))),
                    cx,
                );
                return false;
            }
        } else if (matches!(self.panel, Panel::Comments) || self.inline_thread().is_some())
            && let Load::Ready(page) = &mut self.page
        {
            if !page.items.iter().any(|row| row.id == id) {
                let index = page
                    .items
                    .iter()
                    .take_while(|row| row.pin.is_some())
                    .count();
                page.items.insert(index, row);
            }
            self.select(id);
        } else {
            self.open_anchor(app_core::links::CommentAnchor { id, root: None }, cx);
            return false;
        }
        true
    }

    pub(super) fn confirm_delete(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let prompt = window.prompt(
            PromptLevel::Warning,
            "删除这条评论？",
            None,
            &["删除", "取消"],
            cx,
        );
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let confirmed = prompt.await == Ok(0);
            let _ = view.update_in(cx, |view, window, cx| {
                view.work.take();
                if confirmed {
                    view.action(id, Action::Delete, window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn start_report(
        &mut self,
        id: Id,
        author: Option<(Id, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.writer(cx).is_none() {
            return;
        }
        self.composer.report = Some(Report {
            id,
            author,
            reason: None,
        });
        self.composer
            .report_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        scroll_to(&self.composer.anchor, window, cx);
        cx.notify();
    }

    pub(super) fn report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&Report {
            id,
            reason: Some(reason),
            ..
        }) = self.composer.report.as_ref()
        else {
            self.notice = Some("请选择举报原因。".into());
            cx.notify();
            return;
        };
        let detail = self
            .composer
            .report_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if matches!(reason, 0 | 22) && detail.is_empty() {
            self.notice = Some("请填写举报说明。".into());
            cx.notify();
            return;
        }
        self.action(id, Action::Report { reason, detail }, window, cx);
    }

    pub(super) fn export(
        &mut self,
        rows: Vec<(Comment, usize)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.work.is_some() {
            return;
        }
        let Some(content) = self.content() else {
            return;
        };
        let title = content.title.clone();
        let footer = self.interactions.image_source.then(|| {
            rows.first().map_or_else(
                || self.url.to_string(),
                |(row, _)| self.link_for(row).to_string(),
            )
        });
        let id = rows.first().map(|(row, _)| row.id);
        let name = id.map_or_else(|| "评论.png".to_owned(), |id| format!("评论-{id}.png"));
        let directory = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let api = self.api.clone();
        self.notice = None;
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            if !path
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                            {
                                return Err("文件名需以 .png 结尾。".into());
                            }
                            let rows = rows
                                .into_iter()
                                .map(|(row, depth)| {
                                    let mut images = Vec::new();
                                    for picture in &row.pictures {
                                        let bytes = api
                                            .catalog()
                                            .cover(&picture.url)
                                            .map_err(|error| error.to_string())?;
                                        let pic = image::load_from_memory(&bytes)
                                            .map_err(|error| error.to_string())?;
                                        images.push(pic.thumbnail(800, 500).into_rgba8());
                                    }
                                    Ok(crate::ui::export::ExportRow {
                                        author: row.author.name,
                                        message: row.message,
                                        timestamp: format::timestamp(row.posted_at),
                                        depth,
                                        images,
                                    })
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            crate::ui::export::save_png(&path, &title, &rows, footer.as_deref())?;
                            Ok(Some(path))
                        })
                        .await
                }
                Ok(Err(error)) => Err(error.to_string()),
                _ => Ok(None),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.work.take();
                match result {
                    Ok(Some(path)) => {
                        window.push_notification(format!("评论已保存到 {}", path.display()), cx);
                    }
                    Err(error) => view.notice = Some(format!("无法保存 PNG。{error}")),
                    Ok(None) => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn convert_formula(original: &InputContent) -> InputContent {
    let text = original.text();
    let mut output = String::new();
    let mut tokens = Vec::new();
    let mut end = 0;
    for span in original.tokens() {
        let range = span.range();
        output.push_str(&format::unicode_math(&text[end..range.start]));
        let start = output.len();
        output.push_str(&text[range.clone()]);
        tokens.push((start..output.len(), span.token().clone()));
        end = range.end;
    }
    output.push_str(&format::unicode_math(&text[end..]));
    tokens
        .into_iter()
        .try_fold(InputContent::new(output), |content, (range, token)| {
            content.with_token(range, token)
        })
        .unwrap_or_else(|_| original.clone())
}
