use super::*;
use app_core::{
    comments::{
        Action, CommentAccount, EmotePanel, NewComment, Picture, Pin, Vote, mention_ranges,
    },
    dynamics::Person,
    snapshots::SnapshotLookup,
    video::VideoIdentity,
};
use std::{collections::BTreeMap, io::Write};

pub const MAX_COMMENT_PICTURES: usize = 9;
const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;

pub const COMMENT_REPORT_REASONS: &[(u32, &str)] = &[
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

pub fn comment_report_needs_detail(reason: u32) -> bool {
    matches!(reason, 0 | 22)
}

pub enum Edit {
    Vote {
        id: NonZeroU64,
        previous: Vote,
        button: Vote,
    },
    Post {
        message: String,
        reply_to: Option<(NonZeroU64, NonZeroU64)>,
        pictures: Vec<Picture>,
        mentions: BTreeMap<String, NonZeroU64>,
    },
    Pin {
        id: NonZeroU64,
        pinned: bool,
    },
    Delete {
        id: NonZeroU64,
        root: Option<NonZeroU64>,
    },
    Report {
        id: NonZeroU64,
        reason: u32,
        detail: String,
    },
}

pub enum Change {
    Vote {
        id: NonZeroU64,
        next: Vote,
    },
    Posted {
        row: Option<Box<Comment>>,
        root: Option<NonZeroU64>,
    },
    Pinned {
        id: NonZeroU64,
        pinned: bool,
    },
    Deleted {
        id: NonZeroU64,
        root: Option<NonZeroU64>,
    },
    Reported {
        id: NonZeroU64,
    },
}

impl Change {
    pub fn posted(&self) -> Option<CommentAnchor> {
        match self {
            Self::Posted {
                row: Some(row),
                root,
            } => Some(CommentAnchor {
                id: row.id,
                root: *root,
            }),
            _ => None,
        }
    }

    pub fn apply(&self, row: &mut Comment) {
        match self {
            Self::Vote { id, next } if *id == row.id && row.vote != *next => {
                if *next == Vote::Like {
                    row.likes = row.likes.saturating_add(1);
                } else if row.vote == Vote::Like {
                    row.likes = row.likes.saturating_sub(1);
                }
                row.vote = *next;
            }
            Self::Posted {
                root: Some(id),
                row: Some(_),
            } if *id == row.id => {
                row.reply_count = row.reply_count.saturating_add(1);
            }
            Self::Pinned { id, pinned } => {
                if *id == row.id {
                    row.pin = pinned.then_some(Pin::Owner);
                } else if *pinned && row.pin == Some(Pin::Owner) {
                    row.pin = None;
                }
            }
            Self::Deleted {
                id,
                root: Some(root_id),
            } if *root_id == row.id && *id != row.id => {
                row.reply_count = row.reply_count.saturating_sub(1);
            }
            _ => {}
        }
    }
}

fn authorize(expected: Identity, actual: Identity) -> Result<(), RequestError> {
    if expected == Identity::Guest || actual == Identity::Guest {
        return Err(RequestError::SignIn("请先登录主账号".into()));
    }
    if expected != actual {
        return Err(changed());
    }
    Ok(())
}

fn validate_upload_image(bytes: &[u8]) -> Result<&'static str, RequestError> {
    if bytes.is_empty() {
        return Err(RequestError::Unavailable("图片文件为空。".into()));
    }
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(RequestError::Unavailable(
            "单张图片大小不能超过 20 MiB。".into(),
        ));
    }
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => Ok(".png"),
        Ok(image::ImageFormat::Jpeg) => Ok(".jpg"),
        Ok(image::ImageFormat::Gif) => Ok(".gif"),
        Ok(image::ImageFormat::WebP) => Ok(".webp"),
        _ => Err(RequestError::Unavailable(
            "仅支持 PNG、JPEG、GIF 或 WebP 图片。".into(),
        )),
    }
}

