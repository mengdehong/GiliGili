use super::*;
use app_core::{
    comments::{Action, CommentAccount, NewComment, Vote},
    video::VideoIdentity,
};

pub enum Edit {
    Vote {
        id: NonZeroU64,
        previous: Vote,
        button: Vote,
    },
    Post {
        message: String,
        reply_to: Option<(NonZeroU64, NonZeroU64)>,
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
    vote: impl FnOnce(NonZeroU64, Action) -> Result<(), RequestError>,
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
            vote(id, Action::Vote { previous, next })?;
            Ok(Change::Vote { id, next })
        }
        Edit::Post { message, reply_to } => {
            let message = message.trim();
            if message.is_empty() || message.chars().count() > 1000 {
                return Err(RequestError::Unavailable("请输入 1 到 1000 个字".into()));
            }
            let root = reply_to.map(|(id, _)| id);
            let row = post(NewComment {
                message: message.to_owned(),
                reply_to,
                ..Default::default()
            })?;
            let row = row.filter(|r| r.root == root).map(Box::new);
            Ok(Change::Posted { row, root })
        }
    }
}

impl Thread {
    pub fn apply(&mut self, change: &Change) {
        let root = self.window.replies.root.id;
        if let Change::Posted {
            root: Some(target),
            row: Some(row),
        } = change
            && root == *target
        {
            if self.window.contains(row.id) {
                return;
            }
            self.window.insert_posted((**row).clone());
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
    fn reply_submission_keeps_parent_and_rejects_empty_text() {
        let reply_to = Some((id(1), id(2)));
        let edit = |text: &str| Edit::Post {
            message: text.into(),
            reply_to,
        };
        let change = apply_edit(
            edit(" 回复 "),
            |_, _| unreachable!(),
            |draft| {
                assert_eq!(draft.message, "回复");
                assert_eq!(draft.reply_to, reply_to);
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
        assert!(apply_edit(edit(" "), |_, _| unreachable!(), |_| unreachable!()).is_err());
    }
}
