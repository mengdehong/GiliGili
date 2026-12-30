use std::{
    collections::{BTreeMap, HashMap, HashSet},
    num::NonZeroU64,
    sync::Arc,
    time::Duration,
};

use app_core::{
    VideoPart,
    accounts::{Account, Buvid, Cookies, Identity, LoginMethod, Purpose, Session},
    article::{Article, ArticleBlock, ArticleImage, ArticleSource, ArticleSpan, TextKind, Toggle},
    comments::{
        Author as CommentAuthor, Comment, Emote, EmoteChoice, EmotePackage, EmoteSize,
        FanMedal as CommentMedal, Picture, Pin, ReplyPreview, Subject, SubjectKind, Vote as CommentVote,
    },
    danmaku::{
        AccountRule, Advanced, BlockRule, Coordinate, Danmaku, Layer, Mode as DanmakuMode, Trajectory,
        UserHash,
    },
    dynamics::{
        DynamicId, Media as DynamicMedia, MediaKind, Person, Post, Reservation, ReservationControl,
        ReservationToggle, Segment as DynamicSegment, Stats as DynamicStats, Topic, Vote as DynamicVote,
        VoteChoice,
    },
    favorites::{FavoriteResource, Folder, ResourceId},
    feed::RankCategory,
    history::{PlaybackSettings, ResumePoint, SearchHint, WatchPoint, WatchProgress},
    links::{LinkTarget, VideoId, VideoLink},
    list::Progress,
    live_browse::{LiveArea, LiveSubarea},
    live_events::{DanmakuMedal, DanmakuSender, LiveDanmaku, SuperChat},
    live_interaction::FanMedal as LiveFanMedal,
    messages::{
        ChatSettings, Conversation, ConversationId, Message, MessageAudience, MessageAudienceSetting,
        MessageBody, MessagePreference, MessageTarget, MessageToggle, NoticeActor, NoticeComment,
        NoticeKind, NoticeSubject, Notification, SystemNoticeSegment,
    },
    pgc::{FollowStatus, SeasonEpisode, SeasonKind},
    pgc_browse::{BrowseKind, FilmCategory},
    pgc_reviews::{OwnShortReview, Review, ReviewId, ReviewScore},
    segments::{
        Action as SegmentAction, Category as SegmentCategory, CommunitySegment, Interval, PgcKind,
        PgcSegment, SegmentSpec,
    },
    space::{
        UserLevel,
        account::{ProfileFields, Sex},
        relations::{FollowState, GroupId, Relationship},
    },
    video::{Relation, Vote as VideoVote},
};
use media_core::playback::PlayerOptions;

use crate::{
    DEMO_USER_MID, DEMO_USER_NAME,
    fixtures::{
        CommentThread, CreatorRecord, DemoState, LiveRoomRecord, RemoteHistoryEntry, SeasonRecord,
        VideoRecord, bvid_for_aid, cover_dimensions, cover_path, fixed_https_url, now_system,
        now_unix_secs, nz32, nz64, utc_at, video_path,
    },
};

struct VideoMetaSpec {
    aid: u64,
    cover_idx: usize,
    owner_uid: u64,
    title: &'static str,
    desc: &'static str,
    category: &'static str,
    rank: RankCategory,
    reason: Option<&'static str>,
    badge: Option<&'static str>,
    tags: &'static [&'static str],
    parts: &'static [(&'static str, u64)],
    collection: Option<(u64, &'static str)>,
    views: u64,
    danmaku: u64,
    likes: u64,
    coins: u64,
    favs: u64,
    shares: u64,
    extra_lines: &'static [&'static str],
}

const VIDEO_SPECS: &[VideoMetaSpec] = &[
    VideoMetaSpec {
        aid: 10001,
        cover_idx: 0,
        owner_uid: 720101,
        title: "从国际空间站看地球，24 秒飞过昼夜",
        desc: "镜头来自国际空间站（ISS）远征任务实拍延时：从阳光照亮的云层与弧形地平线出发，掠过突尼斯与西西里岛，穿过东亚沿海璀璨的城市灯火，最终遇见南极洲地平线上方跃动的绿色极光。",
        category: "知识",
        rank: RankCategory::Knowledge,
        reason: Some("百万点赞 · 精选延时"),
        badge: None,
        tags: &["国际空间站", "地球延时", "天文地理", "极光", "科普纪录"],
        parts: &[
            ("空间站全航段：24 秒飞过昼夜", 24),
            ("地中海与意大利海岸线延时", 24),
            ("东亚城市夜光与南极光带", 24),
        ],
        collection: Some((9001, "近地轨道地球影像合集")),
        views: 1_284_600,
        danmaku: 18_420,
        likes: 156_800,
        coins: 89_300,
        favs: 112_400,
        shares: 24_900,
        extra_lines: &[
            "居然能看到地球的弧度",
            "原来西西里岛在这里",
            "能找到上海和长三角的灯光吗？",
            "绿色的南极光光带太震撼了",
            "400 公里高空的视角真的治愈",
        ],
    },
    VideoMetaSpec {
        aid: 10002,
        cover_idx: 1,
        owner_uid: 720102,
        title: "赤狐的耳朵为什么总在转？",
        desc: "在北方林地的冬末清晨跟踪拍摄野生赤狐：它的一对耳廓能独立旋转近 150 度，精准定位积雪下方三十厘米田鼠的细微动静。",
        category: "动物",
        rank: RankCategory::Animal,
        reason: Some("自然科普精选"),
        badge: None,
        tags: &["野生动物", "赤狐", "自然观察", "动物行为学"],
        parts: &[("正片：林地里的听声辨位高手", 24)],
        collection: Some((9002, "山野自然观察手记")),
        views: 486_200,
        danmaku: 4_390,
        likes: 52_100,
        coins: 19_800,
        favs: 31_400,
        shares: 6_200,
        extra_lines: &[
            "小耳朵像雷达一样左右转",
            "毛茸茸的大尾巴太可爱了",
            "雪地定位精度堪比声呐",
            "眼神好清澈！",
        ],
    },
    VideoMetaSpec {
        aid: 10003,
        cover_idx: 2,
        owner_uid: 720103,
        title: "东京湾日落前，等一架飞机经过",
        desc: "架好长焦三脚架守候在若洲海滨公园：夕阳把东京门户大桥染成琥珀色，羽田机场起降的航迹恰好穿过桁架与海面之间。",
        category: "科技",
        rank: RankCategory::Tech,
        reason: Some("高赞摄影手记"),
        badge: None,
        tags: &["长焦摄影", "东京湾", "日落延时", "航空摄影"],
        parts: &[("机位勘景与日落方位计算", 24), ("实拍原片与色调曲线解析", 24)],
        collection: Some((9003, "铁道与海岸线影像集")),
        views: 319_500,
        danmaku: 2_810,
        likes: 34_700,
        coins: 14_200,
        favs: 26_900,
        shares: 3_850,
        extra_lines: &["这个金色时刻的光线绝了", "构图强迫症极度舒适", "长焦压缩感太有电影味了"],
    },
    VideoMetaSpec {
        aid: 10004,
        cover_idx: 3,
        owner_uid: 720104,
        title: "叉烧和溏心蛋，一碗味噌拉面怎么做",
        desc: "家庭厨房也能复刻的浓郁札幌风味味噌拉面：低温慢煮梅花肉叉烧、六分半钟酱油渍溏心蛋，加上白味噌与赤味噌黄金配比汤底。",
        category: "美食",
        rank: RankCategory::Food,
        reason: Some("深夜食堂高分食谱"),
        badge: None,
        tags: &["拉面", "溏心蛋", "家庭料理", "深夜食堂"],
        parts: &[("P1 汤底熬制与双味噌调配", 24), ("P2 喷枪炙烤叉烧与六分半溏心蛋", 24)],
        collection: None,
        views: 742_900,
        danmaku: 9_640,
        likes: 88_500,
        coins: 46_100,
        favs: 97_200,
        shares: 15_400,
        extra_lines: &[
            "大半夜点进来是我的错",
            "溏心蛋切开的瞬间流心太犯规了",
            "已经记好六分半钟配方！",
            "隔着屏幕都闻到炙烤叉烧香了",
        ],
    },
    VideoMetaSpec {
        aid: 10005,
        cover_idx: 4,
        owner_uid: 720105,
        title: "沿着溪流，走到冰岛高地的瀑布前",
        desc: "徒步穿越玄武岩峡谷与苔原溪流，在没有游客的清晨抵达冰岛内陆高地瀑布，收录原生态水声与风声。",
        category: "纪录片",
        rank: RankCategory::Documentary,
        reason: Some("沉浸式徒步风光"),
        badge: None,
        tags: &["冰岛", "徒步旅行", "风光摄影", "白噪音"],
        parts: &[("冰岛高地峡谷徒步全记录", 24)],
        collection: None,
        views: 528_000,
        danmaku: 5_120,
        likes: 61_300,
        coins: 28_400,
        favs: 44_700,
        shares: 7_900,
        extra_lines: &[
            "戴上耳机听水声太治愈了",
            "玄武岩柱状节理好像外星球",
            "壁纸级画面，帧帧能截图",
        ],
    },
    VideoMetaSpec {
        aid: 10006,
        cover_idx: 5,
        owner_uid: 720103,
        title: "京都梅小路车库里的嵯峨野小火车",
        desc: "探访京都铁道博物馆与梅小路扇形车库，近距离观察经典的嵯峨野观光铁道DE10型牵引机车与复古车厢细节。",
        category: "生活",
        rank: RankCategory::All,
        reason: Some("铁道迷必看"),
        badge: None,
        tags: &["铁道", "京都", "嵯峨野小火车", "机械美学"],
        parts: &[("梅小路车库机车巡礼", 24)],
        collection: Some((9003, "铁道与海岸线影像集")),
        views: 214_800,
        danmaku: 2_450,
        likes: 21_900,
        coins: 8_700,
        favs: 15_300,
        shares: 2_600,
        extra_lines: &[
            "红黄配色的涂装太经典了",
            "铁道迷狂喜！扇形车库保存得真好",
            "秋天坐这趟车看保津峡红叶绝美",
        ],
    },
    VideoMetaSpec {
        aid: 10007,
        cover_idx: 6,
        owner_uid: 720106,
        title: "今天的猫又睡在窗边了",
        desc: "午后三点的阳光刚好落在木质窗台，记录橘白小猫晒着太阳打盹的安静下午。",
        category: "动物",
        rank: RankCategory::Animal,
        reason: Some("今日份云吸猫"),
        badge: None,
        tags: &["猫咪", "治愈日常", "午后阳光", "萌宠"],
        parts: &[("窗边午睡实录", 24)],
        collection: None,
        views: 639_400,
        danmaku: 7_830,
        likes: 94_200,
        coins: 33_500,
        favs: 52_600,
        shares: 19_100,
        extra_lines: &["小胡须在阳光下发光！", "晒得暖洋洋的我也困了", "呼吸起伏好安静好治愈"],
    },
    VideoMetaSpec {
        aid: 10008,
        cover_idx: 7,
        owner_uid: 720106,
        title: "巴黎散步｜傍晚六点的蒙马特街区",
        desc: "第一视角城市漫步（Citywalk）：从圣心堂石阶一路走向小丘广场与石板坡道，记录蓝调时刻街角暖黄的咖啡馆灯光。",
        category: "时尚",
        rank: RankCategory::Fashion,
        reason: Some("蓝调时刻街景漫游"),
        badge: None,
        tags: &["城市漫游", "巴黎", "街拍", "蓝调时刻"],
        parts: &[("蒙马特石板路傍晚漫步", 24)],
        collection: None,
        views: 278_300,
        danmaku: 1_960,
        likes: 29_400,
        coins: 11_300,
        favs: 23_800,
        shares: 4_100,
        extra_lines: &["蓝调时刻配暖黄路灯永远的神", "石板路的反光质感太棒了", "足不出户云逛街"],
    },
    VideoMetaSpec {
        aid: 10009,
        cover_idx: 8,
        owner_uid: 720104,
        title: "练习了三个月，终于能拉出树叶了",
        desc: "家用半自动咖啡机拉花进阶记录：从打发丝滑绵密的全脂奶泡开始，拆解融合高度、注入流量与手腕摆动节奏。",
        category: "美食",
        rank: RankCategory::Food,
        reason: Some("咖啡入门实用干货"),
        badge: None,
        tags: &["咖啡拉花", "拿铁", "手冲与浓缩", "生活手记"],
        parts: &[("奶泡打发角度与温度控制", 24), ("树叶拉花慢动作手部拆解", 24)],
        collection: None,
        views: 391_700,
        danmaku: 3_520,
        likes: 43_800,
        coins: 18_900,
        favs: 38_600,
        shares: 5_300,
        extra_lines: &[
            "纹路好清晰！奶泡光泽感满分",
            "练了半年还是大蒜的过来取经了",
            "收尾一提太丝滑了",
        ],
    },
    VideoMetaSpec {
        aid: 10010,
        cover_idx: 9,
        owner_uid: 720105,
        title: "雪山上的第一束光是怎么拍的？",
        desc: "零下十五度凌晨四点出发登顶观景台，讲解日照金山的曝光包围策略、高反差动态范围控制与低温电池保温技巧。",
        category: "科技",
        rank: RankCategory::Tech,
        reason: Some("风光摄影实战教程"),
        badge: None,
        tags: &["日照金山", "雪山摄影", "相机教程", "户外风光"],
        parts: &[("雪山晨光拍摄全流程", 24)],
        collection: Some((9001, "近地轨道地球影像合集")),
        views: 452_100,
        danmaku: 3_940,
        likes: 51_600,
        coins: 24_700,
        favs: 46_200,
        shares: 6_800,
        extra_lines: &[
            "见者好运！日照金山太壮观了",
            "高光和暗部细节保留得真稳",
            "凌晨四点爬山的毅力瑞思拜",
        ],
    },
    VideoMetaSpec {
        aid: 10011,
        cover_idx: 10,
        owner_uid: 720103,
        title: "用一条乡间铁轨，讲清楚一点透视",
        desc: "摄影构图基础第一课：利用平行铁轨向远方汇聚的消失点，直观理解焦距、机位高度与画面纵深感的关系。",
        category: "知识",
        rank: RankCategory::Knowledge,
        reason: Some("零基础摄影必修"),
        badge: None,
        tags: &["摄影构图", "一点透视", "相机入门", "审美提升"],
        parts: &[("消失点与视线引导", 24), ("不同焦段下的透视对比", 24)],
        collection: Some((9003, "铁道与海岸线影像集")),
        views: 816_400,
        danmaku: 6_280,
        likes: 92_300,
        coins: 54_100,
        favs: 108_500,
        shares: 17_200,
        extra_lines: &[
            "三分钟讲懂了以前看书半天没懂的透视",
            "引导线构图教科书级示范",
            "已收藏，周末出去扫街试试",
        ],
    },
    VideoMetaSpec {
        aid: 10012,
        cover_idx: 11,
        owner_uid: 720102,
        title: "跟着一只熊蜂，看看花粉去了哪里",
        desc: "百微镜头下的春季花园：放大观察熊蜂绒毛沾满金色花粉、在橙色花瓣间振动授粉的奇妙微观世界。",
        category: "知识",
        rank: RankCategory::Knowledge,
        reason: Some("微观自然奇观"),
        badge: None,
        tags: &["微距摄影", "昆虫观察", "熊蜂", "自然科普"],
        parts: &[("百微镜头下的授粉时刻", 24)],
        collection: Some((9002, "山野自然观察手记")),
        views: 342_600,
        danmaku: 2_980,
        likes: 39_100,
        coins: 15_600,
        favs: 24_300,
        shares: 4_500,
        extra_lines: &[
            "腿上的花粉篮装得满满当当",
            "微距镜头下的绒毛根根分明",
            "勤劳的小胖蜂太可爱了",
        ],
    },
    VideoMetaSpec {
        aid: 10013,
        cover_idx: 12,
        owner_uid: 720102,
        title: "清晨五点，湖边的鸟已经醒了",
        desc: "薄雾还未散尽的湿地湖畔，同期声收录晨光破晓时的水鸟鸣唱与水面涟漪。",
        category: "音乐",
        rank: RankCategory::Music,
        reason: Some("清晨自然白噪音"),
        badge: None,
        tags: &["森林白噪音", "观鸟", "日出晨雾", "助眠放松"],
        parts: &[("破晓湿地同期声记录", 24)],
        collection: Some((9002, "山野自然观察手记")),
        views: 264_900,
        danmaku: 2_140,
        likes: 31_200,
        coins: 12_400,
        favs: 29_700,
        shares: 3_400,
        extra_lines: &[
            "写代码的时候当背景音太舒服了",
            "晨雾和水面金光像油画一样",
            "心一下子静下来了",
        ],
    },
    VideoMetaSpec {
        aid: 10014,
        cover_idx: 13,
        owner_uid: 720106,
        title: "城市夜景拍摄，如何留下车灯的轨迹",
        desc: "天桥机位慢门实战：ND减光镜选择、4秒至8秒快门速度测试，拍出红白交织的丝滑城市车流光轨。",
        category: "科技",
        rank: RankCategory::Tech,
        reason: Some("夜景长曝光指南"),
        badge: None,
        tags: &["长曝光", "城市夜景", "车轨摄影", "后期调色"],
        parts: &[("慢门车流光轨拍摄技巧", 24)],
        collection: None,
        views: 375_200,
        danmaku: 3_190,
        likes: 41_500,
        coins: 17_800,
        favs: 36_400,
        shares: 4_900,
        extra_lines: &[
            "红白车灯拉丝质感绝了",
            "原来快门控制在 6 秒刚刚好",
            "三脚架已经准备好了！",
        ],
    },
    VideoMetaSpec {
        aid: 10015,
        cover_idx: 14,
        owner_uid: 720102,
        title: "阳台上的月季又开了",
        desc: "记录南向小阳台三盆灌木月季从春剪、催芽到满枝盛放的四十天生长延时，附有机追肥与病虫害预防心得。",
        category: "生活",
        rank: RankCategory::All,
        reason: Some("阳台园艺热门"),
        badge: None,
        tags: &["阳台园艺", "月季", "植物延时", "生活美学"],
        parts: &[("四十天开花延时与养护笔记", 24)],
        collection: Some((9002, "山野自然观察手记")),
        views: 298_700,
        danmaku: 2_670,
        likes: 35_900,
        coins: 13_900,
        favs: 27_500,
        shares: 3_700,
        extra_lines: &[
            "花瓣层层舒展的延时太美了",
            "连小蜜蜂都吸引过来了",
            "养花人看不得这个，立马想加盆",
        ],
    },
    VideoMetaSpec {
        aid: 10016,
        cover_idx: 15,
        owner_uid: 720103,
        title: "在海边等太阳落下，听一会儿浪声",
        desc: "什么都不想的傍晚海滩：看夕阳一点点沉入海平线，潮水漫过细沙，留给忙碌一天的你二十四秒放空时间。",
        category: "纪录片",
        rank: RankCategory::Documentary,
        reason: Some("晚安治愈精选"),
        badge: None,
        tags: &["海浪声", "海边日落", "治愈风景", "放空时刻"],
        parts: &[("日落海浪同期声", 24)],
        collection: Some((9003, "铁道与海岸线影像集")),
        views: 912_500,
        danmaku: 11_300,
        likes: 118_400,
        coins: 52_600,
        favs: 89_100,
        shares: 21_500,
        extra_lines: &[
            "敬所有热爱生活的人",
            "听着海浪声一整天的疲惫都没了",
            "下次一定去海边看一次日落",
            "晚安，陌生人",
        ],
    },
];

