//! Local video shelves share the account database's selection and deletion transaction.
use std::{fmt, num::NonZeroU64};

use app_core::{
    VideoCard,
    accounts::{Identity, Purpose},
    links::Bvid,
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::{AccountStore, purpose_id, saved_mid};

const PERSONAL_LIMIT: u64 = 512;
const GLOBAL_LIMIT: u64 = 8192;
const CARD_LIMIT: usize = 12 * 1024;
const PAGE_SIZE: usize = 40;
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS lab_saved_videos (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        mid TEXT REFERENCES accounts(mid) ON DELETE CASCADE,
        bvid TEXT NOT NULL,
        card TEXT NOT NULL CHECK(length(CAST(card AS BLOB)) <= 12288),
        title TEXT NOT NULL,
        owner TEXT NOT NULL
    );
    CREATE UNIQUE INDEX IF NOT EXISTS lab_saved_identity_video
        ON lab_saved_videos(ifnull(mid, ''), bvid);
    CREATE INDEX IF NOT EXISTS lab_saved_identity_sequence
        ON lab_saved_videos(mid, seq DESC);
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Changed,
    Full,
    Invalid,
    Unavailable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Changed => "主账号已切换，请重新打开本机片单。",
            Self::Full => "本机片单已满，请先移除部分内容。",
            Self::Invalid => "本机片单内容格式无效。",
            Self::Unavailable => "暂时无法访问本机片单。",
        })
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}

pub struct Page {
    pub identity: Identity,
    pub items: Vec<VideoCard>,
    pub next: Option<u64>,
}

pub struct Shelf {
    store: AccountStore,
}

impl Shelf {
    pub fn open() -> Result<Self, Error> {
        let path = crate::paths::data_dir()
            .map_err(|_| Error::Unavailable)?
            .join(AccountStore::FILENAME);
        Self::from_store(AccountStore::open(path).map_err(|_| Error::Unavailable)?)
    }

    fn from_store(mut store: AccountStore) -> Result<Self, Error> {
        let transaction = store
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(SCHEMA)?;
        transaction.commit()?;
        Ok(Self { store })
    }