fn filter_active_mentions(
    message: &str,
    mentions: BTreeMap<String, NonZeroU64>,
) -> BTreeMap<String, NonZeroU64> {
    if mentions.is_empty() || !message.contains('@') {
        return BTreeMap::new();
    }
    let matched: HashSet<NonZeroU64> = mention_ranges(message, &mentions)
        .map(|(_, uid)| uid)
        .collect();
    mentions
        .into_iter()
        .filter(|(name, uid)| matched.contains(uid) && message.contains(&format!("@{name}")))
        .collect()
}

pub fn emote_packages(app: &Application) -> Result<Arc<EmotePanel>, RequestError> {
    let account = app.playback_account_for(Purpose::Main)?;
    if let SnapshotLookup::Fresh(panel) = app.cached_comment_panel(account.uid, 0) {
        return Ok(panel);
    }
    app.fetch_comment_panel(account.uid, account.cookie.as_ref(), 0)
}

pub fn upload_picture_bytes(
    app: &Application,
    reader: Identity,
    bytes: &[u8],
) -> Result<Picture, RequestError> {
    let ext = validate_upload_image(bytes)?;
    let session = VideoIdentity::required(app)?;
    authorize(reader, Identity::Saved(session.mid()))?;
    let account = session.account();
    let writer = CommentAccount {
        cookie: account.cookie.clone(),
        csrf: account.csrf()?.to_owned(),
    };
    app.verify_reader(Purpose::Main, reader)?;
    let dir = storage::offline::media_root()
        .ok()
        .and_then(|media| {
            media
                .parent()
                .and_then(|p| p.parent())
                .map(|d| d.join("upload-tmp"))
        })
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    let mut temp = tempfile::Builder::new()
        .prefix("giligili-reply-")
        .suffix(ext)
        .tempfile_in(&dir)
        .map_err(|error| RequestError::Unavailable(format!("无法准备上传图片：{error}")))?;
    temp.as_file_mut()
        .write_all(bytes)
        .map_err(|error| RequestError::Unavailable(format!("无法写入临时图片：{error}")))?;
    app.comments().upload_comment_picture(temp.path(), &writer)
}

pub fn search_mentions(
    app: &Application,
    reader: Identity,
    keyword: Option<&str>,
) -> Result<Vec<Person>, RequestError> {
    let session = VideoIdentity::required(app)?;
    authorize(reader, Identity::Saved(session.mid()))?;
    let account = session.account();
    app.verify_reader(Purpose::Main, reader)?;
    let keyword = keyword.map(str::trim).filter(|s| !s.is_empty());
    let items = app
        .dynamic_feed()
        .dynamic_mentions(keyword, Some(account.cookie))?;
    app.verify_reader(Purpose::Main, reader)?;
    Ok(items
        .into_iter()
        .take(30)
        .map(|item| Person {
            id: item.id,
            name: item.name.trim().chars().take(128).collect(),
            avatar: item
                .avatar
                .as_deref()
                .and_then(|url| crate::rich::thumbnail(url, 96)),
        })
        .collect())
}

impl Topic {
    pub fn guest_visible(
        self,
        app: &Application,
        reader: Identity,
        anchor: CommentAnchor,
    ) -> Result<bool, RequestError> {
        if !self.phone_interactions() || reader == Identity::Guest {
            return Err(RequestError::PermissionDenied);
        }
        if self.expected.is_some_and(|previous| previous != reader) {
            return Err(changed());
        }
        app.verify_reader(Purpose::Main, reader)?;
        let result = app_core::comments::VisibilityCheck::AfterPost.run(
            app.comments(),
            self.subject,
            anchor,
        );
        app.verify_reader(Purpose::Main, reader)?;
        match result {
            Err(RequestError::Unavailable(_)) => Ok(false),
            other => other,
        }
    }

