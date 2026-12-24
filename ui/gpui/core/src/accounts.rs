use std::num::NonZeroU64;

use app_core::accounts::{Accounts, Identity, Purpose};
pub use app_core::video::VideoIdentity;
use gpui_kit::{App, Global};

#[derive(Clone, Copy, Default)]
pub struct AccountChanges {
    purposes: [u64; Purpose::ALL.len()],
    profiles: u64,
}

impl Global for AccountChanges {}

struct AccountChangeHandler(fn(&mut App));

impl Global for AccountChangeHandler {}

impl AccountChanges {
    pub fn on_publish(handler: fn(&mut App), cx: &mut App) {
        cx.set_global(AccountChangeHandler(handler));
    }

    pub fn profile_revision(cx: &App) -> u64 {
        cx.try_global::<Self>().map_or(0, |changes| changes.profiles)
    }

    pub fn revision(cx: &App, purpose: Purpose) -> u64 {
        let changes = cx.try_global::<Self>().copied().unwrap_or_default();
        changes.purposes[purpose.index()]
    }

    pub fn notify(cx: &mut App, purpose: Option<Purpose>) {
        Self::publish(cx, true, |item| purpose.is_none_or(|purpose| purpose == item));
    }

    pub fn switch(
        store: &dyn Accounts,
        purpose: Option<Purpose>,
        identity: Identity,
        cx: &mut App,
    ) -> Result<(), String> {
        let changed = store.select_identity(purpose, identity)?;
        Self::publish(cx, false, |purpose| changed.contains(&purpose));
        Ok(())
    }

    fn publish(cx: &mut App, refresh_profiles: bool, changed: impl Fn(Purpose) -> bool) {
        let mut changes = cx.try_global::<Self>().copied().unwrap_or_default();
        let mut any_changed = false;
        for purpose in Purpose::ALL {
            if changed(purpose) {
                let revision = &mut changes.purposes[purpose.index()];
                *revision = revision.wrapping_add(1);
                any_changed = true;
            }
        }
        if any_changed {
            if refresh_profiles {
                changes.profiles = changes.profiles.wrapping_add(1);
            }
            cx.set_global(changes);
            if let Some(handler) = cx.try_global::<AccountChangeHandler>().map(|handler| handler.0) {
                handler(cx);
            }
        }
    }
}

pub fn numeric_uid(term: &str) -> Option<NonZeroU64> {
    if term.bytes().all(|byte| byte.is_ascii_digit()) {
        term.parse().ok()
    } else {
        None
    }
}