pub(crate) fn build_initial_state(media_base_url: &str, signed_in: bool) -> DemoState {
    let base = media_base_url.trim_end_matches('/').to_owned();
    let demo_mid = nz64(DEMO_USER_MID);
    #[expect(clippy::expect_used, reason = "fixed valid demo cookie header")]
    let cookies = Cookies::parse(
        "SESSDATA=demo_session_offline; bili_jct=demo_csrf_token; DedeUserID=720001; sid=demosid1",
    )
    .expect("valid demo cookies");
    let demo_session = Session::new(
        Account {
            mid: demo_mid,
            name: String::from(DEMO_USER_NAME),
            method: LoginMethod::Cookie,
        },
        cookies,
        Some(String::from("demo_access_key")),
    );
    let default_buvid = Buvid::parse("DEMO-GILIGILI-WEB-BUVID3")
        .and_then(|b| b.with_guest("DEMO-BUVID4-WEB", Some(1_767_000_000), 1_767_000_000));
    let mut buvids = Vec::new();
    if let Some(b) = default_buvid {
        buvids.push((Identity::Guest, b.clone()));
        buvids.push((Identity::Saved(demo_mid), b));
    }

    let saved_accounts = if signed_in {
        vec![demo_session.clone()]
    } else {
        Vec::new()
    };
    let active_identity = if signed_in {
        Identity::Saved(demo_mid)
    } else {
        Identity::Guest
    };
    let mut selected_identities = HashMap::new();
    for purpose in Purpose::ALL {
        selected_identities.insert(purpose, active_identity);
    }

    let creators = build_creators(&base, demo_mid);
    let mut relationships = BTreeMap::new();
    for uid_num in [720101_u64, 720102, 720103, 720104] {
        relationships.insert(
            nz64(uid_num),
            Relationship {
                state: FollowState::Following,
                special: uid_num == 720101,
                followed_at: Some(1_760_000_000),
                groups: if uid_num == 720101 {
                    vec![GroupId::SPECIAL]
                } else {
                    vec![GroupId::DEFAULT]
                },
            },
        );
    }

    let videos = build_videos(&base, &creators);
    let mut video_relations = HashMap::new();
    video_relations.insert(
        nz64(10001),
        Relation {
            vote: VideoVote::Like,
            coins: 2,
            favorited: true,
            season_favored: None,
        },
    );
    video_relations.insert(
        nz64(10004),
        Relation {
            vote: VideoVote::Like,
            coins: 1,
            favorited: true,
            season_favored: None,
        },
    );

    let (folders, folder_resources) = build_favorites(&base, demo_mid, &videos);
    let watch_later = vec![nz64(10003), nz64(10005), nz64(10010), nz64(10014)];
    let now_secs = now_unix_secs();
    let remote_history = vec![
        RemoteHistoryEntry {
            bvid: bvid_for_aid(nz64(10001)),
            aid: nz64(10001),
            cid: nz64(100011),
            part: nz32(1),
            viewed_at: now_secs.saturating_sub(600),
            progress: Progress::Elapsed(Duration::from_secs(12)),
            season_id: None,
            episode_id: None,
        },
        RemoteHistoryEntry {
            bvid: bvid_for_aid(nz64(10004)),
            aid: nz64(10004),
            cid: nz64(100041),
            part: nz32(1),
            viewed_at: now_secs.saturating_sub(3600),
            progress: Progress::Completed,
            season_id: None,
            episode_id: None,
        },
        RemoteHistoryEntry {
            bvid: bvid_for_aid(nz64(10011)),
            aid: nz64(10011),
            cid: nz64(100111),
            part: nz32(1),
            viewed_at: now_secs.saturating_sub(7200),
            progress: Progress::Elapsed(Duration::from_secs(8)),
            season_id: None,
            episode_id: None,
        },
    ];

    let mut local_resumes = HashMap::new();
    local_resumes.insert(
        bvid_for_aid(nz64(10001)),
        ResumePoint {
            cid: nz64(100011),
            part: nz32(1),
            position: Duration::from_secs(12),
        },
    );
    let mut account_resumes = HashMap::new();
    account_resumes.insert(
        (demo_mid, bvid_for_aid(nz64(10001))),
        (
            Some((nz64(100011), nz32(1), WatchProgress::At(Duration::from_secs(12)))),
            Some(WatchPoint {
                cid: nz64(100011),
                progress: WatchProgress::At(Duration::from_secs(12)),
            }),
        ),
    );

    let seasons = build_seasons(&base, &videos);
    let mut season_follows = BTreeMap::new();
    season_follows.insert(nz64(28001), FollowStatus::Watching);
    season_follows.insert(nz64(28002), FollowStatus::Plan);
    season_follows.insert(nz64(28004), FollowStatus::Watching);
    season_follows.insert(nz64(28005), FollowStatus::Finished);

    let mut own_short_reviews = BTreeMap::new();
    own_short_reviews.insert(
        nz64(38001),
        OwnShortReview {
            id: ReviewId(nz64(81001)),
            score: Some(ReviewScore::Five),
            content: String::from("空间站实拍地球弧度与南极光那一幕真是年度最震撼纪录短片！"),
        },
    );

    let (dynamics, dynamic_votes, topics, articles) =
        build_dynamics_and_articles(&base, &creators, &videos);
    let (comments, emote_packages) =
        build_comments_and_emotes(&base, &creators, &videos, &dynamics, &articles);
    let community_segments = build_community_segments(&videos);
    let (live_areas, live_rooms, live_medals) = build_live(&base, &creators);
    let (conversations, chat_settings, chat_messages, notifications, message_preferences) =
        build_messages(&base, demo_mid, &creators, &videos);

    let mut search_hints_visible = BTreeMap::new();
    for hint in SearchHint::ALL {
        search_hints_visible.insert(hint, true);
    }

    DemoState {
        media_base_url: base.clone(),
        network_prefs: app_core::NetworkPrefs::default(),
        cache_max_bytes: 256 * 1024 * 1024,
        persist_enabled: true,
        cache_generation: 1,
        next_id: 900_000,
        demo_session,
        saved_accounts,
        selected_identities,
        buvids,
        creators,
        relationships,
        follow_groups: vec![
            (GroupId::SPECIAL, String::from("特别关注")),
            (GroupId::DEFAULT, String::from("默认分组")),
            (GroupId(101), String::from("自然与天文")),
            (GroupId(102), String::from("摄影与美食")),
        ],
        profile_fields: ProfileFields {
            uname: String::from(DEMO_USER_NAME),
            sign: Some(String::from("记录海岸线、星空与日常光影 · GiliGili 离线演示账号")),
            birthday: Some(String::from("06-21")),
            sex: Sex::Private,
        },
        profile_avatar: cover_path(&base, 15),
        coin_balance: 128.0,
        privacy_settings: DemoState::build_privacy_defaults(),
        login_devices: vec![(
            String::from("GiliGili Web Playground"),
            true,
            String::from("刚刚"),
            String::from("Web 浏览器演示环境"),
        )],
        login_records: vec![(
            String::from("127.0.0.1"),
            String::from("2026-12-30 12:00"),
            String::from("本地离线演示"),
        )],
        coin_records: vec![
            (
                String::from("2026-12-30 09:00"),
                String::from("+1.0"),
                String::from("每日登录奖励"),
            ),
            (
                String::from("2026-12-29 21:15"),
                String::from("-2.0"),
                String::from("给《从国际空间站看地球，24 秒飞过昼夜》投币"),
            ),
        ],
        exp_records: vec![(
            String::from("2026-12-30 09:00"),
            String::from("+5"),
            String::from("观看视频奖励"),
        )],
        videos,
        video_relations,
        disliked_aids: HashSet::new(),
        folders,
        folder_resources,
        subscribed_folders: HashSet::new(),
        subscribed_seasons: HashSet::from([nz64(9001)]),
        watch_later,
        remote_history,
        history_paused: false,
        local_resumes,
        account_resumes,
        review_watches: HashMap::new(),
        season_entries: HashMap::new(),
        watched_coverages: Vec::new(),
        player_options: PlayerOptions::default(),
        playback_settings: PlaybackSettings::default(),
        search_history: vec![
            String::from("空间站"),
            String::from("拉面"),
            String::from("冰岛瀑布"),
            String::from("一点透视"),
        ],
        search_recording: true,
        search_hints_visible,
        search_blocked_uids: HashSet::new(),
        blocked_authors: BTreeMap::new(),
        sent_comments: HashMap::new(),
        deleted_messages: HashMap::new(),
        seasons,
        season_follows,
        own_short_reviews,
        dynamics,
        dynamic_votes,
        topics,
        articles,
        comments,
        emote_packages,
        extra_danmaku: HashMap::new(),
        liked_danmaku: HashSet::new(),
        recalled_danmaku: HashSet::new(),
        danmaku_rules: vec![AccountRule {
            id: Some(nz64(1)),
            value: BlockRule::Keyword(String::from("剧透警告示例")),
        }],
        community_segments,
        live_areas,
        live_rooms,
        live_subscribers: HashMap::new(),
        live_medals,
        live_medal_hide_profile: false,
        live_medal_only_wearing: false,
        live_shield_keywords: Vec::new(),
        live_shield_users: Vec::new(),
        conversations,
        chat_settings,
        chat_messages,
        notifications,
        message_preferences,
        message_keywords: Vec::new(),
    }
}

