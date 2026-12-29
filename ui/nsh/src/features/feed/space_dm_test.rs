use std::{num::NonZeroU64, rc::Rc, time::Duration};

use super::*;
use app_core::space::{
    UserLevel,
    account::{
        BalanceRecord, LoginDevice, LoginRecord, PrivacyKey, PrivacySetting, ProfileFields, Sex,
    },
    content::{
        ContentKind, Live as SpaceLive, Profile as CreatorProfile, SpaceTab, Tab as SpaceSection,
    },
};
use mobile_client::creator::{Location, Query, Section as AccountSection, Shelf};
use nsh_core::platform::Os;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use serde_json::{Value, json};
use ui_nsh_widgets::mine::User;

fn uid(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap_or(NonZeroU64::MIN)
}

fn sample_creator(id: u64, medals_visible: bool, live: bool) -> CreatorProfile {
    CreatorProfile {
        uid: uid(id),
        name: format!("UP主{id}"),
        avatar: Some("https://i0.hdslb.com/bfs/face/member/noface.jpg".into()),
        banner: None,
        description: "测试个性签名".into(),
        level: Some(UserLevel::Senior),
        following: Some(42),
        followers: Some(12800),
        tabs: vec![
            SpaceSection {
                kind: SpaceTab::Home,
                sections: vec![],
                collections: vec![],
            },
            SpaceSection {
                kind: SpaceTab::Dynamics,
                sections: vec![ContentKind::Dynamics],
                collections: vec![],
            },
            SpaceSection {
                kind: SpaceTab::Uploads,
                sections: vec![
                    ContentKind::AllUploads,
                    ContentKind::Videos,
                    ContentKind::Articles,
                ],
                collections: vec![],
            },
        ],
        default_tab: Some(SpaceTab::Home),
        previews: vec![],
        live: live.then(|| SpaceLive {
            room: uid(9001),
            title: "直播间".into(),
            online: true,
        }),
        reservations: vec![],
        medals_visible,
    }
}

fn sample_creator_rich_uploads(id: u64) -> CreatorProfile {
    let mut profile = sample_creator(id, true, false);
    if let Some(uploads) = profile
        .tabs
        .iter_mut()
        .find(|section| section.kind == SpaceTab::Uploads)
    {
        uploads.sections = vec![
            ContentKind::Videos,
            ContentKind::Articles,
            ContentKind::ArticleCollections,
            ContentKind::Audio,
            ContentKind::Collections,
        ];
    }
    profile
}

fn directory_card(id: u64, name: &str, subtitle: &str) -> Card {
    Card {
        target: Target::Creator(uid(id).into()),
        title: name.into(),
        owner: subtitle.into(),
        cover: None,
        views: None,
        duration: None,
        progress: None,
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        viewed_at: None,
        history_key: None,
        badge: None,
    }
}

fn start_harness_observed<C: Component>(
    width: f32,
    height: f32,
    smallest_width_dp: u16,
    observer: impl FnMut(&str, &nsh_core::MountBatch) + Send + 'static,
) -> Result<(tempfile::TempDir, Headless), String>
where
    C::Props: Default,
{
    let private = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = private.path();
    let root = windowed_root::<C>()
        .app_id("io.github.giligili.space.test")
        .capabilities_json(r#"{"clipboard":true,"picker":true,"host":["giligili.secure","giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.rotate","giligili.canRotate","giligili.finish","giligili.canBack","giligili.pip","giligili.pipMode"],"network":{"hosts":["hdslb.com","*.hdslb.com"]}}"#);
    let mut cfg = EngineConfig::new(root);
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(width),
        height: px(height),
    };
    cfg.support_dir = Some(dir.join("runtime"));
    cfg.data_dir = Some(dir.join("state"));
    let launch = json!({
        "tv": false,
        "smallest_width_dp": smallest_width_dp,
        "can_rotate": false,
        "online_audio": true,
        "system_media": true,
        "audio_disconnect": true,
        "playback_tuning": true,
        "caption_drag": true,
        "background_audio": true,
        "pip": false,
        "secure_storage": true,
        "system_menu": true,
        "offline": false,
        "incoming": false,
        "clipboard": true,
        "files": crate::fixture_storage().join("files"),
        "cache": crate::fixture_storage().join("cache")
    });
    cfg.host
        .send("giligili.environment", launch)
        .map_err(|_| "env".to_string())?;
    cfg.host
        .handle("giligili.secure", |call| call.resolve(json!(true)));
    cfg.host
        .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
    for name in ["giligili.canBack", "giligili.fullscreen", "giligili.finish"] {
        cfg.host.handle(name, |call| call.resolve(Value::Null));
    }
    cfg.host
        .handle("giligili.rotate", |call| call.resolve(json!(false)));
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    ui.observe(observer);
    ui.first_render().map_err(|e| e.to_string())?;
    Ok((private, ui))
}

pub(super) fn start_harness<C: Component>(
    width: f32,
    height: f32,
    smallest_width_dp: u16,
) -> Result<(tempfile::TempDir, Headless), String>
where
    C::Props: Default,
{
    start_harness_observed::<C>(width, height, smallest_width_dp, |_, _| {})
}

#[component]
fn OwnSpaceHarness() -> impl IntoElement {
    crate::with_shell(|shell| {
        let b = browser(shell);
        let uid = uid(1001);
        let data: Signal<Option<Rc<Result<mine::space::account::Data, RequestError>>>> =
            signal_with(None, SignalEquals::Never);
        b.mine_state.user.set(User {
            id: Some(uid),
            name: "测试主账号".into(),
            avatar: None,
            level: crate::kit::user_level(UserLevel::Regular(6)),
            vip: true,
            coins: Some("128".into()),
            bcoins: Some("12".into()),
            following: Some(33),
            followers: Some(99),
        });
        b.space.apply_profile(b, sample_creator(1001, true, false));
        b.route.set(Browse::Mine);
        on_host_event("test.cmd", move |event| {
            let Some(cmd) = event.as_str() else { return };
            match cmd {
                "open-own" => b.open_mine(mine::Entry::Space),
                "open-uploads" => {
                    b.route
                        .set(Browse::Creator(Query::mine(uid, Shelf::Uploads)));
                    b.count.set(0);
                }
                "open-rich-uploads" => {
                    b.space.apply_profile(b, sample_creator_rich_uploads(1001));
                    b.route
                        .set(Browse::Creator(Query::mine(uid, Shelf::Uploads)));
                    b.count.set(0);
                }
                "open-own-medals-empty" => {
                    b.space.apply_profile(b, sample_creator(1001, true, false));
                    b.route
                        .set(Browse::Creator(Query::mine(uid, Shelf::Medals)));
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load.set(FeedLoad::Idle);
                }
                "open-own-medals-hidden" => {
                    b.space.apply_profile(b, sample_creator(1001, false, false));
                    b.route
                        .set(Browse::Creator(Query::mine(uid, Shelf::Medals)));
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load.set(FeedLoad::Idle);
                }
                "open-settings-privacy" => {
                    let rail = PageRail::new(Some(b), Primary::Settings, || false);
                    rail.open_space(uid, AccountSection::Privacy);
                }
                "seed-fans" => {
                    b.request.cancel();
                    b.display(
                        catalog::Page {
                            items: vec![directory_card(2002, "粉丝一号", "粉丝签名")],
                            next: None,
                        }
                        .into(),
                        Load::Open,
                    );
                    b.load.set(FeedLoad::Idle);
                }
                "empty-fans" => {
                    b.request.cancel();
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load.set(FeedLoad::Idle);
                }
                "hide-medals" => {
                    b.space.apply_profile(b, sample_creator(1001, false, false));
                }
                "data-profile" => data.set(Some(Rc::new(Ok(mine::space::account::Data::Profile(
                    ProfileFields {
                        uname: "测试主账号".into(),
                        sign: Some("原签名".into()),
                        birthday: Some("2000-01-01".into()),
                        sex: Sex::Private,
                    },
                ))))),
                "data-privacy" => data.set(Some(Rc::new(Ok(mine::space::account::Data::Privacy(
                    PrivacyKey::ALL
                        .into_iter()
                        .map(|key| PrivacySetting { key, enabled: true })
                        .collect(),
                ))))),
                "data-security" => {
                    if let Ok(rows) = mine::space::account::security_rows(
                        Ok(vec![
                            LoginDevice {
                                device_name: Some("Pixel 8".into()),
                                is_current_device: Some(true),
                                latest_login_at: Some("2026-12-26 10:00".into()),
                                source: Some("Android".into()),
                            },
                            LoginDevice {
                                device_name: Some("Linux Desktop".into()),
                                is_current_device: Some(false),
                                latest_login_at: Some("2026-12-25 09:00".into()),
                                source: Some("Web".into()),
                            },
                        ]),
                        Ok(vec![LoginRecord {
                            ip: Some("203.0.113.1".into()),
                            time_at: Some("2026-12-26 10:00".into()),
                            geo: Some("上海".into()),
                        }]),
                    ) {
                        data.set(Some(Rc::new(Ok(mine::space::account::Data::Records(rows)))));
                    }
                }
                "data-security-error" => {
                    if let Err(err) = mine::space::account::security_rows(
                        Err(RequestError::Retryable("设备查询失败".into())),
                        Err(RequestError::Retryable("历史查询失败".into())),
                    ) {
                        data.set(Some(Rc::new(Err(err))));
                    }
                }
                "data-coins" => {
                    let rows = mine::space::account::balance_rows(vec![
                        BalanceRecord {
                            time: "2026-12-26 08:00".into(),
                            delta: "5".into(),
                            reason: "每日登录奖励".into(),
                        },
                        BalanceRecord {
                            time: "2026-12-25 18:00".into(),
                            delta: "-2".into(),
                            reason: "给视频投币".into(),
                        },
                    ]);
                    data.set(Some(Rc::new(Ok(mine::space::account::Data::Records(rows)))));
                }
                "data-empty-records" => {
                    data.set(Some(Rc::new(Ok(mine::space::account::Data::Records(
                        vec![],
                    )))));
                }
                "sign-out" => {
                    b.mine_state.user.set(User::default());
                    b.space.clear();
                    b.previous.with(VecDeque::clear);
                    b.route.set(Browse::Mine);
                }
                "back" => {
                    let _ = b.back();
                }
                _ => {}
            }
        });
        view()
            .size_full()
            .bg(tokens::BG)
            .child(view().flex_1().child(if shell.family == UiFamily::Phone {
                b.phone_workspace()
            } else {
                b.large_workspace()
            }))
            .child(dynamic(move || {
                let (uid, _) = b.route.with(mine::space::account)?;
                data.get()?;
                Some(
                    view()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .top(move || {
                            px(if keyboard_height().0 > 0. {
                                96.
                            } else if shell.ui_ctx.get().content_height() < 460. {
                                186.
                            } else {
                                262.
                            })
                        })
                        .bg(tokens::BG)
                        .test_id("injected-account-body")
                        .child(untracked(|| b.space.render_account(b, uid, data))),
                )
            }))
            .child(dynamic(move || {
                b.sheet.get().map(|sheet| {
                    untracked(|| match sheet {
                        Sheet::Space if b.route.with(mine::space::own) => {
                            view().absolute().inset_0().child(b.space.menu(b))
                        }
                        Sheet::Space => view().absolute().inset_0().child(creator::more(b)),
                        _ => view(),
                    })
                })
            }))
    })
}

