use std::{
    env,
    error::Error,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use app_ui::playback_test::{self, Input, Sample, Step};
use serde_json::json;
use storage::{backup, cache::Cache, offline};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err("隐藏窗口播放测试目前仅支持 macOS 和 Linux".into());
    }
    if let Some(input) = env::var_os("GILIGILI_PLAYBACK_WORKER") {
        let input = if let Some(second) = env::var_os("GILIGILI_PLAYBACK_SECOND") {
            Input::Journey(input.into(), second.into())
        } else if env::var_os("GILIGILI_PLAYBACK_TRAY").is_some() {
            Input::Tray(input.into())
        } else if env::var_os("GILIGILI_PLAYBACK_CONTROLS").is_some() {
            Input::Controls(input.into())
        } else if let Some(bvid) = input.to_str().and_then(app_core::links::Bvid::parse) {
            Input::Online(bvid)
        } else {
            Input::File(input.into())
        };
        return worker(input);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    #[cfg(all(target_os = "macos", feature = "screenshots"))]
    if let Some(directory) = env::var_os("GILIGILI_SCREENSHOTS") {
        let profile = tempfile::tempdir()?;
        storage::set_roots(profile.path().join("files"), profile.path().join("cache"))?;
        let group = env::var("GILIGILI_SCREENSHOT_GROUP").unwrap_or_else(|_| "all".into());
        if env::var_os("GILIGILI_SCREENSHOT_FIXED").is_some()
            && matches!(group.as_str(), "media" | "room")
        {
            generate(
                Path::new(&env::var("GILIGILI_SCREENSHOT_VIDEO")?),
                "testsrc2=size=960x540:rate=24",
                "30",
            )?;
        }
        return worker(Input::Screenshots(directory.into(), group));
    }
    if args == ["--tray"] {
        return run("local", Mode::Tray);
    }
    if args == ["--journey"] {
        return run("local", Mode::Journey);
    }
    if args.first().is_some_and(|arg| arg == "--controls") {
        if args.len() > 2 {
            return Err("用法：--controls [本地视频路径]".into());
        }
        return run(args.get(1).map_or("local", String::as_str), Mode::Controls);
    }
    let inputs = if args.is_empty() {
        vec!["local".into(), "BV1GJ411x7h7".into()]
    } else {
        args
    };
    let mut failed = Vec::new();
    for input in inputs {
        if let Err(error) = run(&input, Mode::Metrics) {
            eprintln!("{input} 测试失败，{error}");
            failed.push(input);
        }
    }
    if !failed.is_empty() {
        return Err(failed.join(", ").into());
    }
    Ok(())
}

enum Mode {
    Metrics,
    Controls,
    Tray,
    Journey,
}

fn generate(file: &Path, source: &str, seconds: &str) -> Result<()> {
    let status = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            source,
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=mono",
            "-t",
            seconds,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "120",
            "-c:a",
            "aac",
        ])
        .arg(file)
        .status()?;
    if !status.success() {
        return Err("生成测试视频失败".into());
    }

    Ok(())
}

fn run(input: &str, mode: Mode) -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut command = Command::new(env::current_exe()?);
    let source = if input == "local" {
        let file = root.path().join(match mode {
            Mode::Metrics => "1080p60.mp4",
            Mode::Controls => "controls.mp4",
            Mode::Tray => "tray.mp4",
            Mode::Journey => "first.mp4",
        });
        match mode {
            Mode::Metrics => generate(&file, "testsrc2=size=1920x1080:rate=60", "15")?,
            Mode::Controls => generate(&file, "testsrc2=size=320x180:rate=30", "15")?,
            Mode::Tray => {
                command.env("GILIGILI_PLAYBACK_TRAY", "1");
                generate(&file, "testsrc2=size=320x180:rate=30", "3")?;
            }
            Mode::Journey => {
                let second = root.path().join("second.mp4");
                generate(&file, "testsrc2=size=320x180:rate=30", "20")?;
                generate(&second, "testsrc2=size=480x270:rate=30", "10")?;
                command.env("GILIGILI_PLAYBACK_SECOND", second);
            }
        }
        file
    } else if matches!(mode, Mode::Metrics) && app_core::links::Bvid::parse(input).is_some() {
        input.into()
    } else {
        Path::new(input).canonicalize()?
    };
    eprintln!("播放测试 {input}");
    if matches!(mode, Mode::Controls) {
        command.env("GILIGILI_PLAYBACK_CONTROLS", "1");
    }
    for key in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] {
        command.env_remove(key);
    }
    let mut child = command
        .env("HOME", root.path())
        .env("GILIGILI_PLAYBACK_WORKER", source)
        .current_dir(root.path())
        .spawn()?;
    let deadline = Instant::now()
        + Duration::from_secs(match mode {
            Mode::Controls | Mode::Tray | Mode::Journey => 45,
            Mode::Metrics => 135,
        });
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            return Err(status.to_string().into());
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err("测试进程超时".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(all(target_os = "macos", feature = "screenshots"))]
fn screenshot_account(app: &app_core::Application, path: &Path) -> Result<()> {
    use app_core::accounts::{AccountScope, AccountSelection, LoginRequest, Purpose};
    let source = storage::accounts::AccountStore::open_read_only(path)?;
    let selected = AccountSelection::read(&source, Purpose::Main, AccountScope::SavedOnly)?;
    let session = selected.session.ok_or("本机未设置已登录的主账号")?;
    let verified = app
        .authentication()
        .recheck_session(&session, selected.buvid.as_ref())
        .map_err(|_| "主账号验证失败，请检查登录状态与网络")?;
    let temporary = app.accounts()?;
    temporary.login(LoginRequest::Add, &verified)?;
    temporary.set_buvid(selected.identity, selected.buvid.as_ref())?;
    Ok(())
}

