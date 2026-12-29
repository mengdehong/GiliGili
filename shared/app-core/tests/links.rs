use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::{
    comments::Source,
    links::{
        Bvid, CommentAnchor, FavoriteFolderLink, LinkTarget, PageLink, SpaceLink, SpaceSection, VideoId,
        VideoLink,
    },
    space::content::CollectionId,
};
use url::Url;

#[test]
fn desktop_activation_accepts_only_one_bilibili_app_url() {
    let link = VideoLink::parse("https://www.bilibili.com/video/av123?t=3").unwrap();
    assert_eq!(
        LinkTarget::parse_app_url("BILIBILI://video/123?start_progress=3000"),
        Some(LinkTarget::Video(link)),
    );
    for address in [
        "共享 bilibili://video/123",
        "bilibili://invalid bilibili://video/123",
        "bilibili://video/123\nbilibili://video/456",
        "https://www.bilibili.com/video/av123",
    ] {
        assert_eq!(LinkTarget::parse_app_url(address), None, "{address}");
    }
}

#[test]
fn comment_links_keep_the_root_and_selected_reply() {
    let root = NonZeroU64::new(700).unwrap();
    let reply = NonZeroU64::new(701).unwrap();
    let anchor = CommentAnchor { id: reply, root: Some(root) };
    let video = VideoLink::parse("av123").unwrap();
    let target = LinkTarget::VideoComment(video.clone(), anchor);
    assert_eq!(LinkTarget::parse(anchor.url(&video.to_url()).as_str()), Some(target.clone()));
    assert_eq!(
        LinkTarget::parse(
            "https://www.bilibili.com/h5/comment/sub?oid=123&pageType=1&root=700&comment_secondary_id=701"
        ),
        Some(target),
    );
    assert!(matches!(
        LinkTarget::parse("https://m.bilibili.com/h5/read/cv123?comment_root_id=700"),
        Some(LinkTarget::Page(url))
            if Source::from_url(&url) == Some(Source::Article(NonZeroU64::new(123).unwrap()))
                && CommentAnchor::parse(&url) == Some(CommentAnchor { id: root, root: Some(root) })
    ));
}

#[test]
fn id_shaped_b23_links_preserve_playback_options_and_comment_targets() {
    let video = VideoLink::parse("https://www.bilibili.com/video/BV1gciBYWE8H?p=2&t=90").unwrap();
    assert_eq!(
        LinkTarget::parse("https://b23.tv/BV1gciBYWE8H?p=2&t=90"),
        Some(LinkTarget::Video(video.clone())),
    );
    let root = NonZeroU64::new(123).unwrap();
    let reply = NonZeroU64::new(124).unwrap();
    assert_eq!(
        LinkTarget::parse(
            "https://b23.tv/BV1gciBYWE8H?p=2&t=90&comment_root_id=123&comment_secondary_id=124"
        ),
        Some(LinkTarget::VideoComment(video, CommentAnchor { id: reply, root: Some(root) })),
    );
}

#[test]
fn opens_notification_comment_links_at_the_selected_reply() {
    let root = NonZeroU64::new(700).unwrap();
    let reply = NonZeroU64::new(701).unwrap();
    let anchor = CommentAnchor { id: reply, root: Some(root) };
    assert_eq!(
        LinkTarget::parse("bilibili://comment/msg_fold/1/123/700/699/?anchor=701"),
        Some(LinkTarget::VideoComment(VideoLink::parse("av123").unwrap(), anchor)),
    );
    for url in [
        "bilibili://comment/detail/17/456/700/?anchor=701",
        "bilibili://comment/msg_fold/11/123/700/699/?anchor=701&enterUri=bilibili%3A%2F%2Ffollowing%2Fdetail%2F456",
    ] {
        assert!(matches!(
            LinkTarget::parse(url),
            Some(LinkTarget::Page(url))
                if Source::from_url(&url) == Some(Source::Dynamic(NonZeroU64::new(456).unwrap()))
                    && CommentAnchor::parse(&url) == Some(anchor)
        ));
    }
}

