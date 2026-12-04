use std::{fmt, thread, time::Duration};

use app_core::{
    Application, RequestError,
    links::{Bvid, VideoId},
    video::{CoinAmount, VideoAccount, Vote},
};

const POLL_ATTEMPTS: usize = 5;
const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
struct CoinState {
    coins: u8,
    vote: Vote,
}

impl fmt::Display for CoinState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let vote = match self.vote {
            Vote::None => "未投票",
            Vote::Like => "已点赞",
            Vote::Dislike => "已点踩",
        };
        write!(f, "已投 {} 枚，{vote}", self.coins)
    }
}

pub(super) fn run(
    app: &Application,
    account: &VideoAccount<'_>,
    bvid: Bvid,
    submit: bool,
) -> Result<(), String> {
    let id = VideoId::Bv(bvid);
    let detail = app
        .catalog()
        .detail(&id)
        .map_err(|error| request_error("读取视频详情", error))?;
    if !detail.matches_id(&id) || detail.redirected_episode.is_some() {
        return Err("请选择直接打开普通视频详情的 BV 号。".into());
    }
    let target = detail.target().ok_or("视频详情缺少有效的稿件 ID。")?;
    let actions = app.video_actions();
    let read = || {
        let relation = actions
            .video_relation(&target, account)
            .map_err(|error| request_error("读取投币状态", error))?;
        Ok(CoinState {
            coins: relation.coins,
            vote: relation.vote,
        })
    };
    let before = read()?;
    println!("{} 当前{before}。", target.bvid);
    if !submit {
        return Ok(());
    }

    let owner = detail.owner_id.ok_or("视频详情缺少有效的作者 UID。")?;
    if owner == account.mid {
        return Err("请选择其他账号发布的视频。".into());
    }
    let amount = CoinAmount::One;
    if !amount.fits(before.coins) {
        return Err(format!("该视频的剩余可投额度不足。{before}。"));
    }
    account
        .csrf()
        .map_err(|_| "测试账号会话缺少投币所需的 CSRF 凭据。")?;

    let expected = CoinState {
        coins: before.coins + amount.count(),
        vote: Vote::Like,
    };
    let submission = actions
        .coin_video(&target, account, amount, true)
        .map_err(|error| request_error("提交投币", error));
    let mut unchanged_reads = 0;
    let mut last_observation = String::new();
    for attempt in 0..POLL_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(POLL_INTERVAL);
        }
        match (&submission, read()) {
            (Ok(()), Ok(current)) if current == expected => {
                println!("投币验收通过。{} 当前{current}。", target.bvid);
                return Ok(());
            }
            (Err(error), Ok(current)) if current != before => {
                return Err(format!(
                    "{error}复查读到「{current}」，提交前为「{before}」。无法确认提交结果。"
                ));
            }
            (_, Ok(current)) => {
                if current == before {
                    unchanged_reads += 1;
                }
                last_observation = format!("最后一次复查读到「{current}」。");
            }
            (_, Err(error)) => last_observation = error,
        }
    }

    match submission {
        Ok(()) => Err(format!(
            "投币请求已返回成功，预期「{expected}」。{last_observation}投币验收未通过。"
        )),
        Err(error) if unchanged_reads == POLL_ATTEMPTS => {
            Err(format!("{error}{POLL_ATTEMPTS} 次复查均读到「{before}」。"))
        }
        Err(error) => Err(format!(
            "{error}复查有失败，无法确认投币状态。{last_observation}"
        )),
    }
}

fn request_error(operation: &str, error: RequestError) -> String {
    let reason = match error {
        RequestError::Retryable(_) => "请求结果未确认",
        RequestError::InvalidResponse(_) => "哔哩哔哩响应无效",
        RequestError::Unavailable(_) => "该资源或操作不可用",
        RequestError::SignIn(_) => "当前账号会话无法用于该操作",
    };
    format!("{operation}失败。{reason}。")
}
