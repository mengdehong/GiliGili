use crate::common::{guest, public};
use mobile_client::{
    article::{self, Block, Kind},
    catalog::{self, Browse, Home, Target},
    creator::{self, Location, Shelf},
};

#[test]
#[ignore = "uses a public space and its dynamic detail service"]
fn guest_post_and_embedded_targets() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let page = public(catalog::browse(&app, &Browse::Home(Home::Popular), None))?.page;
    let mut selected = None;
    for (i, item) in page.items.iter().take(3).enumerate() {
        let Target::Online(link) = &item.target else {
            continue;
        };
        let details = public(catalog::detail(&app, link.clone(), false))?;
        let Some(uid) = details.video.owner_id else {
            continue;
        };
        let location = Location {
            uid,
            shelf: Shelf::Posts,
        };
        let posts = public(creator::page(&app, &location.into(), None))?;
        eprintln!(
            "profile={i} posts={} more={}",
            posts.items.len(),
            posts.next.is_some()
        );
        if !posts.items.is_empty() {
            selected = Some(posts);
            break;
        }
    }
    let posts = selected.ok_or("no public post sample")?;
    let mut read = 0;
    for (index, row) in posts.items.iter().take(3).enumerate() {
        let Target::Reading(source) = row.target else {
            continue;
        };
        assert!(matches!(source.kind, Kind::Post(_)));
        let document = if std::env::var_os("GILIGILI_DIRECT_POST").is_some() {
            public(article::read(&app, source))?
        } else {
            row.document.clone().ok_or("no reader body in timeline")?
        };
        assert_eq!(document.source, source);
        let body = &document.body;
        let media = body
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Media { .. }))
            .count();
        eprintln!(
            "post={index} blocks={} photos={} media={media} references={} comments={}",
            body.blocks.len(),
            body.images.len(),
            body.references.len(),
            document.topic.is_some()
        );
        read += 1;
        if body
            .references
            .iter()
            .any(|r| matches!(r.target, article::Link::Target(Target::Online(_))))
        {
            break;
        }
    }
    if read == 0 {
        return Err("no posts");
    }
    Ok(())
}