#[test]
fn space_links_keep_the_requested_native_section() {
    let uid = NonZeroU64::new(123).unwrap();
    for (path, section) in [
        ("", SpaceSection::Home),
        ("/dynamic", SpaceSection::Dynamics),
        ("/video", SpaceSection::Videos),
        ("/lists", SpaceSection::Collections),
        ("/article", SpaceSection::Articles),
        ("/favlist", SpaceSection::Favorites),
        ("/bangumi", SpaceSection::Bangumi),
        ("/cheese", SpaceSection::Courses),
    ] {
        let target = LinkTarget::parse(&format!("http://space.bilibili.com/{uid}{path}/?from=search"));
        let Some(LinkTarget::Page(url)) = target else {
            panic!("missing space link for {path}")
        };
        assert_eq!(SpaceLink::from_url(&url), Some(SpaceLink { uid, section }));
    }
    assert!(LinkTarget::parse("https://space.bilibili.com/123//").is_none());
    assert!(
        SpaceLink::from_url(&url::Url::parse("https://space.bilibili.com.evil/123/dynamic").unwrap())
            .is_none()
    );
}

#[test]
fn parses_official_video_links_and_rebuilds_a_clean_share_url() {
    let input =
        "  //m.bilibili.com/video/bv1B7411m7LV/?p=3&start_progress=12501&t=30&spm_id_from=share#extra  ";
    let link = VideoLink::parse(input).unwrap();

    assert_eq!(link.id, VideoId::Bv(Bvid::parse("BV1B7411m7LV").unwrap()));
    assert_eq!(link.part, NonZeroU32::new(3));
    assert_eq!(link.start, Some(Duration::from_millis(12_501)));

    let url = link.to_url();
    assert_eq!(url.as_str(), "https://www.bilibili.com/video/BV1B7411m7LV?p=3&t=12.501");
    assert_eq!(VideoLink::parse(url.as_str()), Some(link));
}

#[test]
fn opens_mobile_video_links_with_the_requested_part_and_timestamp() {
    let link = VideoLink::parse("https://m.bilibili.com/mobile/video/av123?p=2&t=17.5");
    assert_eq!(
        link.map(|video| video.to_url().to_string()).as_deref(),
        Some("https://www.bilibili.com/video/av123?p=2&t=17.5")
    );
}

#[test]
fn opens_shared_favorite_folder_links() {
    let id = NonZeroU64::new(12_345_678).unwrap();
    let web = "https://www.bilibili.com/medialist/detail/ml12345678";
    for (input, expected) in [
        (web, Url::parse(web).unwrap()),
        ("bilibili://medialist/detail/12345678", Url::parse(web).unwrap()),
        (
            "bilibili://medialist/detail/12345678?from=share#items",
            Url::parse(&format!("{web}?from=share#items")).unwrap(),
        ),
    ] {
        assert_eq!(LinkTarget::parse(input), Some(LinkTarget::Page(expected)), "{input}");
    }
    for input in [
        web,
        "https://www.bilibili.com/list/ml12345678?spm_id_from=share#items",
        "https://space.bilibili.com/123/favlist?fid=12345678",
        "https://space.bilibili.com/123/favlist?fid=12345678&ftype=create",
    ] {
        let url = Url::parse(input).unwrap();
        assert_eq!(FavoriteFolderLink::from_url(&url), Some(FavoriteFolderLink(id)));
        assert_eq!(LinkTarget::from_web(input), Some(LinkTarget::Page(url)));
    }
    for input in [
        "https://www.bilibili.com/medialist/detail/ml0",
        "https://www.bilibili.com/list/ml-12345678",
        "https://space.bilibili.com/0/favlist?fid=12345678",
        "https://space.bilibili.com/123/favlist?fid=0",
        "https://space.bilibili.com/123/favlist?fid=%2B1",
        "https://space.bilibili.com/123/favlist?fid=12345678&ftype=collect&ctype=21",
        "https://space.bilibili.com.example/123/favlist?fid=12345678",
    ] {
        let url = Url::parse(input).unwrap();
        assert_eq!(FavoriteFolderLink::from_url(&url), None, "{input}");
    }

    let subscribed = "https://space.bilibili.com/123/favlist?fid=12345678&ftype=collect&ctype=21";
    assert!(matches!(LinkTarget::from_web(subscribed), Some(LinkTarget::Page(url))
            if SpaceLink::from_url(&url).is_some_and(|space| space.section == SpaceSection::Favorites)));
    assert_eq!(
        LinkTarget::from_web(
            "https://www.bilibili.com/list/ml12345678?oid=170001&bvid=BV1B7411m7LV&p=2"
        ),
        None
    );
}

