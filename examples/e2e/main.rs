mod coin;

use std::{env, fs, num::NonZeroU64, path::Path, process::ExitCode, sync::Arc};

use app_core::{
    Application,
    accounts::{Buvid, Session},
    backup::LocalData,
    links::Bvid,
    video::VideoAccount,
};
use app_ui::Settings;
use serde::Deserialize;
use storage::{backup::WebDav, cache::MemoryCache};

const ACCOUNT_FILE: &str = ".secret/e2e-account.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountSelector {
    account: String,
    uid: NonZeroU64,
}

struct E2e {
    app: Application,
    session: Session,
    buvid: Option<Buvid>,
}

impl E2e {
    fn connect() -> Result<Self, String> {
        let data = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(ACCOUNT_FILE))
            .map_err(|_| format!("无法读取 {ACCOUNT_FILE}。"))?;
        let selector: AccountSelector = serde_json::from_slice(&data)
            .map_err(|_| format!("{ACCOUNT_FILE} 需要包含账号名 account 和非零数字 uid。"))?;
        let (session, buvid) = storage::accounts::read_saved_session(selector.uid)?
            .ok_or_else(|| format!("GiliGili 中没有保存账号 {} 的会话。", selector.account))?;
        if session.account().name != selector.account {
            return Err(format!(
                "{ACCOUNT_FILE} 中的账号名与 UID 在本地账号库中不匹配。"
            ));
        }
        let settings: Settings = storage::backup::LocalFiles
            .load_settings()
            .map_err(|_| "无法读取 GiliGili 设置。")?;
        let network = settings.network();
        let remote = adapter::connect(network, Arc::new(MemoryCache::new(network.cache_max_bytes)))
            .map_err(|_| "无法初始化 GiliGili 网络连接。")?;
        let app = Application::new(
            remote,
            storage::Repositories,
            WebDav,
            storage::offline::LocalFiles,
        );
        let session = app
            .authentication()
            .recheck_session(&session, buvid.as_ref())
            .map_err(|error| format!("E2E 账号会话校验失败。{error}"))?;
        Ok(Self {
            app,
            session,
            buvid,
        })
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let args: Vec<_> = args.iter().map(|arg| arg.to_str()).collect();
    let coin_test = match args.as_slice() {
        [] | [Some("--help" | "-h")] => {
            println!(
                "cargo run --example e2e -- check-account\n\
                 cargo run --example e2e -- coin <BV号> [--submit]\n\n\
                 账号由 {ACCOUNT_FILE} 指定。coin 默认读取状态，--submit 实际投 1 枚并同时点赞。"
            );
            return Ok(());
        }
        [Some("check-account")] => None,
        [Some("coin"), Some(bvid)] | [Some("coin"), Some(bvid), Some("--submit")] => Some((
            Bvid::parse(bvid).ok_or("请输入有效的 BV 号。")?,
            args.len() == 3,
        )),
        _ => return Err("参数无效。使用 --help 查看用法。".into()),
    };

    let e2e = E2e::connect()?;
    let account = e2e.session.account();
    println!("E2E 账号 {}（UID {}）会话有效。", account.name, account.mid);
    let Some((bvid, submit)) = coin_test else {
        return Ok(());
    };
    let cookie = e2e.session.cookie_header(e2e.buvid.as_ref());
    let video_account = VideoAccount {
        cookie: &cookie,
        mid: account.mid,
        csrf: e2e.session.csrf(),
        access_key: e2e.session.access_key(),
    };
    coin::run(&e2e.app, &video_account, bvid, submit)
}