    pub fn write(
        self,
        app: &Application,
        reader: Identity,
        edit: Edit,
        record_sent: bool,
    ) -> Result<Change, RequestError> {
        if !self.phone_interactions() {
            return Err(RequestError::PermissionDenied);
        }
        if self.expected.is_some_and(|previous| previous != reader) {
            return Err(changed());
        }
        let session = VideoIdentity::required(app)?;
        authorize(reader, Identity::Saved(session.mid()))?;
        let account = session.account();
        let writer = CommentAccount {
            cookie: account.cookie.clone(),
            csrf: account.csrf()?.to_owned(),
        };
        app.verify_reader(Purpose::Main, reader)?;
        let change = apply_edit(
            edit,
            |id, action| {
                app.comments()
                    .comment_action(self.subject, id, action, &writer)
            },
            |draft| app.comments().post_comment(self.subject, draft, &writer),
        )?;
        app.verify_reader(Purpose::Main, reader)?;
        if record_sent
            && self.is_video()
            && let Change::Posted {
                row: Some(row),
                root,
            } = &change
        {
            let anchor = CommentAnchor {
                id: row.id,
                root: *root,
            };
            let entry = SentComment {
                id: row.id,
                link: anchor.url(&self.video_url()).to_string(),
                message: String::new(),
                created_at: row.posted_at,
            };
            if app
                .history()
                .and_then(|store| {
                    store
                        .record_sent_comment(session.mid(), &entry)
                        .map_err(|e| e.to_string())
                })
                .is_err()
            {
                log::warn!("cannot save sent comment link");
            }
        }
        Ok(change)
    }
}

fn apply_edit(
    edit: Edit,
    act: impl FnOnce(NonZeroU64, Action) -> Result<(), RequestError>,
    post: impl FnOnce(NewComment) -> Result<Option<Comment>, RequestError>,
) -> Result<Change, RequestError> {
    match edit {
        Edit::Vote {
            id,
            previous,
            button,
        } => {
            let next = if previous == button {
                Vote::None
            } else {
                button
            };
            act(id, Action::Vote { previous, next })?;
            Ok(Change::Vote { id, next })
        }
        Edit::Post {
            message,
            reply_to,
            pictures,
            mentions,
        } => {
            let message = message.trim();
            if (message.is_empty() && pictures.is_empty()) || message.chars().count() > 1000 {
                return Err(RequestError::Unavailable("请输入 1 到 1000 个字".into()));
            }
            if pictures.len() > MAX_COMMENT_PICTURES {
                return Err(RequestError::Unavailable(format!(
                    "评论最多添加 {MAX_COMMENT_PICTURES} 张图片"
                )));
            }
            let mentions = filter_active_mentions(message, mentions);
            let root = reply_to.map(|(id, _)| id);
            let row = post(NewComment {
                message: message.to_owned(),
                reply_to,
                pictures,
                mentions,
            })?;
            let row = row.filter(|r| r.root == root).map(Box::new);
            Ok(Change::Posted { row, root })
        }
        Edit::Pin { id, pinned } => {
            act(id, Action::Pin(pinned))?;
            Ok(Change::Pinned { id, pinned })
        }
        Edit::Delete { id, root } => {
            act(id, Action::Delete)?;
            Ok(Change::Deleted { id, root })
        }
        Edit::Report { id, reason, detail } => {
            if !COMMENT_REPORT_REASONS
                .iter()
                .any(|(code, _)| *code == reason)
            {
                return Err(RequestError::Unavailable("请选择有效的举报原因".into()));
            }
            let detail = detail.trim().chars().take(500).collect::<String>();
            if comment_report_needs_detail(reason) && detail.is_empty() {
                return Err(RequestError::Unavailable("请填写举报说明".into()));
            }
            act(id, Action::Report { reason, detail })?;
            Ok(Change::Reported { id })
        }
    }
}

