use super::*;
use app_core::list::ListKey;
use std::collections::HashMap;

impl Card {
    fn watched(item: app_core::list::ListItem) -> Option<Self> {
        let LinkTarget::Video(link) = item.target? else {
            return None;
        };
        Some(Self {
            target: Target::Online(link),
            title: item.title,
            owner: item.subtitle,
            cover: item.cover,
            duration: item.duration,
            views: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            history_key: match item.key {
                Some(ListKey::History(key)) => Some(key),
                _ => None,
            },
            progress: item.progress,
            badge: item.viewed_at.map(|at| {
                ui_model::format::history_viewed(
                    at.with_timezone(&chrono::Local),
                    chrono::Local::now().date_naive(),
                    true,
                )
            }),
        })
    }
}

pub fn history(
    app: &Application,
    keyword: &str,
    cursor: Option<&Cursor>,
) -> Result<(Identity, Page), RequestError> {
    let before = match cursor {
        None => None,
        Some(Cursor::History(before)) => Some(*before),
        _ => return Err(RequestError::Unavailable("历史分页位置无效。".into())),
    };
    let (identity, page) = records::page(app, keyword, before)?;
    let next = match page.next {
        Some(app_core::list::Cursor::Local(before)) => Some(Cursor::History(before)),
        None => None,
        _ => {
            return Err(RequestError::InvalidResponse(
                "本地历史分页位置无效。".into(),
            ));
        }
    };
    let items = page.items.into_iter().filter_map(Card::watched).collect();
    Ok((identity, Page { items, next }))
}

/// Match by upload and part, not the changing timestamp inside a link.
/// Returning to a long list should not allocate a String for each old row.
#[derive(Default)]
pub struct HistoryChanges {
    items: HashMap<NonZeroU32, HashMap<String, Card>>,
}

impl HistoryChanges {
    pub fn take(&mut self, old: &Card) -> Option<Card> {
        let Target::Online(link) = &old.target else {
            return None;
        };
        let key = old.history_key.as_ref()?;
        let part = self.items.get_mut(&link.part?)?;
        let update = part.get(&key.business)?;
        if update.history_key.as_ref()?.kid <= key.kid {
            return None;
        }
        part.remove(&key.business)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Local history replaces the recency key on every save. Read only the
/// prefix since the newest loaded key, after pending player writes. Do not
/// give a page a new cursor or reorder its rows while the user is away.
pub async fn history_changes(
    client: &crate::Client,
    expected: Identity,
    keyword: String,
    newest: NonZeroU64,
    limit: usize,
) -> Result<HistoryChanges, RequestError> {
    let mut changed = HistoryChanges::default();
    let mut remaining = limit;
    let mut cursor = None;
    while remaining > 0 {
        let query = keyword.clone();
        let (identity, page) = client
            .write(move |app| history(app, &query, cursor.as_ref()))
            .await?;
        if identity != expected {
            return Err(RequestError::Unavailable(
                "观看记录账号已切换，请刷新".into(),
            ));
        }
        for card in page.items {
            let (Some(key), Target::Online(link)) = (&card.history_key, &card.target) else {
                continue;
            };
            if key.kid <= newest || remaining == 0 {
                return Ok(changed);
            }
            if let Some(part) = link.part {
                changed
                    .items
                    .entry(part)
                    .or_default()
                    .entry(key.business.clone())
                    .or_insert(card);
            }
            remaining -= 1;
        }
        let Some(Cursor::History(before)) = page.next else {
            break;
        };
        if before <= newest {
            break;
        }
        cursor = Some(Cursor::History(before));
    }
    Ok(changed)
}