struct CreatorSpec {
    uid_num: u64,
    name: &'static str,
    avatar_idx: usize,
    banner_idx: usize,
    bio: &'static str,
    lvl: u8,
    vip: bool,
    verified: bool,
    following: u64,
    followers: u64,
    room: Option<u64>,
    medal: &'static str,
    mlvl: u32,
}

fn build_creators(base: &str, demo_mid: NonZeroU64) -> BTreeMap<NonZeroU64, CreatorRecord> {
    let entries: &[CreatorSpec] = &[
        CreatorSpec {
            uid_num: DEMO_USER_MID,
            name: DEMO_USER_NAME,
            avatar_idx: 15,
            banner_idx: 0,
            bio: "记录海岸线、星空与日常光影 · GiliGili 离线演示账号",
            lvl: 6,
            vip: true,
            verified: false,
            following: 24,
            followers: 1_280,
            room: None,
            medal: "观测员",
            mlvl: 12,
        },
        CreatorSpec {
            uid_num: 720101,
            name: "近地轨道观测站",
            avatar_idx: 0,
            banner_idx: 9,
            bio: "分享航天遥感、空间站地球延时与天文地理科普。",
            lvl: 6,
            vip: true,
            verified: true,
            following: 42,
            followers: 684_000,
            room: Some(5001),
            medal: "轨道舱",
            mlvl: 24,
        },
        CreatorSpec {
            uid_num: 720102,
            name: "山野自然志",
            avatar_idx: 1,
            banner_idx: 12,
            bio: "野生动物跟踪观察、微距昆虫与山林湿地同期声。",
            lvl: 6,
            vip: true,
            verified: true,
            following: 65,
            followers: 392_000,
            room: Some(5002),
            medal: "山野客",
            mlvl: 18,
        },
        CreatorSpec {
            uid_num: 720103,
            name: "铁道与海岸线",
            avatar_idx: 5,
            banner_idx: 2,
            bio: "慢火车旅行、海岸线日落与零基础摄影构图课。",
            lvl: 6,
            vip: true,
            verified: true,
            following: 51,
            followers: 518_000,
            room: Some(5003),
            medal: "海风号",
            mlvl: 21,
        },
        CreatorSpec {
            uid_num: 720104,
            name: "深夜食堂手记",
            avatar_idx: 3,
            banner_idx: 8,
            bio: "认真做好每一碗热汤面与每一杯日常手冲拿铁。",
            lvl: 5,
            vip: true,
            verified: false,
            following: 38,
            followers: 446_000,
            room: Some(5004),
            medal: "暖汤派",
            mlvl: 15,
        },
        CreatorSpec {
            uid_num: 720105,
            name: "极地行者阿岚",
            avatar_idx: 4,
            banner_idx: 9,
            bio: "冰岛高地、雪山晨光与极寒户外风光摄影手记。",
            lvl: 6,
            vip: false,
            verified: true,
            following: 29,
            followers: 315_000,
            room: Some(5005),
            medal: "极光团",
            mlvl: 16,
        },
        CreatorSpec {
            uid_num: 720106,
            name: "街角胶片馆",
            avatar_idx: 7,
            banner_idx: 13,
            bio: "城市蓝调时刻漫步、慢门夜景与窗边猫咪日常。",
            lvl: 5,
            vip: false,
            verified: false,
            following: 84,
            followers: 274_000,
            room: Some(5006),
            medal: "胶片匣",
            mlvl: 11,
        },
    ];

    let mut map = BTreeMap::new();
    for spec in entries {
        let uid = if spec.uid_num == DEMO_USER_MID {
            demo_mid
        } else {
            nz64(spec.uid_num)
        };
        map.insert(
            uid,
            CreatorRecord {
                uid,
                name: String::from(spec.name),
                avatar: cover_path(base, spec.avatar_idx),
                banner: cover_path(base, spec.banner_idx),
                bio: String::from(spec.bio),
                level: UserLevel::new(spec.lvl, spec.lvl == 6 && spec.verified),
                vip: spec.vip,
                verified: spec.verified,
                following_count: spec.following,
                followers_count: spec.followers,
                room_id: spec.room.map(nz64),
                medal_name: String::from(spec.medal),
                medal_level: spec.mlvl,
            },
        );
    }
    map
}

fn build_videos(base: &str, creators: &BTreeMap<NonZeroU64, CreatorRecord>) -> Vec<VideoRecord> {
    let base_epoch = 1_766_800_000_u64;
    let mut list = Vec::with_capacity(VIDEO_SPECS.len());
    for (idx, spec) in VIDEO_SPECS.iter().enumerate() {
        let aid = nz64(spec.aid);
        let bvid = bvid_for_aid(aid);
        let owner_id = nz64(spec.owner_uid);
        let (owner_name, owner_avatar) = creators
            .get(&owner_id)
            .map(|c| (c.name.clone(), c.avatar.clone()))
            .unwrap_or_else(|| (String::from("观测员"), cover_path(base, 0)));
        let parts: Vec<VideoPart> = spec
            .parts
            .iter()
            .enumerate()
            .map(|(p_idx, &(p_title, secs))| VideoPart {
                number: nz32(u32::try_from(p_idx + 1).unwrap_or(1)),
                cid: nz64(spec.aid * 10 + u64::try_from(p_idx + 1).unwrap_or(1)),
                title: String::from(p_title),
                duration: Some(Duration::from_secs(secs)),
            })
            .collect();
        let tags = spec
            .tags
            .iter()
            .enumerate()
            .map(|(t_idx, &tag)| {
                (
                    nz64(spec.aid * 100 + u64::try_from(t_idx + 1).unwrap_or(1)),
                    String::from(tag),
                )
            })
            .collect();
        let chapters = vec![
            (0.0, 6.0, String::from("空间站的窗外")),
            (6.0, 12.0, String::from("飞越地中海")),
            (12.0, 18.0, String::from("亚洲城市夜景")),
            (18.0, 24.0, String::from("南半球的极光")),
        ];
        let subtitles_zh = vec![
            (0, 3_000, String::from("从空间站俯瞰，云层下露出陆地。")),
            (3_000, 6_000, String::from("视野的尽头，是弧形的地平线。")),
            (6_000, 9_000, String::from("从突尼斯海岸向东北飞行。")),
            (9_000, 12_000, String::from("越过西西里岛，前方是意大利。")),
            (12_000, 15_000, String::from("这是夜晚的中国东部。")),
            (15_000, 18_000, String::from("沿海城市的灯光连成了一片。")),
            (18_000, 21_000, String::from("空间站的镜头朝向南极洲。")),
            (21_000, 24_000, String::from("地平线上方，那抹绿色是南极光。")),
        ];
        let subtitles_en = vec![
            (
                0,
                6_000,
                String::from("Looking down from the ISS as continents appear beneath the clouds."),
            ),
            (
                6_000,
                12_000,
                String::from("Flying northeast from Tunisia across Sicily toward Italy."),
            ),
            (
                12_000,
                18_000,
                String::from("Nighttime city lights linked together along eastern Asia."),
            ),
            (
                18_000,
                24_000,
                String::from("Aurora Australis glowing green above the southern horizon."),
            ),
        ];
        let base_danmaku = build_video_danmaku(spec.aid, spec.title, spec.extra_lines);
        let notes = vec![(
            nz64(spec.aid * 10 + 9),
            owner_name.clone(),
            format!(
                "《{}》分镜时间轴与机位参数整理：00:00 窗外云层 → 00:06 地中海 → 00:12 城市夜光 → 00:18 极光收尾。",
                spec.title
            ),
            String::from("2026-12-28"),
        )];

        list.push(VideoRecord {
            aid,
            bvid,
            title: String::from(spec.title),
            description: String::from(spec.desc),
            cover: cover_path(base, spec.cover_idx),
            owner_id,
            owner_name,
            owner_avatar,
            published_at: base_epoch.saturating_sub(u64::try_from(idx).unwrap_or(0) * 21_600),
            category: String::from(spec.category),
            rank_category: spec.rank,
            reason: spec.reason.map(String::from),
            badge: spec.badge.map(String::from),
            tags,
            parts,
            collection_id: spec.collection.map(|(id, _)| nz64(id)),
            collection_title: spec.collection.map(|(_, t)| String::from(t)),
            views: spec.views,
            danmaku_count: spec.danmaku,
            replies_count: 18 + u64::try_from(idx).unwrap_or(0) * 3,
            favorites_count: spec.favs,
            coins_count: spec.coins,
            shares_count: spec.shares,
            likes_count: spec.likes,
            chapters,
            notes,
            subtitles_zh,
            subtitles_en,
            base_danmaku,
        });
    }
    list
}

