use std::{
    env,
    error::Error,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use app_core::{accounts::Purpose, links::Bvid, pgc::SeasonLink};
use app_ui::playback_test::{self, Input, Sample, Step};
use serde_json::json;
use storage::{backup, cache::Cache, offline};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn related(input: &str) -> Result<Input> {
    if let Some(id) = Bvid::parse(input) {
        return Ok(Input::Related(id));
    }
    let (prefix, digits) = input.split_at_checked(2).ok_or("需要 BV、ep 或 ss 号")?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("需要有效的分集或作品编号".into());
    }
    let id = digits.parse()?;
    Ok(Input::RelatedSeason(match prefix {
        "ep" => SeasonLink::Episode(id),
        "ss" => SeasonLink::Season(id),
        _ => return Err("需要 BV、ep 或 ss 号".into()),
    }))
}

fn main() -> Result<()> {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err("隐藏窗口播放测试目前仅支持 macOS 和 Linux".into());
    }
    if let Some(input) = env::var_os("GILIGILI_PLAYBACK_WORKER") {
        let input = if let Some(second) = env::var_os("GILIGILI_PLAYBACK_SECOND") {
            Input::Journey(input.into(), second.into())
        } else if env::var_os("GILIGILI_PLAYBACK_CONTROLS").is_some() {
            Input::Controls(input.into())
        } else if let Ok(mode) = env::var("GILIGILI_TEST_CARDS") {
            match mode.as_str() {
                "mine" => Input::Mine,
                "library" => Input::Library,
                "favorites" if input == "categories" => Input::FavoriteCategories,
                "favorites" => Input::Favorites,
                "cached" | "cached-full" => {
                    let id = input.to_str().and_then(Bvid::parse).ok_or("离线缓存测试需要 BV 号")?;
                    if mode == "cached-full" {
                        Input::CachedList(id)
                    } else {
                        Input::Cached(id)
                    }
                }
                "search" => Input::Search,
                "space" => {
                    Input::Space(input.to_str().and_then(Bvid::parse).ok_or("空间测试需要 BV 号")?)
                }
                "home" if input == "home" => Input::Home(None),
                "home" => {
                    Input::Home(Some(input.to_str().and_then(Bvid::parse).ok_or("预览测试需要 BV 号")?))
                }
                "finished" => {
                    Input::Finished(input.to_str().and_then(Bvid::parse).ok_or("播完推荐需要 BV 号")?)
                }
                "related" => related(input.to_str().ok_or("推荐编号无效")?)?,
                _ => return Err("无效的卡片测试类型".into()),
            }
        } else if let Some(bvid) = input.to_str().and_then(Bvid::parse) {
            Input::Online(bvid)
        } else {
            Input::File(input.into())
        };
        return worker(input);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    if let Some(
        flag @ ("--mine" | "--library" | "--favorites" | "--cached" | "--search" | "--space" | "--home"
        | "--related" | "--finished"),
    ) = args.first().map(String::as_str)
    {
        let (mode, input) = match (flag, &args[1..]) {
            ("--mine", []) => (CardTest::Mine, "mine"),
            ("--library", []) => (CardTest::Library, "library"),
            ("--favorites", []) => (CardTest::Favorites, "favorites"),
            ("--favorites", [scope]) if scope == "categories" => (CardTest::Favorites, "categories"),
            ("--cached", [id, scope]) if scope == "full" => {
                Bvid::parse(id).ok_or("离线缓存测试需要 BV 号")?;
                (CardTest::CachedList, id.as_str())
            }
            ("--cached", [id]) => {
                Bvid::parse(id).ok_or("离线缓存测试需要 BV 号")?;
                (CardTest::Cached, id.as_str())
            }
            ("--space", [id]) => {
                Bvid::parse(id).ok_or("空间测试需要 BV 号")?;
                (CardTest::Space, id.as_str())
            }
            ("--search", []) => (CardTest::Search, "search"),
            ("--home", []) => (CardTest::Home, "home"),
            ("--home", [id]) => {
                Bvid::parse(id).ok_or("预览测试需要 BV 号")?;
                (CardTest::Home, id.as_str())
            }
            ("--related", [id]) => {
                related(id)?;
                (CardTest::Related, id.as_str())
            }
            ("--finished", [id]) => {
                Bvid::parse(id).ok_or("播完推荐需要 BV 号")?;
                (CardTest::Finished, id.as_str())
            }
            _ => {
                return Err(
                    "用法：--mine、--library、--favorites [categories]、--cached BV号 [full]、--space BV号、--search、--home [预览 BV 号]、--related BV号|ep号|ss号 或 --finished BV号"
                        .into(),
                );
            }
        };
        return run(input, Mode::Cards(mode));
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
    Cards(CardTest),
    Controls,
    Journey,
}

#[derive(Clone, Copy)]
enum CardTest {
    Mine,
    Library,
    Favorites,
    Cached,
    CachedList,
    Space,
    Search,
    Home,
    Related,
    Finished,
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
        let (name, source, seconds) = match mode {
            Mode::Cards(_) => return Err("相关推荐测试需要 BV、ep 或 ss 号".into()),
            Mode::Metrics => ("1080p60.mp4", "testsrc2=size=1920x1080:rate=60", "15"),
            Mode::Controls => ("controls.mp4", "testsrc2=size=320x180:rate=30", "15"),
            Mode::Journey => ("first.mp4", "testsrc2=size=320x180:rate=30", "20"),
        };
        let file = root.path().join(name);
        generate(&file, source, seconds)?;
        if matches!(mode, Mode::Journey) {
            let second = root.path().join("second.mp4");
            generate(&second, "testsrc2=size=480x270:rate=30", "10")?;
            command.env("GILIGILI_PLAYBACK_SECOND", second);
        }
        file
    } else if matches!(mode, Mode::Cards(_))
        || matches!(mode, Mode::Metrics) && Bvid::parse(input).is_some()
    {
        input.into()
    } else {
        Path::new(input).canonicalize()?
    };
    eprintln!("播放测试 {input}");
    if matches!(mode, Mode::Controls) {
        command.env("GILIGILI_PLAYBACK_CONTROLS", "1");
    }
    if let Mode::Cards(test) = mode {
        let accounts = env::var_os("GILIGILI_TEST_ACCOUNTS").ok_or("需要只读测试账号库")?;
        command.env("GILIGILI_TEST_ACCOUNTS", Path::new(&accounts).canonicalize()?);
        if let Some(output) = env::var_os("GILIGILI_PLAYBACK_OUTPUT") {
            std::fs::create_dir_all(&output)?;
            command.env("GILIGILI_PLAYBACK_OUTPUT", Path::new(&output).canonicalize()?);
        }
        command.env(
            "GILIGILI_TEST_CARDS",
            match test {
                CardTest::Related => "related",
                CardTest::Finished => "finished",
                CardTest::Home => "home",
                CardTest::Search => "search",
                CardTest::Mine => "mine",
                CardTest::Library => "library",
                CardTest::Favorites => "favorites",
                CardTest::Cached => "cached",
                CardTest::CachedList => "cached-full",
                CardTest::Space => "space",
            },
        );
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
            Mode::Controls => 25,
            Mode::Journey | Mode::Cards(CardTest::Related) => 45,
            Mode::Cards(_) => 90,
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

fn worker(input: Input) -> Result<()> {
    let source = match &input {
        Input::File(path) | Input::Controls(path) | Input::Journey(path, _) => {
            path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        }
        Input::Online(id) | Input::Related(id) | Input::Finished(id) => id.to_string(),
        Input::RelatedSeason(link) => link.address(),
        Input::Space(id) | Input::Cached(id) | Input::CachedList(id) => id.to_string(),
        Input::Mine => "mine".into(),
        Input::Library => "library".into(),
        Input::Favorites => "favorites".into(),
        Input::FavoriteCategories => "favorite-categories".into(),
        Input::Search => "search".into(),
        Input::Home(id) => id.as_ref().map_or_else(|| "home".into(), ToString::to_string),
    };
    let purposes: &[Purpose] = match input {
        Input::Related(_) | Input::Search => &[Purpose::Recommendations],
        Input::RelatedSeason(_) => &[Purpose::Playback],
        Input::Mine | Input::Space(_) => &[Purpose::Main, Purpose::Recommendations],
        Input::Library => &[Purpose::Main, Purpose::History, Purpose::Recommendations],
        Input::Favorites | Input::FavoriteCategories => &[Purpose::Main],
        Input::Cached(_) | Input::CachedList(_) => {
            &[Purpose::Main, Purpose::Playback, Purpose::Recommendations]
        }
        Input::Home(_) | Input::Finished(_) => &[Purpose::Recommendations, Purpose::Playback],
        _ => &[],
    };
    if !purposes.is_empty() {
        let root = env::current_dir()?;
        storage::set_roots(root.join("files"), root.join("cache"))?;
    }
    let preview = if let Input::Home(id) = &input {
        id.clone()
    } else {
        None
    };
    let cached = match &input {
        Input::Cached(id) | Input::CachedList(id) => Some(id.clone()),
        _ => None,
    };
    let offline_ui = matches!(input, Input::Journey(..) | Input::Controls(_));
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
            let remote = adapter::connect(&prefs, cache, adapter::MediaBudget::Standard)?;
            if !purposes.is_empty() {
                let profile = RecommendationProfile::verified(&remote, purposes)?;
                let app =
                    app_core::Application::new(remote, profile, backup::WebDav, offline::LocalFiles)
                        .with_snapshots(storage::snapshots::PageSnapshots::open_or_memory());
                if let Some(id) = preview {
                    cache_preview(&app, id)?;
                }
                if let Some(id) = cached {
                    seed_cached(&app, id).map_err(|e| format!("无法准备离线缓存测试，{e}"))?;
                }
                return Ok(app);
            }
            let app = app_core::Application::new(
                remote,
                storage::Repositories,
                backup::WebDav,
                offline::LocalFiles,
            )
            .with_snapshots(storage::snapshots::PageSnapshots::open_or_memory());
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

fn seed_cached(app: &app_core::Application, id: Bvid) -> Result<()> {
    use app_core::{
        accounts::Identity,
        download::Source,
        links::{VideoId, VideoLink},
        offline::{Options, State},
    };
    let user = app.playback_account().map_err(|e| e.diagnostic())?;
    let account = Identity::Saved(user.uid.ok_or("缺少播放账号")?);
    let source = Source::Video(VideoLink { id: VideoId::Bv(id), part: None, start: None });
    let catalog = app
        .downloads()
        .download_catalog(&source, user.cookie.as_ref())
        .map_err(|e| e.diagnostic())?;
    let episodes = catalog
        .entries()
        .take(16)
        .map(|(_, episode)| episode.clone())
        .collect::<Vec<_>>();
    if episodes.len() < 12 {
        return Err("请选择至少有 12 个分集的视频".into());
    }
    let cover = episodes
        .iter()
        .find_map(|episode| episode.cover.as_deref())
        .ok_or("缺少分集封面")?;
    let image = app.catalog().cover(cover).map_err(|e| e.diagnostic())?;
    let mut queue = app.offline().open_queue()?;
    if !queue.entries().is_empty() {
        return Err("需要空的临时下载队列".into());
    }
    let root = env::current_dir()?;
    let clip = root.join("sample.mp4");
    generate(&clip, "testsrc2=size=320x180:rate=30", "20")?;
    let video = json!({"size": clip.metadata()?.len(), "identity": "local", "duration_ms": 20_000});
    let media = serde_json::to_vec(&json!({"video": [video], "duration_ms": 20_000}))?;
    let options = Options::Video { video: 80, audio: None, play_info: false };
    queue.enqueue(episodes, options, account, &root.join("test-episodes"))?;
    for (index, mut entry) in queue.entries().to_vec().into_iter().enumerate() {
        let directory = entry.directory();
        std::fs::create_dir_all(&directory)?;
        std::fs::write(offline::cover_path(&entry), &image)?;
        if index != 0 {
            std::fs::hard_link(&clip, directory.join("video-0.mp4"))?;
            std::fs::write(directory.join("media.json"), &media)?;
        }
        entry.episode.duration_ms = 20_000;
        entry.position_ms = [0, 6_000, 20_000][index % 3];
        entry.state = State::Complete;
        queue.replace(entry)?;
    }
    Ok(())
}

fn cache_preview(app: &app_core::Application, id: Bvid) -> std::result::Result<(), String> {
    use app_core::{
        accounts::AccountScope,
        feed::{Card, CardTarget, Page, Source},
        links::VideoId,
        snapshots,
    };
    let viewer = app
        .read_account(Purpose::Recommendations, AccountScope::SavedOnly)?
        .session
        .ok_or("缺少推荐账号")?;
    let playback = app.playback_account().map_err(|e| e.diagnostic())?;
    let target = VideoId::Bv(id);
    let video = app
        .catalog()
        .detail_for_playback(&target, playback.cookie.as_ref(), playback.authenticated)
        .map_err(|e| e.diagnostic())?;
    let part = video.part(None)?;
    let card = Card {
        target: CardTarget::Video(target),
        cid: Some(part.cid),
        duration: part.duration.map(|d| d.as_secs()),
        title: video.title,
        owner: video.owner,
        cover: video.cover,
        owner_id: video.owner_id,
        aid: video.aid,
        published: video.published_at.and_then(|v| v.try_into().ok()),
        views: video.stats.as_ref().and_then(|stats| stats.views),
        danmaku: video.stats.as_ref().and_then(|stats| stats.danmaku),
        likes: video.stats.as_ref().and_then(|stats| stats.likes),
        categories: Vec::new(),
        reason: None,
        badge: None,
        followed: false,
        app_feedback: None,
    };
    let source = Source::for_account(Some(viewer.account().method));
    if matches!(
        snapshots::home_feed(Some(source))
            .for_reader(Some(viewer.account().mid))
            .write(app.snapshots(), &Page { cards: vec![card], next: None }),
        snapshots::SnapshotWrite::Skipped
    ) {
        return Err("无法保存测试预览页".into());
    }
    Ok(())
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

struct RecommendationProfile(Vec<VerifiedAccount>);

struct VerifiedAccount {
    purposes: Vec<Purpose>,
    session: app_core::accounts::Session,
    buvid: Option<app_core::accounts::Buvid>,
}

impl RecommendationProfile {
    fn verified(
        remote: &impl app_core::accounts::auth::Authentication,
        purposes: &[Purpose],
    ) -> std::result::Result<Self, String> {
        use app_core::accounts::{AccountScope, AccountSelection};
        let file = env::var_os("GILIGILI_TEST_ACCOUNTS").ok_or("需要只读测试账号库")?;
        let db = storage::accounts::AccountStore::open_read_only(file).map_err(|e| e.to_string())?;
        let mut accounts = Vec::<VerifiedAccount>::new();
        for &purpose in purposes {
            let account = AccountSelection::read(&db, purpose, AccountScope::SavedOnly)?;
            let session = account
                .session
                .ok_or_else(|| format!("未配置{}的登录身份", purpose.label()))?;
            let mid = session.account().mid;
            if let Some(existing) = accounts.iter_mut().find(|a| a.session.account().mid == mid) {
                existing.purposes.push(purpose);
            } else {
                let verified = remote
                    .recheck_session(&session, account.buvid.as_ref())
                    .map_err(|_| "测试账号校验失败")?;
                if verified.account().mid != mid {
                    return Err("测试账号不匹配".into());
                }
                accounts.push(VerifiedAccount {
                    purposes: vec![purpose],
                    session: verified,
                    buvid: account.buvid,
                });
            }
            println!("已验证{}的登录状态", purpose.label());
        }
        Ok(Self(accounts))
    }
}

impl app_core::Repositories for RecommendationProfile {
    fn accounts(&self) -> std::result::Result<Box<dyn app_core::accounts::Accounts>, String> {
        use app_core::accounts::{Accounts, Identity, LoginRequest};
        let store = storage::accounts::AccountStore::in_memory().map_err(|e| e.to_string())?;
        for account in &self.0 {
            store.login(LoginRequest::Add, &account.session)?;
        }
        store.assign(&Purpose::ALL, Identity::Guest)?;
        for account in &self.0 {
            let id = Identity::Saved(account.session.account().mid);
            store.set_buvid(id, account.buvid.as_ref()).map_err(|e| e.to_string())?;
            store.assign(&account.purposes, id)?;
        }
        Ok(Box::new(store))
    }

    fn history(&self) -> std::result::Result<Box<dyn app_core::history::History>, String> {
        app_core::Repositories::history(&storage::Repositories)
    }
}
