use std::{
    collections::{HashMap, hash_map::Entry},
    ops::Range,
    sync::LazyLock,
};

use app_core::{
    dynamics::{FollowedAuthor, Person, Topic},
    live_browse::LiveRoomCard,
};
use regex::Regex;
use url::Url;

use crate::content_links;

pub fn merge_followed(authors: &mut Vec<FollowedAuthor>, rooms: &[LiveRoomCard]) {
    let mut positions = HashMap::new();
    authors.retain(|author| {
        let index = positions.len();
        let Entry::Vacant(entry) = positions.entry(author.person.id) else {
            return false;
        };
        entry.insert(index);
        true
    });
    for room in rooms.iter().filter(|room| room.live) {
        let Some(id) = room.streamer_id else { continue };
        if let Some(&index) = positions.get(&id) {
            authors[index].room.get_or_insert(room.room);
        } else if let Some(name) = &room.streamer {
            positions.insert(id, authors.len());
            authors.push(FollowedAuthor {
                person: Person { id, name: name.clone(), avatar: None },
                has_update: false,
                room: Some(room.room),
            });
        }
    }
    authors.sort_by_key(|author| match (author.room, author.has_update) {
        (Some(_), _) => 0,
        (None, true) => 1,
        (None, false) => 2,
    });
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlainAction {
    Topic(Topic),
    Search(String),
    Link(Url),
}

#[expect(
    clippy::expect_used,
    reason = "the topic pattern is a fixed regular expression"
)]
static TOPICS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"#(?:[^\s#，。、；,;]*[\p{L}\p{N}][^\s#，。、；,;]*#|[\p{L}\p{N}_·]+(?:\.[\p{L}\p{N}_·]+)*)",
    )
    .expect("dynamic topic")
});

pub fn topic_ranges(text: &str) -> impl Iterator<Item = Range<usize>> {
    plain_actions(text, None)
        .into_iter()
        .filter_map(move |(range, action)| {
            (matches!(action, PlainAction::Search(_)) && text[range.clone()].ends_with('#'))
                .then_some(range)
        })
}

pub fn plain_actions(plain: &str, topic: Option<&Topic>) -> Vec<(Range<usize>, PlainAction)> {
    let topics = |range: Range<usize>| {
        let start = range.start;
        TOPICS.find_iter(&plain[range]).filter_map(move |tag| {
            let range = start + tag.start()..start + tag.end();
            if plain[..range.start].ends_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '/') {
                return None;
            }
            let name = tag.as_str().trim_matches('#');
            let action = topic.filter(|topic| topic.name == name).map_or_else(
                || PlainAction::Search(name.into()),
                |topic| PlainAction::Topic(topic.clone()),
            );
            Some((range, action))
        })
    };
    let mut actions = Vec::new();
    let mut start = 0;
    for (range, url) in content_links::in_prose(plain) {
        actions.extend(topics(start..range.start));
        start = range.end;
        actions.push((range, PlainAction::Link(url)));
    }
    actions.extend(topics(start..plain.len()));
    actions
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use super::*;

    #[test]
    fn topic_tags_allow_internal_periods_and_symbols_in_closed_tags() {
        let text =
            "更新 #鸣潮4.0版本#、#鸣潮4.0版本. 和 #句末。还有 #崩坏：星穹铁道# #C++# #未闭合，#闭合#";
        let tags: Vec<_> = plain_actions(text, None)
            .into_iter()
            .map(|(range, action)| (&text[range], action))
            .collect();
        assert_eq!(
            tags,
            [
                ("#鸣潮4.0版本#", PlainAction::Search("鸣潮4.0版本".into())),
                ("#鸣潮4.0版本", PlainAction::Search("鸣潮4.0版本".into())),
                ("#句末", PlainAction::Search("句末".into())),
                ("#崩坏：星穹铁道#", PlainAction::Search("崩坏：星穹铁道".into())),
                ("#C++#", PlainAction::Search("C++".into())),
                ("#未闭合", PlainAction::Search("未闭合".into())),
                ("#闭合#", PlainAction::Search("闭合".into())),
            ]
        );
    }

    #[test]
    fn matching_post_topic_resolves_to_topic_action_while_urls_keep_fragments() {
        let topic = Topic {
            id: NonZeroU64::new(7).unwrap(),
            name: "问卷".into(),
        };
        let address = "https://example.com/survey?a=1&b=2#survey";
        let text = format!("#问卷# #其他# 链接见{address}");
        let actions: Vec<_> = plain_actions(&text, Some(&topic))
            .into_iter()
            .map(|(range, action)| (&text[range], action))
            .collect();
        assert_eq!(
            actions,
            [
                ("#问卷#", PlainAction::Topic(topic)),
                ("#其他#", PlainAction::Search("其他".into())),
                (address, PlainAction::Link(Url::parse(address).unwrap())),
            ]
        );
    }
}