fn build_video_danmaku(aid: u64, title: &str, custom_lines: &[&str]) -> Vec<Danmaku> {
    let base_id = aid * 1_000;
    let mut items = Vec::new();
    let presets: &[(u64, DanmakuMode, u32, bool, &str)] = &[
        (600, DanmakuMode::Scroll, 0xFFFFFF, false, "前排打卡！画质好清晰"),
        (1_400, DanmakuMode::Top, 0xFFE15D, false, "建议开启弹幕与字幕食用"),
        (2_500, DanmakuMode::Scroll, 0xFFFFFF, false, "居然能看到地球的弧度"),
        (4_200, DanmakuMode::Scroll, 0x7FE7FF, true, "地平线的蓝色大气层好美"),
        (6_300, DanmakuMode::Top, 0x98F5B1, false, "前方飞越地中海与西西里岛"),
        (8_100, DanmakuMode::Scroll, 0xFFFFFF, false, "原来西西里岛在这里"),
        (
            10_500,
            DanmakuMode::Bottom,
            0xFFD6A5,
            false,
            "靴子形状的意大利半岛一下就认出来了",
        ),
        (12_400, DanmakuMode::Top, 0xFFB3C6, false, "高能预警：亚洲沿海城市夜景！"),
        (14_200, DanmakuMode::Scroll, 0xFFFFFF, false, "能找到上海和长三角吗？"),
        (16_500, DanmakuMode::Scroll, 0xFFE15D, true, "万家灯火连成一片太浪漫了"),
        (18_400, DanmakuMode::Top, 0x72EFDD, false, "南半球极光出现了！！"),
        (20_100, DanmakuMode::Scroll, 0x80FFDB, true, "绿色的光带好清楚"),
        (22_200, DanmakuMode::Bottom, 0xFFFFFF, false, "下次一定！完结撒花"),
    ];

    for (i, &(ms, mode, color, colorful, text)) in presets.iter().enumerate() {
        items.push(Danmaku {
            id: nz64(base_id + u64::try_from(i + 1).unwrap_or(1)),
            position: Duration::from_millis(ms),
            mode,
            font_size: nz32(25).into(),
            color,
            colorful,
            likes: 24 + u64::try_from(i * 7).unwrap_or(0),
            user_hash: Some(UserHash::from_uid(nz64(720101 + u64::try_from(i % 6).unwrap_or(0)))),
            text: String::from(text),
            advanced: None,
            picture: None,
            weight: 8,
        });
    }

    for (j, &line) in custom_lines.iter().enumerate() {
        let ms = 1_800 + u64::try_from(j).unwrap_or(0) * 4_500;
        items.push(Danmaku {
            id: nz64(base_id + 100 + u64::try_from(j + 1).unwrap_or(1)),
            position: Duration::from_millis(ms.min(23_000)),
            mode: DanmakuMode::Scroll,
            font_size: Some(nz32(25)),
            color: if j % 2 == 0 { 0xFFFFFF } else { 0xA8E6CF },
            colorful: j % 3 == 0,
            likes: 48 + u64::try_from(j * 11).unwrap_or(0),
            user_hash: Some(UserHash::from_uid(nz64(DEMO_USER_MID))),
            text: String::from(line),
            advanced: None,
            picture: None,
            weight: 9,
        });
    }

    items.push(Danmaku {
        id: nz64(base_id + 900),
        position: Duration::from_millis(3_200),
        mode: DanmakuMode::Advanced,
        font_size: Some(nz32(22)),
        color: 0x72EFDD,
        colorful: false,
        likes: 96,
        user_hash: Some(UserHash::from_uid(nz64(720101))),
        text: format!("ISS · {title}"),
        advanced: Some(Arc::new(Advanced {
            layer: Layer { segment: 1, order: 0 },
            text: String::from("ISS 轨道高度 408 km · 速度 7.66 km/s"),
            family: None,
            trajectory: Trajectory::Line {
                from: [Coordinate::Relative(0.06), Coordinate::Relative(0.86)],
                to: [Coordinate::Relative(0.14), Coordinate::Relative(0.86)],
            },
            alpha: (0.92, 0.92),
            duration: 4.5,
            travel: 4.5,
            delay: 0.0,
            ease_in: false,
            outline: true,
            rotation: 0.0,
            horizontal_scale: 1.0,
        })),
        picture: None,
        weight: 10,
    });

    items.sort_by_key(|d| d.position);
    items
}

fn build_favorites(
    base: &str,
    demo_mid: NonZeroU64,
    videos: &[VideoRecord],
) -> (Vec<Folder>, BTreeMap<NonZeroU64, Vec<FavoriteResource>>) {
    let f1 = nz64(60001);
    let f2 = nz64(60002);
    let f3 = nz64(60003);

    let to_resource = |v: &VideoRecord, offset_hours: i64| FavoriteResource {
        owner_id: Some(v.owner_id),
        id: Some(ResourceId::video(v.aid)),
        title: v.title.clone(),
        subtitle: v.owner_name.clone(),
        cover: Some(v.cover.clone()),
        target: Some(LinkTarget::Video(VideoLink {
            id: VideoId::Bv(v.bvid.clone()),
            part: None,
            start: None,
        })),
        duration: Some(Duration::from_secs(v.total_duration_secs())),
        added_at: Some(utc_at(1_766_900_000 - offset_hours * 3600)),
        views: Some(v.views),
    };

    let mut resources = BTreeMap::new();
    let r1: Vec<FavoriteResource> = [0_usize, 3, 6, 15]
        .into_iter()
        .enumerate()
        .filter_map(|(i, idx)| videos.get(idx).map(|v| to_resource(v, i64::try_from(i).unwrap_or(0))))
        .collect();
    let r2: Vec<FavoriteResource> = [0_usize, 1, 4, 11, 12]
        .into_iter()
        .enumerate()
        .filter_map(|(i, idx)| videos.get(idx).map(|v| to_resource(v, i64::try_from(i).unwrap_or(0))))
        .collect();
    let r3: Vec<FavoriteResource> = [2_usize, 9, 10, 13]
        .into_iter()
        .enumerate()
        .filter_map(|(i, idx)| videos.get(idx).map(|v| to_resource(v, i64::try_from(i).unwrap_or(0))))
        .collect();

    let folders = vec![
        Folder {
            id: f1,
            owner: Some(demo_mid),
            title: String::from("默认收藏夹"),
            intro: String::from("随手收藏的治愈视频与美食食谱"),
            cover: Some(cover_path(base, 0)),
            media_count: u64::try_from(r1.len()).unwrap_or(0),
            contains_video: false,
            subscribed: None,
            default_folder: true,
            public: true,
        },
        Folder {
            id: f2,
            owner: Some(demo_mid),
            title: String::from("自然与地理影像"),
            intro: String::from("空间站地球延时、野生动物与冰岛风光精选"),
            cover: Some(cover_path(base, 4)),
            media_count: u64::try_from(r2.len()).unwrap_or(0),
            contains_video: false,
            subscribed: None,
            default_folder: false,
            public: true,
        },
        Folder {
            id: f3,
            owner: Some(demo_mid),
            title: String::from("摄影与后期笔记"),
            intro: String::from("构图透视、慢门车轨与日照金山实拍教程"),
            cover: Some(cover_path(base, 10)),
            media_count: u64::try_from(r3.len()).unwrap_or(0),
            contains_video: false,
            subscribed: None,
            default_folder: false,
            public: true,
        },
    ];

    resources.insert(f1, r1);
    resources.insert(f2, r2);
    resources.insert(f3, r3);
    (folders, resources)
}

