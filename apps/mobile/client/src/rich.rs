//! Convert shared prose into a bounded presentation model. URL parsing stays
//! off the UI thread. External URLs and unresolved short links remain inert.
use std::collections::BTreeMap;

use app_core::{
    VideoDetail,
    comments::{Comment, Emote, EmoteSize},
    links::LinkTarget,
};
use ui_model::comments::{self, Fragment, InlineAction};

use crate::catalog::{self, Target};

const MAX_RUNS: usize = 192;
const MAX_ACTIONS: usize = 64;
const MAX_MESSAGE: usize = 16 * 1024;
const MAX_META: usize = 96;
const MAX_IMAGES: usize = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Jump(u64),
    Open(Target),
}

impl Action {
    fn from_inline(action: InlineAction) -> Option<Self> {
        Some(match action {
            InlineAction::Seek(seconds) => Self::Jump(seconds),
            InlineAction::Mention(uid) => Self::Open(Target::Creator(uid.into())),
            InlineAction::Open(url) => {
                if url.as_str().len() > 4096 {
                    return None;
                }
                Self::Open(Target::from_link(LinkTarget::parse(url.as_str())?)?)
            }
        })
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub action: Action,
}

#[derive(Clone, Debug)]
pub enum Run {
    Text(String),
    Link(String, usize),
    Emote {
        source: String,
        large: bool,
        label: String,
    },
}

#[derive(Default)]
pub struct Prose {
    pub runs: Vec<Run>,
    pub choices: Vec<Choice>,
}

impl Prose {
    pub fn plain(message: &str) -> Self {
        Self {
            runs: vec![Run::Text(message.chars().take(MAX_MESSAGE).collect())],
            choices: vec![],
        }
    }

    pub fn description(video: &VideoDetail, follow: bool) -> Self {
        let mut prose = Self::build(&video.description, None, true, follow);
        if follow {
            for staff in video.staff.iter().take(30) {
                if let Some(mid) = staff.mid {
                    prose.choice(
                        &format!("{}  {}", staff.name, staff.role),
                        Action::Open(Target::Creator(mid.into())),
                    );
                }
            }
        }
        prose
    }

    pub fn comment(comment: &Comment, timestamps: bool, follow: bool) -> Self {
        Self::build(&comment.message, Some(comment), timestamps, follow)
    }

    fn choice(&mut self, label: &str, action: Action) -> Option<usize> {
        if let Some(index) = self
            .choices
            .iter()
            .position(|existing| existing.action == action)
        {
            return Some(index);
        }
        if self.choices.len() >= MAX_ACTIONS {
            return None;
        }
        let index = self.choices.len();
        self.choices.push(Choice {
            label: label.trim().chars().take(96).collect(),
            action,
        });
        Some(index)
    }

    fn build(message: &str, comment: Option<&Comment>, timestamps: bool, follow: bool) -> Self {
        if message.len() > MAX_MESSAGE
            || comment.is_some_and(|c| {
                c.links.len() + c.emotes.len() + c.mentions.len() > MAX_META
                    || c.links.iter().any(|(k, l)| {
                        k.len() > 4096
                            || l.url.as_str().len() > 4096
                            || l.title.as_ref().is_some_and(|t| t.len() > 1024)
                    })
            })
        {
            return Self::plain(message);
        }
        let empty_emotes = BTreeMap::new();
        let empty_mentions = BTreeMap::new();
        let empty_links = BTreeMap::new();
        let body = comments::comment_body(
            message,
            comment.map_or(&empty_emotes, |c| &c.emotes),
            comment.map_or(&empty_mentions, |c| &c.mentions),
            comment.map_or(&empty_links, |c| &c.links),
            timestamps,
        );
        Self::from_body(message, body, follow)
    }

    pub fn preview(message: &str, emotes: &BTreeMap<String, Emote>) -> Self {
        if message.len() > MAX_MESSAGE || emotes.len() > MAX_META {
            return Self::plain(message);
        }
        let body = comments::CommentBody {
            fragments: comments::emote_parts(message, emotes),
            additional_links: vec![],
        };
        Self::from_body(message, body, false)
    }