    pub fn contains(&self, bvid: &Bvid) -> Result<(Identity, bool), Error> {
        let transaction = self.store.connection.unchecked_transaction()?;
        let identity = selected(&transaction)?;
        let exists = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM lab_saved_videos WHERE mid IS ?1 AND bvid = ?2)",
            params![saved_mid(identity), bvid.as_str()],
            |row| row.get(0),
        )?;
        transaction.commit()?;
        Ok((identity, exists))
    }

    pub fn page(&self, keyword: &str, before: Option<u64>) -> Result<Page, Error> {
        let before = before.map(i64::try_from).transpose().map_err(|_| Error::Invalid)?;
        let transaction = self.store.connection.unchecked_transaction()?;
        let identity = selected(&transaction)?;
        let needle = keyword.trim().to_lowercase();
        let mut raw = {
            let mut statement = transaction.prepare(
                "SELECT seq, bvid, card FROM lab_saved_videos
                 WHERE mid IS ?1 AND (?2 IS NULL OR seq < ?2)
                   AND (?3 = '' OR instr(title, ?3) > 0 OR instr(owner, ?3) > 0)
                 ORDER BY seq DESC LIMIT 41",
            )?;
            statement
                .query_map(params![saved_mid(identity), before, needle], |row| {
                    Ok((row.get::<_, u64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let next = (raw.len() > PAGE_SIZE).then(|| raw[PAGE_SIZE - 1].0);
        raw.truncate(PAGE_SIZE);
        let items = raw
            .into_iter()
            .map(|(_, bvid, json)| {
                if json.len() > CARD_LIMIT {
                    return Err(Error::Invalid);
                }
                let card: VideoCard = serde_json::from_str(&json).map_err(|_| Error::Invalid)?;
                if card.bvid.as_str() != bvid {
                    return Err(Error::Invalid);
                }
                Ok(card)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        transaction.commit()?;
        Ok(Page { identity, items, next })
    }

    pub fn set(&mut self, expected: Identity, card: &VideoCard, save: bool) -> Result<(), Error> {
        let transaction = self
            .store
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let identity = selected(&transaction)?;
        if identity != expected {
            return Err(Error::Changed);
        }
        let mid = saved_mid(identity);
        if !save {
            transaction.execute(
                "DELETE FROM lab_saved_videos WHERE mid IS ?1 AND bvid = ?2",
                params![mid, card.bvid.as_str()],
            )?;
        } else {
            let json = serde_json::to_string(card).map_err(|_| Error::Invalid)?;
            if json.len() > CARD_LIMIT {
                return Err(Error::Invalid);
            }
            let existing: Option<u64> = transaction
                .query_row(
                    "SELECT seq FROM lab_saved_videos WHERE mid IS ?1 AND bvid = ?2",
                    params![mid, card.bvid.as_str()],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(sequence) = existing {
                transaction.execute(
                    "UPDATE lab_saved_videos SET card = ?1, title = ?2, owner = ?3 WHERE seq = ?4",
                    params![json, card.title.to_lowercase(), card.owner.to_lowercase(), sequence],
                )?;
            } else {
                let own: u64 = transaction.query_row(
                    "SELECT count(*) FROM lab_saved_videos WHERE mid IS ?1",
                    [&mid],
                    |row| row.get(0),
                )?;
                let global: u64 =
                    transaction
                        .query_row("SELECT count(*) FROM lab_saved_videos", [], |row| row.get(0))?;
                if own >= PERSONAL_LIMIT || global >= GLOBAL_LIMIT {
                    return Err(Error::Full);
                }
                transaction.execute("INSERT INTO lab_saved_videos(mid, bvid, card, title, owner) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![mid, card.bvid.as_str(), json, card.title.to_lowercase(), card.owner.to_lowercase()])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

fn selected(transaction: &Transaction<'_>) -> Result<Identity, Error> {
    let mid: Option<String> = transaction.query_row(
        "SELECT mid FROM purposes WHERE purpose = ?1",
        [purpose_id(Purpose::Main)],
        |row| row.get(0),
    )?;
    match mid {
        None => Ok(Identity::Guest),
        Some(mid) => Ok(Identity::Saved(mid.parse::<NonZeroU64>().map_err(|_| Error::Invalid)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::accounts::{Account, Accounts, Cookies, LoginMethod, LoginRequest, Session};
    use std::time::Duration;

    fn setup() -> (tempfile::TempDir, AccountStore, Shelf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(AccountStore::FILENAME);
        let account = AccountStore::open(&path).unwrap();
        let shelf = Shelf::from_store(AccountStore::open(path).unwrap()).unwrap();
        (directory, account, shelf)
    }

    fn session(mid: u64) -> Session {
        Session::new(
            Account {
                mid: NonZeroU64::new(mid).unwrap(),
                name: "合成账号".into(),
                method: LoginMethod::Cookie,
            },
            Cookies::parse("SESSDATA=synthetic; bili_jct=synthetic").unwrap(),
            None,
        )
    }

    fn card(number: u64) -> VideoCard {
        VideoCard {
            bvid: Bvid::from_aid(NonZeroU64::new(number).unwrap()).unwrap(),
            title: format!("合成内容 {number}"),
            owner: "合成作者".into(),
            owner_id: None,
            cover: None,
            duration: Some(Duration::from_secs(90)),
            views: Some(123),
        }
    }

    #[test]
    fn guest_and_saved_shelves_survive_relogin_and_forget_cascades_only_saved_rows() {
        let (_directory, accounts, mut shelf) = setup();
        let video = card(1);
        shelf.set(Identity::Guest, &video, true).unwrap();
        shelf.set(Identity::Guest, &video, true).unwrap();
        assert_eq!(shelf.page("", None).unwrap().items.len(), 1);
        let alice = session(1);
        accounts.login(LoginRequest::Add, &alice).unwrap();
        let saved = Identity::Saved(alice.account().mid);
        assert_eq!(shelf.contains(&video.bvid).unwrap(), (saved, false));
        assert_eq!(shelf.set(Identity::Guest, &video, false), Err(Error::Changed));
        shelf.set(saved, &video, true).unwrap();
        accounts.login(LoginRequest::Add, &alice).unwrap();
        assert_eq!(shelf.contains(&video.bvid).unwrap(), (saved, true));
        let bob = session(2);
        accounts.login(LoginRequest::Add, &bob).unwrap();
        let other = Identity::Saved(bob.account().mid);
        accounts.switch(Purpose::Main, other).unwrap();
        assert_eq!(shelf.contains(&video.bvid).unwrap(), (other, false));
        shelf.set(other, &video, true).unwrap();
        assert!(accounts.forget(alice.account().mid).unwrap());
        assert_eq!(shelf.contains(&video.bvid).unwrap(), (other, true));
        let remaining: u64 = shelf
            .store
            .connection
            .query_row("SELECT count(*) FROM lab_saved_videos WHERE mid = '1'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(remaining, 0);
        accounts.switch(Purpose::Main, Identity::Guest).unwrap();
        assert_eq!(shelf.contains(&video.bvid).unwrap(), (Identity::Guest, true));
        shelf.set(Identity::Guest, &video, false).unwrap();
        shelf.set(Identity::Guest, &video, false).unwrap();
        assert!(shelf.page("", None).unwrap().items.is_empty());
    }

    #[test]
    fn pages_use_stable_sequences_and_literal_unicode_case_insensitive_search() {
        let (_directory, _accounts, mut shelf) = setup();
        for number in 1..=47 {
            shelf.set(Identity::Guest, &card(number), true).unwrap();
        }
        let first = shelf.page("", None).unwrap();
        assert_eq!(first.items.len(), PAGE_SIZE);
        assert_eq!(first.items[0].bvid, card(47).bvid);
        let before = first.next.unwrap();
        shelf.set(Identity::Guest, &card(48), true).unwrap();
        shelf.set(Identity::Guest, &card(2), false).unwrap();
        shelf.set(Identity::Guest, &card(47), true).unwrap();
        let older = shelf.page("", Some(before)).unwrap();
        assert_eq!(older.items.len(), 6);
        assert!(older.next.is_none());
        assert_eq!(older.items[0].bvid, card(7).bvid);
        assert!(
            older
                .items
                .iter()
                .all(|item| first.items.iter().all(|old| old.bvid != item.bvid))
        );
        let mut special = card(49);
        special.title = "Äpfel 100%_literal".into();
        special.owner = "Пример作者".into();
        shelf.set(Identity::Guest, &special, true).unwrap();
        for needle in ["ÄPFEL", "пример", "%_", "100%_LITERAL"] {
            assert_eq!(shelf.page(needle, None).unwrap().items.len(), 1);
        }
        assert!(shelf.page("' OR 1=1 --", None).unwrap().items.is_empty());
        let reopened = Shelf::from_store(
            AccountStore::open(_directory.path().join(AccountStore::FILENAME)).unwrap(),
        )
        .unwrap();
        assert!(reopened.contains(&special.bvid).unwrap().1);
    }

    #[test]
    fn a_full_shelf_keeps_existing_rows_and_still_allows_idempotent_updates_and_removal() {
        let (_directory, _accounts, mut shelf) = setup();
        for number in 1..=PERSONAL_LIMIT {
            shelf.set(Identity::Guest, &card(number), true).unwrap();
        }
        assert_eq!(shelf.set(Identity::Guest, &card(999), true), Err(Error::Full));
        let mut changed = card(1);
        changed.title = "更新标题".into();
        shelf.set(Identity::Guest, &changed, true).unwrap();
        assert!(shelf.contains(&card(512).bvid).unwrap().1);
        assert_eq!(shelf.page("更新标题", None).unwrap().items.len(), 1);
        changed.title = "🙂".repeat(CARD_LIMIT);
        assert_eq!(shelf.set(Identity::Guest, &changed, true), Err(Error::Invalid));
        assert_eq!(shelf.page("更新标题", None).unwrap().items.len(), 1);
        shelf.set(Identity::Guest, &changed, false).unwrap();
        shelf.set(Identity::Guest, &card(999), true).unwrap();
        assert!(shelf.contains(&card(999).bvid).unwrap().1);
    }

    #[test]
    fn global_capacity_is_checked_in_the_same_transaction_as_insertion() {
        let (_directory, accounts, mut shelf) = setup();
        for mid in 1..=16 {
            accounts.login(LoginRequest::Add, &session(mid)).unwrap();
        }
        let transaction = shelf.store.connection.transaction().unwrap();
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO lab_saved_videos(mid,bvid,card,title,owner) VALUES (?1,?2,?3,?4,?5)",
                )
                .unwrap();
            for i in 0..GLOBAL_LIMIT {
                let item = card(i + 1);
                insert
                    .execute(params![
                        (i / PERSONAL_LIMIT + 1).to_string(),
                        item.bvid.as_str(),
                        serde_json::to_string(&item).unwrap(),
                        item.title.to_lowercase(),
                        item.owner.to_lowercase()
                    ])
                    .unwrap();
            }
        }
        transaction.commit().unwrap();
        accounts.switch(Purpose::Main, Identity::Guest).unwrap();
        assert_eq!(shelf.set(Identity::Guest, &card(9000), true), Err(Error::Full));
        assert!(!shelf.contains(&card(9000).bvid).unwrap().1);
        accounts.forget(NonZeroU64::MIN).unwrap();
        shelf.set(Identity::Guest, &card(9000), true).unwrap();
        assert_eq!(shelf.page("", None).unwrap().items.len(), 1);
    }
}