#[test]
fn phone_own_space_fans_account_sections_ime_and_rotation() -> Result<(), String> {
    let (_dir, mut ui) = start_harness::<OwnSpaceHarness>(360., 800., 360)?;
    ui.wait_for("id:mine-page")?;
    ui.send_host_event("test.cmd", json!("open-own"))?;
    ui.wait_for("id:mine-space")?;
    assert!(ui.shows("个人空间"));
    assert!(ui.shows("UP主1001"));
    assert!(ui.shows("大会员"));
    assert!(ui.shows("硬币 128  ·  B币 12  ·"));
    assert!(ui.screen().id("id:space-uid").is_ok());
    assert!(ui.screen().id("id:space-level-badge").is_ok());
    assert!(ui.screen().id("id:space-vip-badge").is_ok());
    ui.wait_for("id:own-space-primary-tabs")?;
    ui.wait_for("id:own-space-subfilters")?;
    let primary_row = ui
        .screen()
        .layout("id:own-space-primary-tabs")?
        .ok_or("own primary tabs")?;
    let subfilter_row = ui
        .screen()
        .layout("id:own-space-subfilters")?
        .ok_or("own subfilters")?;
    assert!(
        subfilter_row.bounds.origin.y.0
            >= primary_row.bounds.origin.y.0 + primary_row.bounds.size.height.0 - 1.,
        "own space subfilters should sit on row 2 below primary tabs"
    );

    ui.send_host_event("test.cmd", json!("open-uploads"))?;
    ui.wait_for("id:space-uploads")?;
    ui.wait_for("id:own-space-subfilters")?;
    assert!(ui.screen().id("id:space-submit").is_err());

    ui.set_viewport(Size {
        width: px(320.),
        height: px(600.),
    })?;
    assert!(ui.shows("硬币 128  ·"));
    assert!(!ui.shows("硬币 128  ·  B币 12  ·"));
    let uid_box = ui.screen().layout("id:space-uid")?.ok_or("uid")?;
    assert!(!uid_box.clipped && !uid_box.hidden);
    let fans_box = ui.screen().layout("id:space-metric-Fans")?.ok_or("fans")?;
    assert!(!fans_box.clipped && !fans_box.hidden);
    let more_box = ui.screen().layout("id:space-more")?.ok_or("more")?;
    assert!(!more_box.clipped && !more_box.hidden);

    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    let hero_land = ui.screen().layout("id:space-hero")?.ok_or("hero-land")?;
    assert!(hero_land.bounds.size.height.0 <= 132.);

    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    ui.press("id:space-metric-Fans")?;
    ui.wait_for("text:粉丝")?;
    assert!(ui.screen().id("id:search-open").is_err());
    ui.send_host_event("test.cmd", json!("seed-fans"))?;
    ui.wait_for("id:social-card-0")?;
    assert!(ui.shows("粉丝一号"));
    ui.send_host_event("test.cmd", json!("empty-fans"))?;
    ui.wait_for("text:暂无内容")?;

    ui.send_host_event("test.cmd", json!("back"))?;
    ui.wait_for("id:space-uploads")?;
    assert!(ui.shows("个人空间"));
    ui.send_host_event("test.cmd", json!("back"))?;
    ui.wait_for("id:mine-page")?;

    ui.send_host_event("test.cmd", json!("open-settings-privacy"))?;
    ui.wait_for("text:空间隐私")?;
    assert!(ui.screen().id("id:search-open").is_err());
    ui.send_host_event("test.cmd", json!("data-privacy"))?;
    ui.wait_for("id:space-privacy-save")?;
    assert!(ui.shows("公开我的收藏"));
    assert!(ui.shows("公开我的粉丝列表"));
    ui.send_host_event("test.cmd", json!("back"))?;
    ui.wait_for("id:mine-page")?;

    ui.send_host_event("test.cmd", json!("open-own"))?;
    ui.wait_for("id:space-more")?;
    ui.press("id:space-more")?;
    ui.wait_for("text:空间隐私")?;
    assert!(ui.shows("登录与安全"));
    assert!(ui.shows("硬币与经验"));
    assert!(ui.shows("粉丝勋章"));
    assert!(ui.shows("分享主页"));
    ui.send_host_event("test.cmd", json!("back"))?;

    ui.send_host_event("test.cmd", json!("hide-medals"))?;
    ui.press("id:space-more")?;
    ui.wait_for("text:登录与安全")?;
    assert!(!ui.shows("粉丝勋章"));
    ui.press("text:登录与安全")?;
    ui.wait_for("text:登录与安全")?;
    ui.send_host_event("test.cmd", json!("data-security"))?;
    ui.wait_for("text:已登录设备")?;
    assert!(ui.shows("Pixel 8"));
    assert!(ui.shows("当前设备"));
    assert!(ui.shows("近期登录记录"));
    assert!(ui.shows("上海 · 203.0.113.1"));

    ui.send_host_event("test.cmd", json!("data-security-error"))?;
    ui.wait_for("text:重试")?;

    ui.press("id:space-more")?;
    ui.press("text:硬币与经验")?;
    ui.wait_for("text:硬币记录")?;
    assert!(ui.shows("经验记录"));
    ui.send_host_event("test.cmd", json!("data-coins"))?;
    ui.wait_for("text:每日登录奖励")?;
    assert!(ui.shows("+5"));
    assert!(ui.shows("-2"));
    ui.send_host_event("test.cmd", json!("data-empty-records"))?;
    ui.wait_for("text:暂无记录")?;

    ui.press("id:space-profile")?;
    assert!(ui.screen().id("id:own-space-subfilters").is_err());
    ui.send_host_event("test.cmd", json!("data-profile"))?;
    ui.wait_for("id:space-profile-name")?;
    let avatar_btn = ui
        .screen()
        .layout("id:space-profile-avatar")?
        .ok_or("space-profile-avatar")?;
    assert!(!avatar_btn.clipped && !avatar_btn.hidden);
    assert!(avatar_btn.bounds.size.height.0 >= 32.);
    ui.wait_for("id:space-profile-sex")?;
    assert!(
        ui.screen()
            .accessibility_state("id:space-profile-sex-0")?
            .selected
    );
    ui.press("id:space-profile-sex-1")?;
    assert!(
        ui.screen()
            .accessibility_state("id:space-profile-sex-1")?
            .selected
    );
    ui.press("id:space-profile-sex-0")?;
    assert!(
        ui.screen()
            .accessibility_state("id:space-profile-sex-0")?
            .selected
    );
    assert!(ui.screen().id("id:space-profile-nick-hint").is_err());
    ui.clear("id:space-profile-name")?;
    ui.type_text("id:space-profile-name", "新昵称")?;
    ui.wait_for("id:space-profile-nick-hint")?;
    assert!(ui.shows("修改昵称可能消耗 6 个硬币。"));
    assert!(ui.shows("保存后同步至哔哩哔哩"));

    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    assert_eq!(
        ui.screen().input_text("id:space-profile-name")?,
        Some("新昵称")
    );
    assert!(ui.screen().id("id:space-hero").is_ok());

    ui.set_environment("show ime", |env| env.keyboard_height = px(200.))?;
    assert!(ui.screen().id("id:space-hero").is_err());
    assert_eq!(
        ui.screen().input_text("id:space-profile-name")?,
        Some("新昵称")
    );

    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    assert!(ui.screen().id("id:space-hero").is_err());
    assert!(ui.screen().id("id:bottom-nav").is_err());

    ui.set_environment("hide ime", |env| env.keyboard_height = px(0.))?;
    ui.wait_for("id:space-hero")?;
    ui.wait_for("id:bottom-nav")?;

    ui.send_host_event("test.cmd", json!("open-own-medals-empty"))?;
    ui.wait_for("text:暂无粉丝勋章")?;
    assert!(!ui.shows("UP 主未公开粉丝勋章"));
    assert!(ui.screen().id("id:own-space-subfilters").is_err());

    ui.send_host_event("test.cmd", json!("open-own-medals-hidden"))?;
    ui.wait_for("text:暂未公开粉丝勋章")?;
    assert!(!ui.shows("UP 主未公开粉丝勋章"));

    ui.send_host_event("test.cmd", json!("sign-out"))?;
    ui.wait_for("id:mine-page")?;
    Ok(())
}