    fn from_body(message: &str, body: comments::CommentBody<'_>, follow: bool) -> Self {
        if body.fragments.len() > MAX_RUNS {
            return Self::plain(message);
        }
        let mut result = Self::default();
        let allow = |action: &Action| matches!(action, Action::Jump(_)) || follow;
        for part in body.fragments {
            let span = match part {
                Fragment::Text(t) => Run::Text(if t.contains('$') {
                    comments::unicode_math(t)
                } else {
                    t.into()
                }),
                Fragment::Link { label, action, .. } => {
                    if let Some(index) = Action::from_inline(action)
                        .filter(allow)
                        .and_then(|act| result.choice(&label, act))
                    {
                        Run::Link(label.into_owned(), index)
                    } else {
                        Run::Text(label.into_owned())
                    }
                }
                Fragment::Emote(emote) => {
                    if let Some(source) = catalog::image_source(&emote.url) {
                        Run::Emote {
                            source,
                            large: emote.size == EmoteSize::Large,
                            label: emote.token.clone(),
                        }
                    } else {
                        Run::Text(emote.token.clone())
                    }
                }
            };
            result.runs.push(span);
        }
        if follow {
            for (label, action) in body.additional_links {
                if let Some(target) = Action::from_inline(action) {
                    result.choice(&label, target);
                }
            }
        }
        result
    }
}

/// Keep dimensions alongside the original source so a gallery can request
/// a useful decode size before the view receives its first bitmap.
#[derive(Clone)]
pub struct Picture {
    pub url: String,
    pub size: Option<(u32, u32)>,
}

pub fn pictures(comment: &Comment) -> Vec<Picture> {
    images(&comment.pictures, MAX_IMAGES)
}

pub(crate) fn images(pictures: &[app_core::comments::Picture], limit: usize) -> Vec<Picture> {
    pictures
        .iter()
        .filter_map(|p| {
            Some(Picture {
                url: catalog::image_source(&p.url)?,
                size: (p.width > 0 && p.height > 0).then_some((p.width, p.height)),
            })
        })
        .take(limit)
        .collect()
}

pub fn thumbnail(url: &str, side: u16) -> Option<String> {
    thumbnail_size(url, side, side)
}

pub fn thumbnail_size(url: &str, width: u16, height: u16) -> Option<String> {
    let original = catalog::image_source(url)?;
    Some(
        adapter::sized_cover_url(
            &original,
            app_core::CoverSize {
                width: width.try_into().ok()?,
                height: height.try_into().ok()?,
            },
        )?
        .into(),
    )
}

pub fn posted(seconds: u64) -> String {
    if seconds == 0 {
        String::new()
    } else {
        comments::timestamp_label(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_video_ids_and_math_do_not_activate_external_urls() {
        let text = Prose::build(
            "1:02:03 和 0:15，av123 0:15，https://example.org/11:23，$x^2$。",
            None,
            true,
            true,
        );
        assert_eq!(text.choices.len(), 3);
        assert_eq!(text.choices[0].action, Action::Jump(3723));
        assert_eq!(text.choices[1].action, Action::Jump(15));
        assert!(matches!(
            text.choices[2].action,
            Action::Open(Target::Online(_))
        ));
        assert!(
            text.runs
                .iter()
                .any(|r| matches!(r,Run::Text(t) if t.contains("x²")))
        );
    }

    #[test]
    fn comment_anchor_remains_distinct_and_relative_seek_is_scoped() {
        let raw = "00:30 https://www.bilibili.com/video/av123?comment_root_id=123&comment_secondary_id=456";
        let text = Prose::build(raw, None, false, true);
        assert!(
            matches!(&text.choices[..],[Choice{action:Action::Open(Target::Comment(_,anchor)),..}] if anchor.id.get()==456&&anchor.root.is_some_and(|r|r.get()==123))
        );
        let local = Prose::build(raw, None, true, false);
        assert!(matches!(
            &local.choices[..],
            [Choice {
                action: Action::Jump(30),
                ..
            }]
        ));
        assert!(
            Prose::build(&"av123 ".repeat(500), None, true, true)
                .choices
                .is_empty()
        );
    }
}
