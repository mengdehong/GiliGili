use std::{num::NonZeroU64, sync::Arc};

use app_core::{NetworkPrefs, Remote, cache::ResponseCache, links::Bvid};
use reqwest::{ResponseBuilderExt, blocking::Response};
use serde_json::json;
use url::Url;

use super::{Api, network::HttpError};

#[derive(Clone, Copy)]
pub enum BenchFixture {
    Memory,
    Home,
    Comments,
    MixedDanmaku,
}

#[derive(Clone, Copy)]
pub(super) enum Replay {
    Memory(BenchFixture),
    Screenshots,
    Offline,
}

pub fn screenshots(prefs: &NetworkPrefs, cache: Arc<dyn ResponseCache>) -> impl Remote + use<> {
    let mut api = Api::with_network(prefs, cache, crate::MediaBudget::Standard, "0.0.0");
    api.transport.replay = Some(Replay::Screenshots);
    api
}

pub fn offline(
    prefs: &NetworkPrefs,
    cache: Arc<dyn ResponseCache>,
    budget: crate::MediaBudget,
) -> impl Remote + use<> {
    let mut api = Api::with_network(prefs, cache, budget, "0.0.0");
    api.transport.replay = Some(Replay::Offline);
    api
}

pub fn connect(prefs: &NetworkPrefs, cache: Arc<dyn ResponseCache>) -> impl Remote + use<> {
    benchmark(prefs, cache, BenchFixture::Memory)
}

pub fn benchmark(
    prefs: &NetworkPrefs,
    cache: Arc<dyn ResponseCache>,
    fixture: BenchFixture,
) -> impl Remote + use<> {
    let mut api = Api::with_network(prefs, cache, crate::MediaBudget::Standard, "0.0.0");
    api.transport.replay = Some(Replay::Memory(fixture));
    api
}

pub(super) fn response(url: &Url, replay: Replay) -> Result<(Response, Arc<[u8]>), HttpError> {
    let body: Arc<[u8]> = payload(url, replay).ok_or(HttpError::InvalidResponse)?.into();
    let response = http::Response::builder()
        .url(url.clone())
        .body(hyper::body::Bytes::from_owner(body.clone()))
        .map_err(|_| HttpError::InvalidResponse)?;
    Ok((response.into(), body))
}

fn offline_video_cards(start: u64, count: u64) -> Vec<serde_json::Value> {
    (start..start + count)
        .filter_map(|id| {
            let nz = NonZeroU64::new(id)?;
            Some(json!({
                "aid": id,
                "bvid": Bvid::from_aid(nz)?.as_str(),
                "cid": id,
                "title": format!("封面 {id}"),
                "pic": format!("https://i0.hdslb.com/bfs/archive/{id}.jpg"),
                "owner": {"mid": 1, "name": "测试"},
                "duration": 180,
                "pubdate": 1700000000,
                "stat": {"view": 1000 * id, "danmaku": 10 * id, "like": 50 * id},
            }))
        })
        .collect()
}