#[test]
fn tablet_own_space_keeps_web_submit_button() -> Result<(), String> {
    let (_dir, mut ui) = start_harness::<OwnSpaceHarness>(1280., 800., 800)?;
    ui.wait_for("id:mine-page")?;
    ui.send_host_event("test.cmd", json!("open-uploads"))?;
    ui.wait_for("id:space-submit")?;
    assert!(ui.shows("网页投稿"));
    Ok(())
}

#[component]
fn PublicSpaceDmHarness() -> impl IntoElement {
    crate::with_shell(|shell| {
        let b = browser(shell);
        let peer_uid = uid(2002);
        let other_uid = uid(1001);
        b.route.set(Browse::Creator(
            Location {
                uid: peer_uid,
                shelf: Shelf::Videos,
            }
            .into(),
        ));
        b.creator.apply(&sample_creator(2002, true, true), false);
        b.creator.owner.replace(Some(peer_uid));
        on_host_event("test.cmd", move |event| {
            let Some(cmd) = event.as_str() else { return };
            match cmd {
                "hide-medals" => {
                    b.creator.apply(&sample_creator(2002, false, false), false);
                }
                "seed-medals" => {
                    b.request.cancel();
                    b.display(
                        catalog::Page {
                            items: vec![directory_card(3003, "主播A", "铁粉 · Lv.12")],
                            next: None,
                        }
                        .into(),
                        Load::Open,
                    );
                    b.load.set(FeedLoad::Idle);
                }
                "empty-medals" => {
                    b.request.cancel();
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load.set(FeedLoad::Idle);
                }
                "guest-medals" => {
                    b.request.cancel();
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Medals,
                        }
                        .into(),
                    ));
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load.set(FeedLoad::Failed {
                        mode: Load::Open,
                        message: "此内容需要登录后查看".into(),
                        needs_sign_in: true,
                    });
                }
                "private-medals" => {
                    b.request.cancel();
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Medals,
                        }
                        .into(),
                    ));
                    b.rows.replace(Rows::default());
                    b.count.set(0);
                    b.load
                        .set(FeedLoad::Restricted("UP 主未公开粉丝勋章".into()));
                }
                "open-uploads" => {
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Videos,
                        }
                        .into(),
                    ));
                }
                "open-dynamics" => {
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Posts,
                        }
                        .into(),
                    ));
                }
                "open-rich-uploads" => {
                    b.creator.apply(&sample_creator_rich_uploads(2002), false);
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Uploads,
                        }
                        .into(),
                    ));
                }
                "open-home" => {
                    b.route.set(Browse::Creator(
                        Location {
                            uid: peer_uid,
                            shelf: Shelf::Overview,
                        }
                        .into(),
                    ));
                }
                "set-banner" => {
                    let mut profile = sample_creator(2002, true, true);
                    profile.banner = Some("https://i0.hdslb.com/bfs/space/banner.jpg".into());
                    b.creator.apply(&profile, false);
                }
                "login-other" => {
                    b.mine_state.user.set(User {
                        id: Some(other_uid),
                        name: "其他账号".into(),
                        ..Default::default()
                    });
                    shell.identity_epoch.update(|e| *e += 1);
                }
                "login-self" => {
                    b.mine_state.user.set(User {
                        id: Some(peer_uid),
                        name: "UP主2002".into(),
                        ..Default::default()
                    });
                    shell.identity_epoch.update(|e| *e += 1);
                }
                "open-dm" => {
                    b.sheet.set(Some(Sheet::Chat(peer_uid)));
                }
                _ => {}
            }
        });
        view()
            .size_full()
            .bg(tokens::BG)
            .child(if shell.family == UiFamily::Phone {
                b.phone_workspace()
            } else {
                b.large_workspace()
            })
            .child(dynamic(move || {
                let message = b.banner.get()?;
                Some(
                    view()
                        .absolute()
                        .bottom(px(16.))
                        .left(px(16.))
                        .test_id("toast-banner")
                        .child(text(message)),
                )
            }))
            .child(dynamic(move || {
                let close = move || b.sheet.set(None);
                b.sheet.get().map(|sheet| {
                    untracked(|| match sheet {
                        Sheet::Space => view().absolute().inset_0().child(creator::more(b)),
                        Sheet::Chat(uid) => view().absolute().inset_0().child(notifications::page(
                            b,
                            Some(uid),
                            None,
                            close,
                        )),
                        _ => view(),
                    })
                })
            }))
    })
}

#[test]
fn phone_public_space_medals_privacy_and_dm_peer_retention_across_guest_login() -> Result<(), String>
{
    let (_dir, mut ui) = start_harness::<PublicSpaceDmHarness>(360., 800., 360)?;
    ui.wait_for("id:creator-section")?;
    assert!(ui.shows("UP主2002"));
    assert!(ui.shows("粉丝勋章"));
    assert!(ui.screen().id("id:creator-whisper").is_ok());
    assert!(ui.screen().id("id:follow-2002").is_ok());
    assert!(ui.screen().id("id:creator-actions").is_ok());

    ui.press("text:粉丝勋章")?;
    ui.send_host_event("test.cmd", json!("seed-medals"))?;
    ui.wait_for("id:social-card-0")?;
    assert!(ui.shows("主播A"));
    assert!(ui.shows("铁粉 · Lv.12"));

    ui.send_host_event("test.cmd", json!("empty-medals"))?;
    ui.wait_for("text:粉丝勋章中暂无可查看的内容")?;

    ui.press("id:creator-whisper")?;
    ui.wait_for("id:notifications")?;
    ui.wait_for("id:notifications-login")?;
    assert!(ui.screen().id("id:notifications >> text:UP主2002").is_ok());
    assert!(ui.screen().id("id:notifications-inbox").is_err());

    ui.send_host_event("test.cmd", json!("login-other"))?;
    ui.wait_until(
        "peer retained after guest login",
        Duration::from_secs(4),
        |s| {
            s.id("id:notifications").is_ok()
                && s.id("id:notifications-inbox").is_err()
                && s.id("id:notifications >> text:UP主2002").is_ok()
        },
    )?;

    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    assert!(ui.screen().id("id:notifications").is_ok());
    assert!(ui.screen().id("id:notifications-inbox").is_err());
    assert!(ui.screen().id("id:notifications >> text:UP主2002").is_ok());

    ui.send_host_event("test.cmd", json!("login-self"))?;
    ui.wait_until("self chat closed with toast", Duration::from_secs(4), |s| {
        s.id("id:notifications").is_err()
            && s.id("id:toast-banner >> text:无法给自己发私信").is_ok()
    })?;
    assert!(ui.screen().id("id:creator-whisper").is_err());

    ui.send_host_event("test.cmd", json!("hide-medals"))?;
    assert!(!ui.shows("粉丝勋章"));
    Ok(())
}

