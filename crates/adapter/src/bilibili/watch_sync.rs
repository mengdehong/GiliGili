use std::{num::NonZeroU64, time::Duration};

use app_core::{
    history::{WatchPoint, WatchProgress},
    list::HistoryPosition,
    watch_sync::{RecentWatchPage, WatchRemote, WatchReport},
};
use http::HeaderValue;
use serde::Deserialize;

use super::{Api, RequestError, SITE, http_error, links::Bvid};

const WATCH_READ_TIMEOUT: Duration = Duration::from_millis(1500);
const WATCH_REPORT_TIMEOUT: Duration = Duration::from_secs(4);
const COMPLETED_REPORT_SECONDS: i64 = -1;
const COMPLETED_PLAYER_MILLIS: i64 = COMPLETED_REPORT_SECONDS * 1000;

impl WatchRemote for Api {
    fn recent_watch_page(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<RecentWatchPage, RequestError> {
        self.recent_video_history(after, cookie)
    }

    fn read_watch_point(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<WatchPoint>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let query = self.sign_wbi_query(
            [("bvid", bvid.to_string()), ("cid", cid.to_string())],
            Some(cookie),
        )?;
        let request = self
            .envelope_request("/x/player/wbi/v2", &referer, query, Some(cookie))
            .timeout(WATCH_READ_TIMEOUT);
        let info: WireWatchPoint = self
            .read_envelope(request.call().map_err(http_error)?)?
            .into_data()?;
        info.into_point(uid, cid)
    }

    fn report_watch(
        &self,
        report: &WatchReport,
        cookie: &HeaderValue,
        csrf: &str,
    ) -> Result<(), RequestError> {
        self.web_post_envelope_with_timeout::<serde::de::IgnoredAny>(
            "/x/v2/history/report",
            cookie,
            csrf,
            report_fields(report),
            [],
            Some(WATCH_REPORT_TIMEOUT),
        )?
        .checked()
        .map(|_| ())
    }
}

fn report_fields(report: &WatchReport) -> [(&'static str, String); 3] {
    let progress = match report.point.progress {
        WatchProgress::At(position) => position.as_secs().to_string(),
        WatchProgress::Completed => COMPLETED_REPORT_SECONDS.to_string(),
    };
    [
        ("aid", report.aid.to_string()),
        ("cid", report.point.cid.to_string()),
        ("progress", progress),
    ]
}

#[derive(Deserialize)]
struct WireWatchPoint {
    cid: NonZeroU64,
    login_mid: u64,
    last_play_cid: Option<u64>,
    last_play_time: Option<i64>,
}

impl WireWatchPoint {
    fn into_point(
        self,
        uid: NonZeroU64,
        requested_cid: NonZeroU64,
    ) -> Result<Option<WatchPoint>, RequestError> {
        if self.login_mid == 0 {
            return Err(RequestError::SignIn("观看记录账号的登录已失效。".into()));
        }
        if self.cid != requested_cid || self.login_mid != uid.get() {
            return Err(RequestError::InvalidResponse(
                "哔哩哔哩返回的播放进度与请求的账号或分 P 不符。".into(),
            ));
        }
        let Some(cid) = self.last_play_cid.and_then(NonZeroU64::new) else {
            return Ok(None);
        };
        let progress = match self.last_play_time {
            Some(COMPLETED_PLAYER_MILLIS) => WatchProgress::Completed,
            Some(time) if time >= 0 => WatchProgress::At(Duration::from_millis(time as u64)),
            _ => return Ok(None),
        };
        Ok(Some(WatchPoint { cid, progress }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const UID: NonZeroU64 = NonZeroU64::MIN;
    const CID: NonZeroU64 = NonZeroU64::new(2).unwrap();
    const OTHER_CID: NonZeroU64 = NonZeroU64::new(3).unwrap();

    #[test]
    fn progress_reports_use_aid_cid_and_whole_seconds_or_completion_sentinel() {
        let mut report = WatchReport {
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            aid: NonZeroU64::new(42).unwrap(),
            point: WatchPoint {
                cid: CID,
                progress: WatchProgress::At(Duration::from_millis(7_999)),
            },
        };
        assert_eq!(
            report_fields(&report),
            [
                ("aid", "42".into()),
                ("cid", "2".into()),
                ("progress", "7".into())
            ]
        );
        report.point.progress = WatchProgress::Completed;
        assert_eq!(report_fields(&report)[2], ("progress", "-1".into()));
    }

    #[test]
    fn verified_progress_can_refer_to_a_different_part_and_uses_milliseconds() {
        let info: WireWatchPoint = serde_json::from_value(json!({
            "cid": CID, "login_mid": UID, "last_play_cid": OTHER_CID, "last_play_time": 7_000,
        }))
        .unwrap();
        assert_eq!(
            info.into_point(UID, CID).unwrap(),
            Some(WatchPoint {
                cid: OTHER_CID,
                progress: WatchProgress::At(Duration::from_secs(7)),
            })
        );

        let info: WireWatchPoint = serde_json::from_value(json!({
            "cid": CID, "login_mid": UID, "last_play_cid": OTHER_CID, "last_play_time": -1000,
        }))
        .unwrap();
        assert_eq!(
            info.into_point(UID, CID).unwrap(),
            Some(WatchPoint {
                cid: OTHER_CID,
                progress: WatchProgress::Completed
            })
        );
    }

    #[test]
    fn missing_or_unrecognized_progress_is_unknown() {
        for (cid, time) in [
            (None, None),
            (Some(0), Some(8_000)),
            (Some(2), None),
            (Some(0), Some(0)),
            (Some(2), Some(-1)),
            (Some(2), Some(-50)),
        ] {
            let info = WireWatchPoint {
                cid: CID,
                login_mid: UID.get(),
                last_play_cid: cid,
                last_play_time: time,
            };
            assert_eq!(info.into_point(UID, CID).unwrap(), None);
        }
    }

    #[test]
    fn a_played_part_at_zero_is_not_missing_or_completed() {
        let info = WireWatchPoint {
            cid: CID,
            login_mid: UID.get(),
            last_play_cid: Some(CID.get()),
            last_play_time: Some(0),
        };
        assert_eq!(
            info.into_point(UID, CID).unwrap(),
            Some(WatchPoint {
                cid: CID,
                progress: WatchProgress::At(Duration::ZERO),
            })
        );
    }

    #[test]
    fn unverified_account_or_request_part_is_not_accepted() {
        let info = |uid, cid| WireWatchPoint {
            cid,
            login_mid: uid,
            last_play_cid: Some(CID.get()),
            last_play_time: Some(7_000),
        };
        assert!(matches!(
            info(0, CID).into_point(UID, CID),
            Err(RequestError::SignIn(_))
        ));
        assert!(matches!(
            info(2, CID).into_point(UID, CID),
            Err(RequestError::InvalidResponse(_))
        ));
        assert!(matches!(
            info(UID.get(), OTHER_CID).into_point(UID, CID),
            Err(RequestError::InvalidResponse(_))
        ));
    }
}
