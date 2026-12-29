use app_core::{
    Repositories,
    accounts::{Accounts, Identity},
    history::History,
};

struct Profile(tempfile::TempDir);

impl Repositories for Profile {
    fn accounts(&self) -> Result<Box<dyn Accounts>, String> {
        Ok(Box::new(
            storage::accounts::AccountStore::open(self.0.path().join("accounts"))
                .map_err(|e| e.to_string())?,
        ))
    }
    fn history(&self) -> Result<Box<dyn History>, String> {
        Ok(Box::new(
            storage::history::HistoryStore::open(self.0.path().join("history"))
                .map_err(|e| e.to_string())?,
        ))
    }
}

#[test]
fn concurrent_guest_requests_preserve_custom_device() {
    use app_core::accounts::{Buvid, GuestBootstrap};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let profile = Profile(tempfile::tempdir().unwrap());
    let custom = Buvid::parse("custom-device").unwrap();
    profile
        .accounts()
        .unwrap()
        .set_buvid(Identity::Guest, Some(&custom))
        .unwrap();
    let bootstrap = GuestBootstrap::default();
    let calls = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                let header = bootstrap
                    .cookie(&profile, |id| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        Ok(id.unwrap().with_guest("ab+/=-", Some(123), 123).unwrap())
                    })
                    .unwrap()
                    .unwrap();
                assert_eq!(header, "buvid3=custom-device; buvid4=ab+/=-; b_nut=123");
            });
        }
    });
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(
        Buvid::parse("ok")
            .unwrap()
            .with_guest("x; SESSDATA=bad", None, 1)
            .is_none()
    );
}

#[test]
fn rejected_bootstrap_does_not_repeat_or_rotate() {
    use app_core::accounts::{Buvid, GuestBootstrap, AuthError};
    let profile = Profile(tempfile::tempdir().unwrap());
    let custom = Buvid::parse("manual").unwrap();
    profile
        .accounts()
        .unwrap()
        .set_buvid(Identity::Guest, Some(&custom))
        .unwrap();
    let bootstrap = GuestBootstrap::default();
    assert!(bootstrap.cookie(&profile, |_| Err(AuthError::RiskControl)).is_err());
    assert_eq!(bootstrap.cookie(&profile, |_| panic!()).unwrap().unwrap(), "buvid3=manual");
}