fn build_seasons(base: &str, videos: &[VideoRecord]) -> Vec<SeasonRecord> {
    let make_ep = |ep_id: u64, title: &str, video_idx: usize, badge: Option<&str>| -> SeasonEpisode {
        let v = &videos[video_idx % videos.len()];
        SeasonEpisode {
            id: nz64(ep_id),
            title: String::from(title),
            cover: Some(v.cover.clone()),
            badge: badge.map(String::from),
            restriction: None,
            preview: None,
            aid: Some(v.aid),
            bvid: Some(v.bvid.clone()),
            cid: Some(v.primary_cid()),
            duration_ms: v.total_duration_secs() * 1000,
        }
    };

    let op_ed = {
        let mut segs = Vec::new();
        if let Some(iv) = Interval::new(0.0, 2.0) {
            segs.push(PgcSegment { kind: PgcKind::Opening, interval: iv });
        }
        if let Some(iv) = Interval::new(22.0, 24.0) {
            segs.push(PgcSegment { kind: PgcKind::Ending, interval: iv });
        }
        segs
    };

    let make_reviews = |base_id: u64, subject: &str| -> (Vec<Review>, Vec<Review>) {
        let long = vec![Review {
            id: ReviewId::new(base_id + 1),
            author_id: Some(nz64(720103)),
            author: String::from("铁道与海岸线"),
            avatar: Some(cover_path(base, 5)),
            likes: Some(428),
            title: Some(format!("帧帧壁纸：《{subject}》的镜头语言与声音设计")),
            content: format!(
                "从广角空间感到环境同期声的层次递进，《{subject}》用极克制的叙事把观众直接带进现场。强烈推荐戴耳机全屏观看。"
            ),
            date: Some(String::from("2026-12-26")),
            score: Some(ReviewScore::Five),
            article: Some(ArticleSource::Read(nz64(40001))),
        }];
        let short = vec![
            Review {
                id: ReviewId::new(base_id + 2),
                author_id: Some(nz64(720102)),
                author: String::from("山野自然志"),
                avatar: Some(cover_path(base, 1)),
                likes: Some(196),
                title: None,
                content: String::from("节奏舒服，配乐与自然声场融合得恰到好处，二刷依然感动。"),
                date: Some(String::from("2026-12-28")),
                score: Some(ReviewScore::Five),
                article: None,
            },
            Review {
                id: ReviewId::new(base_id + 3),
                author_id: Some(nz64(720106)),
                author: String::from("街角胶片馆"),
                avatar: Some(cover_path(base, 7)),
                likes: Some(89),
                title: None,
                content: String::from("光影色调质感一流，每一集都能学到构图巧思！"),
                date: Some(String::from("2026-12-29")),
                score: Some(ReviewScore::Five),
                article: None,
            },
        ];
        (long, short)
    };

    let (l1, s1) = make_reviews(80100, "星轨观测日志 第一季");
    let (l2, s2) = make_reviews(80200, "星轨观测日志 第二季");
    let (l3, s3) = make_reviews(80300, "铁道漫游物语");
    let (l4, s4) = make_reviews(80400, "山海自然纪行");
    let (l5, s5) = make_reviews(80500, "冰岛高地风物志");
    let (l6, s6) = make_reviews(80600, "街角深夜食堂");

    vec![
        SeasonRecord {
            id: nz64(28001),
            media_id: nz64(38001),
            kind: SeasonKind::Anime,
            browse_kind: BrowseKind::Anime,
            film_category: FilmCategory::All,
            title: String::from("星轨观测日志 第一季"),
            subtitle: String::from("400 公里高空的昼夜巡航"),
            description: String::from(
                "跟随近地轨道观测员的视角，记录地球云层、海岸线、城市夜光与南极光带的四季流转。",
            ),
            cover: cover_path(base, 0),
            badge: Some(String::from("独家")),
            areas: vec![String::from("中国大陆")],
            styles: vec![String::from("科幻"), String::from("科普"), String::from("治愈")],
            year: 2026,
            ongoing: false,
            rating_score: 9.8,
            rating_count: 26_400,
            views: 3_620_000,
            danmakus: 84_500,
            follow_text: String::from("42.8万追番"),
            update_text: String::from("全 4 话"),
            published_text: String::from("2026年10月开播"),
            owner_id: nz64(720101),
            owner_name: String::from("近地轨道观测站"),
            episodes: vec![
                make_ep(70101, "第1话 空间站的窗外", 0, None),
                make_ep(70102, "第2话 飞越地中海", 2, None),
                make_ep(70103, "第3话 东亚夜光连城", 13, None),
                make_ep(70104, "第4话 南半球的极光", 9, Some("高能")),
            ],
            extras: vec![make_ep(70191, "PV 轨道延时幕后花絮", 0, Some("花絮"))],
            sibling_seasons: vec![
                (nz64(28001), String::from("星轨观测日志 第一季")),
                (nz64(28002), String::from("星轨观测日志 第二季")),
            ],
            pgc_segments: op_ed.clone(),
            long_reviews: l1,
            short_reviews: s1,
        },
        SeasonRecord {
            id: nz64(28002),
            media_id: nz64(38002),
            kind: SeasonKind::Anime,
            browse_kind: BrowseKind::Anime,
            film_category: FilmCategory::All,
            title: String::from("星轨观测日志 第二季"),
            subtitle: String::from("跨越晨昏线的极地航迹"),
            description: String::from(
                "全新高分辨率传感器上线，深入追踪极地雪山晨光、洋流云系与夜间雷暴闪电。",
            ),
            cover: cover_path(base, 9),
            badge: Some(String::from("热播")),
            areas: vec![String::from("中国大陆")],
            styles: vec![String::from("科幻"), String::from("冒险")],
            year: 2026,
            ongoing: true,
            rating_score: 9.7,
            rating_count: 14_800,
            views: 1_940_000,
            danmakus: 39_200,
            follow_text: String::from("42.8万追番"),
            update_text: String::from("更新至第 3 话"),
            published_text: String::from("2026年12月开播"),
            owner_id: nz64(720101),
            owner_name: String::from("近地轨道观测站"),
            episodes: vec![
                make_ep(70201, "第1话 第一束雪山晨光", 9, None),
                make_ep(70202, "第2话 冰原峡谷的水声", 4, None),
                make_ep(70203, "第3话 海平线落日余晖", 15, Some("最新")),
            ],
            extras: Vec::new(),
            sibling_seasons: vec![
                (nz64(28001), String::from("星轨观测日志 第一季")),
                (nz64(28002), String::from("星轨观测日志 第二季")),
            ],
            pgc_segments: op_ed.clone(),
            long_reviews: l2,
            short_reviews: s2,
        },
        SeasonRecord {
            id: nz64(28003),
            media_id: nz64(38003),
            kind: SeasonKind::Anime,
            browse_kind: BrowseKind::Anime,
            film_category: FilmCategory::All,
            title: String::from("铁道漫游物语"),
            subtitle: String::from("乘着慢火车穿过山海与四季"),
            description: String::from(
                "从京都梅小路蒸汽扇形车库出发，沿着乡间单线铁轨一路驶向落日海岸。",
            ),
            cover: cover_path(base, 5),
            badge: Some(String::from("口碑")),
            areas: vec![String::from("日本")],
            styles: vec![String::from("日常"), String::from("治愈"), String::from("旅行")],
            year: 2025,
            ongoing: false,
            rating_score: 9.6,
            rating_count: 19_200,
            views: 2_180_000,
            danmakus: 47_600,
            follow_text: String::from("31.5万追番"),
            update_text: String::from("全 3 话"),
            published_text: String::from("2025年4月开播"),
            owner_id: nz64(720103),
            owner_name: String::from("铁道与海岸线"),
            episodes: vec![
                make_ep(70301, "第1话 梅小路车库的早晨", 5, None),
                make_ep(70302, "第2话 延伸向远方的铁轨", 10, None),
                make_ep(70303, "第3话 终点站是日落海滩", 15, None),
            ],
            extras: Vec::new(),
            sibling_seasons: Vec::new(),
            pgc_segments: op_ed,
            long_reviews: l3,
            short_reviews: s3,
        },
        SeasonRecord {
            id: nz64(28004),
            media_id: nz64(38004),
            kind: SeasonKind::Film,
            browse_kind: BrowseKind::Film,
            film_category: FilmCategory::Documentary,
            title: String::from("山海自然纪行"),
            subtitle: String::from("生灵万物与四季风声"),
            description: String::from(
                "深入北方林地、高山草甸与清晨湿地，记录赤狐、熊蜂与候鸟的真实栖息瞬间。",
            ),
            cover: cover_path(base, 1),
            badge: Some(String::from("4K 纪录")),
            areas: vec![String::from("中国大陆")],
            styles: vec![String::from("自然"), String::from("生态"), String::from("纪录片")],
            year: 2026,
            ongoing: true,
            rating_score: 9.9,
            rating_count: 32_100,
            views: 4_850_000,
            danmakus: 68_300,
            follow_text: String::from("58.2万追剧"),
            update_text: String::from("更新至第 4 集"),
            published_text: String::from("2026年11月上线"),
            owner_id: nz64(720102),
            owner_name: String::from("山野自然志"),
            episodes: vec![
                make_ep(70401, "第1集 林间赤狐的听觉密码", 1, None),
                make_ep(70402, "第2集 花丛间的金色授粉者", 11, None),
                make_ep(70403, "第3集 破晓五点的湿地鸟鸣", 12, None),
                make_ep(70404, "第4集 庭院花开四十天", 14, Some("最新")),
            ],
            extras: Vec::new(),
            sibling_seasons: Vec::new(),
            pgc_segments: Vec::new(),
            long_reviews: l4,
            short_reviews: s4,
        },
        SeasonRecord {
            id: nz64(28005),
            media_id: nz64(38005),
            kind: SeasonKind::Film,
            browse_kind: BrowseKind::Film,
            film_category: FilmCategory::Movie,
            title: String::from("冰岛高地风物志"),
            subtitle: String::from("火山苔原、冰川溪流与极夜微光"),
            description: String::from(
                "历时三个月徒步穿越冰岛内陆无人高地，用纯净的自然声景呈现地球最年轻的土地。",
            ),
            cover: cover_path(base, 4),
            badge: Some(String::from("高分电影")),
            areas: vec![String::from("冰岛"), String::from("英国")],
            styles: vec![String::from("风光"), String::from("地理"), String::from("纪实")],
            year: 2025,
            ongoing: false,
            rating_score: 9.7,
            rating_count: 21_500,
            views: 2_910_000,
            danmakus: 35_400,
            follow_text: String::from("27.4万追剧"),
            update_text: String::from("全 2 集"),
            published_text: String::from("2025年9月上映"),
            owner_id: nz64(720105),
            owner_name: String::from("极地行者阿岚"),
            episodes: vec![
                make_ep(70501, "上篇 玄武岩峡谷与瀑布", 4, None),
                make_ep(70502, "下篇 雪峰之巅的第一束光", 9, None),
            ],
            extras: Vec::new(),
            sibling_seasons: Vec::new(),
            pgc_segments: Vec::new(),
            long_reviews: l5,
            short_reviews: s5,
        },
        SeasonRecord {
            id: nz64(28006),
            media_id: nz64(38006),
            kind: SeasonKind::Film,
            browse_kind: BrowseKind::Film,
            film_category: FilmCategory::Series,
            title: String::from("街角深夜食堂"),
            subtitle: String::from("热汤拉面、手冲拿铁与城市夜归人"),
            description: String::from(
                "当暮色降临街角，一碗熬足八小时的味噌叉烧拉面与一杯树叶拉花拿铁，温暖每一个晚归的夜晚。",
            ),
            cover: cover_path(base, 3),
            badge: Some(String::from("治愈剧集")),
            areas: vec![String::from("中国大陆"), String::from("日本")],
            styles: vec![String::from("美食"), String::from("人文"), String::from("生活")],
            year: 2026,
            ongoing: false,
            rating_score: 9.6,
            rating_count: 18_900,
            views: 3_140_000,
            danmakus: 51_200,
            follow_text: String::from("36.9万追剧"),
            update_text: String::from("全 3 集"),
            published_text: String::from("2026年8月上线"),
            owner_id: nz64(720104),
            owner_name: String::from("深夜食堂手记"),
            episodes: vec![
                make_ep(70601, "第1集 炙烤叉烧与味噌汤底", 3, None),
                make_ep(70602, "第2集 三个月练就的一片树叶", 8, None),
                make_ep(70603, "第3集 傍晚六点的街角灯光", 7, None),
            ],
            extras: Vec::new(),
            sibling_seasons: Vec::new(),
            pgc_segments: Vec::new(),
            long_reviews: l6,
            short_reviews: s6,
        },
    ]
}

type DynamicsSeed = (
    Vec<Post>,
    BTreeMap<NonZeroU64, DynamicVote>,
    Vec<(Topic, String, u64, bool, bool)>,
    BTreeMap<(bool, NonZeroU64), Article>,
);