fn worker(input: Input) -> Result<()> {
    let source = match &input {
        Input::File(path) | Input::Tray(path) | Input::Controls(path) | Input::Journey(path, _) => {
            path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        }
        Input::Online(id) => id.to_string(),
        #[cfg(all(target_os = "macos", feature = "screenshots"))]
        Input::Screenshots(..) => String::new(),
    };
    let offline_ui = matches!(input, Input::Journey(..) | Input::Tray(_) | Input::Controls(_));
    #[cfg(all(target_os = "macos", feature = "screenshots"))]
    let account = match &input {
        Input::Screenshots(..) => env::var_os("GILIGILI_SCREENSHOT_ACCOUNT"),
        _ => None,
    };
    #[cfg(all(target_os = "macos", feature = "screenshots"))]
    let fixed = matches!(&input, Input::Screenshots(_, group) if group!="offline")
        && env::var_os("GILIGILI_SCREENSHOT_FIXED").is_some();
    playback_test::run(
        backup::LocalFiles,
        media_mpv_desktop::MpvBackend::default().with_relay(adapter::playback_relay),
        move |prefs| {
            let mut prefs = prefs.clone();
            if offline_ui {
                prefs.proxy = app_core::network::ProxyMode::Manual("http://127.0.0.1:1".parse()?);
                prefs.retry_count = 0;
            }
            let cache = Cache::open_or_memory(prefs.cache_max_bytes);
            #[cfg(all(target_os = "macos", feature = "screenshots"))]
            if fixed {
                if account.is_some() {
                    return Err("固定数据不能加载真实账号".into());
                }
                let app = app_core::Application::new(
                    adapter::screenshot_replay(&prefs, cache),
                    storage::Repositories,
                    backup::WebDav,
                    offline::LocalFiles,
                )
                .with_snapshots(storage::snapshots::PageSnapshots::open_or_memory());
                seed_screenshots(&app)?;
                match env::var("GILIGILI_SCREENSHOT_GROUP").as_deref() {
                    Ok("profile") => {
                        use app_core::accounts::{Account, Cookies, LoginMethod, LoginRequest, Session};
                        let store = app.accounts()?;
                        for (mid, label) in [(72001_u64, "海岸观测员"), (72002, "星空读书会")]
                        {
                            let user = Session::new(
                                Account {
                                    mid: mid.try_into().unwrap(),
                                    name: label.into(),
                                    method: LoginMethod::Cookie,
                                },
                                Cookies::parse("SESSDATA=fixture-only").unwrap(),
                                None,
                            );
                            store.login(LoginRequest::Add, &user)?;
                        }
                    }
                    Ok("history") => seed_history(&app)?,
                    _ => {}
                }
                return Ok(app);
            }
            let app = app_core::Application::new(
                adapter::connect(
                    &prefs,
                    cache,
                    adapter::MediaBudget::Standard,
                    env!("CARGO_PKG_VERSION"),
                ),
                storage::Repositories,
                backup::WebDav,
                offline::LocalFiles,
            )
            .with_snapshots(storage::snapshots::PageSnapshots::open_or_memory());
            #[cfg(all(target_os = "macos", feature = "screenshots"))]
            if let Some(path) = account {
                screenshot_account(&app, Path::new(&path)).map_err(|error| error.to_string())?;
            }
            if offline_ui {
                seed_home(&app)?;
            }
            Ok(app)
        },
        input,
        move |sample| assess(&source, sample),
    );
    Ok(())
}

