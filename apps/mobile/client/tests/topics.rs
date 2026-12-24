//! Exercise topic discovery, navigation and typed continuation with a guest root.
mod common;
use app_core::{accounts::Identity, links::LinkTarget};
use common::{guest, public};
use mobile_client::{
    catalog::{self, Browse, Target},
    search,
    social::{self, Filter, Link, Query, Stream},
};

#[test]
#[ignore = "requires a public topic catalog"]
fn guest_uses_topic_list() -> Result<(), &'static str> {
    let (_root, app) = guest()?;
    let read = |query| public(catalog::browse(&app, &Browse::Social(query), None));
    let topics = read(Query::topics(""))?.page;
    let matched = read(Query::topics("#游戏#"))?.page;
    eprintln!(
        "explore={} matching={}",
        topics.items.len(),
        matched.items.len()
    );
    let item = topics
        .items
        .first()
        .or_else(|| matched.items.first())
        .ok_or("no topics")?;
    let Target::Social(link @ Link::Topic(id)) = item.target else {
        return Err("missing topic");
    };
    let url = format!("https://www.bilibili.com/v/topic/detail?topic_id={id}");
    if LinkTarget::parse(&url).and_then(Target::from_link) != Some(item.target.clone()) {
        return Err("topic route");
    }
    let dest = public(search::submit(
        &app,
        search::Query {
            term: url,
            ..Default::default()
        },
    ))?;
    if !matches!(dest,search::Destination::Open(target) if target==item.target) {
        return Err("search route");
    }
    let header = public(social::topic(&app, id))?;
    if header.title.is_empty() {
        return Err("empty topic header");
    }
    let query = link.query(header.title);
    let first = read(query.clone())?;
    if first.identity != Some(Identity::Guest) {
        return Err("stray account");
    }
    let order = first.order.ok_or("sort context")?;
    let prepared = first
        .page
        .items
        .iter()
        .filter(|item| item.document.is_some())
        .count();
    eprintln!(
        "entries={} prepared={} sorts={} default={} more={}",
        first.page.items.len(),
        prepared,
        order.sorts.len(),
        order.selected.is_some(),
        first.page.next.is_some()
    );
    if prepared == 0 {
        return Err("no readable posts");
    }
    if let Some(cursor) = &first.page.next {
        let next = public(catalog::browse(
            &app,
            &Browse::Social(query.clone()),
            Some(cursor),
        ))?;
        eprintln!("next={}", next.page.items.len());
        if next.order.and_then(|o| o.selected) != order.selected {
            return Err("sort changed");
        }
    }
    if let Some(sort) = order.sorts.iter().find(|v| Some(v.id) != order.selected) {
        let alt = read(Query {
            stream: Stream::Topic {
                id,
                sort: Some(sort.id),
            },
            ..query
        })?;
        eprintln!("alternative={}", alt.page.items.len());
        if alt.order.and_then(|o| o.selected) != Some(sort.id) {
            return Err("wrong sort");
        }
    }
    let private = Browse::Social(Stream::Timeline(Filter::All).into());
    if !catalog::browse(&app, &private, None).is_err_and(|err| err.needs_sign_in()) {
        return Err("guest timeline unexpectedly accessible");
    }
    Ok(())
}
