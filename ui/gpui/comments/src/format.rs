pub(super) use ui_model::comments::{
    comment_body, emote_parts, timestamp, timestamp_label, unicode_math, Fragment, InlineAction,
    InlineIcon,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, num::NonZeroU64};
    use app_core::comments::{CommentLink, CommentLinkKind, Emote};
    use url::Url;
    use crate::inline::Message;
    use ui_kit::ui::{BASE_REM_SIZE, INLINE_OBJECT};

    fn render(
        text: &str,
        supplied: &BTreeMap<String, CommentLink>,
        timestamps: bool,
    ) -> (Message, Vec<(String, InlineAction)>) {
        let emotes = BTreeMap::new();
        let body = comment_body(text, &emotes, &BTreeMap::new(), supplied, timestamps);
        (Message::from_fragments(body.fragments, BASE_REM_SIZE), body.additional_links)
    }

    fn link(url: &str) -> CommentLink {
        CommentLink {
            url: Url::parse(url).unwrap(),
            title: None,
            icon: None,
            kind: CommentLinkKind::Regular,
        }
    }

    fn emote(token: &str) -> Emote {
        Emote {
            token: token.into(),
            label: "Love".into(),
            url: "https://i0.hdslb.com/emote.png".into(),
            size: app_core::comments::EmoteSize::Large,
        }
    }

    #[test]
    fn each_mention_is_clickable_and_extra_at_signs_remain_plain() {
        let uid = NonZeroU64::new(570041658).unwrap();
        let mentions = BTreeMap::from([("sl星宫六喰".into(), uid)]);
        let text = "@sl星宫六喰 @sl星宫六喰 @@@@@@@@sl星宫六喰";
        let empty = BTreeMap::new();
        let links = BTreeMap::new();
        let body = comment_body(text, &empty, &mentions, &links, false);
        assert!(body.additional_links.is_empty());
        let rendered = Message::from_fragments(body.fragments, BASE_REM_SIZE);
        assert_eq!(rendered.text().as_ref(), text);
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [("@sl星宫六喰", &InlineAction::Mention(uid)); 3]
        );
    }

    #[test]
    fn a_user_name_in_a_query_does_not_split_the_url_or_steal_the_real_mention() {
        let uid = NonZeroU64::MIN;
        let mentions = BTreeMap::from([("Alice".into(), uid)]);
        let url = "https://example.org/?to=@Alice&at=1:20";
        let text = format!("{url}，@Alice 1:20");
        let emotes = BTreeMap::new();
        let links = BTreeMap::new();
        let body = comment_body(&text, &emotes, &mentions, &links, true);
        let rendered = Message::from_fragments(body.fragments, BASE_REM_SIZE);
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [
                (url, &InlineAction::Open(link(url).url)),
                ("@Alice", &InlineAction::Mention(uid)),
                ("1:20", &InlineAction::Seek(80)),
            ]
        );
    }

    #[test]
    fn supplied_text_links_are_actionable_at_their_original_positions() {
        let url = "https://example.org/event";
        let supplied = BTreeMap::from([("活动详情".into(), link(url))]);
        let (rendered, additional) = render("点击活动详情了解更多", &supplied, false);
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [("活动详情", &InlineAction::Open(link(url).url))]
        );
        assert!(additional.is_empty());
    }

    #[test]
    fn visible_external_address_is_the_actual_destination() {
        let url = "https://example.org/a";
        let supplied = BTreeMap::from([(url.into(), link("https://example.org/b"))]);
        let (rendered, _) = render(url, &supplied, false);
        assert_eq!(rendered.actions().next(), Some((url, &InlineAction::Open(link(url).url))));
    }

    #[test]
    fn adjacent_emotes_are_not_part_of_an_external_url() {
        let token = "[Mygo表情包_Love]";
        let url = "https://game.bilibili.com/bdon/xmascamp1209/";
        let text = format!("更多活动详情查看：{url}{token}{token}");
        let emotes = BTreeMap::from([(token.to_owned(), emote(token))]);
        let links = BTreeMap::new();
        let body = comment_body(&text, &emotes, &BTreeMap::new(), &links, true);
        assert!(body.additional_links.is_empty());
        let rendered = Message::from_fragments(body.fragments, BASE_REM_SIZE);
        assert_eq!(
            rendered.text().as_ref(),
            format!("更多活动详情查看：{INLINE_OBJECT}{url}{INLINE_OBJECT}{INLINE_OBJECT}")
        );
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [(url, &InlineAction::Open(link(url).url))]
        );
        assert!(rendered.has_images());
    }

    #[test]
    fn words_and_timestamps_skip_mentions_emotes_and_link_destinations() {
        let uid = NonZeroU64::MIN;
        let mentions = BTreeMap::from([("Love".into(), uid)]);
        let emotes = BTreeMap::from([("[Love]".into(), emote("[Love]"))]);
        let search = "https://search.bilibili.com/all?keyword=Love";
        let links = BTreeMap::from([(
            "Love".into(),
            CommentLink {
                kind: CommentLinkKind::WordSearch { match_once: true },
                ..link(search)
            },
        )]);
        let text = "@Love[Love] https://example.org/Love[Love]Love 1:23[Love]Love";
        let body = comment_body(text, &emotes, &mentions, &links, true);
        assert!(body.additional_links.is_empty());
        let rendered = Message::from_fragments(body.fragments, BASE_REM_SIZE);
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [
                ("@Love", &InlineAction::Mention(uid)),
                (
                    "https://example.org/Love",
                    &InlineAction::Open(link("https://example.org/Love").url)
                ),
                ("Love", &InlineAction::Open(link(search).url)),
                ("1:23", &InlineAction::Seek(83))
            ]
        );
    }

    #[test]
    fn word_search_keeps_the_original_text_and_respects_match_once() {
        let url = "https://search.bilibili.com/all?keyword=Rust+GPUI";
        for match_once in [true, false] {
            let supplied = BTreeMap::from([(
                "关键词".into(),
                CommentLink {
                    kind: CommentLinkKind::WordSearch { match_once },
                    title: Some("Rust GPUI".into()),
                    icon: Some("https://i0.hdslb.com/search.png".into()),
                    ..link(url)
                },
            )]);
            let (message, additional_links) = render("关键词在这里，关键词。", &supplied, false);
            assert!(additional_links.is_empty());
            let second = if match_once {
                String::new()
            } else {
                INLINE_OBJECT.to_string()
            };
            assert_eq!(
                message.text().as_ref(),
                format!("关键词{INLINE_OBJECT}在这里，关键词{second}。")
            );
            assert!(message.has_images());
            assert_eq!(message.actions().count(), if match_once { 1 } else { 2 });
            for (label, action) in message.actions() {
                assert_eq!(label, "关键词");
                assert_eq!(action, &InlineAction::Open(link(url).url));
            }
        }
    }

    #[test]
    fn external_links_stay_inline_at_every_occurrence_with_a_leading_icon() {
        let url = "https://example.org/page?a=1&b=2#intro";
        let supplied =
            BTreeMap::from([("相关视频".into(), link(url)), ("另一个标题".into(), link(url))]);
        let message = format!("首曝 {url}，预告见 {url}。");
        let (rendered, additional_links) = render(&message, &supplied, false);
        assert!(additional_links.is_empty());
        assert_eq!(
            rendered.text().as_ref(),
            format!("首曝 {INLINE_OBJECT}{url}，预告见 {INLINE_OBJECT}{url}。")
        );
        assert_eq!(
            rendered.actions().collect::<Vec<_>>(),
            [(url, &InlineAction::Open(link(url).url)); 2]
        );
    }

    #[test]
    fn comment_links_include_recognized_app_urls_from_messages_and_the_api() {
        let raw = "bilibili://video/123?p=2&t=37";
        let message = format!("预告见 {raw}。bilibili://unsupported/123");
        let supplied = BTreeMap::from([
            ("预告".into(), link(raw)),
            ("作者".into(), link("bilibili://space/456")),
        ]);
        let (rendered, additional_links) = render(&message, &supplied, false);
        assert_eq!(rendered.actions().next(), Some(("av123", &InlineAction::Open(link(raw).url))));
        assert!(rendered.text().ends_with("。bilibili://unsupported/123"));
        assert_eq!(
            additional_links,
            [("作者".to_owned(), InlineAction::Open(link("bilibili://space/456").url))]
        );
    }

    #[test]
    fn keeps_bangumi_links_in_place_and_seeks_only_video_timecodes() {
        let episode = "https://b23.tv/ep173181";
        let season = "https://b23.tv/ss1512";
        let message = format!(
            "[派对]\n0:50 {episode} 雏鹤爱\n1:01{season} 泽村英梨梨\n111. 普通文本\n2:50 {episode}"
        );
        let supplied = BTreeMap::from([(
            episode.into(),
            CommentLink {
                title: Some("龙王的工作！".into()),
                icon: Some("https://i0.hdslb.com/play.png".into()),
                ..link(episode)
            },
        )]);
        assert_eq!(render(&message, &supplied, false).0.actions().count(), 3);
        let emote = app_core::comments::Emote {
            token: "[派对]".into(),
            label: "派对".into(),
            url: "https://i0.hdslb.com/emote.png".into(),
            size: app_core::comments::EmoteSize::Small,
        };
        let emotes = BTreeMap::from([(emote.token.clone(), emote)]);
        let body = comment_body(&message, &emotes, &BTreeMap::new(), &supplied, true);
        assert!(body.additional_links.is_empty());
        let rendered = Message::from_fragments(body.fragments, BASE_REM_SIZE);
        let actions = rendered.actions().collect::<Vec<_>>();
        assert_eq!(actions[0].1, &InlineAction::Seek(50));
        assert_eq!(actions[1].1, &InlineAction::Open(link(episode).url));
        assert_eq!(actions[2].1, &InlineAction::Seek(61));
        assert_eq!(actions[3].1, &InlineAction::Open(link(season).url));
        assert!(rendered.text().starts_with(INLINE_OBJECT));
        assert_eq!(
            rendered.actions().map(|(label, _)| label).collect::<Vec<_>>(),
            ["0:50", "龙王的工作！", "1:01", season, "2:50", "龙王的工作！"]
        );
        assert!(rendered.text().contains("龙王的工作！ 雏鹤爱\n1:01"));
    }

    #[test]
    fn promotes_video_and_comment_targets_without_losing_explicit_navigation() {
        let bvid = "BV1gciBYWE8H";
        let video = "https://www.bilibili.com/video/BV1gciBYWE8H";
        let part = "https://b23.tv/BV1gciBYWE8H?p=2&t=90";
        let reply = "https://www.bilibili.com/video/BV1gciBYWE8H#reply123";
        let shared_reply = "bilibili://comment/detail/1/113605760516428/123?anchor=124";
        let short_reply = "https://b23.tv/reply-example";
        let unknown = "https://b23.tv/cm-cmt-1-1Swr5ybn5G5";
        let shop = "https://b23.tv/mall-example";
        let message = format!("{bvid}、av123、{part}、{reply}、{short_reply}、{unknown}\n商品 {shop}");
        let supplied = BTreeMap::from([
            (bvid.into(), CommentLink { title: Some("视频标题".into()), ..link(video) }),
            (part.into(), link(video)),
            (reply.into(), link(video)),
            (short_reply.into(), link(shared_reply)),
        ]);
        let (rendered, additional_links) = render(&message, &supplied, false);
        assert!(additional_links.is_empty());
        let actions = rendered.actions().collect::<Vec<_>>();
        assert_eq!(
            actions.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
            ["视频标题", "av123", bvid, "查看评论", "查看评论", unknown, shop]
        );
        assert_eq!(actions[2].1, &InlineAction::Open(link(part).url));
        assert_eq!(actions[3].1, &InlineAction::Open(link(reply).url));
        assert_eq!(actions[4].1, &InlineAction::Open(link(shared_reply).url));
    }

    #[test]
    fn renders_reservation_and_product_labels_at_their_original_positions() {
        let reservation = "https://b23.tv/reservation";
        let product = "https://b23.tv/mall-coupon";
        let destination = "https://gaoneng.bilibili.com/tetris/page/?pageId=42";
        let message = format!("{product} 商品说明\n游戏上线！ {reservation}");
        let supplied = BTreeMap::from([
            (
                product.into(),
                CommentLink {
                    title: Some("领取优惠券".into()),
                    ..link(destination)
                },
            ),
            (
                reservation.into(),
                CommentLink {
                    title: Some("立即预约".into()),
                    ..link(reservation)
                },
            ),
        ]);
        let (rendered, additional_links) = render(&message, &supplied, false);
        assert!(additional_links.is_empty());
        assert_eq!(rendered.text().as_ref(), "领取优惠券 商品说明\n游戏上线！ 立即预约");
        assert_eq!(
            rendered.actions().next(),
            Some(("领取优惠券", &InlineAction::Open(link(destination).url)))
        );
    }
}
