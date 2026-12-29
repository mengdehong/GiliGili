use std::{num::NonZeroU32, time::Duration};

use app_core::{
    RequestError,
    history::{ResumePoint, SeasonEntry},
    links::Bvid,
    pgc::SeasonLink,
};
use futures_executor::block_on;
use mobile_client::{
    Client, catalog, history,
    library::{HistoryFilter, Query},
};

#[test]
fn episode_history_refreshes_the_link_and_removal_key_after_playback() -> Result<(), RequestError> {
    block_on(async {
        let dir = crate::common::isolated_guard().unwrap();
        let client =
            Client::open(dir.path().join("files"), dir.path().join("cache"), false).await?;
        let episode = 42.try_into().unwrap();
        let position = Duration::from_millis(12_345);
        let save = move |app: &app_core::Application, completed| {
            let store = app.history().map_err(RequestError::Unavailable)?;
            let bvid = Bvid::parse("BV1xx411c7mD").unwrap();
            let cid = 21.try_into().unwrap();
            let part = NonZeroU32::MIN;
            if completed {
                store.save_guest_completion(&bvid, cid, part).unwrap();
            } else {
                store
                    .save_season_entry(
                        &bvid,
                        cid,
                        SeasonEntry {
                            season: 7.try_into().unwrap(),
                            episode,
                            number: part,
                            total: part,
                        },
                    )
                    .unwrap();
                store
                    .save_resume(
                        &bvid,
                        ResumePoint {
                            cid,
                            part,
                            position,
                        },
                    )
                    .unwrap();
            }
            Ok(())
        };
        let (identity, page) = client
            .write(move |app| {
                save(app, false)?;
                catalog::history(app, "", None)
            })
            .await?;
        let card = &page.items[0];
        let target = |at| catalog::Target::TimedSeries(SeasonLink::Episode(episode), at);
        assert_eq!(card.target, target(position));
        let newest = card.history_key.as_ref().unwrap().kid;
        client.save(move |app| save(app, true))?;
        let route = |merged| {
            catalog::Browse::Library(
                Query::History {
                    merged,
                    category: HistoryFilter::All,
                    keyword: String::new(),
                },
                String::new(),
            )
        };
        let guest = catalog::load_history(&client, route(true), None, None).await?;
        assert_eq!(guest.identity, Some(app_core::accounts::Identity::Guest));
        assert!(guest.history.is_none());
        assert_eq!(guest.page.items[0].target, target(Duration::ZERO));
        assert!(
            catalog::load_history(&client, route(false), None, None)
                .await
                .is_err_and(|e| e.needs_sign_in())
        );
        let mut changes =
            catalog::history_changes(&client, identity, String::new(), newest, 40).await?;
        let updated = changes.take(card).unwrap();
        assert_eq!(updated.target, target(Duration::ZERO));
        let key = updated.history_key.unwrap();
        assert!(key.kid > newest);
        client
            .write(move |app| {
                history::delete(app, identity, Some(&[key]))?;
                assert!(catalog::history(app, "", None)?.1.items.is_empty());
                Ok(())
            })
            .await
    })
}