fn build_dynamics_and_articles(
    base: &str,
    creators: &BTreeMap<NonZeroU64, CreatorRecord>,
    videos: &[VideoRecord],
) -> DynamicsSeed {
    let person_of = |uid: u64| -> Person {
        let id = nz64(uid);
        creators
            .get(&id)
            .map(|c| Person {
                id,
                name: c.name.clone(),
                avatar: Some(c.avatar.clone()),
            })
            .unwrap_or(Person {
                id,
                name: String::from("观测员"),
                avatar: Some(cover_path(base, 0)),
            })
    };

    let pic_of = |idx: usize| -> Picture {
        let (width, height) = cover_dimensions(idx);
        Picture {
            url: cover_path(base, idx),
            width,
            height,
            motion: None,
        }
    };

    let topic_space = Topic {
        id: nz64(9101), name: String::from("空间站看地球")
    };
    let topic_photo = Topic {
        id: nz64(9102), name: String::from("周末摄影漫游")
    };
    let topic_food = Topic {
        id: nz64(9103),
        name: String::from("一人食拉面手记"),
    };
    let topic_nature = Topic {
        id: nz64(9104), name: String::from("自然白噪音")
    };

    let topics = vec![
        (
            topic_space.clone(),
            String::from("从 400 公里近地轨道俯瞰地球昼夜流转、海岸线与极光影像。"),
            18_600,
            true,
            true,
        ),
        (
            topic_photo.clone(),
            String::from("分享你镜头里的日落大桥、乡间铁轨、雪山晨光与城市蓝调时刻。"),
            12_400,
            false,
            false,
        ),
        (
            topic_food.clone(),
            String::from("家庭自制拉面、溏心蛋与手冲咖啡拉花的日常练习簿。"),
            9_850,
            true,
            false,
        ),
        (
            topic_nature.clone(),
            String::from("戴上耳机，沉浸在瀑布溪流、清晨鸟鸣与海浪声里。"),
            15_200,
            false,
            true,
        ),
    ];

    let vote_id = nz64(9501);
    let mut dynamic_votes = BTreeMap::new();
    dynamic_votes.insert(
        vote_id,
        DynamicVote {
            title: String::from("下一期地球观测特辑你想看哪个主题？"),
            options: vec![
                VoteChoice {
                    id: nz64(1),
                    text: String::from("太平洋台风眼高空延时"),
                    image: None,
                    count: Some(1_842),
                },
                VoteChoice {
                    id: nz64(2),
                    text: String::from("喜马拉雅山脉日出光影"),
                    image: None,
                    count: Some(2_315),
                },
                VoteChoice {
                    id: nz64(3),
                    text: String::from("北极圈冬季极光全航段"),
                    image: None,
                    count: Some(1_964),
                },
            ],
            max_choices: 1,
            ends_at: Some(i64::try_from(now_unix_secs()).unwrap_or(1_767_000_000) + 86_400 * 5),
            selected: vec![nz64(2)],
        },
    );

    let v0 = &videos[0];
    let post1_id = DynamicId(nz64(50001));
    let post1 = Post {
        id: post1_id,
        author: Some(person_of(720101)),
        published: String::from("18 分钟前"),
        published_action: Some(String::from("投稿了视频")),
        title: String::new(),
        body: vec![
            DynamicSegment::Topic(topic_space.clone()),
            DynamicSegment::Text(String::from(
                " 把国际空间站飞越地中海、东亚城市夜景与南极光的四段高清镜头剪成了 24 秒无缝旅程，配有双语字幕与章节标记，欢迎开启弹幕一起找找你所在的城市灯光！",
            )),
        ],
        caption: None,
        commercial: false,
        pictures: Vec::new(),
        topic: Some(topic_space.clone()),
        original: None,
        media: Some(DynamicMedia {
            owner: Some(person_of(720101)),
            label: v0.title.clone(),
            target: Some(fixed_https_url(&format!("https://www.bilibili.com/video/{}", v0.bvid))),
            cover: Some(v0.cover.clone()),
            kind: MediaKind::Video {
                duration: Some(Duration::from_secs(24)),
                views: Some(String::from("128.5万")),
                danmaku: Some(String::from("1.8万")),
            },
        }),
        stats: DynamicStats {
            likes: 12_480,
            liked: true,
            comments: 342,
            forwards: 896,
        },
        pinned: true,
        private: false,
        vote: Some(vote_id),
        vote_title: Some(String::from("下一期地球观测特辑你想看哪个主题？")),
        reservation: Some(Reservation {
            id: nz64(9601),
            title: String::from("直播预告：空间站夜间过境实时观测"),
            time: Some(String::from("今晚 20:30 直播")),
            participation: Some(String::from("4,280 人已预约")),
            total: Some(4_280),
            control: ReservationControl::Toggle(ReservationToggle {
                status: 0,
                checked_status: 1,
                check_label: String::from("预约"),
                uncheck_label: String::from("已预约"),
            }),
        }),
        comment_subject: Some(Subject { kind: SubjectKind::Video, oid: v0.aid }),
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: false,
        comments_closed: false,
        comments_selected: false,
    };

    let post2_id = DynamicId(nz64(50002));
    let post2 = Post {
        id: post2_id,
        author: Some(person_of(720102)),
        published: String::from("1 小时前"),
        published_action: Some(String::from("发布了图文动态")),
        title: String::from("春季山野与庭院观察四格"),
        body: vec![DynamicSegment::Text(String::from(
            "整理了这一周拍到的四张自然瞬间：雪地里竖起耳朵听声辨位的赤狐、沾满花粉的熊蜂、清晨五点破晓的湖畔，还有阳台上刚盛开的灌木月季。",
        ))],
        caption: None,
        commercial: false,
        pictures: vec![pic_of(1), pic_of(11), pic_of(12), pic_of(14)],
        topic: Some(topic_nature.clone()),
        original: None,
        media: None,
        stats: DynamicStats {
            likes: 4_620,
            liked: false,
            comments: 128,
            forwards: 215,
        },
        pinned: false,
        private: false,
        vote: None,
        vote_title: None,
        reservation: None,
        comment_subject: Some(Subject { kind: SubjectKind::Other(17), oid: nz64(50002) }),
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: true,
        comments_closed: false,
        comments_selected: false,
    };

    let post3_id = DynamicId(nz64(50003));
    let post3 = Post {
        id: post3_id,
        author: Some(person_of(720104)),
        published: String::from("3 小时前"),
        published_action: Some(String::from("发布了图文动态")),
        title: String::from("周末厨房：一碗热拉面配一杯树叶拿铁"),
        body: vec![
            DynamicSegment::Topic(topic_food.clone()),
            DynamicSegment::Text(String::from(
                " 汤底熬了四个钟头，溏心蛋掐表六分三十秒刚刚好流心！饭后再拉一杯拿铁，周末幸福感直接拉满。完整配方已整理进专栏长文。",
            )),
        ],
        caption: None,
        commercial: false,
        pictures: vec![pic_of(3), pic_of(8)],
        topic: Some(topic_food.clone()),
        original: None,
        media: None,
        stats: DynamicStats {
            likes: 6_390,
            liked: true,
            comments: 196,
            forwards: 310,
        },
        pinned: false,
        private: false,
        vote: None,
        vote_title: None,
        reservation: None,
        comment_subject: Some(Subject { kind: SubjectKind::Article, oid: nz64(40002) }),
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: true,
        comments_closed: false,
        comments_selected: false,
    };

    let post4_id = DynamicId(nz64(50004));
    let post4 = Post {
        id: post4_id,
        author: Some(person_of(720103)),
        published: String::from("5 小时前"),
        published_action: Some(String::from("转发了动态")),
        title: String::new(),
        body: vec![
            DynamicSegment::Text(String::from(
                "从地面铁轨的透视消失点到 400 公里高空的弧形地平线，不同尺度下的地球几何感都太迷人了，强烈推荐大家全屏看原片！ ",
            )),
            DynamicSegment::Mention(person_of(720101)),
        ],
        caption: None,
        commercial: false,
        pictures: Vec::new(),
        topic: Some(topic_photo.clone()),
        original: Some(Box::new(post1.clone())),
        media: None,
        stats: DynamicStats {
            likes: 1_890,
            liked: false,
            comments: 64,
            forwards: 92,
        },
        pinned: false,
        private: false,
        vote: None,
        vote_title: None,
        reservation: None,
        comment_subject: Some(Subject { kind: SubjectKind::Other(17), oid: nz64(50004) }),
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: false,
        comments_closed: false,
        comments_selected: false,
    };

    let post5_id = DynamicId(nz64(50005));
    let post5 = Post {
        id: post5_id,
        author: Some(person_of(720106)),
        published: String::from("昨天 21:40"),
        published_action: Some(String::from("发布了图文动态")),
        title: String::from("蓝调时刻与夜间车轨拍摄参数卡"),
        body: vec![
            DynamicSegment::Topic(topic_photo.clone()),
            DynamicSegment::Text(String::from(
                " 傍晚日落后 20 分钟是拍城市街景最好的蓝调窗口：天空还留有深邃的钴蓝色，和街角暖黄灯光形成天然冷暖对比。附上蒙马特街区、天桥慢门车轨与窗边橘猫三张原片。",
            )),
        ],
        caption: None,
        commercial: false,
        pictures: vec![pic_of(7), pic_of(13), pic_of(6)],
        topic: Some(topic_photo),
        original: None,
        media: None,
        stats: DynamicStats {
            likes: 3_420,
            liked: false,
            comments: 87,
            forwards: 145,
        },
        pinned: false,
        private: false,
        vote: None,
        vote_title: None,
        reservation: None,
        comment_subject: Some(Subject { kind: SubjectKind::Other(17), oid: nz64(50005) }),
        folded: None,
        folded_ids: Vec::new(),
        full_text_in_opus: true,
        comments_closed: false,
        comments_selected: false,
    };

    let span = |text: &str, bold: bool| ArticleSpan {
        text: String::from(text),
        link: None,
        emoji: None,
        emoji_size: EmoteSize::Small,
        bold,
        italic: false,
        strike: false,
    };

    let mut articles = BTreeMap::new();
    let art1 = Article {
        source: ArticleSource::Read(nz64(40001)),
        title: Some(String::from("从国际空间站拍地球：轨道延时摄影与地理地标识别指南")),
        author: Some(person_of(720101)),
        published: Some(String::from("2026-12-28 19:30")),
        blocks: vec![
            ArticleBlock::Text {
                kind: TextKind::Heading,
                spans: vec![span("一、408 公里高空的窗口与昼夜节律", true)],
            },
            ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: vec![span(
                    "国际空间站每 92 分钟绕地球一周，宇航员在一天之内会经历 16 次日出与日落。透过穹顶舱（Cupola）的光学玻璃，地球大气层在晨昏线附近呈现出清晰的蔚蓝弧线。",
                    false,
                )],
            },
            ArticleBlock::Image(ArticleImage {
                still: cover_path(base, 0),
                motion: None,
                size: Some(cover_dimensions(0)),
            }),
            ArticleBlock::Rule,
            ArticleBlock::Text {
                kind: TextKind::Heading,
                spans: vec![span("二、如何辨认地中海、东亚城市群与南极光", true)],
            },
            ArticleBlock::Text {
                kind: TextKind::Quote,
                spans: vec![span(
                    "夜晚的城市灯光像金色神经网络一样勾勒出海岸线轮廓，而高纬度电离层则在星空中铺开翠绿色的极光帷幕。",
                    false,
                )],
            },
            ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: vec![span(
                    "在 24 秒浓缩航段中，00:06 可以清晰辨认西西里岛与亚平宁半岛的靴形轮廓；00:12 掠过东亚稠密的城市带；00:18 镜头转向南半球高纬，南极光（Aurora Australis）紧贴着弧形大气边缘律动。",
                    false,
                )],
            },
        ],
        dynamic: Some(post1_id),
        subject: Some(Subject { kind: SubjectKind::Article, oid: nz64(40001) }),
        album_id: None,
        comments: Some(86),
        comments_closed: false,
        likes: Some(Toggle { active: true, count: Some(5_420) }),
        favorites: Some(Toggle { active: true, count: Some(2_180) }),
        forwards: Some(412),
        cover: Some(cover_path(base, 0)),
        summary: String::from(
            "详解国际空间站穹顶舱延时影像中的大气弧线、地中海海岸地标、东亚城市灯火与南极光成因。",
        ),
    };

    let art2 = Article {
        source: ArticleSource::Read(nz64(40002)),
        title: Some(String::from("家庭自制札幌风味味噌拉面与六分半钟溏心蛋完全手册")),
        author: Some(person_of(720104)),
        published: Some(String::from("2026-12-29 17:00")),
        blocks: vec![
            ArticleBlock::Text {
                kind: TextKind::Heading,
                spans: vec![span("双味噌配比与鸡豚清汤基底", true)],
            },
            ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: vec![span(
                    "信州白味噌提供温润回甘，仙台赤味噌带来醇厚豆香，按 7:3 比例与蒜蓉、姜末、芝麻酱慢炒出香后冲入滚烫高汤，层次立刻立体起来。",
                    false,
                )],
            },
            ArticleBlock::Image(ArticleImage {
                still: cover_path(base, 3),
                motion: None,
                size: Some(cover_dimensions(3)),
            }),
            ArticleBlock::Text {
                kind: TextKind::Heading,
                spans: vec![span("六分三十秒流心溏心蛋", true)],
            },
            ArticleBlock::Text {
                kind: TextKind::Paragraph,
                spans: vec![span(
                    "冷藏鸡蛋水沸下锅计时 6 分 30 秒，捞出立即浸入冰水剥壳，放入味醂、日式酱油与木鱼花昆布冷泡液冷藏过夜即可。",
                    false,
                )],
            },
        ],
        dynamic: Some(post3_id),
        subject: Some(Subject { kind: SubjectKind::Article, oid: nz64(40002) }),
        album_id: None,
        comments: Some(64),
        comments_closed: false,
        likes: Some(Toggle { active: false, count: Some(3_890) }),
        favorites: Some(Toggle { active: false, count: Some(4_510) }),
        forwards: Some(285),
        cover: Some(cover_path(base, 3)),
        summary: String::from(
            "白味噌与赤味噌 7:3 黄金配比、梅花肉炙烤叉烧与精准六分半钟溏心蛋实操记录。",
        ),
    };

    articles.insert((false, nz64(40001)), art1);
    articles.insert((false, nz64(40002)), art2);

    for post in [&post2, &post3, &post5] {
        let blocks: Vec<ArticleBlock> = std::iter::once(ArticleBlock::Text {
            kind: TextKind::Paragraph,
            spans: vec![span(&app_core::dynamics::plain_text(post), false)],
        })
        .chain(post.pictures.iter().map(|p| {
            ArticleBlock::Image(ArticleImage {
                still: p.url.clone(),
                motion: None,
                size: Some((p.width, p.height)),
            })
        }))
        .collect();
        let opus = Article {
            source: ArticleSource::Opus(post.id.0),
            title: (!post.title.is_empty()).then(|| post.title.clone()),
            author: post.author.clone(),
            published: Some(post.published.clone()),
            blocks,
            dynamic: Some(post.id),
            subject: post.comment_subject,
            album_id: None,
            comments: Some(post.stats.comments),
            comments_closed: false,
            likes: Some(Toggle {
                active: post.stats.liked,
                count: Some(post.stats.likes),
            }),
            favorites: Some(Toggle { active: false, count: Some(128) }),
            forwards: Some(post.stats.forwards),
            cover: post.pictures.first().map(|p| p.url.clone()),
            summary: app_core::dynamics::plain_text(post),
        };
        articles.insert((true, post.id.0), opus);
    }

    (vec![post1, post2, post3, post4, post5], dynamic_votes, topics, articles)
}