fn payload(url: &Url, replay: Replay) -> Option<Vec<u8>> {
    let fixed = matches!(replay, Replay::Screenshots | Replay::Offline);
    let offline = matches!(replay, Replay::Offline);
    let mixed = matches!(replay, Replay::Memory(BenchFixture::MixedDanmaku));
    let duration = if mixed { 200 } else { 3 };
    let number = |key: &str| url.query_pairs().find(|(k, _)| k == key)?.1.parse::<u64>().ok();
    if offline
        && let Some(rest) = url
            .path()
            .strip_prefix("/updates/")
            .and_then(|path| path.strip_suffix(".json"))
        && let Some((platform, channel)) = rest.split_once('/')
    {
        let version = if channel == "preview" {
            "0.2.0-preview.1"
        } else {
            "0.2.0"
        };
        let tag = format!("v{version}");
        let manifest = json!({
            "schema": 1,
            "platform": platform,
            "channel": channel,
            "version": version,
            "tag": tag,
            "notes_url": format!("https://github.com/mengdehong/GiliGili/releases/tag/{tag}"),
            "packages": {}
        });
        return serde_json::to_vec(&manifest).ok();
    }
    let data = match url.path() {
        "/x/v2/search/trending/ranking" | "/x/v2/search/recommend" if fixed => {
            let hot = [
                "海岸观测",
                "夏日旅行手记",
                "相机入门",
                "灯塔",
                "城市漫游",
                "古建筑",
                "三体",
                "星空摄影",
                "自然纪录片",
                "山海之间",
                "山野徒步",
                "海边的风",
                "铁路旅行",
                "读书会",
                "旧城新貌",
                "海浪声",
            ];
            let discovery = [
                "相机入门",
                "海岛露营",
                "日常速写",
                "天文望远镜",
                "城市漫游",
                "森林白噪音",
                "环湖骑行",
                "胶片冲洗",
                "微距摄影",
                "海洋生物",
            ];
            let words = if url.path().ends_with("recommend") {
                &discovery[..]
            } else {
                &hot[..]
            };
            let list = words
                .iter()
                .map(|keyword| json!({"keyword":keyword}))
                .collect::<Vec<_>>();
            json!({"list":list})
        }
        "/room/v1/Area/getList" if fixed => {
            json!([
                {"id": 1, "name": "娱乐", "list": [{"id": 101, "name": "聊天电台"}, {"id": 102, "name": "音乐现场"}]},
                {"id": 2, "name": "网游", "list": [{"id": 201, "name": "竞技"}, {"id": 202, "name": "单机"}]}
            ])
        }
        "/room/v3/area/getRoomList" if fixed => {
            let rooms = (1..=24)
                .map(|i| {
                    json!({
                        "roomid":i, "uid":i, "title":format!("海岸音乐会 · 机位 {i:02}"),
                        "uname":format!("观测员 {i:02}"), "area_name":"音乐",
                        "cover":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),
                        "online":120*i
                    })
                })
                .collect::<Vec<_>>();
            json!({"list":rooms,"count":24})
        }
        "/x/space/setting/app" if fixed => {
            json!({"privacy":{"fav_video":1,"bangumi":1,"coins_video":0,"likes_video":1,"disable_following":0}})
        }
        "/x/relation/blacks" if fixed => json!({"list":[],"total":0}),
        "/pbp/data" => return Some(br#"{"modules":[]}"#.to_vec()),
        "/x/web-interface/nav" => json!({"wbi_img": {
            "img_url": "https://i0.hdslb.com/0123456789abcdef0123456789abcdef.png",
            "sub_url": "https://i0.hdslb.com/abcdef0123456789abcdef0123456789.png"
        }}),
        "/x/web-interface/wbi/search/all/v2" | "/x/web-interface/wbi/search/type"
            if !matches!(replay, Replay::Screenshots) =>
        {
            json!({
                "numPages": 1,
                "result": [{
                    "type":"video", "bvid":Bvid::from_aid(NonZeroU64::MIN)?.as_str(),
                    "title":"海岸观测", "author":"观测员", "duration":"03:00"
                }]
            })
        }
        "/x/web-interface/suggest" if offline => json!({
            "result": {"tag": [{"value": "海岸观测"}]}
        }),
        "/x/web-interface/wbi/index/top/feed/rcmd" => {
            let count = if matches!(replay, Replay::Memory(BenchFixture::Home | BenchFixture::Comments))
            {
                500
            } else {
                40
            };
            let start = 1 + number("fresh_idx").unwrap_or(0) * count;
            let cards = (start..start + count)
                .map(|id| {
                    json!({
                        "aid": id, "cid": id, "title": format!("封面 {id}"),
                        "pic": format!("https://i0.hdslb.com/bfs/archive/{id}.jpg"),
                        "owner": {"mid": 1, "name": "测试"}, "duration": 3,
                    })
                })
                .collect::<Vec<_>>();
            json!({"item": cards})
        }
        "/x/v2/feed/index" if offline => {
            let start = 1 + number("idx").unwrap_or(0);
            let items = (start..start + 20)
                .map(|id| {
                    json!({
                        "card_goto": "av",
                        "param": id.to_string(),
                        "idx": id,
                        "title": format!("封面 {id}"),
                        "cover": format!("https://i0.hdslb.com/bfs/archive/{id}.jpg"),
                        "args": {"up_name": "测试", "up_id": 1, "aid": id},
                        "player_args": {"aid": id, "cid": id, "duration": 180}
                    })
                })
                .collect::<Vec<_>>();
            json!({"items": items})
        }
        "/x/web-interface/popular"
        | "/x/web-interface/popular/precious"
        | "/x/web-interface/ranking/v2"
        | "/x/web-interface/popular/series/one"
            if offline =>
        {
            json!({"list": offline_video_cards(1, 20), "no_more": true})
        }
        "/pgc/web/rank/list" | "/pgc/season/rank/web/list" if offline => {
            let list = (1..=12)
                .map(|i| {
                    json!({
                        "season_id": 26300 + i,
                        "title": format!("自然手记 · 第 {i} 季"),
                        "cover": format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),
                        "badge": "独家",
                        "stat": {"view": 5000 * i, "danmaku": 100 * i},
                        "new_ep": {"index_show": "全12话"}
                    })
                })
                .collect::<Vec<_>>();
            json!({"list": list})
        }
        "/x/web-interface/popular/series/list" if offline => json!({
            "list": [
                {"number": 1, "name": "2026年第1期 01.01-01.07", "subject": "每周精选"}
            ]
        }),
        "/pgc/season/index/condition" if offline => json!({
            "order": [{"field": "3", "name": "追番人数", "sort": "0"}],
            "filter": [{
                "field": "area",
                "name": "地区",
                "values": [{"keyword": "-1", "name": "全部"}, {"keyword": "2", "name": "日本"}]
            }]
        }),
        "/pgc/season/index/result" if offline => {
            let list = (1..=12)
                .map(|i| {
                    json!({
                        "season_id": 26280 + i,
                        "title": format!("沿海旅行手记 · 第 {i} 季"),
                        "cover": format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),
                        "index_show": "全12话"
                    })
                })
                .collect::<Vec<_>>();
            json!({"has_next": 0, "list": list})
        }
        "/x/v2/space" if offline => {
            let uid = number("vmid").unwrap_or(2);
            let bvid = Bvid::from_aid(NonZeroU64::MIN)?.as_str().to_owned();
            json!({
                "card": {
                    "name": format!("观测员 {uid}"),
                    "face": format!("https://i0.hdslb.com/bfs/archive/{uid}.jpg"),
                    "sign": "海岸观测记录",
                    "attention": 12,
                    "fans": 3456,
                    "level_info": {"current_level": 6}
                },
                "tab2": [
                    {"param": "home", "title": "主页"},
                    {"param": "dynamic", "title": "动态"},
                    {"param": "contribute", "title": "投稿", "items": [{"param": "video", "title": "视频"}]}
                ],
                "default_tab": "home",
                "medal": 1,
                "archive": {
                    "item": [{
                        "title": "空间示例视频 1",
                        "cover": "https://i0.hdslb.com/bfs/archive/1.jpg",
                        "bvid": bvid,
                        "param": "1",
                        "duration": 180,
                        "play": 1200,
                        "ctime": 1700000000
                    }]
                }
            })
        }
        "/x/web-interface/card" if offline => json!({
            "space": {"l_img": "https://i0.hdslb.com/bfs/archive/3.jpg"}
        }),
        "/x/space/wbi/acc/info" if offline => {
            let uid = number("mid").unwrap_or(2);
            json!({
                "mid": uid,
                "name": format!("观测员 {uid}"),
                "face": format!("https://i0.hdslb.com/bfs/archive/{uid}.jpg"),
                "sign": "海岸观测记录",
                "level": 6
            })
        }
        "/x/v2/space/archive/cursor"
        | "/x/v2/space/archive/charging"
        | "/x/v2/space/bangumi"
        | "/x/v2/space/comic"
        | "/x/v2/space/coinarc"
        | "/x/v2/space/likearc"
            if offline =>
        {
            let bvid = Bvid::from_aid(NonZeroU64::MIN)?.as_str().to_owned();
            json!({
                "item": [{
                    "title": "空间示例视频 1",
                    "cover": "https://i0.hdslb.com/bfs/archive/1.jpg",
                    "bvid": bvid,
                    "param": "1",
                    "duration": 180,
                    "play": 1200,
                    "ctime": 1700000000
                }],
                "has_next": false
            })
        }
        path if path.starts_with("/bfs/archive/") => {
            let id = path.rsplit_once('/')?.1.split_once('.')?.0.parse::<u32>().ok()?;
            let pixels = image::RgbImage::from_fn(384, 216, |x, y| {
                if fixed {
                    let [r, g, b] =
                        [[32, 105, 124], [98, 74, 125], [156, 81, 52], [49, 95, 75]][id as usize % 4];
                    let slope = (x + id * 37) % 384;
                    let level = if y > 170 - slope / 6 {
                        0
                    } else if y > 95 + slope / 6 {
                        28
                    } else if (slope as i32 - 230).pow(2) + (y as i32 - 64).pow(2) < 900 {
                        117
                    } else {
                        65 - y / 4
                    };
                    return image::Rgb([r, g, b].map(|v: u32| (v + level).min(255) as u8));
                }
                image::Rgb([(x + id) as u8, (y + id / 256) as u8, (id + x + y) as u8])
            });
            let mut bytes = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut bytes)
                .encode_image(&pixels)
                .ok()?;
            return Some(bytes);
        }
        "/pgc/season/web/related/recommend" if fixed => {
            let seasons = (1..=6)
                .map(|i| {
                    json!({
                        "season_id": 26300+i, "title":format!("自然手记 · 第 {i} 季"),
                        "cover":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),
                        "subtitle": "全 12 话"
                    })
                })
                .collect::<Vec<_>>();
            json!({"season":seasons})
        }
        "/pgc/view/web/season" if fixed => {
            let episodes=(1..=12).map(|i|json!({
                "id":i,"aid":i,"cid":i,"title":i.to_string(),"long_title":format!("第 {i} 话 · 海岸线"),
                "cover":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),"duration":1440000
            })).collect::<Vec<_>>();
            let seasons = (1..=3)
                .map(|i| json!({"season_id":26280+i,"season_title":format!("第 {i} 季")}))
                .collect::<Vec<_>>();
            json!({"season_id":26281,"media_id":121,"title":"沿海旅行手记","type":1,"cover":"https://i0.hdslb.com/bfs/archive/6.jpg","seasons":seasons,"episodes":episodes})
        }
        "/xlive/app-interface/v2/index/feed" if fixed => {
            let rooms=(1..=24).map(|i|json!({"card_type":"small_card_v1","card_data":{"small_card_v1":{
                "roomid":i,"uid":i,"title":format!("沿海观测 · 机位 {i:02}"),"uname":format!("观测员 {i:02}"),
                "area_name":"自然","cover":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"),"online":120*i
            }}})).collect::<Vec<_>>();
            json!({"card_list":rooms,"has_more":0})
        }
        "/x/web-interface/view" => {
            let id = number("aid").and_then(NonZeroU64::new).unwrap_or(NonZeroU64::MIN);
            if fixed {
                json!({
                    "aid":id,"bvid":Bvid::from_aid(id)?.as_str(),"cid":id,
                    "title":"从潮汐到星空 · 海岸观测笔记（上）","duration":724,
                    "pic":"https://i0.hdslb.com/bfs/archive/7.jpg",
                    "owner":{"mid":1,"name":"海岸观测站","face":"https://i0.hdslb.com/bfs/archive/4.jpg"},
                    "stat":{"view":236789,"like":2531,"coin":423,"favorite":1802,"reply":128,"danmaku":73},
                    "pubdate":1640995200,"desc":"沿着海岸线，记录一天中光线、风向和潮汐的变化。",
                    "pages":[{"cid":id,"page":1,"part":"清晨与海","duration":724}]
                })
            } else {
                json!({
                    "aid": id, "bvid": Bvid::from_aid(id)?.as_str(), "cid": id,
                    "title": format!("视频 {id}"), "owner": {"name": "测试", "mid": 1},
                    "pages": [{"cid": id, "page": 1, "duration": duration}]
                })
            }
        }
        "/x/player/wbi/playurl" | "/x/player/playurl" => json!({
            "quality": 64, "format": "mp4", "timelength": duration * 1000,
            "durl": [{"url": format!("https://media.invalid/{}.mp4", number("cid").unwrap_or(1)), "length": duration * 1000}]
        }),
        "/x/v2/dm/web/view" => return Some(super::danmaku::sample_index()),
        "/x/v2/dm/web/seg.so" if mixed => {
            return std::fs::read(std::env::var_os("GILIGILI_PERF_SEGMENT")?).ok();
        }
        "/x/v2/dm/web/seg.so" => {
            return Some(super::danmaku::sample_segment(number("oid").unwrap_or(1)));
        }
        "/x/emote/package" | "/x/emote/user/panel/web" if fixed => {
            let emotes = (1..=24).map(|i|json!({"text":format!("[风景{i}]"),"url":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg")})).collect::<Vec<_>>();
            json!({"packages":[{"type":1,"text":"小黄脸","url":"https://i0.hdslb.com/bfs/archive/3.jpg","emote":emotes}]})
        }
        "/x/article/viewinfo" => json!({"title": "评论列表", "mid": 1}),
        "/x/v2/reply/wbi/main" => {
            let oid = number("oid").unwrap_or(1);
            let large = matches!(replay, Replay::Memory(BenchFixture::Comments));
            let replies = (1..=if large { 10_000 } else { 128 })
                .map(|i| {
                    if large {
                        let text = "第一次看到这么漂亮的风景，想知道这是在哪里拍摄的。".repeat(if i % 5 == 0 { 6 } else { 1 });
                        json!({
                            "rpid":i, "mid":i, "ctime":1700000000,
                            "member":{"mid":i.to_string(),"uname":format!("观众 {i}"),"avatar":format!("https://i0.hdslb.com/bfs/archive/{}.jpg", 10000 + i % 100)},
                            "content":{"message":format!("评论 {oid} / {i} {text}")}
                        })
                    } else if fixed {
                        json!({
                            "rpid":i,"mid":i,"ctime":1640995200,
                            "member":{"mid":i.to_string(),"uname":format!("观测员 {i:02}"),"avatar":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg")},
                            "content":{"message":if i%2==0 {"这段海浪声很适合在傍晚听。"} else {"00:36 远处的灯塔刚好亮了，下一期会介绍潮汐的变化吗？"}}
                        })
                    } else {json!({
                        "rpid": i, "mid": 1, "ctime": 1700000000,
                        "member": {"mid": "1", "uname": "测试"},
                        "content": {"message": format!("评论 {oid} / {i}")}
                    })}
                })
                .collect::<Vec<_>>();
            json!({"cursor": {"all_count": replies.len(), "is_end": true}, "replies": replies})
        }
        "/x/polymer/web-dynamic/v1/feed/all" if fixed => {
            let items = (1..=8)
                .map(|i| {
                    let text = if i % 2 == 1 {
                        "清晨六点的潮汐，远处的灯塔在雾里。"
                    } else {
                        "今天整理完了海岸旅行的照片，下周一起看星星。"
                    };
                    json!({
                        "id_str":i.to_string(), "type":"DYNAMIC_TYPE_WORD",
                        "modules":{
                            "module_author":{
                                "mid":i, "name":format!("观测员 {i:02}"), "pub_ts":1640995200,
                                "face":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg")
                            },
                            "module_dynamic":{"desc":{"text":text}},
                            "module_stat":{"like":{"count":i*4},"comment":{"count":i},"forward":{"count":0}}
                        }
                    })
                })
                .collect::<Vec<_>>();
            json!({"items":items,"has_more":false})
        }
        "/x/polymer/web-dynamic/v1/portal" if fixed => {
            let items = (1..=8)
                .map(|i| {
                    json!({
                        "mid":i, "name":format!("观测员 {i:02}"),
                        "face":format!("https://i0.hdslb.com/bfs/archive/{i}.jpg")
                    })
                })
                .collect::<Vec<_>>();
            json!({"up_list":{"items":items,"has_more":false},"live_users":{"count":0,"items":[]}})
        }
        "/x/polymer/web-dynamic/v1/feed/space" => {
            let uid = number("host_mid").unwrap_or(1);
            let items = (1..=128)
                .map(|i| {
                    json!({
                        "id_str": i.to_string(), "type": "DYNAMIC_TYPE_WORD",
                        "modules": {
                            "module_author": {"mid": uid, "name": "测试", "pub_ts": 1700000000},
                            "module_dynamic": {"desc": {"text": format!("动态 {uid} / {i}")}}
                        }
                    })
                })
                .collect::<Vec<_>>();
            json!({"items": items, "has_more": false})
        }
        "/x/web-interface/archive/related" | "/x/tag/archive/tags" => json!([]),
        "/x/player/online/total" => json!({"total":"1"}),
        _ => json!({}),
    };
    serde_json::to_vec(&json!({"code": 0, "data": data})).ok()
}