#[test]
fn keeps_supported_page_addresses_including_query_and_fragment() {
    let uid = NonZeroU64::new(123).unwrap();
    let id = NonZeroU64::new(456).unwrap();
    for (input, expected) in [
        (
            "https://www.bilibili.com/v/topic/detail/?topic_id=456&spm_id_from=share#comments",
            PageLink::Topic(id),
        ),
        (
            "https://space.bilibili.com/123/lists/456?type=season&spm_id_from=share#items",
            PageLink::SpaceCollection { uid, id: CollectionId::Season(id) },
        ),
        (
            "https://space.bilibili.com/123/lists/456/?type=series",
            PageLink::SpaceCollection { uid, id: CollectionId::Series(id) },
        ),
        (
            "https://space.bilibili.com/123/channel/collectiondetail?sid=456",
            PageLink::SpaceCollection { uid, id: CollectionId::Season(id) },
        ),
        (
            "https://space.bilibili.com/123/channel/seriesdetail?sid=456",
            PageLink::SpaceCollection { uid, id: CollectionId::Series(id) },
        ),
        ("https://www.bilibili.com/watchlater", PageLink::WatchLater),
        ("https://www.bilibili.com/watchlater/#/list", PageLink::WatchLater),
        ("https://www.bilibili.com/watchlater/list", PageLink::WatchLater),
        ("https://www.bilibili.com/list/watchlater", PageLink::WatchLater),
        ("https://www.bilibili.com/account/history", PageLink::History),
        (
            "https://search.bilibili.com/all?keyword=%E5%8A%A8%E7%94%BB+%2B+Rust",
            PageLink::Search("动画 + Rust".into()),
        ),
        (
            "https://search.bilibili.com/zh-Hans/all?keyword=Rust",
            PageLink::Search("Rust".into()),
        ),
    ] {
        let url = Url::parse(input).unwrap();
        assert_eq!(PageLink::from_url(&url), Some(expected), "{input}");
        assert_eq!(LinkTarget::from_web(input), Some(LinkTarget::Page(url)), "{input}");
    }
}

#[test]
fn rejects_ambiguous_or_invalid_native_page_links() {
    for input in [
        "https://www.bilibili.com/v/topic/detail?topic_id=0",
        "https://www.bilibili.com/v/topic/detail?topic_id=18446744073709551616",
        "https://www.bilibili.com/v/topic/detail?topic_id=%2B456",
        "https://www.bilibili.com/v/topic/detail?topic=456",
        "https://www.bilibili.com/v/topic/detail/embed?topic_id=456",
        "https://www.bilibili.com/ignored/../v/topic/detail?topic_id=456",
        "https://space.bilibili.com/123/lists/0?type=season",
        "https://space.bilibili.com/0/lists/456?type=series",
        "https://space.bilibili.com/123/lists/456",
        "https://space.bilibili.com/123/lists/456?type=article",
        "https://space.bilibili.com/123/channel/collectiondetail?sid=-456",
        "https://space.bilibili.com/123/channel/seriesdetail?sid=0",
        "https://www.bilibili.com/watchlater/#/av456",
        "https://www.bilibili.com/list/watchlater?bvid=BV1B7411m7LV",
        "https://search.bilibili.com/all?keyword=+",
        "https://search.bilibili.com/video?keyword=Rust",
        "https://search.bilibili.com.example/all?keyword=Rust",
        "https://www.bilibili.com/all?keyword=Rust",
        "https://example.org@search.bilibili.com/all?keyword=Rust",
        "https://search.bilibili.com:444/all?keyword=Rust",
        "ftp://search.bilibili.com/all?keyword=Rust",
    ] {
        assert_eq!(LinkTarget::from_web(input), None, "{input}");
    }
    for input in [
        "https://example.org@search.bilibili.com/all?keyword=Rust",
        "https://search.bilibili.com:444/all?keyword=Rust",
        "ftp://search.bilibili.com/all?keyword=Rust",
    ] {
        assert_eq!(PageLink::from_url(&Url::parse(input).unwrap()), None, "{input}");
    }
}

