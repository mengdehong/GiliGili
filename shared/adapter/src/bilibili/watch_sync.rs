use std::{num::NonZeroU64, time::Duration};

use app_core::{
    history::{WatchPoint, WatchProgress},
    list::{HistoryPosition, Progress},
    pgc::SeasonLink,
    watch_sync::{RecentWatchPage, SeasonHeartbeat, SeasonWatch, WatchRemote, WatchReport},
};
use http::HeaderValue;
use serde::Deserialize;

use super::{
    Api, RequestError, SITE, api_error, download::AuthenticatedEnvelope, http_error, links::Bvid,
    pgc::SeasonStatus,
};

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
        let info = self.cached_play_info(bvid, cid, &referer, Some(cookie), Some(WATCH_READ_TIMEOUT))?;
        let login_mid = info
            .login_mid
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩返回的播放进度不完整。".into()))?;
        WireWatchPoint {
            cid: info.cid,
            login_mid,
            last_play_cid: info.last_play_cid,
            last_play_time: info.last_play_time,
        }
        .into_point(uid, cid)
    }

    fn read_season_progress(
        &self,
        target: SeasonWatch,
        cookie: &HeaderValue,
    ) -> Result<Option<Progress>, RequestError> {
        let response = self
            .envelope_request(
                "/pgc/view/web/season",
                &SeasonLink::Episode(target.episode).address(),
                [("season_id", target.season.to_string())],
                Some(cookie),
            )
            .timeout(WATCH_READ_TIMEOUT)
            .call()
            .map_err(http_error)?;
        let url = response.url().clone();
        let envelope: AuthenticatedEnvelope<SeasonStatus> = AuthenticatedEnvelope::read(response)?;
        self.transport.observe_api_code(&url, envelope.code);
        envelope.into_data(api_error)?.progress(target)
    }

    fn report_watch(
        &self,
        report: &WatchReport,
        cookie: &HeaderValue,
        csrf: &str,
    ) -> Result<(), RequestError> {
        let (endpoint, fields, query) = match report.season {
            Some(beat) => {
                let fields = heartbeat_fields(report, beat)?;
                let query = self.sign_wbi_query(heartbeat_query(&fields), Some(cookie))?;
                ("/x/click-interface/web/heartbeat", fields, query)
            }
            None => ("/x/v2/history/report", report_fields(report).into(), Default::default()),
        };
        let result = self
            .web_post_envelope_with_timeout::<serde::de::IgnoredAny>(
                endpoint,
                cookie,
                csrf,
                fields,
                query,
                Some(WATCH_REPORT_TIMEOUT),
            )
            .and_then(|envelope| envelope.checked().map(|_| ()));
        self.play_infos.invalidate(|key| key.bvid() != &report.bvid);
        result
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

fn heartbeat_fields(
    report: &WatchReport,
    beat: SeasonHeartbeat,
) -> Result<Vec<(&'static str, String)>, RequestError> {
    let category = beat
        .target
        .category
        .ok_or_else(|| RequestError::Unavailable("缺少作品类型，无法同步分集进度。".into()))?;
    let duration = beat.target.duration.as_secs();
    if duration == 0 {
        return Err(RequestError::Unavailable("缺少分集时长，无法同步观看进度。".into()));
    }
    let position = match report.point.progress {
        WatchProgress::At(time) => time.as_secs().min(duration),
        WatchProgress::Completed => duration,
    };
    let furthest = beat.furthest.as_secs().max(position).min(duration);
    Ok(vec![
        ("aid", report.aid.to_string()),
        ("cid", report.point.cid.to_string()),
        ("sid", beat.target.season.to_string()),
        ("epid", beat.target.episode.to_string()),
        ("type", "4".into()),
        ("sub_type", category.to_string()),
        ("dt", "2".into()),
        ("play_type", "0".into()),
        ("session", beat.session.simple().to_string()),
        ("start_ts", beat.started_at.to_string()),
        ("realtime", beat.played.as_secs().to_string()),
        ("real_played_time", beat.played.as_secs().to_string()),
        ("played_time", position.to_string()),
        ("last_play_progress_time", position.to_string()),
        ("max_play_progress_time", furthest.to_string()),
        ("video_duration", duration.to_string()),
        ("platform", "web".into()),
        ("mobi_app", "web".into()),
        ("device", "web".into()),
        ("spmid", "666.25".into()),
    ])
}

fn heartbeat_query(fields: &[(&'static str, String)]) -> impl Iterator<Item = (&'static str, String)> {
    fields
        .iter()
        .filter_map(|(name, value)| {
            let key = match *name {
                "aid" => "w_aid",
                "dt" => "w_dt",
                "start_ts" => "w_start_ts",
                "realtime" => "w_realtime",
                "played_time" => "w_played_time",
                "real_played_time" => "w_real_played_time",
                "video_duration" => "w_video_duration",
                "last_play_progress_time" => "w_last_play_progress_time",
                _ => return None,
            };
            Some((key, value.clone()))
        })
        .chain([("web_location", "1315873".into())])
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
            season: None,
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            aid: NonZeroU64::new(42).unwrap(),
            point: WatchPoint {
                cid: CID,
                progress: WatchProgress::At(Duration::from_millis(7_999)),
            },
        };
        assert_eq!(
            report_fields(&report),
            [("aid", "42".into()), ("cid", "2".into()), ("progress", "7".into())]
        );
        report.point.progress = WatchProgress::Completed;
        assert_eq!(report_fields(&report)[2], ("progress", "-1".into()));
    }

    fn target() -> SeasonWatch {
        SeasonWatch {
            season: NonZeroU64::new(12).unwrap(),
            episode: NonZeroU64::new(21).unwrap(),
            category: std::num::NonZeroU8::new(5),
            duration: Duration::from_millis(1_440_200),
        }
    }

    #[test]
    fn season_heartbeat_keeps_play_time_distinct_from_position_after_seeking() {
        let beat = SeasonHeartbeat {
            target: target(),
            session: uuid::Uuid::new_v4(),
            started_at: 1_800_000_000,
            played: Duration::from_secs(38),
            furthest: Duration::from_secs(924),
        };
        let mut report = WatchReport {
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            aid: NonZeroU64::new(42).unwrap(),
            point: WatchPoint {
                cid: CID,
                progress: WatchProgress::At(Duration::from_millis(756_999)),
            },
            season: Some(beat),
        };
        let fields = heartbeat_fields(&report, beat).unwrap();
        let query: std::collections::BTreeMap<_, _> = heartbeat_query(&fields).collect();
        let fields: std::collections::BTreeMap<_, _> = fields.into_iter().collect();
        for (key, value) in [
            ("type", "4"),
            ("sub_type", "5"),
            ("aid", "42"),
            ("cid", "2"),
            ("sid", "12"),
            ("epid", "21"),
            ("video_duration", "1440"),
            ("played_time", "756"),
            ("last_play_progress_time", "756"),
            ("max_play_progress_time", "924"),
            ("realtime", "38"),
            ("real_played_time", "38"),
        ] {
            assert_eq!(fields[key], value);
        }
        for key in [
            "aid",
            "dt",
            "start_ts",
            "played_time",
            "last_play_progress_time",
            "video_duration",
            "realtime",
            "real_played_time",
        ] {
            assert_eq!(query[format!("w_{key}").as_str()], fields[key]);
        }
        report.point.progress = WatchProgress::Completed;
        let completed: std::collections::BTreeMap<_, _> =
            heartbeat_fields(&report, beat).unwrap().into_iter().collect();
        assert_eq!(completed["last_play_progress_time"], "1440");
        assert_eq!(completed["max_play_progress_time"], "1440");
        assert_eq!(completed["session"], fields["session"]);
    }

    #[test]
    fn season_readback_rejects_unrelated_episodes_and_distinguishes_zero_from_completion() {
        let read = |season: u64, episode: u64, time: i64| {
            let reply: AuthenticatedEnvelope<SeasonStatus> = serde_json::from_value(json!({
                "code": 0, "result": {
                    "season_id": season,
                    "user_status": {"progress": {"last_ep_id": episode, "last_time": time}}
                }
            }))
            .unwrap();
            reply.into_data(api_error)?.progress(target())
        };
        assert_eq!(read(12, 21, 756).unwrap(), Some(Progress::Elapsed(Duration::from_secs(756))));
        assert_eq!(read(12, 21, 0).unwrap(), Some(Progress::Elapsed(Duration::ZERO)));
        assert_eq!(read(12, 21, -1).unwrap(), Some(Progress::Completed));
        assert_eq!(read(12, 21, 1440).unwrap(), Some(Progress::Completed));
        assert_eq!(read(12, 22, 756).unwrap(), None);
        assert_eq!(read(12, 0, 0).unwrap(), None);
        assert!(read(13, 21, 756).is_err());

        let denied: reqwest::blocking::Response =
            http::Response::new(r#"{"code":-101,"message":"账号未登录","result":[]}"#).into();
        let error = AuthenticatedEnvelope::<SeasonStatus>::read(denied)
            .and_then(|envelope| envelope.into_data(api_error))
            .err()
            .unwrap();
        assert!(error.needs_sign_in(), "{error:?}");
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
            Some(WatchPoint { cid: OTHER_CID, progress: WatchProgress::Completed })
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
        assert!(matches!(info(0, CID).into_point(UID, CID), Err(RequestError::SignIn(_))));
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
