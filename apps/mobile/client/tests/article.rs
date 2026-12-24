mod common;

use std::num::NonZeroU32;

use app_core::{comments::Sort, search::Category};
use common::{guest, public};
use mobile_client::{
    article,
    catalog::Target,
    search::{self, Query},
};

#[test]
#[ignore = "requires public article search and reading services"]
fn public_article_and_reader_identity() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let query = Query {
        term: "Rust".into(),
        category: Category::Article,
        ..Default::default()
    };
    let page = public(search::results(&app, &query, NonZeroU32::MIN))?;
    eprintln!("items={} more={}", page.items.len(), page.next.is_some());
    let mut read = false;
    for (i, card) in page.items.into_iter().take(5).enumerate() {
        let Target::Reading(source) = card.target else {
            return Err("wrong article target");
        };
        let document = match article::read(&app, source) {
            Ok(doc) => doc,
            Err(error) => {
                let reason = error.diagnostic();
                eprintln!("article={i} read={reason}");
                if error.can_retry() {
                    break;
                }
                continue;
            }
        };
        let body = &document.body;
        eprintln!(
            "article={i} blocks={} images={} links={} headings={}",
            body.blocks.len(),
            body.images.len(),
            body.references.len(),
            body.headings.len()
        );
        assert!(!body.blocks.is_empty());
        read = true;
        if body.images.is_empty() && i < 4 {
            continue;
        }
        if let Some(topic) = document.topic {
            let page = public(topic.page(&app, Sort::Hot, None))?;
            eprintln!("comments={} more={}", page.items.len(), page.next.is_some());
        }
        return Ok(());
    }
    if read {
        Ok(())
    } else {
        Err("no readable sample")
    }
}