fn assess(source: &str, sample: Sample) -> bool {
    let first = sample.frames[0];
    let end = first + sample.window();
    let longest = sample
        .frames
        .windows(2)
        .take_while(|w| w[0] < end)
        .map(|w| w[1].min(end) - w[0])
        .max()
        .unwrap_or_default();
    let mut av = sample.av_offsets_ms;
    av.sort_by(f64::total_cmp);
    let p95 = (av.len() >= 10).then(|| av[(av.len() * 95).div_ceil(100) - 1]);
    let mut failures = Vec::new();
    if longest > Duration::from_millis(100) {
        failures.push("交帧间隔超过 100ms".to_owned());
    }
    match p95 {
        None => failures.push("音画样本不足".to_owned()),
        Some(value) if value > 50. => failures.push("音画偏差 P95 超过 50ms".to_owned()),
        _ => {}
    }
    match sample.position {
        None => failures.push("未确认播放位置".to_owned()),
        Some(pos) if (pos - sample.target).abs() > 0.25 => {
            failures.push(format!("播放位置误差超过 250ms，目标 {:.2}s，实际 {pos:.2}s", sample.target))
        }
        _ => {}
    }
    if matches!(sample.step, Step::Forward | Step::Backward) && first > Duration::from_millis(500) {
        failures.push("跳转后首帧距操作超过 500ms".to_owned());
    }
    println!(
        "{}",
        json!({
            "source": source,
            "step": format!("{:?}", sample.step),
            "first_frame_ms": (first.as_secs_f64() * 1000.).round(),
            "max_gap_ms": (longest.as_secs_f64() * 1000.).round(),
            "av_abs_p95_ms": p95.map(f64::round),
            "failures": failures,
        })
    );
    failures.is_empty()
}

fn seed_home(app: &app_core::Application) -> std::result::Result<(), String> {
    use app_core::{
        feed::{Card, CardTarget, Page, Source},
        links::VideoId,
        snapshots,
    };
    let cards = (1..=80)
        .filter_map(std::num::NonZeroU64::new)
        .map(|id| Card {
            target: CardTarget::Video(VideoId::Av(id)),
            title: format!("本地测试视频 {id}"),
            cover: None,
            owner: "测试".into(),
            owner_id: None,
            aid: Some(id),
            cid: None,
            duration: Some(20),
            views: None,
            danmaku: None,
            likes: None,
            published: None,
            categories: Vec::new(),
            reason: None,
            badge: None,
            followed: false,
            app_feedback: None,
        })
        .collect();
    if matches!(
        snapshots::home_feed(Some(Source::Web)).write(app.snapshots(), &Page { cards, next: None }),
        snapshots::SnapshotWrite::Skipped
    ) {
        return Err("写入测试首页失败".into());
    }
    Ok(())
}

