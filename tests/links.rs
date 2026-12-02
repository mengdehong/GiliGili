use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use giligili::bilibili::{
    comments::Source,
    links::{Bvid, CommentAnchor, LinkTarget, SpaceLink, SpaceSection, VideoId, VideoLink},
};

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
    let anchor = CommentAnchor {
        id: reply,
        root: Some(root),
    };
    let video = VideoLink::parse("av123").unwrap();
    let target = LinkTarget::VideoComment(video.clone(), anchor);
    assert_eq!(
        LinkTarget::parse(anchor.url(&video.to_url()).as_str()),
        Some(target.clone())
    );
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
fn opens_notification_comment_links_at_the_selected_reply() {
    let root = NonZeroU64::new(700).unwrap();
    let reply = NonZeroU64::new(701).unwrap();
    let anchor = CommentAnchor {
        id: reply,
        root: Some(root),
    };
    assert_eq!(
        LinkTarget::parse("bilibili://comment/msg_fold/1/123/700/699/?anchor=701"),
        Some(LinkTarget::VideoComment(
            VideoLink::parse("av123").unwrap(),
            anchor
        )),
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
        let target = LinkTarget::parse(&format!(
            "http://space.bilibili.com/{uid}{path}/?from=search"
        ));
        let Some(LinkTarget::Page(url)) = target else {
            panic!("missing space link for {path}")
        };
        assert_eq!(SpaceLink::from_url(&url), Some(SpaceLink { uid, section }));
    }
    assert!(LinkTarget::parse("https://space.bilibili.com/123//").is_none());
    assert!(
        SpaceLink::from_url(
            &url::Url::parse("https://space.bilibili.com.evil/123/dynamic").unwrap()
        )
        .is_none()
    );
}

#[test]
fn parses_official_video_links_and_rebuilds_a_clean_share_url() {
    let input = "  //m.bilibili.com/video/bv1B7411m7LV/?p=3&start_progress=12501&t=30&spm_id_from=share#extra  ";
    let link = VideoLink::parse(input).unwrap();

    assert_eq!(link.id, VideoId::Bv(Bvid::parse("BV1B7411m7LV").unwrap()));
    assert_eq!(link.part, NonZeroU32::new(3));
    assert_eq!(link.start, Some(Duration::from_millis(12_501)));

    let url = link.to_url();
    assert_eq!(
        url.as_str(),
        "https://www.bilibili.com/video/BV1B7411m7LV?p=3&t=12.501"
    );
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
    let web = "https://www.bilibili.com/medialist/detail/ml12345678";
    for input in [web, "bilibili://medialist/detail/12345678"] {
        assert_eq!(
            LinkTarget::parse(input),
            Some(LinkTarget::Page(url::Url::parse(web).unwrap())),
            "{input}"
        );
    }
    assert!(LinkTarget::parse("https://www.bilibili.com/medialist/detail/ml0").is_none());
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
        (
            "https://www.bilibili.com/opus/123",
            "https://www.bilibili.com/opus/123",
        ),
        (
            "https://www.bilibili.com/read/cv123",
            "https://www.bilibili.com/read/cv123",
        ),
        (
            "【直播分享】 https://live.bilibili.com/123",
            "https://live.bilibili.com/123",
        ),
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
    assert_eq!(
        link.to_url().as_str(),
        "https://www.bilibili.com/video/av170001?p=2&t=30"
    );
    for (input, expected) in [
        (
            "bilibili://pgc/season/ep/123",
            "https://www.bilibili.com/bangumi/play/ep123",
        ),
        (
            "bilibili://cheese/season/839",
            "https://www.bilibili.com/cheese/play/ss839",
        ),
        (
            "https://www.bilibili.com/cheese/play/ep37314?t=23",
            "https://www.bilibili.com/cheese/play/ep37314?t=23",
        ),
        (
            "bilibili://article/123",
            "https://www.bilibili.com/read/cv123",
        ),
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
        assert_eq!(
            video.to_url().as_str(),
            "https://www.bilibili.com/video/av123"
        );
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

    for input in [
        "BV1B7411m7L",
        "BV1B7411m7LVX",
        "BV1B7411m7_V",
        "ＢV1B7411m7LV",
    ] {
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
    assert_eq!(
        link.to_url().as_str(),
        "https://www.bilibili.com/video/BV1B7411m7LV"
    );
}

#[test]
fn round_trips_the_full_duration_range() {
    let mut link = VideoLink::parse("av1").unwrap();
    for duration in [Duration::ZERO, Duration::from_nanos(1), Duration::MAX] {
        link.start = Some(duration);
        assert_eq!(VideoLink::parse(link.to_url().as_str()), Some(link.clone()));
    }
}
