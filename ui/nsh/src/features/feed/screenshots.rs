use super::*;
use nsh_core::time::now;
use std::time::Duration;

pub(crate) async fn check_account(client: &Client, platform: &mut Platform) {
    let Some(expected) = platform.screenshot_signed_in else {
        return;
    };
    let Some(route) = platform.screenshot_route.as_deref() else {
        return;
    };
    let verify = expected && route == "check-account";
    let result = client
        .read(Priority::Interactive, move |app| {
            let Some(main) = nsh_client::mine::main_account(app, false)? else {
                return Ok(false);
            };
            if verify {
                let account = nsh_client::account::recheck_session(app, main.mid)
                    .map_err(|_| RequestError::Unavailable("主账号校验失败".into()))?;
                if account.mid != main.mid {
                    return Err(RequestError::InvalidResponse("账号不匹配".into()));
                }
            }
            Ok(true)
        })
        .await;
    let failure = match result {
        Ok(active) if active == expected && (!active || platform.secure_storage) => return,
        Ok(false) => "account-required",
        _ => "account-error",
    };
    platform.screenshot_route = Some(failure.into());
}

pub(super) fn open(root: View, b: Browser, route: &str) -> View {
    let target = match route {
        "check-account" => return report(root, || "ready"),
        "account-required" => return report(root, || "account-required"),
        "account-error" => return report(root, || "account-error"),
        "video" | "season" | "description" | "comments" => {
            use app_core::streams::{VideoQuality, VideoQualityPreference};
            let position = Duration::from_secs(30);
            let target = if route == "season" {
                "26281"
                    .parse()
                    .ok()
                    .map(|id| Target::TimedSeries(app_core::pgc::SeasonLink::Season(id), position))
            } else {
                app_core::links::VideoLink::parse("BV1Xs41117XN").map(|mut link| {
                    link.start = Some(position);
                    Target::Online(link)
                })
            };
            let Some(target) = target else {
                return report(root, || "error");
            };
            b.shell.preferences.update(|prefs| {
                prefs.autoplay = false;
                prefs.enter_fullscreen = false;
                prefs.quality = VideoQualityPreference::Fixed(VideoQuality::P720);
                prefs.preferred_codec = Some(Codec::Avc);
                prefs.watch_sync = false;
                prefs.history_mode = nsh_client::preferences::HistoryMode::Paused;
            });
            b.open(target);
            return root;
        }
        "history" => library::section(3),
        "watch-later" => library::section(1),
        "favorites" => library::section(2),
        "home" => Browse::Home(Home::Recommended),
        "popular" => Browse::Home(Home::Popular),
        "ranking" => Browse::Home(Home::Ranking),
        "weekly" => Browse::Home(Home::Weekly),
        "classics" => Browse::Home(Home::Classics),
        "anime" => Browse::Home(Home::Anime),
        "film" => Browse::Home(Home::Film),
        "live" => Browse::Live(nsh_client::live::Browse::Hot, "热门".into()),
        "social" | "following" if b.shell.caps.secure_storage => {
            b.social_page();
            b.route.get_untracked()
        }
        "mine" | "profile" => {
            b.go(Browse::Mine);
            Browse::Mine
        }
        "downloads" if b.shell.caps.offline => {
            b.select_rail(Primary::Downloads);
            return root;
        }
        "search" => {
            b.select_rail(Primary::Search);
            return root;
        }
        key if key.starts_with("settings-") => {
            b.select_rail(Primary::Settings);
            return root;
        }
        _ => {
            return report(root, || "error");
        }
    };
    if !matches!(target, Browse::Social(_) | Browse::Mine) {
        if b.route.get_untracked() == target {
            b.fetch(Load::Open);
        } else {
            b.go(target.clone());
        }
    }
    let guest_social = route == "social";
    let profile = route == "profile";
    let favorites = route == "favorites";
    report(root, move || {
        let current = b.route.get_untracked();
        if current != target
            && !(favorites && library::favorites::active(b.shell.policy_untracked(), &current))
        {
            return "error";
        }
        match b.load.get_untracked() {
            FeedLoad::Loading { .. } => "loading",
            FeedLoad::Failed {
                needs_sign_in: true,
                ..
            } if guest_social => "ready",
            FeedLoad::Failed { .. } | FeedLoad::Restricted(_) => "error",
            FeedLoad::Idle if guest_social => "error",
            FeedLoad::Idle if profile && b.main_uid().is_none() => "loading",
            FeedLoad::Idle if target == Browse::Mine => "ready",
            FeedLoad::Idle if b.count.get_untracked() == 0 => "empty",
            FeedLoad::Idle
                if b.visible.get().is_none()
                    && !matches!(target, Browse::Social(_) | Browse::Library(..)) =>
            {
                "loading"
            }
            FeedLoad::Idle => "ready",
        }
    })
}

pub(in crate::features) fn report(root: View, status: impl Fn() -> &'static str + 'static) -> View {
    let laid_out = stored(false);
    spawn(async move {
        let start = now();
        while now().saturating_duration_since(start) < Duration::from_secs(12) {
            timer(Duration::from_millis(100)).await;
            if laid_out.get() && status() != "loading" {
                timer(Duration::from_millis(500)).await;
                if status() != "loading" {
                    break;
                }
            }
        }
        let result = if laid_out.get() { status() } else { "loading" };
        crate::host::post(crate::host::SCREENSHOT_READY, Value::String(result.into()));
    });
    root.on_layout(move |bounds: &Bounds<Points>| {
        laid_out.replace(bounds.size.width.0 > 0. && bounds.size.height.0 > 0.);
    })
}