#[cfg(all(target_os = "macos", feature = "screenshots"))]
fn seed_history(app: &app_core::Application) -> std::result::Result<(), String> {
    use app_core::{
        history::{LocalWatch, WatchPoint, WatchProgress},
        accounts::Identity,
        links::VideoId,
    };
    let history = app.history()?;
    for i in 1_u64..=8 {
        let id = i.try_into().unwrap();
        let mut video = app
            .catalog()
            .detail_for_playback(&VideoId::Av(id), None, false)
            .map_err(|e| e.to_string())?;
        video.title = format!("海岸旅行笔记 · 第 {i:02} 集");
        video.cover = Some(format!("https://i0.hdslb.com/bfs/archive/{i}.jpg"));
        let part = video.parts.first().ok_or("离线样本缺少分集")?;
        history.save_metadata(&video, part.number).map_err(|e| e.to_string())?;
        history
            .save_review(
                Identity::Guest,
                &video.bvid,
                LocalWatch {
                    part: part.number,
                    point: WatchPoint {
                        cid: part.cid,
                        progress: WatchProgress::At(Duration::from_secs(60 * i)),
                    },
                },
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(all(target_os = "macos", feature = "screenshots"))]
fn seed_screenshots(app: &app_core::Application) -> std::result::Result<(), String> {
    use app_core::{
        feed::{Card, CardTarget, Page, Source, RankCategory, WeeklyIssue},
        links::VideoId,
        snapshots,
    };
    let history = app.history()?;
    for term in ["极光延时摄影", "手绘地图", "日落观测", "三体读书笔记"] {
        history.record_search(term).map_err(|error| error.to_string())?;
    }
    let titles = [
        "潮汐与灯塔",
        "沿着北纬三十度，寻找隐没在群山之间的湖泊与古老村落",
        "手绘城市漫游 · 02",
        "用一台旧相机，记录四季光影中的细微变化",
    ];
    let cards = (1..=32)
        .filter_map(std::num::NonZeroU64::new)
        .map(|id| Card {
            target: CardTarget::Video(VideoId::Av(id)),
            title: format!("{} · {id:02}", titles[(id.get() as usize - 1) % 4]),
            cover: Some(format!("https://i0.hdslb.com/bfs/archive/{id}.jpg")),
            owner: format!("观测员 {id:02}"),
            owner_id: Some(id),
            aid: Some(id),
            cid: Some(id),
            duration: Some(67 * id.get()),
            views: Some(id.get() * 21453),
            danmaku: Some(137),
            likes: Some(531),
            published: Some(1640995200),
            categories: Vec::new(),
            reason: None,
            badge: None,
            followed: false,
            app_feedback: None,
        })
        .collect();
    let page = Page { cards, next: None };
    use app_core::pgc_browse::{
        FilmCategory, IndexCategory, IndexField, IndexFilters, IndexGroup, IndexOption,
        IndexPageSnapshot,
    };
    use app_core::live_browse::LiveArea;
    let store = app.snapshots();
    let issues = vec![WeeklyIssue {
        number: 1,
        name: "第 1 期".into(),
        subject: "山海之间".into(),
        dates: None,
    }];
    let areas = ["音乐", "游戏", "绘画", "户外", "生活", "知识", "体育", "美食"]
        .into_iter()
        .zip(1_u32..)
        .map(|(name, id)| LiveArea {
            id: id.try_into().unwrap(),
            name: name.into(),
            children: vec![],
        })
        .collect();
    let mut writes = vec![
        snapshots::weekly_issues(None).write(store, &issues),
        snapshots::LIVE_AREAS.write(store, &areas),
    ];
    for snapshot in [
        snapshots::home_feed(None),
        snapshots::home_feed(Some(Source::Web)),
        snapshots::home_feed(Some(Source::Desktop)),
        snapshots::home_feed(Some(Source::App)),
        snapshots::ranking(RankCategory::All),
        snapshots::classics(),
        snapshots::weekly(1, None),
    ] {
        writes.push(snapshot.write(store, &page));
    }
    use app_core::{
        pgc::SeasonLink,
        pgc_browse::{BrowseKind, CardPage, PgcCard},
    };
    for (kind, title) in [(BrowseKind::Anime, "沿海旅行手记"), (BrowseKind::Film, "看见群山")]
    {
        let cards = (1..=24)
            .filter_map(std::num::NonZeroU64::new)
            .map(|id| PgcCard {
                target: SeasonLink::Season(id),
                season_id: Some(id),
                title: format!("{title} · {id:02}"),
                cover: Some(format!("https://i0.hdslb.com/bfs/archive/{id}.jpg")),
                badge: None,
                details: vec!["全 12 话".into(), "2022".into()],
            })
            .collect();
        let page = CardPage { cards, has_next: false };
        writes.push(snapshots::featured(kind).write(store, &page));
        let category = match kind {
            BrowseKind::Anime => IndexCategory::Anime,
            BrowseKind::Film => IndexCategory::Film(FilmCategory::Movie),
        };
        let filters = IndexFilters(
            [
                ("地区", IndexField::Region),
                ("风格", IndexField::Style),
                ("年份", IndexField::Year),
                ("状态", IndexField::Status),
                ("排序", IndexField::Order),
            ]
            .into_iter()
            .filter_map(|(label, field)| {
                IndexGroup::new(
                    label.into(),
                    field,
                    vec![IndexOption {
                        name: format!("全部{label}"),
                        keyword: "-1".into(),
                        sort: None,
                    }],
                )
            })
            .collect(),
        );
        writes.push(snapshots::index_filters(category).write(store, &filters));
        writes
            .push(snapshots::index_page(category).write(store, &IndexPageSnapshot::new(filters, page)));
    }
    if writes.contains(&snapshots::SnapshotWrite::Skipped) {
        return Err("固定数据写入失败".into());
    }
    Ok(())
}
