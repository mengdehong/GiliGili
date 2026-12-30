pub(super) use ui_model::comments::{
    comment_body, emote_parts, timestamp, timestamp_label, unicode_math, Fragment, InlineAction,
    InlineIcon,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::{borrow::Cow, num::NonZeroU64};
    use app_core::comments::{Emote, EmoteSize};
    use url::Url;
    use crate::inline::Message;
    use ui_kit::ui::{BASE_REM_SIZE, INLINE_OBJECT};

    #[test]
    fn message_from_fragments_places_inline_objects_and_preserves_action_ranges() {
        let emote = Emote {
            token: "[Love]".into(),
            label: "Love".into(),
            url: "https://i0.hdslb.com/emote.png".into(),
            size: EmoteSize::Large,
        };
        let web = Url::parse("https://example.org/page").unwrap();
        let search = Url::parse("https://search.bilibili.com/all?keyword=Rust").unwrap();
        let mention = NonZeroU64::new(42).unwrap();
        let fragments = vec![
            Fragment::Text("前缀 "),
            Fragment::Emote(&emote),
            Fragment::Text(" "),
            Fragment::Link {
                label: Cow::Borrowed("https://example.org/page"),
                icon: Some(InlineIcon::Link),
                action: InlineAction::Open(web.clone()),
            },
            Fragment::Text(" "),
            Fragment::Link {
                label: Cow::Borrowed("关键词"),
                icon: Some(InlineIcon::Search),
                action: InlineAction::Open(search.clone()),
            },
            Fragment::Text(" "),
            Fragment::Link {
                label: Cow::Borrowed("@Alice"),
                icon: None,
                action: InlineAction::Mention(mention),
            },
            Fragment::Text(" "),
            Fragment::Link {
                label: Cow::Borrowed("1:20"),
                icon: None,
                action: InlineAction::Seek(80),
            },
        ];
        let rendered = Message::from_fragments(fragments, BASE_REM_SIZE);
        assert_eq!(
            rendered.text().as_ref(),
            format!(
                "前缀 {INLINE_OBJECT} {INLINE_OBJECT}https://example.org/page 关键词{INLINE_OBJECT} @Alice 1:20"
            )
        );
        assert!(rendered.has_images());
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [
                ("https://example.org/page", &InlineAction::Open(web)),
                ("关键词", &InlineAction::Open(search)),
                ("@Alice", &InlineAction::Mention(mention)),
                ("1:20", &InlineAction::Seek(80)),
            ]
        );
    }
}