#[test]
fn recognizes_the_official_short_link_hosts_without_widening_the_code_syntax() {
    for host in ["b23.tv", "bili22.cn", "bili23.cn", "bili33.cn", "bili2233.cn"] {
        let input = format!("https://{host}/Ab_c-123?share_source=copy");
        assert_eq!(
            LinkTarget::from_web(&input),
            Some(LinkTarget::Short(url::Url::parse(&input).unwrap())),
        );
        for input in [
            format!("https://{host}.example/Ab_c-123"),
            format!("https://{host}@example.org/Ab_c-123"),
            format!("https://{host}:444/Ab_c-123"),
            format!("https://{host}/nested/Ab_c-123"),
            format!("https://{host}/../Ab_c-123"),
            format!("https://{host}/%41b_c-123"),
        ] {
            assert_eq!(LinkTarget::from_web(&input), None, "{input}");
        }
    }
}

#[test]
fn routes_supported_bilibili_pages_and_short_links_in_share_text() {
    for (input, expected) in [
        (
            "m.bilibili.com/bangumi/play/ss123",
            "https://m.bilibili.com/bangumi/play/ss123",
        ),
        (
            "https://www.bilibili.com/bangumi/media/md123",
            "https://www.bilibili.com/bangumi/media/md123",
        ),
        ("http://t.bilibili.com/123", "https://t.bilibili.com/123"),
        ("https://www.bilibili.com/opus/123", "https://www.bilibili.com/opus/123"),
        ("https://www.bilibili.com/read/cv123", "https://www.bilibili.com/read/cv123"),
        ("【直播分享】 https://live.bilibili.com/123", "https://live.bilibili.com/123"),
        ("//space.bilibili.com/123", "https://space.bilibili.com/123"),
    ] {
        assert!(
            matches!(LinkTarget::parse(input), Some(LinkTarget::Page(url)) if url.as_str() == expected),
            "{input}"
        );
    }

    assert!(
        matches!(LinkTarget::parse("【视频分享】https://b23.tv/Test123。"), Some(LinkTarget::Short(url)) if url.as_str() == "https://b23.tv/Test123")
    );
    assert_eq!(
        LinkTarget::user_home(NonZeroU64::new(123).unwrap()).as_str(),
        "https://space.bilibili.com/123"
    );
}

#[test]
fn rejects_invalid_links_without_opening_arbitrary_web_pages() {
    for input in [
        "123",
        "http://b23.tv.evil.example/Test123",
        "https://b23.tv@localhost/Test123",
        "https://b23.tv:444/Test123",
        "https://b23.tv/../Test123",
        "https://space.bilibili.com/+123",
        "https://space.bilibili.com/123/../../redirect",
        "https://www.bilibili.com/read/cv0",
        "https://www.bilibili.com/opus/-1",
        "https://live.bilibili.com/admin",
        "bilibili://video/../video/av123",
        "bilibili://user@space/123",
        "AV123 新闻视频",
    ] {
        assert!(LinkTarget::parse(input).is_none(), "{input}");
    }
}

#[test]
fn opens_bilibili_app_links_as_the_corresponding_content() {
    let target = LinkTarget::parse("bilibili://video/170001?p=2&start_progress=30000").unwrap();
    let LinkTarget::Video(link) = target else {
        panic!("expected video link")
    };
    assert_eq!(link.to_url().as_str(), "https://www.bilibili.com/video/av170001?p=2&t=30");
    for (input, expected) in [
        ("bilibili://pgc/season/ep/123", "https://www.bilibili.com/bangumi/play/ep123"),
        ("bilibili://cheese/season/839", "https://www.bilibili.com/cheese/play/ss839"),
        (
            "https://www.bilibili.com/cheese/play/ep37314?t=23",
            "https://www.bilibili.com/cheese/play/ep37314?t=23",
        ),
        ("bilibili://article/123", "https://www.bilibili.com/read/cv123"),
        ("bilibili://opus/123", "https://www.bilibili.com/opus/123"),
        ("bilibili://live/123", "https://live.bilibili.com/123"),
        ("bilibili://space/123", "https://space.bilibili.com/123"),
    ] {
        assert!(
            matches!(LinkTarget::parse(input), Some(LinkTarget::Page(url)) if url.as_str() == expected)
        );
    }
}

