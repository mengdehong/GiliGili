use super::*;
use app_core::segments::Category as Kind;

pub(super) const GROUPS: &[Group] = &[
    ("社区片段", &[Setting::SponsorEnabled]),
    (
        "常用规则",
        &[
            Setting::Community(Kind::Sponsor),
            Setting::Community(Kind::Selfpromo),
            Setting::Community(Kind::ExclusiveAccess),
            Setting::Community(Kind::Interaction),
            Setting::Community(Kind::Intro),
            Setting::Community(Kind::Outro),
        ],
    ),
    (
        "更多规则",
        &[
            Setting::Community(Kind::PoiHighlight),
            Setting::Community(Kind::Preview),
            Setting::Community(Kind::Padding),
            Setting::Community(Kind::Filler),
            Setting::Community(Kind::MusicOfftopic),
            Setting::Community(Kind::Jumpscare),
        ],
    ),
    (
        "服务器与高级设置",
        &[
            Setting::SponsorMinimum,
            Setting::SponsorServer,
            Setting::SponsorCheck,
            Setting::SponsorUserId,
            Setting::SponsorCopyUserId,
            Setting::SponsorRegenerateUserId,
        ],
    ),
];

pub(super) fn id(kind: Kind) -> &'static str {
    match kind {
        Kind::Sponsor => "settings-segment-sponsor",
        Kind::Selfpromo => "settings-segment-selfpromo",
        Kind::ExclusiveAccess => "settings-segment-exclusive",
        Kind::Interaction => "settings-segment-interaction",
        Kind::Intro => "settings-segment-intro",
        Kind::Outro => "settings-segment-outro",
        Kind::PoiHighlight => "settings-segment-highlight",
        Kind::Preview => "settings-segment-preview",
        Kind::Padding => "settings-segment-padding",
        Kind::Filler => "settings-segment-filler",
        Kind::MusicOfftopic => "settings-segment-music",
        Kind::Jumpscare => "settings-segment-jumpscare",
    }
}

pub(super) fn address(prefs: &Preferences) -> &str {
    let address = prefs.sponsor.address();
    if address.is_empty() {
        app_core::segments::Preferences::DEFAULT_SERVER
    } else {
        address
    }
}

pub(super) fn user_id_summary(prefs: &Preferences) -> String {
    let masked = prefs.sponsor.masked_user_id();
    if masked.is_empty() {
        "未生成".into()
    } else {
        masked
    }
}

impl Editor {
    pub(super) fn check_sponsor(self) {
        self.busy.set(true);
        self.message.set(String::new());
        let client = self.shell.client.get();
        self.save.start(async move {
            let result = client.probe_segments().await;
            self.busy.set(false);
            self.message.set(match result {
                Ok(()) => "连接成功".into(),
                Err(
                    RequestError::Unavailable(message)
                    | RequestError::InvalidResponse(message)
                    | RequestError::Retryable(message),
                ) => message,
                Err(e) => describe(&e),
            });
        });
    }

    pub(super) fn copy_sponsor_user_id(self) {
        if !self.shell.caps.clipboard {
            return;
        }
        let user_id = self
            .shell
            .preferences
            .with_untracked(|prefs| prefs.sponsor.user_id().to_owned());
        if user_id.is_empty() {
            self.message.set("尚未生成私人用户 ID".into());
            return;
        }
        self.copy_setting(
            Setting::SponsorCopyUserId,
            user_id,
            "私人用户 ID 已复制",
            "已请求复制私人用户 ID",
            "无法复制私人用户 ID",
        );
    }

    pub(super) fn regenerate_sponsor_user_id(self) {
        let mut prefs = self.shell.preferences.get_untracked();
        let existed = prefs.sponsor.has_valid_user_id();
        if let Err(error) = prefs.sponsor.regenerate_user_id() {
            self.message.set(error.into());
            return;
        }
        self.persist_then(prefs, move || {
            self.message.set(
                if existed {
                    "已重新生成私人用户 ID"
                } else {
                    "已生成私人用户 ID"
                }
                .into(),
            );
        });
    }
}
