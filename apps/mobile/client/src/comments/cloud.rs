use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    danmaku::RuleChange,
    snapshots,
};
use std::{num::NonZeroU64, sync::Arc};

pub use danmaku_core::cloud::CloudRules;

pub enum Source {
    Guest,
    Account(NonZeroU64, Option<Arc<CloudRules>>),
}

pub fn cached(app: &Application) -> Result<Source, RequestError> {
    let identity = app
        .accounts()
        .and_then(|a| a.selected(Purpose::Main))
        .map_err(|_| RequestError::Unavailable("无法读取主账号".into()))?;
    let Identity::Saved(uid) = identity else {
        return Ok(Source::Guest);
    };
    let rules = snapshots::danmaku_rules(uid)
        .read(app.snapshots())
        .into_value()
        .filter(|data| data.owner == uid)
        .map(CloudRules::compile);
    app.verify_reader(Purpose::Main, identity)?;
    Ok(Source::Account(uid, rules))
}

pub fn refresh(app: &Application, uid: NonZeroU64) -> Result<Arc<CloudRules>, RequestError> {
    let rules = app.refresh_danmaku_rules(uid)?;
    if rules.owner != uid {
        return Err(RequestError::InvalidResponse(
            "弹幕屏蔽规则账号不匹配".into(),
        ));
    }
    app.verify_reader(Purpose::Main, Identity::Saved(uid))?;
    Ok(CloudRules::compile(rules))
}

pub fn change(
    app: &Application,
    source: &CloudRules,
    change: RuleChange,
) -> Result<Arc<CloudRules>, RequestError> {
    if let RuleChange::AddRegex(pattern) = &change
        && danmaku_core::cloud::cloud_regex(pattern).is_none()
    {
        return Err(RequestError::Unavailable("正则表达式无效或不兼容".into()));
    }
    let next = app.change_danmaku_rule(&source.data, &change)?;
    app.verify_reader(Purpose::Main, Identity::Saved(next.owner))?;
    Ok(CloudRules::compile(next))
}