#[test]
fn recognizes_av_ids_and_leaves_bare_numbers_to_uid_search() {
    let id = VideoId::Av(NonZeroU64::new(123).unwrap());
    for input in [
        "  AV00123  ",
        "av123",
        "www.bilibili.com/video/av123",
        "http://bilibili.com/video/av123/",
    ] {
        let video = VideoLink::parse(input).unwrap();
        assert_eq!(video.id, id);
        assert_eq!(video.to_url().as_str(), "https://www.bilibili.com/video/av123");
    }

    for input in ["123", "av0", "av+123", "av18446744073709551616"] {
        assert_eq!(VideoLink::parse(input), None, "{input}");
    }
}

#[test]
fn validates_bv_ids_and_preserves_suffix_case() {
    let bvid = Bvid::parse("bV1B7411m7LV").unwrap();
    assert_eq!(bvid.as_str(), "BV1B7411m7LV");
    assert_eq!(bvid.to_string(), "BV1B7411m7LV");
    assert_eq!(
        VideoLink::parse("BV1B7411m7LV").map(|video| video.id),
        Some(VideoId::Bv(bvid))
    );

    for input in ["BV1B7411m7L", "BV1B7411m7LVX", "BV1B7411m7_V", "ＢV1B7411m7LV"] {
        assert_eq!(Bvid::parse(input), None, "{input}");
    }
}

#[test]
fn rejects_lookalike_hosts_and_other_routes() {
    for input in [
        "https://www.bilibili.com.example.org/video/BV1B7411m7LV",
        "https://bаlibili.com/video/BV1B7411m7LV",
        "https://ｗｗｗ.bilibili.com/video/BV1B7411m7LV",
        "https://www.bilibili.com@evil.example/video/BV1B7411m7LV",
        "https://example.org@www.bilibili.com/video/BV1B7411m7LV",
        "https://www.bilibili.com:444/video/BV1B7411m7LV",
        "ftp://www.bilibili.com/video/BV1B7411m7LV",
        "https://b23.tv/BV1B7411m7LV",
        "https://space.bilibili.com/123",
        "https://www.bilibili.com/bangumi/play/BV1B7411m7LV",
        "https://www.bilibili.com/read/../video/BV1B7411m7LV",
        "https://www.bilibili.com/video/BV1B7411m7LV/extra",
    ] {
        assert_eq!(VideoLink::parse(input), None, "{input}");
    }
}

#[test]
fn ignores_invalid_optional_fields_and_keeps_precise_seconds() {
    let input = "HTTPS://WWW.BILIBILI.COM:443/video/BV1B7411m7LV?p=0&p=2&t=NaN&t=99999999.123456789&start_progress=-1";
    let link = VideoLink::parse(input).unwrap();
    assert_eq!(link.part, NonZeroU32::new(2));
    assert_eq!(link.start, Some(Duration::new(99_999_999, 123_456_789)));
    assert_eq!(VideoLink::parse(link.to_url().as_str()), Some(link));

    let input = "https://www.bilibili.com/video/BV1B7411m7LV?p=4294967296&t=-1";
    let link = VideoLink::parse(input).unwrap();
    assert_eq!(link.part, None);
    assert_eq!(link.start, None);
    assert_eq!(link.to_url().as_str(), "https://www.bilibili.com/video/BV1B7411m7LV");
}

#[test]
fn round_trips_the_full_duration_range() {
    let mut link = VideoLink::parse("av1").unwrap();
    for duration in [Duration::ZERO, Duration::from_nanos(1), Duration::MAX] {
        link.start = Some(duration);
        assert_eq!(VideoLink::parse(link.to_url().as_str()), Some(link.clone()));
    }
}

#[cfg(test)]
mod property_tests {
    use super::*;
    use app_core::links::{SHORT_LINK_HOSTS, web_url};
    use proptest::prelude::*;