#[test]
fn phone_creator_space_separates_tabs_filters_stats_and_medals_notices() -> Result<(), String> {
    let (_dir, mut ui) = start_harness::<PublicSpaceDmHarness>(360., 800., 360)?;
    ui.wait_for("id:creator-primary-tabs")?;
    ui.wait_for("id:creator-subfilters")?;
    ui.wait_for("id:creator-summary")?;
    ui.wait_for("id:creator-stats")?;
    ui.wait_for("id:creator-bio")?;

    let primary = ui
        .screen()
        .layout("id:creator-primary-tabs")?
        .ok_or("primary tabs")?;
    let subfilters = ui
        .screen()
        .layout("id:creator-subfilters")?
        .ok_or("subfilters")?;
    assert!(
        subfilters.bounds.origin.y.0
            >= primary.bounds.origin.y.0 + primary.bounds.size.height.0 - 1.,
        "subfilters should sit on row 2 below primary tabs"
    );

    for id in ["id:space-tab-4", "id:space-tab-5", "id:space-tab-6"] {
        let pill = ui.screen().layout(id)?.ok_or(id)?;
        assert!(!pill.clipped && !pill.hidden, "{id} should be visible");
        assert!(pill.bounds.origin.y.0 >= subfilters.bounds.origin.y.0 - 1.);
    }

    let banner = ui
        .screen()
        .layout("id:creator-banner")?
        .ok_or("creator-banner")?;
    let actions = ui
        .screen()
        .layout("id:creator-banner-actions")?
        .ok_or("creator-banner-actions")?;
    let meta = ui
        .screen()
        .layout("id:creator-banner-meta")?
        .ok_or("creator-banner-meta")?;
    assert!(
        meta.bounds.origin.y.0 >= banner.bounds.origin.y.0 - 1.
            && meta.bounds.origin.y.0 + meta.bounds.size.height.0
                <= banner.bounds.origin.y.0 + banner.bounds.size.height.0 + 1.,
        "portrait meta stays inside banner scrim"
    );
    assert!(
        actions.bounds.origin.y.0 >= banner.bounds.origin.y.0 - 1.
            && actions.bounds.origin.y.0 + actions.bounds.size.height.0
                <= banner.bounds.origin.y.0 + banner.bounds.size.height.0 + 1.,
        "portrait secondary actions dock inside banner top-right"
    );
    for id in ["id:creator-whisper", "id:creator-actions"] {
        let cell = ui.screen().layout(id)?.ok_or(id)?;
        assert!(
            cell.bounds.origin.y.0 >= banner.bounds.origin.y.0 - 1.
                && cell.bounds.origin.y.0 + cell.bounds.size.height.0
                    <= banner.bounds.origin.y.0 + banner.bounds.size.height.0 + 1.,
            "{id} should sit inside banner top-right dock in portrait"
        );
    }

    let card = ui
        .screen()
        .layout("id:creator-card")?
        .ok_or("creator-card")?;
    let summary = ui
        .screen()
        .layout("id:creator-summary")?
        .ok_or("creator-summary")?;
    assert!(
        (summary.bounds.origin.y.0 - (banner.bounds.origin.y.0 + banner.bounds.size.height.0))
            .abs()
            <= 2.,
        "portrait footer attaches directly beneath banner"
    );
    assert!(
        summary.bounds.origin.y.0 + summary.bounds.size.height.0
            <= card.bounds.origin.y.0 + card.bounds.size.height.0 + 1.,
        "portrait footer stays inside integrated profile card"
    );
    let follow = ui.screen().layout("id:follow-2002")?.ok_or("follow")?;
    assert!(
        follow.bounds.origin.y.0 >= banner.bounds.origin.y.0 + banner.bounds.size.height.0 - 1.,
        "portrait follow sits in attached card footer below banner"
    );
    assert!(
        (follow.bounds.size.width.0 - ui_nsh_widgets::UserCard::FOLLOW_WIDTH).abs() < 1.,
        "portrait follow button keeps compact fixed width"
    );
    let stats = ui.screen().layout("id:creator-stats")?.ok_or("stats")?;
    let bio = ui.screen().layout("id:creator-bio")?.ok_or("bio")?;
    assert!(
        stats.bounds.origin.x.0 >= card.bounds.origin.x.0 + 11.5,
        "portrait stats sit inside card footer"
    );
    assert!(
        stats.bounds.origin.y.0 >= banner.bounds.origin.y.0 + banner.bounds.size.height.0 - 1.,
        "portrait stats sit below banner artwork"
    );
    assert!(
        follow.bounds.origin.x.0 >= stats.bounds.origin.x.0 + stats.bounds.size.width.0 - 1.,
        "portrait compact follow aligns to the right of stats on row 1"
    );
    assert!(
        bio.bounds.origin.x.0 >= card.bounds.origin.x.0 + 11.5,
        "portrait bio sits inside card footer"
    );
    assert!(bio.bounds.origin.y.0 >= stats.bounds.origin.y.0 + stats.bounds.size.height.0 - 1.);
    assert!(ui.shows("1.3万 粉丝 · 42 关注"));
    assert!(ui.shows("测试个性签名"));

    ui.send_host_event("test.cmd", json!("open-home"))?;
    assert!(ui.screen().id("id:creator-subfilters").is_err());

    ui.send_host_event("test.cmd", json!("open-uploads"))?;
    ui.wait_for("id:creator-subfilters")?;

    ui.set_viewport(Size {
        width: px(760.),
        height: px(360.),
    })?;
    assert!(ui.screen().id("id:creator-summary").is_err());
    ui.wait_for("id:creator-banner-meta")?;
    assert!(ui.shows("UID 2002 · 1.3万 粉丝 · 42 关注"));
    let land_banner = ui
        .screen()
        .layout("id:creator-banner")?
        .ok_or("land-banner")?;
    let land_actions = ui
        .screen()
        .layout("id:creator-banner-actions")?
        .ok_or("land-actions")?;
    let land_name = ui.screen().layout("id:creator-name")?.ok_or("land-name")?;
    assert!(
        land_actions.bounds.origin.y.0 >= land_banner.bounds.origin.y.0 - 1.
            && land_actions.bounds.origin.y.0 + land_actions.bounds.size.height.0
                <= land_banner.bounds.origin.y.0 + land_banner.bounds.size.height.0 + 1.,
        "landscape actions stay inside banner scrim"
    );
    assert!(
        land_actions.bounds.origin.x.0
            >= land_name.bounds.origin.x.0 + land_name.bounds.size.width.0 - 1.,
        "landscape actions align to the right of identity"
    );

    ui.set_viewport(Size {
        width: px(360.),
        height: px(800.),
    })?;
    ui.send_host_event("test.cmd", json!("guest-medals"))?;
    ui.wait_for("id:library-sign-in")?;
    assert!(ui.shows("登录后查看粉丝勋章"));
    assert!(ui.shows("登录主账号"));
    assert!(!ui.shows("暂时无法查看此内容"));
    assert!(ui.screen().id("id:creator-subfilters").is_err());

    ui.send_host_event("test.cmd", json!("private-medals"))?;
    ui.wait_for("id:grid-empty")?;
    assert!(ui.shows("UP 主未公开粉丝勋章"));
    assert!(!ui.shows("暂时无法查看此内容"));
    assert!(!ui.shows("重试"));

    ui.send_host_event("test.cmd", json!("empty-medals"))?;
    ui.send_host_event("test.cmd", json!("hide-medals"))?;
    ui.wait_for("text:UP 主未公开粉丝勋章")?;
    assert!(!ui.shows("重试"));
    Ok(())
}

#[test]
fn phone_and_tablet_space_subfilters_switch_between_segmented_and_filter_strip()
-> Result<(), String> {
    for (width, height, sw) in [(360., 800., 360), (1280., 800., 800)] {
        let (_dir, mut own) = start_harness::<OwnSpaceHarness>(width, height, sw)?;
        own.wait_for("id:mine-page")?;
        own.send_host_event("test.cmd", json!("open-own"))?;
        own.wait_for("id:own-space-subfilters")?;
        own.wait_for("id:own-space-subfilters >> id:space-subfilters-segmented")?;
        assert!(
            own.screen()
                .id("id:own-space-subfilters >> id:space-subfilters-strip")
                .is_err()
        );
        own.press("id:space-filter-9")?;
        assert!(
            own.screen()
                .accessibility_state("id:space-filter-9")?
                .selected
        );
        assert!(own.shows("全部"));
        assert!(own.shows("视频"));
        assert!(own.shows("图文"));

        let more = own.screen().layout("id:space-more")?.ok_or("space-more")?;
        assert_eq!(more.bounds.size.width, px(34.));
        assert_eq!(more.bounds.size.height, px(34.));

        own.send_host_event("test.cmd", json!("open-rich-uploads"))?;
        own.wait_for("id:own-space-subfilters >> id:space-subfilters-strip")?;
        assert!(
            own.screen()
                .id("id:own-space-subfilters >> id:space-subfilters-segmented")
                .is_err()
        );
        own.press("id:space-filter-9")?;
        assert!(
            own.screen()
                .accessibility_state("id:space-filter-9")?
                .selected
        );

        let (_dir2, mut creator_ui) = start_harness::<PublicSpaceDmHarness>(width, height, sw)?;
        creator_ui.wait_for("id:creator-subfilters")?;
        creator_ui.send_host_event("test.cmd", json!("open-dynamics"))?;
        creator_ui.wait_for("id:creator-subfilters >> id:space-subfilters-segmented")?;
        assert!(
            creator_ui
                .screen()
                .id("id:creator-subfilters >> id:space-subfilters-strip")
                .is_err()
        );
        assert!(
            creator_ui
                .screen()
                .accessibility_state("id:space-tab-4")?
                .selected
        );
        creator_ui.press("id:space-tab-5")?;
        assert!(
            creator_ui
                .screen()
                .accessibility_state("id:space-tab-5")?
                .selected
        );

        creator_ui.send_host_event("test.cmd", json!("open-rich-uploads"))?;
        creator_ui.wait_for("id:creator-subfilters >> id:space-subfilters-strip")?;
        assert!(
            creator_ui
                .screen()
                .id("id:creator-subfilters >> id:space-subfilters-segmented")
                .is_err()
        );
        assert!(
            creator_ui
                .screen()
                .accessibility_state("id:space-tab-4")?
                .selected
        );
        creator_ui.press("id:space-tab-5")?;
        assert!(
            creator_ui
                .screen()
                .accessibility_state("id:space-tab-5")?
                .selected
        );
    }
    Ok(())
}

