//! Online coverage for sharing a specific comment. Never print the share
//! URL, comment, its id, or a profile. The service may rotate the feed.
mod common;
use app_core::{comments::Sort, links::CommentAnchor};
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Home, Target},
    replies::{Location, Topic},
    rich,
    search::{self, Destination, Query},
};
use std::num::NonZeroU32;

#[test]
#[ignore = "requires a guest video with public comments and replies"]
fn resolve_shared_reply_and_link_actions() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let page = public(catalog::browse(&app, &Browse::Home(Home::Popular), None))?.page;
    let link = page
        .items
        .into_iter()
        .find_map(|card| {
            if let Target::Online(link) = card.target {
                Some(link)
            } else {
                None
            }
        })
        .ok_or("upload")?;
    let data = public(catalog::detail(&app, link.clone(), false))?;
    let topic = Topic::video(&data.video).ok_or("topic")?;
    let page = public(topic.page(&app, Sort::Hot, None))?;
    let first = page
        .items
        .iter()
        .find(|row| row.reply_count > 0)
        .ok_or("no thread")?;
    let photos = page
        .items
        .iter()
        .map(|row| rich::pictures(row).len())
        .sum::<usize>();
    let links = page
        .items
        .iter()
        .map(|row| rich::Prose::comment(row, true, true).choices.len())
        .sum::<usize>();
    eprintln!(
        "public rows={} pictures={photos} actions={links}",
        page.items.len()
    );
    let batch = public(topic.replies(&app, first.id, NonZeroU32::MIN, None))?;
    let answer = batch
        .pages
        .first()
        .and_then(|(_, replies)| replies.items.first())
        .ok_or("no visible child")?;
    let anchor = CommentAnchor {
        id: answer.id,
        root: Some(first.id),
    };
    let query = Query {
        term: anchor.url(&link.to_url()).to_string(),
        ..Default::default()
    };
    let destination = public(search::submit(&app, query))?;
    assert!(matches!(destination,Destination::Open(Target::Comment(_,target)) if target==anchor));
    let (rows, located) = public(topic.anchored(&app, Sort::Hot, None, Some(anchor)))?;
    assert!(located == Some(true) && rows.items.first().is_some_and(|r| r.id == first.id));
    let found = public(topic.replies(&app, first.id, NonZeroU32::MIN, Some(answer.id)))?;
    assert!(found.location == Location::Found(answer.id));
    eprintln!("pages={} selected=true", found.pages.len());
    Ok(())
}