    const BVID_LIMIT: u64 = 1 << 51;
    const ALLOWED_PAGE_HOSTS: [&str; 7] = [
        "www.bilibili.com",
        "m.bilibili.com",
        "bilibili.com",
        "space.bilibili.com",
        "search.bilibili.com",
        "live.bilibili.com",
        "t.bilibili.com",
    ];

    fn video_link_strategy() -> impl Strategy<Value = VideoLink> {
        let id = prop_oneof![
            (1u64..BVID_LIMIT)
                .prop_map(|aid| VideoId::Bv(Bvid::from_aid(NonZeroU64::new(aid).unwrap()).unwrap())),
            (1u64..=u64::MAX).prop_map(|aid| VideoId::Av(NonZeroU64::new(aid).unwrap())),
        ];
        let part = prop::option::of((1u32..=u32::MAX).prop_map(|p| NonZeroU32::new(p).unwrap()));
        let start = prop::option::of(
            (0u64..=u64::MAX, 0u32..1_000_000_000u32)
                .prop_map(|(secs, nanos)| Duration::new(secs, nanos)),
        );
        (id, part, start).prop_map(|(id, part, start)| VideoLink { id, part, start })
    }

    fn adversarial_link_strategy() -> impl Strategy<Value = String> {
        let scheme = prop_oneof![
            Just(""),
            Just("//"),
            Just("http://"),
            Just("https://"),
            Just("HTTPS://"),
            Just("bilibili://"),
            Just("BILIBILI://"),
            Just("file://"),
            Just("javascript:"),
            Just("ftp://"),
            Just("data:"),
        ];
        let userinfo =
            prop_oneof![Just(""), Just("www.bilibili.com@"), Just("b23.tv@"), Just("user:pass@"),];
        let host = prop_oneof![
            Just("www.bilibili.com"),
            Just("m.bilibili.com"),
            Just("bilibili.com"),
            Just("space.bilibili.com"),
            Just("search.bilibili.com"),
            Just("live.bilibili.com"),
            Just("t.bilibili.com"),
            Just("b23.tv"),
            Just("bili22.cn"),
            Just("www.bilibili.com.evil.com"),
            Just("b23.tv.attacker.org"),
            Just("127.0.0.1"),
            Just("[::1]"),
            Just("localhost"),
            Just("evil.example"),
        ];
        let port = prop_oneof![Just(""), Just(":80"), Just(":443"), Just(":8080")];
        let path = prop_oneof![
            Just("/video/av123"),
            Just("/video/BV1B7411m7LV?p=2&t=10"),
            Just("/../video/av123"),
            Just("/\\video/av123"),
            Just("/123/dynamic"),
            Just("/all?keyword=rust"),
            Just("/Ab_c-123"),
            Just("/read/cv123"),
            Just("/opus/456"),
            Just("/bangumi/play/ep789"),
            Just("/comment/detail/11/1/2?enterUri=bilibili://comment/detail/11/1/2"),
            Just("/comment/detail/11/1/2?enterUri=https://evil.example/x"),
            Just("/comment/detail/12/1/2?enterUri=bilibili://opus/456"),
            Just("/x\r\n/video/av123"),
            Just("/x /video/av123"),
        ];
        prop_oneof![
            (scheme, userinfo, host, port, path)
                .prop_map(|(s, u, h, p, path)| format!("{s}{u}{h}{p}{path}")),
            ".*",
        ]
    }