fn light_glacier_palette() -> tokens::UiPalette {
    tokens::UiPalette {
        is_dark: false,
        background: rgb(0xf4f9fd),
        chrome: rgb(0xeef6fc),
        popover: rgb(0xffffff),
        surface: rgb(0xffffff),
        input: rgb(0xc4d5e3),
        ink: rgb(0x142838),
        muted: rgb(0x486176),
        meta: rgb(0x6d8498),
        border: rgb(0xd4e2ee),
        hover: rgb(0xe4eff8),
        pressed: rgb(0xd7e7f4),
        accent: rgb(0x165d95),
        accent_fill: None,
        player_accent: rgb(0x165d95),
        accent_hover: rgb(0x124f7e),
        accent_active: rgb(0x0f436b),
        selection: rgb(0x165d95).opacity(0.14),
        on_accent: rgb(0xffffff),
        divider: rgb(0x000000),
        danger: rgb(0xc43c44),
        danger_tint: rgb(0xfceced),
        warning: rgb(0x9a6700),
        warning_tint: rgb(0xfff6e0),
        success: rgb(0x1f7a4c),
        info_tint: rgb(0xe7f3fb),
        segment_trough: rgb(0x000000).opacity(0.05),
        segment_thumb: rgb(0xffffff),
        segment_thumb_border: rgb(0x000000).opacity(0.06),
    }
}

#[component]
fn SubfilterLightPhoneFixture() -> impl IntoElement {
    let keyboard = signal(false);
    let ctx =
        crate::policy::reactive_context(crate::policy::DeviceKind::Handheld, keyboard, Some(360.));
    tokens::provide_palette(computed(light_glacier_palette));
    let dynamics = vec![
        creator::SubfilterItem {
            id: "dyn-0".into(),
            label: "全部",
            active: true,
            focus_index: 0,
        },
        creator::SubfilterItem {
            id: "dyn-1".into(),
            label: "视频",
            active: false,
            focus_index: 1,
        },
        creator::SubfilterItem {
            id: "dyn-2".into(),
            label: "图文",
            active: false,
            focus_index: 2,
        },
    ];
    let uploads = ["全部", "视频", "图文", "文集", "音频", "合集与列表"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| creator::SubfilterItem {
            id: format!("up-{i}").into(),
            label,
            active: i == 0,
            focus_index: i,
        })
        .collect();
    view()
        .size_full()
        .child(
            view()
                .flex_row()
                .w_full()
                .test_id("dyn-row")
                .child(creator::subfilter_bar(ctx, dynamics, |_| false, |_| {})),
        )
        .child(
            view()
                .flex_row()
                .w_full()
                .test_id("up-row")
                .child(creator::subfilter_bar(ctx, uploads, |_| false, |_| {})),
        )
}

#[component]
fn SubfilterDarkTabletFixture() -> impl IntoElement {
    let keyboard = signal(false);
    let ctx =
        crate::policy::reactive_context(crate::policy::DeviceKind::Handheld, keyboard, Some(800.));
    tokens::provide_palette(computed(tokens::UiPalette::default));
    let dynamics = vec![
        creator::SubfilterItem {
            id: "tab-dyn-0".into(),
            label: "全部",
            active: true,
            focus_index: 0,
        },
        creator::SubfilterItem {
            id: "tab-dyn-1".into(),
            label: "视频",
            active: false,
            focus_index: 1,
        },
        creator::SubfilterItem {
            id: "tab-dyn-2".into(),
            label: "图文",
            active: false,
            focus_index: 2,
        },
    ];
    let uploads = ["全部", "视频", "图文", "文集", "音频", "合集与列表"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| creator::SubfilterItem {
            id: format!("tab-up-{i}").into(),
            label,
            active: i == 0,
            focus_index: i,
        })
        .collect();
    view()
        .size_full()
        .child(view().flex_row().w_full().child(creator::subfilter_bar(
            ctx,
            dynamics,
            |_| false,
            |_| {},
        )))
        .child(view().flex_row().w_full().child(creator::subfilter_bar(
            ctx,
            uploads,
            |_| false,
            |_| {},
        )))
}

fn find_id(batch: &nsh_core::MountBatch, test_id: &str) -> Result<u32, String> {
    batch
        .items
        .iter()
        .find_map(|item| match item {
            nsh_core::MountItem::ViewProps { id, props }
                if props.test_id.as_deref() == Some(test_id) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .ok_or_else(|| format!("missing test_id {test_id}"))
}

fn style_of(batch: &nsh_core::MountBatch, target: u32) -> Result<&nsh_core::ViewStyle, String> {
    batch
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            nsh_core::MountItem::ViewStyle { id, style } if *id == target => Some(style.as_ref()),
            _ => None,
        })
        .ok_or_else(|| format!("missing style {target}"))
}

fn props_of(batch: &nsh_core::MountBatch, target: u32) -> Result<&nsh_core::ViewProps, String> {
    batch
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            nsh_core::MountItem::ViewProps { id, props } if *id == target => Some(props.as_ref()),
            _ => None,
        })
        .ok_or_else(|| format!("missing props {target}"))
}

fn frame_of(batch: &nsh_core::MountBatch, target: u32) -> Result<Bounds<Points>, String> {
    batch
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            nsh_core::MountItem::Frame { id, frame } if *id == target => Some(*frame),
            _ => None,
        })
        .ok_or_else(|| format!("missing frame {target}"))
}

fn children_of(batch: &nsh_core::MountBatch, parent: u32) -> Vec<u32> {
    let mut ids = Vec::new();
    for item in &batch.items {
        if let nsh_core::MountItem::Insert {
            parent: p, child, ..
        } = item
            && *p == parent
        {
            ids.push(*child);
        }
    }
    ids
}

