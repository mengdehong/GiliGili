//! Map the shared feed to playable mobile targets. The recommendation cursor
//! is opaque: refreshing, opening and appending have different wire semantics.
use super::*;

pub(crate) fn home_page(
    app: &Application,
    home: Home,
    cursor: Option<&Cursor>,
    prefs: &FeedPrefs,
    refresh: Option<u32>,
) -> Result<Loaded, RequestError> {
    if let Home::Anime | Home::Film = home {
        let kind = if home == Home::Anime {
            BrowseKind::Anime
        } else {
            BrowseKind::Film
        };
        let page = series::recommendations(app, kind, page_number(cursor)?)?;
        return Ok(channels::seasons(page).into());
    }
    let request = request(home, cursor, refresh)?;
    let reader = Reader::selected(app, Purpose::Recommendations)?;
    let mut weekly_issues = Vec::new();
    let listing = match home {
        Home::Recommended => Listing::Recommended(crate::preferences::feed::source(
            prefs,
            reader.session.as_ref(),
        )),
        Home::Popular => Listing::Popular,
        Home::Ranking => Listing::Ranking(RankCategory::All),
        Home::Weekly => {
            weekly_issues = channels::issues_for(app, &reader)?;
            let Some(issue) = weekly_issues.first() else {
                return Ok(Page {
                    items: vec![],
                    next: None,
                }
                .into());
            };
            Listing::Weekly {
                number: issue.number,
                uid: reader.uid(),
            }
        }
        Home::Classics => Listing::Classics,
        Home::Anime | Home::Film => return Err(invalid()),
    };
    let page = list(app, listing, &reader, request, &prefs.filters)?;
    Ok(Loaded {
        issue: weekly_issues.first().cloned(),
        weekly_issues,
        ..page.into()
    })
}

fn invalid() -> RequestError {
    RequestError::Unavailable("首页分页位置无效，请刷新。".into())
}

fn request(
    home: Home,
    cursor: Option<&Cursor>,
    refresh: Option<u32>,
) -> Result<PageRequest, RequestError> {
    match (home, cursor, refresh) {
        (_, None, None) => Ok(PageRequest::Initial),
        (_, None, Some(index)) => Ok(PageRequest::Refresh(index)),
        (Home::Recommended, Some(Cursor::Recommendation(index)), None) => {
            Ok(PageRequest::More(*index))
        }
        (Home::Popular | Home::Classics, Some(Cursor::Page(number)), None) => {
            Ok(PageRequest::More(number.get()))
        }
        _ => Err(invalid()),
    }
}

pub(super) fn list(
    app: &Application,
    listing: Listing,
    reader: &Reader,
    request: PageRequest,
    filters: &Filters,
) -> Result<Page, RequestError> {
    let page = listing.fetch(app, request, reader)?;
    let scope = listing.scope();
    Ok(Page {
        items: page
            .cards
            .into_iter()
            .filter(|card| filters.allows(card, scope))
            .filter_map(Card::feed)
            .collect(),
        next: match listing {
            Listing::Recommended(_) => page.next.map(Cursor::Recommendation),
            _ => page.next.and_then(NonZeroU32::new).map(Cursor::Page),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refresh_is_distinct_from_append_and_cross_feed_cursors_fail() {
        let next = Cursor::Recommendation(17);
        assert!(matches!(
            request(Home::Recommended, None, Some(17)),
            Ok(PageRequest::Refresh(17))
        ));
        assert!(matches!(
            request(Home::Recommended, Some(&next), None),
            Ok(PageRequest::More(17))
        ));
        assert!(request(Home::Recommended, Some(&next), Some(1)).is_err());
        assert!(request(Home::Popular, Some(&next), None).is_err());
        assert!(request(Home::Ranking, Some(&Cursor::Page(NonZeroU32::MIN)), None).is_err());
    }
}