    fn assert_safe_target(target: &LinkTarget) -> Result<(), TestCaseError> {
        match target {
            LinkTarget::Short(url) => {
                prop_assert_eq!(url.scheme(), "https");
                prop_assert!(url.username().is_empty());
                prop_assert!(url.password().is_none());
                prop_assert!(url.port().is_none());
                prop_assert!(url.host_str().is_some_and(|h| SHORT_LINK_HOSTS.contains(&h)));
            }
            LinkTarget::Page(url) => {
                prop_assert_eq!(url.scheme(), "https");
                prop_assert!(url.username().is_empty());
                prop_assert!(url.password().is_none());
                prop_assert!(url.port().is_none());
                prop_assert!(url.host_str().is_some_and(|h| ALLOWED_PAGE_HOSTS.contains(&h)));
            }
            LinkTarget::Video(_) | LinkTarget::VideoComment(_, _) => {}
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn bvid_from_aid_round_trips_and_is_injective(
            a in 1u64..BVID_LIMIT,
            b in 1u64..BVID_LIMIT,
            overflow in BVID_LIMIT..=u64::MAX,
        ) {
            let bv_a = Bvid::from_aid(NonZeroU64::new(a).unwrap()).unwrap();
            let bv_b = Bvid::from_aid(NonZeroU64::new(b).unwrap()).unwrap();
            prop_assert_eq!(bv_a.as_str().len(), 12);
            prop_assert!(bv_a.as_str().starts_with("BV1"));
            let suffix = &bv_a.as_str()[2..];
            for prefix in ["BV", "bv", "Bv", "bV"] {
                prop_assert_eq!(Bvid::parse(&format!("{prefix}{suffix}")), Some(bv_a.clone()));
            }
            prop_assert_eq!(a == b, bv_a == bv_b);
            prop_assert_eq!(Bvid::from_aid(NonZeroU64::new(overflow).unwrap()), None);
        }

        #[test]
        fn video_favorite_and_comment_links_round_trip(
            video in video_link_strategy(),
            folder_id in 1u64..=u64::MAX,
            uid in 1u64..=u64::MAX,
            comment_id in 1u64..=u64::MAX,
            comment_root in prop::option::of(1u64..=u64::MAX),
            keyword in "[a-zA-Z0-9\u{4e00}-\u{9fff} ]{1,24}",
        ) {
            let video_url = video.to_url();
            prop_assert_eq!(VideoLink::parse(video_url.as_str()), Some(video.clone()));
            prop_assert_eq!(LinkTarget::parse(video_url.as_str()), Some(LinkTarget::Video(video)));

            let folder = FavoriteFolderLink(NonZeroU64::new(folder_id).unwrap());
            let folder_url = folder.to_url();
            prop_assert_eq!(FavoriteFolderLink::from_url(&folder_url), Some(folder));
            prop_assert_eq!(LinkTarget::from_web(folder_url.as_str()), Some(LinkTarget::Page(folder_url)));

            let uid = NonZeroU64::new(uid).unwrap();
            let home = LinkTarget::user_home(uid);
            prop_assert_eq!(SpaceLink::from_url(&home), Some(SpaceLink::home(uid)));

            let anchor = CommentAnchor {
                id: NonZeroU64::new(comment_id).unwrap(),
                root: comment_root.map(|r| NonZeroU64::new(r).unwrap()),
            };
            let anchored = anchor.url(&video_url);
            prop_assert_eq!(anchor.url(&anchored), anchored.clone());
            let expected = CommentAnchor {
                id: anchor.id,
                root: Some(anchor.root.unwrap_or(anchor.id)),
            };
            prop_assert_eq!(CommentAnchor::parse(&anchored), Some(expected));

            if !keyword.trim().is_empty() {
                let search = PageLink::search_url(&keyword);
                prop_assert_eq!(PageLink::from_url(&search), Some(PageLink::Search(keyword)));
            }
        }

        #[test]
        fn adversarial_links_enforce_scheme_host_and_app_url_boundaries(
            input in adversarial_link_strategy(),
        ) {
            if let Some(target) = LinkTarget::parse(&input) {
                assert_safe_target(&target)?;
            }
            if let Some(target) = LinkTarget::from_web(&input) {
                assert_safe_target(&target)?;
            }
            let app = LinkTarget::parse_app_url(&input);
            let valid_app_prefix = input
                .split_once("://")
                .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("bilibili"));
            let has_disallowed = input.bytes().any(|b| b.is_ascii_control() || b == b' ');
            if !valid_app_prefix || has_disallowed {
                prop_assert_eq!(app, None);
            } else if let Some(target) = app {
                assert_safe_target(&target)?;
            }
            if let Some((url, _)) = web_url(&input) {
                prop_assert!(matches!(url.scheme(), "http" | "https"));
                prop_assert!(url.port().is_none());
                prop_assert!(url.username().is_empty());
                prop_assert!(url.password().is_none());
            }
            let _ = VideoLink::parse(&input);
        }
    }
}