#[test]
fn subfilter_bar_styles_match_light_phone_and_dark_tablet_tokens() -> Result<(), String> {
    let mut phone = nsh_core::Core::new(
        nsh_core::ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(240.),
        },
    );
    phone.mount_root(&nsh_core::element::Root::of::<SubfilterLightPhoneFixture>());
    let batch = phone.commit().ok_or("missing light phone batch")?;
    let light = light_glacier_palette();

    let trough = find_id(&batch, "space-subfilters-segmented")?;
    assert_eq!(
        style_of(&batch, trough)?.background_color,
        light.segment_trough.to_packed()
    );
    assert_eq!(frame_of(&batch, trough)?.size.height, px(34.));
    assert_eq!(
        style_of(&batch, trough)?.border_radius,
        px(tokens::radius::MD)
    );

    let dyn0 = find_id(&batch, "dyn-0")?;
    let dyn0_props = props_of(&batch, dyn0)?;
    assert_eq!(
        style_of(&batch, dyn0)?.border_radius,
        px(tokens::radius::SM)
    );
    assert_eq!(dyn0_props.hit_slop.top, px(8.));
    assert_eq!(dyn0_props.hit_slop.bottom, px(8.));
    assert!(
        frame_of(&batch, dyn0)?.size.height.0
            + dyn0_props.hit_slop.top.0
            + dyn0_props.hit_slop.bottom.0
            >= 44.
    );
    let has_light_thumb = batch.items.iter().any(|item| match item {
        nsh_core::MountItem::ViewStyle { style, .. } => {
            style.background_color == rgb(0xffffff).to_packed()
                && style.border_radius == px(tokens::radius::SM)
                && style.borders.colors[0] == light.segment_thumb_border.to_packed()
                && style.effects.as_ref().is_some_and(|e| {
                    e.box_shadows.iter().any(|s| {
                        s.offset_y == px(1.)
                            && s.blur == px(2.)
                            && s.color == rgb(0x000000).opacity(0.08).to_packed()
                    })
                })
        }
        _ => false,
    });
    assert!(has_light_thumb);

    let has_glacier_selected_text = batch.items.iter().any(|item| match item {
        nsh_core::MountItem::Text { text, .. } if text.text == "全部" => text
            .spans
            .first()
            .is_some_and(|s| s.style.color == light.accent.to_packed()),
        _ => false,
    });
    assert!(has_glacier_selected_text);

    let strip = find_id(&batch, "space-subfilters-strip")?;
    assert!(frame_of(&batch, strip)?.size.height >= px(44.));
    let up0 = find_id(&batch, "up-0")?;
    assert_eq!(frame_of(&batch, up0)?.size.height, px(44.));
    let up0_visual = *children_of(&batch, up0)
        .first()
        .ok_or("missing up-0 visual")?;
    let up0_style = style_of(&batch, up0_visual)?;
    assert_eq!(frame_of(&batch, up0_visual)?.size.height, px(30.));
    assert_eq!(up0_style.border_radius, px(tokens::radius::SM));
    assert_eq!(
        up0_style.borders.colors[0],
        tokens::transparent().to_packed()
    );
    let up1 = find_id(&batch, "up-1")?;
    let up1_visual = *children_of(&batch, up1)
        .first()
        .ok_or("missing up-1 visual")?;
    assert_eq!(
        style_of(&batch, up1_visual)?.background_color,
        tokens::transparent().to_packed()
    );

    let mut tablet = nsh_core::Core::new(
        nsh_core::ApproxTextEngine,
        Size {
            width: px(800.),
            height: px(240.),
        },
    );
    tablet.mount_root(&nsh_core::element::Root::of::<SubfilterDarkTabletFixture>());
    let tbatch = tablet.commit().ok_or("missing dark tablet batch")?;
    let dark = tokens::UiPalette::default();
    let t_trough = find_id(&tbatch, "space-subfilters-segmented")?;
    assert_eq!(
        style_of(&tbatch, t_trough)?.background_color,
        dark.segment_trough.to_packed()
    );
    assert_eq!(frame_of(&tbatch, t_trough)?.size.height, px(32.));
    let tab_dyn0 = find_id(&tbatch, "tab-dyn-0")?;
    let hit = props_of(&tbatch, tab_dyn0)?.hit_slop;
    assert_eq!(hit.top, hit.bottom);
    assert!(
        frame_of(&tbatch, t_trough)?.origin.y + frame_of(&tbatch, tab_dyn0)?.origin.y >= hit.top
    );
    assert_eq!(
        frame_of(&tbatch, tab_dyn0)?.size.height + hit.top + hit.bottom,
        px(tokens::MIN_TOUCH_TARGET)
    );
    let tab_up0 = find_id(&tbatch, "tab-up-0")?;
    assert_eq!(
        frame_of(&tbatch, tab_up0)?.size.height,
        px(tokens::MIN_TOUCH_TARGET)
    );
    let visual = *children_of(&tbatch, tab_up0)
        .first()
        .ok_or("missing tablet chip")?;
    assert_eq!(frame_of(&tbatch, visual)?.size.height, px(28.));
    Ok(())
}

#[component]
fn CreatorBannerLightLandscapeFixture() -> impl IntoElement {
    let keyboard = signal(false);
    let ctx =
        crate::policy::reactive_context(crate::policy::DeviceKind::Handheld, keyboard, Some(800.));
    tokens::provide_palette(computed(light_glacier_palette));
    let identity = ui_nsh_widgets::space::Identity {
        name: "测试 UP".into(),
        avatar: None,
        level: crate::kit::user_level(UserLevel::Regular(6)),
    }
    .view(
        text("UID 2002")
            .text_size(px(12.))
            .text_color(rgb(tokens::player::INK))
            .test_id("banner-meta"),
    );
    let actions = ui_nsh_widgets::space::scrim_actions()
        .test_id("banner-glass")
        .child(
            ui_nsh_widgets::space::scrim_button(
                ctx,
                None,
                "已关注",
                || false,
                || false,
                || true,
                || {},
            )
            .test_id("glass-follow"),
        )
        .child(
            ui_nsh_widgets::space::scrim_button(
                ctx,
                None,
                "私信",
                || false,
                || false,
                || true,
                || {},
            )
            .test_id("glass-whisper"),
        )
        .child(
            ui_nsh_widgets::space::scrim_icon_button(ctx, MORE_HORIZ, "空间操作", || false, || {})
                .test_id("glass-more"),
        );
    view().size_full().child(
        ui_nsh_widgets::space::banner(None, false, identity, Some(actions))
            .test_id("banner-root")
            .min_h(px(150.))
            .h(px(150.)),
    )
}

#[component]
fn CreatorBannerLightPortraitFixture() -> impl IntoElement {
    let keyboard = signal(false);
    let ctx =
        crate::policy::reactive_context(crate::policy::DeviceKind::Handheld, keyboard, Some(360.));
    tokens::provide_palette(computed(light_glacier_palette));
    let identity = ui_nsh_widgets::space::Identity {
        name: "测试 UP".into(),
        avatar: None,
        level: crate::kit::user_level(UserLevel::Regular(6)),
    }
    .view(
        text("UID 2002")
            .text_size(px(12.))
            .text_color(rgb(tokens::player::INK))
            .test_id("portrait-meta"),
    );
    view()
        .size_full()
        .child(
            ui_nsh_widgets::space::banner(None, true, identity, None)
                .test_id("portrait-banner")
                .min_h(px(150.))
                .h(px(150.)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .test_id("portrait-actions")
                .child(
                    ui_nsh_widgets::controls::button(
                        ctx,
                        None,
                        "已关注",
                        ui_nsh_widgets::controls::ButtonVariant::Outlined,
                        || false,
                        || false,
                        || true,
                        || {},
                    )
                    .test_id("portrait-follow"),
                )
                .child(
                    ui_nsh_widgets::space::outlined_icon_button(
                        ctx,
                        MORE_HORIZ,
                        "空间操作",
                        || false,
                        || {},
                    )
                    .test_id("portrait-more"),
                ),
        )
}

#[test]
fn level_badges_keep_their_aspect_ratios_at_phone_and_tv_sizes() -> Result<(), String> {
    #[component]
    fn LevelBadges() -> impl IntoElement {
        let levels = (0..=6).map(UserLevel::Regular).chain([UserLevel::Senior]);
        view().items_start().children(levels.flat_map(|level| {
            [11., 16.].into_iter().filter_map(move |size| {
                let badge = crate::kit::user_level(level)?;
                Some(badge.view(size).test_id(&format!("{}-{size}", badge.label)))
            })
        }))
    }

    let mut core = nsh_core::Core::new(nsh_core::ApproxTextEngine, Size::new(px(120.), px(360.)));
    core.mount_root(&nsh_core::element::Root::of::<LevelBadges>());
    let batch = core.commit().ok_or("missing badges")?;
    for level in ui_model::space::levels::all() {
        for size in [11., 16.] {
            let badge = find_id(&batch, &format!("{}-{size}", level.label))?;
            let children = children_of(&batch, badge);
            let [artwork] = children.as_slice() else {
                return Err("expected one level badge".into());
            };
            assert!(batch.items.iter().any(|item| matches!(item,
                nsh_core::MountItem::Canvas { id, .. } if id == artwork
            )));
            let frame = frame_of(&batch, *artwork)?.size;
            assert!((frame.height.0 - 13. * size / 11.).abs() < 1.);
            assert!((frame.width.0 - f32::from(level.width) * size / 11.).abs() < 1.);
        }
    }
    Ok(())
}

#[test]
fn creator_banner_actions_match_frosted_glass_in_landscape_and_native_below_banner_in_portrait()
-> Result<(), String> {
    let light = light_glacier_palette();

    let mut land = nsh_core::Core::new(
        nsh_core::ApproxTextEngine,
        Size {
            width: px(800.),
            height: px(240.),
        },
    );
    land.mount_root(&nsh_core::element::Root::of::<
        CreatorBannerLightLandscapeFixture,
    >());
    let lbatch = land.commit().ok_or("missing landscape batch")?;
    let glass = find_id(&lbatch, "banner-glass")?;
    let glass_style = style_of(&lbatch, glass)?;
    assert_eq!(
        glass_style.background_color,
        rgb(tokens::player::SCRIM).opacity(0.56).to_packed()
    );
    assert_ne!(glass_style.background_color, light.chrome.to_packed());
    assert_eq!(
        glass_style.borders.colors[0],
        rgb(0xffffff).opacity(0.14).to_packed()
    );
    assert_eq!(glass_style.borders.widths.top, px(1.));
    let has_white_follow_ink = lbatch.items.iter().any(|item| match item {
        nsh_core::MountItem::Text { text, .. } if text.text == "已关注" => text
            .spans
            .first()
            .is_some_and(|s| s.style.color == rgb(tokens::player::INK).to_packed()),
        _ => false,
    });
    assert!(has_white_follow_ink);
    let has_white_whisper_ink = lbatch.items.iter().any(|item| match item {
        nsh_core::MountItem::Text { text, .. } if text.text == "私信" => text
            .spans
            .first()
            .is_some_and(|s| s.style.color == rgb(tokens::player::INK).to_packed()),
        _ => false,
    });
    assert!(has_white_whisper_ink);

    let mut port = nsh_core::Core::new(
        nsh_core::ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(300.),
        },
    );
    port.mount_root(&nsh_core::element::Root::of::<
        CreatorBannerLightPortraitFixture,
    >());
    let pbatch = port.commit().ok_or("missing portrait batch")?;
    let pbanner = find_id(&pbatch, "portrait-banner")?;
    let pactions = find_id(&pbatch, "portrait-actions")?;
    let pbanner_frame = frame_of(&pbatch, pbanner)?;
    let pactions_frame = frame_of(&pbatch, pactions)?;
    assert!(
        pactions_frame.origin.y.0 >= pbanner_frame.origin.y.0 + pbanner_frame.size.height.0 - 0.5
    );
    assert!(
        style_of(&pbatch, pactions)
            .map(|style| style.background_color != light.chrome.to_packed())
            .unwrap_or(true)
    );
    let pfollow = find_id(&pbatch, "portrait-follow")?;
    assert_eq!(
        style_of(&pbatch, pfollow)?.background_color,
        light.surface.to_packed()
    );
    let pmore = find_id(&pbatch, "portrait-more")?;
    assert_eq!(
        style_of(&pbatch, pmore)?.background_color,
        light.surface.to_packed()
    );

    #[component]
    fn NeutralFollowFixture() -> impl IntoElement {
        let keyboard = signal(false);
        let ctx = crate::policy::reactive_context(
            crate::policy::DeviceKind::Handheld,
            keyboard,
            Some(360.),
        );
        tokens::provide_palette(computed(light_glacier_palette));
        view()
            .size_full()
            .child(
                ui_nsh_widgets::space::follow_button(
                    ctx,
                    "＋ 关注",
                    || false,
                    || false,
                    || true,
                    || {},
                )
                .test_id("neutral-follow-off"),
            )
            .child(
                ui_nsh_widgets::space::follow_button(
                    ctx,
                    "已关注",
                    || true,
                    || false,
                    || true,
                    || {},
                )
                .test_id("neutral-follow-on"),
            )
    }
    let mut neutral = nsh_core::Core::new(
        nsh_core::ApproxTextEngine,
        Size {
            width: px(360.),
            height: px(160.),
        },
    );
    neutral.mount_root(&nsh_core::element::Root::of::<NeutralFollowFixture>());
    let nbatch = neutral.commit().ok_or("missing neutral follow batch")?;
    let off = find_id(&nbatch, "neutral-follow-off")?;
    let on = find_id(&nbatch, "neutral-follow-on")?;
    let off_style = style_of(&nbatch, off)?;
    let on_style = style_of(&nbatch, on)?;
    assert_eq!(off_style.background_color, light.hover.to_packed());
    assert_ne!(off_style.background_color, light.accent.to_packed());
    assert_eq!(on_style.background_color, light.surface.to_packed());
    assert_ne!(on_style.background_color, light.accent.to_packed());
    Ok(())
}