fn build_comments_and_emotes(
    base: &str,
    creators: &BTreeMap<NonZeroU64, CreatorRecord>,
    videos: &[VideoRecord],
    dynamics: &[Post],
    articles: &BTreeMap<(bool, NonZeroU64), Article>,
) -> (HashMap<Subject, Vec<CommentThread>>, Vec<EmotePackage>) {
    let emotes = [
        ("[星星眼]", "星星眼", 0_usize),
        ("[给心心]", "给心心", 6),
        ("[干杯]", "干杯", 3),
        ("[打call]", "打call", 9),
    ];
    let mut emote_items = Vec::new();
    let mut emote_map = BTreeMap::new();
    for &(token, label, cover_idx) in &emotes {
        let e = Emote {
            token: String::from(token),
            url: cover_path(base, cover_idx),
            label: String::from(label),
            size: EmoteSize::Small,
        };
        emote_map.insert(String::from(token), e.clone());
        emote_items.push(EmoteChoice::Image(e));
    }
    emote_items.push(EmoteChoice::Text(String::from("(⌒▽⌒)")));
    emote_items.push(EmoteChoice::Text(String::from("(*^▽^*)")));
    let packages = vec![EmotePackage {
        name: String::from("观测站表情"),
        cover: Some(cover_path(base, 6)),
        items: emote_items,
    }];

    let author_of = |uid: u64| -> CommentAuthor {
        let id = nz64(uid);
        if let Some(c) = creators.get(&id) {
            CommentAuthor {
                id: Some(c.uid),
                name: c.name.clone(),
                avatar: Some(c.avatar.clone()),
                level: Some(c.level),
                vip: c.vip,
                verified: c.verified,
                medal: Some(CommentMedal { name: c.medal_name.clone(), level: c.medal_level }),
            }
        } else {
            CommentAuthor::default()
        }
    };

    let mut map = HashMap::new();
    for (idx, v) in videos.iter().enumerate() {
        let subject = Subject { kind: SubjectKind::Video, oid: v.aid };
        let root1_id = nz64(v.aid.get() * 100 + 1);
        let reply1_id = nz64(v.aid.get() * 100 + 11);
        let reply2_id = nz64(v.aid.get() * 100 + 12);
        let root2_id = nz64(v.aid.get() * 100 + 2);
        let root3_id = nz64(v.aid.get() * 100 + 3);

        let reply1 = Comment {
            id: reply1_id,
            root: Some(root1_id),
            parent: Some(root1_id),
            author: author_of(720103),
            message: String::from("时间轴整理太贴心了！00:18 南极光出来的那一刻鸡皮疙瘩都起来了。"),
            posted_at: v.published_at + 600,
            ip_location: Some(String::from("浙江")),
            likes: 186,
            vote: CommentVote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: true,
            author_replied: false,
            commercial: false,
        };
        let reply2 = Comment {
            id: reply2_id,
            root: Some(root1_id),
            parent: Some(reply1_id),
            author: author_of(v.owner_id.get()),
            message: String::from("谢谢支持！推荐把画质切到 1080P 并打开双语 CC 字幕体验更好～"),
            posted_at: v.published_at + 1200,
            ip_location: Some(String::from("上海")),
            likes: 242,
            vote: CommentVote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: false,
            author_replied: false,
            commercial: false,
        };

        let root1 = Comment {
            id: root1_id,
            root: None,
            parent: None,
            author: author_of(v.owner_id.get()),
            message: format!(
                "置顶导览：欢迎观看《{}》！本片支持章节跳转、滚动与高级弹幕、双语 CC 字幕与多清晰度切换，欢迎在评论区留下你的观后感。",
                v.title
            ),
            posted_at: v.published_at + 120,
            ip_location: Some(String::from("上海")),
            likes: 1_420 + u64::try_from(idx * 35).unwrap_or(0),
            vote: CommentVote::Like,
            reply_count: 2,
            previews: vec![
                ReplyPreview {
                    id: reply1.id,
                    author_id: reply1.author.id,
                    author: reply1.author.name.clone(),
                    message: reply1.message.clone(),
                    likes: reply1.likes,
                    emotes: BTreeMap::new(),
                },
                ReplyPreview {
                    id: reply2.id,
                    author_id: reply2.author.id,
                    author: reply2.author.name.clone(),
                    message: reply2.message.clone(),
                    likes: reply2.likes,
                    emotes: BTreeMap::new(),
                },
            ],
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: Some(Pin::Owner),
            author_liked: false,
            author_replied: true,
            commercial: false,
        };

        let root2 = Comment {
            id: root2_id,
            root: None,
            parent: None,
            author: author_of(720102),
            message: format!("画面质感和声音细节太稳了 {} 已经一键三连加收藏夹慢慢回味！", "[星星眼]"),
            posted_at: v.published_at + 1800,
            ip_location: Some(String::from("四川")),
            likes: 648,
            vote: CommentVote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: emote_map.clone(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: true,
            author_replied: false,
            commercial: false,
        };

        let root3 = Comment {
            id: root3_id,
            root: None,
            parent: None,
            author: author_of(DEMO_USER_MID),
            message: String::from("在 GiliGili 浏览器端流畅播放 + 弹幕丝滑滚动，离线演示体验太赞了！"),
            posted_at: v.published_at + 3600,
            ip_location: Some(String::from("广东")),
            likes: 315,
            vote: CommentVote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: BTreeMap::new(),
            mentions: BTreeMap::new(),
            links: BTreeMap::new(),
            folded: false,
            pin: None,
            author_liked: true,
            author_replied: false,
            commercial: false,
        };

        map.insert(
            subject,
            vec![
                CommentThread { root: root1, replies: vec![reply1, reply2] },
                CommentThread { root: root2, replies: Vec::new() },
                CommentThread { root: root3, replies: Vec::new() },
            ],
        );
    }

    for post in dynamics {
        if let Some(subject) = post.comment_subject {
            map.entry(subject).or_insert_with(|| {
                let cid = nz64(subject.oid.get() * 10 + 1);
                vec![CommentThread {
                    root: Comment {
                        id: cid,
                        root: None,
                        parent: None,
                        author: author_of(720105),
                        message: String::from("九宫格配图色调太舒服了，已保存学习！"),
                        posted_at: 1_766_950_000,
                        ip_location: Some(String::from("云南")),
                        likes: 94,
                        vote: CommentVote::None,
                        reply_count: 0,
                        previews: Vec::new(),
                        pictures: Vec::new(),
                        emotes: BTreeMap::new(),
                        mentions: BTreeMap::new(),
                        links: BTreeMap::new(),
                        folded: false,
                        pin: None,
                        author_liked: true,
                        author_replied: false,
                        commercial: false,
                    },
                    replies: Vec::new(),
                }]
            });
        }
    }

    for art in articles.values() {
        if let Some(subject) = art.subject {
            map.entry(subject).or_insert_with(|| {
                let cid = nz64(subject.oid.get() * 10 + 5);
                vec![CommentThread {
                    root: Comment {
                        id: cid,
                        root: None,
                        parent: None,
                        author: author_of(720106),
                        message: String::from("排版清爽，图文干货满满，收藏起来周末照着做！"),
                        posted_at: 1_766_960_000,
                        ip_location: Some(String::from("北京")),
                        likes: 128,
                        vote: CommentVote::None,
                        reply_count: 0,
                        previews: Vec::new(),
                        pictures: Vec::new(),
                        emotes: BTreeMap::new(),
                        mentions: BTreeMap::new(),
                        links: BTreeMap::new(),
                        folded: false,
                        pin: None,
                        author_liked: true,
                        author_replied: false,
                        commercial: false,
                    },
                    replies: Vec::new(),
                }]
            });
        }
    }

    (map, packages)
}

fn build_community_segments(
    videos: &[VideoRecord],
) -> HashMap<(app_core::links::Bvid, NonZeroU64), Vec<CommunitySegment>> {
    let mut map = HashMap::new();
    for v in videos {
        if let Some(spec) =
            SegmentSpec::new(SegmentCategory::PoiHighlight, SegmentAction::Poi, [18.0, 18.0])
        {
            map.insert(
                (v.bvid.clone(), v.primary_cid()),
                vec![CommunitySegment {
                    spec,
                    uuid: Some(format!("demo-poi-{}", v.aid)),
                    description: Some(String::from("高光时刻：南极光出现")),
                }],
            );
        }
    }
    map
}

struct LiveSpec {
    room_num: u64,
    uid_num: u64,
    title: &'static str,
    p_id: u32,
    a_id: u32,
    a_name: &'static str,
    cover_idx: usize,
    online: u64,
}

fn build_live(
    base: &str,
    creators: &BTreeMap<NonZeroU64, CreatorRecord>,
) -> (Vec<LiveArea>, Vec<LiveRoomRecord>, Vec<LiveFanMedal>) {
    let areas = vec![
        LiveArea {
            id: nz32(1),
            name: String::from("知识"),
            children: vec![
                LiveSubarea { id: nz32(101), name: String::from("天文地理") },
                LiveSubarea { id: nz32(102), name: String::from("自然科普") },
            ],
        },
        LiveArea {
            id: nz32(2),
            name: String::from("生活"),
            children: vec![
                LiveSubarea {
                    id: nz32(201), name: String::from("风景慢直播")
                },
                LiveSubarea { id: nz32(202), name: String::from("治愈萌宠") },
            ],
        },
        LiveArea {
            id: nz32(3),
            name: String::from("美食"),
            children: vec![LiveSubarea { id: nz32(301), name: String::from("料理手记") }],
        },
        LiveArea {
            id: nz32(4),
            name: String::from("人文"),
            children: vec![LiveSubarea { id: nz32(401), name: String::from("城市漫游") }],
        },
    ];

    let specs: &[LiveSpec] = &[
        LiveSpec {
            room_num: 5001,
            uid_num: 720101,
            title: "24h 国际空间站地球轨道实况慢直播",
            p_id: 1,
            a_id: 101,
            a_name: "天文地理",
            cover_idx: 0,
            online: 18_420,
        },
        LiveSpec {
            room_num: 5002,
            uid_num: 720102,
            title: "清晨湿地水鸟与森林白噪音慢直播",
            p_id: 1,
            a_id: 102,
            a_name: "自然科普",
            cover_idx: 12,
            online: 6_350,
        },
        LiveSpec {
            room_num: 5003,
            uid_num: 720103,
            title: "落日海岸线与海浪同期声陪伴直播",
            p_id: 2,
            a_id: 201,
            a_name: "风景慢直播",
            cover_idx: 15,
            online: 9_840,
        },
        LiveSpec {
            room_num: 5004,
            uid_num: 720104,
            title: "深夜拉面高汤熬制与手冲咖啡答疑",
            p_id: 3,
            a_id: 301,
            a_name: "料理手记",
            cover_idx: 3,
            online: 7_190,
        },
        LiveSpec {
            room_num: 5005,
            uid_num: 720105,
            title: "冰岛高地瀑布与极光守候机位",
            p_id: 2,
            a_id: 201,
            a_name: "风景慢直播",
            cover_idx: 4,
            online: 11_260,
        },
        LiveSpec {
            room_num: 5006,
            uid_num: 720106,
            title: "午后窗边橘猫打盹陪伴自习室",
            p_id: 2,
            a_id: 202,
            a_name: "治愈萌宠",
            cover_idx: 6,
            online: 14_500,
        },
    ];

    let mut rooms = Vec::new();
    let mut medals = Vec::new();
    for spec in specs {
        let room_num = spec.room_num;
        let streamer_id = nz64(spec.uid_num);
        let streamer_name = creators
            .get(&streamer_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| String::from("主播"));
        let medal_name = creators
            .get(&streamer_id)
            .map(|c| c.medal_name.clone())
            .unwrap_or_else(|| String::from("粉丝团"));
        let medal_level = creators.get(&streamer_id).map(|c| c.medal_level).unwrap_or(10);

        medals.push(LiveFanMedal {
            id: nz64(room_num * 10),
            anchor: Some(streamer_id),
            anchor_name: streamer_name.clone(),
            name: medal_name.clone(),
            level: medal_level,
            wearing: room_num == 5001,
        });

        let initial_messages = vec![
            LiveDanmaku {
                text: String::from("晚上好！画面和声音好稳"),
                sender: Some(DanmakuSender {
                    uid: nz64(720103),
                    name: String::from("铁道与海岸线"),
                }),
                medal: Some(DanmakuMedal {
                    name: medal_name.clone(),
                    level: u64::from(medal_level),
                    lit: true,
                }),
                image: None,
                emotes: Vec::new(),
                id: Some(format!("live-msg-{room_num}-1")),
                reply_to: None,
                report: None,
            },
            LiveDanmaku {
                text: String::from("戴上耳机当自习背景太舒服了～"),
                sender: Some(DanmakuSender {
                    uid: nz64(DEMO_USER_MID),
                    name: String::from(DEMO_USER_NAME),
                }),
                medal: Some(DanmakuMedal { name: medal_name, level: 12, lit: true }),
                image: None,
                emotes: Vec::new(),
                id: Some(format!("live-msg-{room_num}-2")),
                reply_to: None,
                report: None,
            },
        ];

        let super_chats = vec![SuperChat {
            id: nz64(room_num * 100 + 1),
            author: String::from("极地行者阿岚"),
            message: format!("感谢《{}》的高清慢直播陪伴！", spec.title),
            price: 30,
            expires_at: now_system() + Duration::from_secs(3600),
        }];

        rooms.push(LiveRoomRecord {
            room_id: nz64(room_num),
            streamer_id,
            streamer_name,
            title: String::from(spec.title),
            parent_area_id: nz32(spec.p_id),
            area_id: nz32(spec.a_id),
            area_name: String::from(spec.a_name),
            cover: cover_path(base, spec.cover_idx),
            online: spec.online,
            live: true,
            initial_messages,
            super_chats,
        });
    }

    let _ = video_path(base);
    (areas, rooms, medals)
}

type MessagesSeed = (
    Vec<Conversation>,
    HashMap<ConversationId, ChatSettings>,
    HashMap<ConversationId, Vec<Message>>,
    Vec<Notification>,
    Vec<MessagePreference>,
);

fn build_messages(
    base: &str,
    demo_mid: NonZeroU64,
    creators: &BTreeMap<NonZeroU64, CreatorRecord>,
    videos: &[VideoRecord],
) -> MessagesSeed {
    let now_ts = now_unix_secs();
    let peer1 = nz64(720101);
    let peer2 = nz64(720104);
    let conv1 = ConversationId::Direct(peer1);
    let conv2 = ConversationId::Direct(peer2);

    let c1_info = creators.get(&peer1);
    let c2_info = creators.get(&peer2);

    let conversations = vec![
        Conversation {
            id: conv1,
            name: c1_info
                .map(|c| c.name.clone())
                .unwrap_or_else(|| String::from("近地轨道观测站")),
            avatar: c1_info.map(|c| c.avatar.clone()),
            preview: String::from("空间站新一期极光延时已经上线，欢迎来体验章节与双语字幕！"),
            unread: 1,
            pinned: true,
            muted: false,
            timestamp: now_ts.saturating_sub(300),
        },
        Conversation {
            id: conv2,
            name: c2_info
                .map(|c| c.name.clone())
                .unwrap_or_else(|| String::from("深夜食堂手记")),
            avatar: c2_info.map(|c| c.avatar.clone()),
            preview: String::from("味噌拉面的六分半溏心蛋配方发在专栏啦～"),
            unread: 0,
            pinned: false,
            muted: false,
            timestamp: now_ts.saturating_sub(3600),
        },
    ];

    let mut chat_settings = HashMap::new();
    chat_settings.insert(
        conv1,
        ChatSettings {
            push: Some(true),
            muted: false,
            pinned: true,
            blocked: false,
        },
    );
    chat_settings.insert(
        conv2,
        ChatSettings {
            push: Some(true),
            muted: false,
            pinned: false,
            blocked: false,
        },
    );

    let mut chat_messages = HashMap::new();
    chat_messages.insert(
        conv1,
        vec![
            Message {
                sender: Some(demo_mid),
                timestamp: now_ts.saturating_sub(900),
                body: MessageBody::Text(String::from("你好！空间站 24 秒飞越昼夜那期的极光镜头是在哪个轨道倾角拍到的？")),
                conversation: conv1,
                owner: demo_mid,
                key: Some(nz64(99001)),
            },
            Message {
                sender: Some(peer1),
                timestamp: now_ts.saturating_sub(300),
                body: MessageBody::Text(String::from("空间站新一期极光延时已经上线，欢迎来体验章节与双语字幕！那段是在 51.6° 轨道南纬最高点附近朝南极洲方向拍摄的。")),
                conversation: conv1,
                owner: demo_mid,
                key: Some(nz64(99002)),
            },
        ],
    );
    chat_messages.insert(
        conv2,
        vec![Message {
            sender: Some(peer2),
            timestamp: now_ts.saturating_sub(3600),
            body: MessageBody::Text(String::from("味噌拉面的六分半溏心蛋配方发在专栏啦～")),
            conversation: conv2,
            owner: demo_mid,
            key: Some(nz64(99003)),
        }],
    );

    let v0 = &videos[0];
    let notifications = vec![
        Notification {
            kind: NoticeKind::Reply,
            actors: vec![NoticeActor {
                name: String::from("近地轨道观测站"),
                avatar: Some(cover_path(base, 0)),
            }],
            title: v0.title.clone(),
            content: String::from("谢谢支持！推荐把画质切到 1080P 并打开双语 CC 字幕体验更好～"),
            subject: NoticeSubject::Comment,
            quoted_reply: Some(String::from("在 GiliGili 浏览器端流畅播放 + 弹幕丝滑滚动！")),
            comment: Some(NoticeComment {
                subject: Subject { kind: SubjectKind::Video, oid: v0.aid },
                source: nz64(1000103),
                quoted: None,
            }),
            cover: Some(v0.cover.clone()),
            system_segments: Vec::new(),
            target: Some(MessageTarget::Content(LinkTarget::Video(VideoLink {
                id: VideoId::Bv(v0.bvid.clone()),
                part: None,
                start: None,
            }))),
            timestamp: String::from("12 分钟前"),
            likes: 16,
            muted: false,
            owner: demo_mid,
            id: Some(77001),
            system_cursor: None,
        },
        Notification {
            kind: NoticeKind::Like,
            actors: vec![
                NoticeActor {
                    name: String::from("山野自然志"),
                    avatar: Some(cover_path(base, 1)),
                },
                NoticeActor {
                    name: String::from("铁道与海岸线"),
                    avatar: Some(cover_path(base, 5)),
                },
            ],
            title: v0.title.clone(),
            content: String::from("赞了你的评论"),
            subject: NoticeSubject::Comment,
            quoted_reply: None,
            comment: None,
            cover: Some(v0.cover.clone()),
            system_segments: Vec::new(),
            target: None,
            timestamp: String::from("45 分钟前"),
            likes: 0,
            muted: false,
            owner: demo_mid,
            id: Some(77002),
            system_cursor: None,
        },
        Notification {
            kind: NoticeKind::System,
            actors: Vec::new(),
            title: String::from("GiliGili 离线交互演示说明"),
            content: String::from(
                "当前处于浏览器本地离线演示模式：点赞、投币、收藏、评论、发弹幕与关注均在当前会话内存中即时生效，不会发起任何外部网络请求。",
            ),
            subject: NoticeSubject::Unknown,
            quoted_reply: None,
            comment: None,
            cover: None,
            system_segments: vec![SystemNoticeSegment::Text(String::from(
                "当前处于浏览器本地离线演示模式：点赞、投币、收藏、评论、发弹幕与关注均在当前会话内存中即时生效，不会发起任何外部网络请求。",
            ))],
            target: None,
            timestamp: String::from("今天"),
            likes: 0,
            muted: false,
            owner: demo_mid,
            id: Some(77003),
            system_cursor: Some(77003),
        },
    ];

    let prefs = vec![
        MessagePreference::Toggle(MessageToggle::PrivateAlerts, true),
        MessagePreference::Toggle(MessageToggle::InterceptSuspicious, true),
        MessagePreference::Toggle(MessageToggle::ReceiveUnfollowed, true),
        MessagePreference::Toggle(MessageToggle::FoldUnfollowed, false),
        MessagePreference::Toggle(MessageToggle::LikeAlerts, true),
        MessagePreference::Audience(MessageAudienceSetting::Reply, MessageAudience::Everyone),
        MessagePreference::Audience(MessageAudienceSetting::Mention, MessageAudience::Everyone),
    ];

    (conversations, chat_settings, chat_messages, notifications, prefs)
}