impl Thread {
    pub fn apply(&mut self, change: &Change) {
        let root = self.window.replies.root.id;
        match change {
            Change::Posted {
                root: Some(target),
                row: Some(row),
            } if root == *target => {
                if self.window.contains(row.id) {
                    return;
                }
                self.window.insert_posted((**row).clone());
            }
            Change::Deleted {
                id,
                root: Some(target),
            } if root == *target && *id != root => {
                self.window.remove(*id);
                self.open.remove(id);
            }
            _ => {}
        }
        change.apply(&mut self.window.replies.root);
        for row in &mut self.window.replies.items {
            change.apply(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replies::tests::{comment, id};

    #[test]
    fn non_video_main_topics_support_phone_interactions_while_playback_stays_read_only() {
        let article = Topic::main(
            Subject {
                kind: SubjectKind::Article,
                oid: id(42),
            },
            Identity::Saved(id(9)),
            Some(id(7)),
        );
        assert!(article.phone_interactions());
        assert_eq!(article.owner(), Some(id(7)));
        assert_eq!(article.expected(), Some(Identity::Saved(id(9))));

        let dynamic = Topic::main(
            Subject {
                kind: SubjectKind::Other(17),
                oid: id(99),
            },
            Identity::Saved(id(9)),
            Some(id(8)),
        );
        assert!(dynamic.phone_interactions());

        let playback = Topic {
            subject: Subject {
                kind: SubjectKind::Video,
                oid: id(1),
            },
            purpose: Purpose::Playback,
            expected: None,
            owner: None,
        };
        assert!(!playback.phone_interactions());
    }

    #[test]
    fn guest_and_switched_identity_cannot_write() {
        let reader = Identity::Saved(id(1));
        assert!(authorize(reader, reader).is_ok());
        assert!(
            authorize(reader, Identity::Guest)
                .unwrap_err()
                .needs_sign_in()
        );
        assert!(authorize(Identity::Guest, reader).is_err());
        assert!(authorize(reader, Identity::Saved(id(2))).is_err());
    }

    #[test]
    fn votes_toggle_only_after_successful_write() {
        let mut row = comment(1);
        let initial = row.likes;
        for (button, result, likes) in [
            (Vote::Like, Vote::Like, initial + 1),
            (Vote::Like, Vote::None, initial),
            (Vote::Like, Vote::Like, initial + 1),
            (Vote::Dislike, Vote::Dislike, initial),
            (Vote::Dislike, Vote::None, initial),
        ] {
            let change=apply_edit(Edit::Vote{id:id(1),previous:row.vote,button}, |target,action| {
                assert_eq!(target,id(1));
                assert!(matches!(action,Action::Vote{previous,next} if previous==row.vote && next==result));
                Ok(())
            },|_| unreachable!()).unwrap();
            change.apply(&mut row);
            change.apply(&mut row);
            assert_eq!((row.vote, row.likes), (result, likes));
        }
        assert!(
            apply_edit(
                Edit::Vote {
                    id: id(1),
                    previous: row.vote,
                    button: Vote::Like
                },
                |_, _| Err(RequestError::PermissionDenied),
                |_| unreachable!()
            )
            .is_err()
        );
        assert_eq!(row.likes, initial);
    }

    #[test]
    fn reply_submission_keeps_parent_pictures_and_only_active_mentions() {
        let reply_to = Some((id(1), id(2)));
        let pic = Picture {
            url: "https://i0.hdslb.com/test.png".into(),
            width: 320,
            height: 240,
            motion: None,
        };
        let mentions = BTreeMap::from([("小明".into(), id(10)), ("已删除".into(), id(11))]);
        let change = apply_edit(
            Edit::Post {
                message: " 回复 @小明 [doge] ".into(),
                reply_to,
                pictures: vec![pic.clone()],
                mentions,
            },
            |_, _| unreachable!(),
            |draft| {
                assert_eq!(draft.message, "回复 @小明 [doge]");
                assert_eq!(draft.reply_to, reply_to);
                assert_eq!(draft.pictures, vec![pic]);
                assert_eq!(draft.mentions, BTreeMap::from([("小明".into(), id(10))]));
                Ok(Some(comment(3)))
            },
        )
        .unwrap();
        assert_eq!(
            change.posted(),
            Some(CommentAnchor {
                id: id(3),
                root: Some(id(1))
            })
        );
        assert!(
            Change::Posted {
                row: None,
                root: Some(id(1))
            }
            .posted()
            .is_none()
        );
        let mut root = comment(1);
        change.apply(&mut root);
        assert_eq!(root.reply_count, 1001);
        assert!(
            apply_edit(
                Edit::Post {
                    message: " ".into(),
                    reply_to,
                    pictures: Vec::new(),
                    mentions: BTreeMap::new(),
                },
                |_, _| unreachable!(),
                |_| unreachable!()
            )
            .is_err()
        );
        assert!(
            apply_edit(
                Edit::Post {
                    message: " ".into(),
                    reply_to: None,
                    pictures: vec![Picture {
                        url: "https://i0.hdslb.com/only.png".into(),
                        width: 100,
                        height: 100,
                        motion: None,
                    }],
                    mentions: BTreeMap::new(),
                },
                |_, _| unreachable!(),
                |draft| {
                    assert!(draft.message.is_empty());
                    assert_eq!(draft.pictures.len(), 1);
                    Ok(None)
                }
            )
            .is_ok()
        );
    }

    #[test]
    fn pin_delete_and_report_actions_validate_and_update_state() {
        let pinned = apply_edit(
            Edit::Pin {
                id: id(2),
                pinned: true,
            },
            |target, action| {
                assert_eq!(target, id(2));
                assert!(matches!(action, Action::Pin(true)));
                Ok(())
            },
            |_| unreachable!(),
        )
        .unwrap();
        let mut first = comment(1);
        first.pin = Some(Pin::Owner);
        let mut second = comment(2);
        pinned.apply(&mut first);
        pinned.apply(&mut second);
        assert_eq!(first.pin, None);
        assert_eq!(second.pin, Some(Pin::Owner));

        let deleted = apply_edit(
            Edit::Delete {
                id: id(2),
                root: Some(id(1)),
            },
            |target, action| {
                assert_eq!(target, id(2));
                assert!(matches!(action, Action::Delete));
                Ok(())
            },
            |_| unreachable!(),
        )
        .unwrap();
        let mut thread = Thread::new(
            NonZeroU32::MIN,
            Replies {
                root: comment(1),
                items: vec![comment(2), comment(3)],
                next: None,
            },
            3,
        )
        .unwrap();
        thread.apply(&deleted);
        assert_eq!(thread.root().reply_count, 999);
        assert_eq!(thread.items().len(), 1);
        assert_eq!(thread.items()[0].id, id(3));

        assert!(
            apply_edit(
                Edit::Report {
                    id: id(2),
                    reason: 999,
                    detail: String::new(),
                },
                |_, _| unreachable!(),
                |_| unreachable!()
            )
            .is_err()
        );
        assert!(
            apply_edit(
                Edit::Report {
                    id: id(2),
                    reason: 0,
                    detail: "   ".into(),
                },
                |_, _| unreachable!(),
                |_| unreachable!()
            )
            .is_err()
        );
        let reported = apply_edit(
            Edit::Report {
                id: id(2),
                reason: 1,
                detail: " 垃圾广告 ".into(),
            },
            |target, action| {
                assert_eq!(target, id(2));
                assert!(matches!(
                    action,
                    Action::Report { reason: 1, ref detail } if detail == "垃圾广告"
                ));
                Ok(())
            },
            |_| unreachable!(),
        )
        .unwrap();
        assert!(matches!(reported, Change::Reported { id: target } if target == id(2)));
    }
}