#[test]
fn creator_and_own_space_keep_avatar_image_stable_across_route_and_profile_updates()
-> Result<(), String> {
    use std::sync::{Arc, Mutex};

    let pub_avatar_events = Arc::new(Mutex::new(
        Vec::<(nsh_core::NodeId, String, Option<f32>)>::new(),
    ));
    let pub_removals = Arc::new(Mutex::new(Vec::<nsh_core::NodeId>::new()));
    let ev_log = pub_avatar_events.clone();
    let rm_log = pub_removals.clone();
    let (_dir, mut pub_ui) =
        start_harness_observed::<PublicSpaceDmHarness>(360., 800., 360, move |_, batch| {
            for item in &batch.items {
                match item {
                    nsh_core::MountItem::Image {
                        id,
                        source: Some(source),
                        options,
                        ..
                    } if source.uri.contains("noface.jpg") => {
                        if let Ok(mut log) = ev_log.lock() {
                            log.push((*id, source.uri.to_string(), options.fade_ms));
                        }
                    }
                    nsh_core::MountItem::Remove { id } | nsh_core::MountItem::Delete { id } => {
                        if let Ok(mut log) = rm_log.lock() {
                            log.push(*id);
                        }
                    }
                    _ => {}
                }
            }
        })?;
    pub_ui.wait_for("id:creator-banner")?;
    let banner_id = pub_ui.screen().id("id:creator-banner")?;
    let pub_avatar_id = {
        let events = pub_avatar_events.lock().map_err(|_| "lock")?;
        let &(id, _, fade_ms) = events
            .last()
            .ok_or("expected creator avatar image mount on initial render")?;
        assert_eq!(fade_ms, Some(0.0));
        id
    };
    let pub_initial_mounts = pub_avatar_events.lock().map_err(|_| "lock")?.len();
    pub_removals.lock().map_err(|_| "lock")?.clear();

    for cmd in [
        "set-banner",
        "open-home",
        "open-dynamics",
        "open-uploads",
        "hide-medals",
        "open-rich-uploads",
    ] {
        pub_ui.send_host_event("test.cmd", json!(cmd))?;
    }
    pub_ui.wait_for("id:space-tab-3")?;
    assert_eq!(pub_ui.screen().id("id:creator-banner")?, banner_id);
    assert_eq!(
        pub_avatar_events.lock().map_err(|_| "lock")?.len(),
        pub_initial_mounts,
        "creator avatar image should not be remounted or re-sent across banner/route/profile updates"
    );
    assert!(
        !pub_removals
            .lock()
            .map_err(|_| "lock")?
            .contains(&pub_avatar_id),
        "creator avatar node should not be unmounted across banner/route/profile updates"
    );

    let (_dir2, mut own_ui) = start_harness::<OwnSpaceHarness>(360., 800., 360)?;
    own_ui.wait_for("id:mine-page")?;
    let own_avatar_events = Arc::new(Mutex::new(
        Vec::<(nsh_core::NodeId, String, Option<f32>)>::new(),
    ));
    let own_removals = Arc::new(Mutex::new(Vec::<nsh_core::NodeId>::new()));
    let ev_log = own_avatar_events.clone();
    let rm_log = own_removals.clone();
    own_ui.observe(move |_, batch: &nsh_core::MountBatch| {
        for item in &batch.items {
            match item {
                nsh_core::MountItem::Image {
                    id,
                    source: Some(source),
                    options,
                    ..
                } if source.uri.contains("noface.jpg") => {
                    if let Ok(mut log) = ev_log.lock() {
                        log.push((*id, source.uri.to_string(), options.fade_ms));
                    }
                }
                nsh_core::MountItem::Remove { id } | nsh_core::MountItem::Delete { id } => {
                    if let Ok(mut log) = rm_log.lock() {
                        log.push(*id);
                    }
                }
                _ => {}
            }
        }
    });
    own_ui.send_host_event("test.cmd", json!("open-own"))?;
    own_ui.wait_for("id:space-hero")?;
    let hero_id = own_ui.screen().id("id:space-hero")?;
    let own_avatar_ids: Vec<_> = {
        let events = own_avatar_events.lock().map_err(|_| "lock")?;
        if events.is_empty() {
            return Err("expected own-space avatar image mount".into());
        }
        for &(_, _, fade_ms) in events.iter() {
            assert_eq!(fade_ms, Some(0.0));
        }
        events.iter().map(|&(id, _, _)| id).collect()
    };
    let initial_mounts = own_avatar_events.lock().map_err(|_| "lock")?.len();
    own_removals.lock().map_err(|_| "lock")?.clear();

    for cmd in [
        "open-uploads",
        "hide-medals",
        "open-rich-uploads",
        "seed-fans",
        "open-own-medals-empty",
        "open-own",
    ] {
        own_ui.send_host_event("test.cmd", json!(cmd))?;
    }
    own_ui.wait_for("id:space-hero")?;
    assert_eq!(own_ui.screen().id("id:space-hero")?, hero_id);
    assert_eq!(
        own_avatar_events.lock().map_err(|_| "lock")?.len(),
        initial_mounts,
        "own-space avatar should not re-emit image loads on tab/profile/list updates"
    );
    let removed = own_removals.lock().map_err(|_| "lock")?;
    for id in own_avatar_ids {
        assert!(
            !removed.contains(&id),
            "own-space avatar node {id:?} should not be unmounted across tab/profile/list updates"
        );
    }
    Ok(())
}

