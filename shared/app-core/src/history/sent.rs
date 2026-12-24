use crate::{comments::Comment, links::CommentAnchor};
use std::{collections::HashSet, num::NonZeroU64 as Id};

#[derive(Clone, Default)]
pub struct SentComments {
    anchors: Vec<CommentAnchor>,
    removed: HashSet<Id>,
}

impl SentComments {
    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    pub fn roots(&self) -> Vec<Id> {
        let mut seen = HashSet::new();
        self.anchors
            .iter()
            .map(|a| a.root.unwrap_or(a.id))
            .filter(|id| seen.insert(*id))
            .collect()
    }

    pub fn reply_in(&self, root: Id) -> Option<Id> {
        self.anchors
            .iter()
            .find(|anchor| anchor.root == Some(root) && anchor.id != root)
            .map(|anchor| anchor.id)
    }

    pub fn contains_root(&self, id: Id) -> bool {
        self.anchors.iter().any(|a| a.root.unwrap_or(a.id) == id)
    }

    pub fn observe(&mut self, uid: Option<Id>, row: &Comment) {
        if uid.is_some() && row.author.id == uid {
            self.record(CommentAnchor { id: row.id, root: row.root });
        }
    }

    pub fn record(&mut self, anchor: CommentAnchor) {
        if !self.removed.contains(&anchor.id)
            && !self.removed.contains(&anchor.root.unwrap_or(anchor.id))
            && !self.anchors.iter().any(|a| a.id == anchor.id)
        {
            self.anchors.insert(0, anchor);
        }
    }

    pub fn remove(&mut self, id: Id) {
        self.removed.insert(id);
        self.anchors.retain(|a| a.id != id && a.root != Some(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        comments::{Subject, SubjectKind},
        history::sent_comment_anchors,
    };
    use url::Url;

    fn id(value: u64) -> Id {
        Id::new(value).unwrap()
    }

    #[test]
    fn reply_targets_exclude_top_level_comments_and_other_threads() {
        let mut sent = SentComments::default();
        sent.record(CommentAnchor { id: id(1), root: Some(id(1)) });
        sent.record(CommentAnchor { id: id(2), root: None });
        sent.record(CommentAnchor { id: id(3), root: Some(id(2)) });
        assert_eq!(sent.reply_in(id(1)), None);
        assert_eq!(sent.reply_in(id(2)), Some(id(3)));
        sent.remove(id(3));
        assert_eq!(sent.reply_in(id(2)), None);
        assert!(sent.contains_root(id(2)));
    }

    #[test]
    fn scopes_records_to_the_video_and_groups_replies() {
        let url = Url::parse("https://www.bilibili.com/video/av123").unwrap();
        let subject = Subject { kind: SubjectKind::Video, oid: id(123) };
        let links = [
            "https://www.bilibili.com/video/av999#reply9",
            "https://www.bilibili.com/video/av123?comment_root_id=1&comment_secondary_id=2",
            "https://www.bilibili.com/video/av123?comment_root_id=1&comment_secondary_id=3",
        ]
        .map(str::to_owned);
        let mut sent = SentComments::default();
        for anchor in sent_comment_anchors(&links, subject, &url) {
            sent.record(anchor);
        }
        assert_eq!(sent.roots(), [id(1)]);
        assert_eq!(sent.reply_in(id(1)), Some(id(3)));
        sent.remove(id(3));
        assert_eq!(sent.reply_in(id(1)), Some(id(2)));
        assert!(sent.contains_root(id(1)));
        sent.remove(id(2));
        assert!(sent.is_empty());
        sent.record(CommentAnchor { id: id(3), root: Some(id(1)) });
        assert!(sent.is_empty());
    }
}