#[component]
fn ReactiveAvatarHarness() -> impl IntoElement {
    let url: Signal<Option<String>> = signal(None);
    let tick = signal(0u32);
    on_host_event("avatar.cmd", move |event| {
        let Some(cmd) = event.as_str() else { return };
        match cmd {
            "set-a" => url.set(Some("https://i0.hdslb.com/bfs/face/a.jpg".into())),
            "set-b" => url.set(Some("https://i0.hdslb.com/bfs/face/b.jpg".into())),
            "clear" => url.set(None),
            "tick" => tick.update(|n| *n += 1),
            _ => {}
        }
    });
    view()
        .test_id("avatar-root")
        .child(ui_nsh_widgets::UserCard::reactive_avatar(
            move || url.get(),
            || 56.,
        ))
        .child(text(move || format!("tick {}", tick.get())))
}

#[test]
fn reactive_avatar_hides_placeholder_after_load_and_resets_only_on_url_change() -> Result<(), String>
{
    use std::sync::{Arc, Mutex};

    let mut cfg = EngineConfig::new(windowed_root::<ReactiveAvatarHarness>());
    cfg.environment.os = Os::Android;
    cfg.viewport = Size {
        width: px(360.),
        height: px(200.),
    };
    let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
    let images = Arc::new(Mutex::new(
        Vec::<(nsh_core::NodeId, String, Option<f32>)>::new(),
    ));
    let icons = Arc::new(Mutex::new(Vec::<nsh_core::NodeId>::new()));
    let removals = Arc::new(Mutex::new(Vec::<nsh_core::NodeId>::new()));
    let img_log = images.clone();
    let icon_log = icons.clone();
    let rm_log = removals.clone();
    ui.observe(move |_, batch: &nsh_core::MountBatch| {
        for item in &batch.items {
            match item {
                nsh_core::MountItem::Image {
                    id,
                    source: Some(source),
                    options,
                    ..
                } => {
                    if let Ok(mut log) = img_log.lock() {
                        log.push((*id, source.uri.to_string(), options.fade_ms));
                    }
                }
                nsh_core::MountItem::Create {
                    id,
                    kind: nsh_core::ViewKind::Canvas,
                } => {
                    if let Ok(mut log) = icon_log.lock() {
                        log.push(*id);
                    }
                }
                nsh_core::MountItem::Remove { id } | nsh_core::MountItem::Delete { id } => {
                    if let Ok(mut log) = rm_log.lock() {
                        log.push(*id);
                    }
                }
                _ => {}
            }
        }
    });
    ui.first_render().map_err(|e| e.to_string())?;
    assert!(images.lock().map_err(|_| "lock")?.is_empty());
    let first_icon = *icons
        .lock()
        .map_err(|_| "lock")?
        .last()
        .ok_or("expected initial fallback icon")?;

    ui.send_host_event("avatar.cmd", json!("set-a"))?;
    let (img_id, uri, fade_ms) = images
        .lock()
        .map_err(|_| "lock")?
        .last()
        .cloned()
        .ok_or("expected avatar image after set-a")?;
    assert_eq!(uri, "https://i0.hdslb.com/bfs/face/a.jpg");
    assert_eq!(fade_ms, Some(0.0));
    assert!(!removals.lock().map_err(|_| "lock")?.contains(&first_icon));

    ui.engine().control().dispatch_event(
        img_id,
        nsh_core::EventKind::Load,
        nsh_core::EventPayload::Image(Size::new(DevicePixels(160), DevicePixels(160))),
    );
    ui.send_host_event("avatar.cmd", json!("tick"))?;
    ui.wait_for("text:tick 1")?;
    assert!(removals.lock().map_err(|_| "lock")?.contains(&first_icon));

    let img_count = images.lock().map_err(|_| "lock")?.len();
    let icon_count = icons.lock().map_err(|_| "lock")?.len();
    ui.send_host_event("avatar.cmd", json!("set-a"))?;
    ui.send_host_event("avatar.cmd", json!("tick"))?;
    ui.wait_for("text:tick 2")?;
    assert_eq!(images.lock().map_err(|_| "lock")?.len(), img_count);
    assert_eq!(icons.lock().map_err(|_| "lock")?.len(), icon_count);

    ui.send_host_event("avatar.cmd", json!("set-b"))?;
    ui.send_host_event("avatar.cmd", json!("tick"))?;
    ui.wait_for("text:tick 3")?;
    let (next_id, next_uri, _) = images
        .lock()
        .map_err(|_| "lock")?
        .last()
        .cloned()
        .ok_or("expected avatar image after set-b")?;
    assert_eq!(next_id, img_id);
    assert_eq!(next_uri, "https://i0.hdslb.com/bfs/face/b.jpg");
    let second_icon = *icons
        .lock()
        .map_err(|_| "lock")?
        .last()
        .ok_or("expected fallback icon while loading new url")?;
    assert_ne!(second_icon, first_icon);

    ui.engine().control().dispatch_event(
        img_id,
        nsh_core::EventKind::Load,
        nsh_core::EventPayload::Image(Size::new(DevicePixels(160), DevicePixels(160))),
    );
    ui.send_host_event("avatar.cmd", json!("tick"))?;
    ui.wait_for("text:tick 4")?;
    assert!(removals.lock().map_err(|_| "lock")?.contains(&second_icon));

    let icons_before_clear = icons.lock().map_err(|_| "lock")?.len();
    ui.send_host_event("avatar.cmd", json!("clear"))?;
    ui.send_host_event("avatar.cmd", json!("set-b"))?;
    ui.send_host_event("avatar.cmd", json!("tick"))?;
    ui.wait_for("text:tick 5")?;
    assert!(icons.lock().map_err(|_| "lock")?.len() > icons_before_clear);
    Ok(())
}

#[component]
fn CreatorFollowStabilityHarness() -> impl IntoElement {
    crate::with_shell(|shell| {
        let b = browser(shell);
        b.follows.observe(b);
        let peer_uid = uid(2002);
        let other_peer = uid(3003);
        let viewer_uid = uid(1001);
        b.mine_state.user.set(User {
            id: Some(viewer_uid),
            name: "测试账号".into(),
            ..Default::default()
        });
        b.route.set(Browse::Creator(
            Location {
                uid: peer_uid,
                shelf: Shelf::Uploads,
            }
            .into(),
        ));
        b.creator.apply(&sample_creator_rich_uploads(2002), false);
        b.creator.owner.replace(Some(peer_uid));
        on_host_event("test.cmd", move |event| {
            let Some(cmd) = event.as_str() else { return };
            match cmd {
                "seed-following" => b.follows.seed_following(peer_uid, true),
                "open-home" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Overview,
                    }
                    .into(),
                )),
                "open-dynamics" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Posts,
                    }
                    .into(),
                )),
                "open-uploads" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Uploads,
                    }
                    .into(),
                )),
                "open-videos" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Videos,
                    }
                    .into(),
                )),
                "open-collections" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Collections,
                    }
                    .into(),
                )),
                "open-medals" => b.route.set(Browse::Creator(
                    Location {
                        uid: peer_uid,
                        shelf: Shelf::Medals,
                    }
                    .into(),
                )),
                "bump-revision" => b.revision.update(|n| *n += 1),
                "switch-creator" => {
                    b.creator.apply(&sample_creator_rich_uploads(3003), false);
                    b.creator.owner.replace(Some(other_peer));
                    b.route.set(Browse::Creator(
                        Location {
                            uid: other_peer,
                            shelf: Shelf::Uploads,
                        }
                        .into(),
                    ));
                }
                _ => {}
            }
        });
        view()
            .size_full()
            .bg(tokens::BG)
            .child(if shell.family == UiFamily::Phone {
                b.phone_workspace()
            } else {
                b.large_workspace()
            })
    })
}

#[test]
fn creator_follow_button_stays_stable_across_space_tab_and_subfilter_switches() -> Result<(), String>
{
    for (width, height, dp) in [(360., 800., 360), (800., 600., 800)] {
        let (_dir, mut ui) = start_harness::<CreatorFollowStabilityHarness>(width, height, dp)?;
        ui.wait_for("id:follow-2002")?;
        ui.send_host_event("test.cmd", json!("seed-following"))?;
        ui.wait_for("text:已关注")?;
        let follow_id = ui.screen().id("id:follow-2002")?;

        for cmd in [
            "open-home",
            "bump-revision",
            "open-dynamics",
            "bump-revision",
            "open-uploads",
            "open-videos",
            "bump-revision",
            "open-collections",
            "bump-revision",
            "open-medals",
        ] {
            ui.send_host_event("test.cmd", json!(cmd))?;
            assert!(
                ui.shows("已关注"),
                "follow state reset after {cmd} at {width}x{height}"
            );
            assert!(
                !ui.shows("＋ 关注"),
                "follow button flashed unfollowed after {cmd} at {width}x{height}"
            );
            assert_eq!(
                ui.screen().id("id:follow-2002")?,
                follow_id,
                "follow button remounted after {cmd} at {width}x{height}"
            );
        }

        ui.send_host_event("test.cmd", json!("switch-creator"))?;
        ui.wait_for("id:follow-3003")?;
        assert!(
            ui.shows("＋ 关注") && !ui.shows("已关注"),
            "switching to another creator should reset follow state at {width}x{height}"
        );
    }
    Ok(())
}
