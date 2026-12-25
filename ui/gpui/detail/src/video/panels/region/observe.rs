use super::*;
use crate::playback_test::{RelatedRows, RelatedSite, RelatedTarget};

impl Region {
    pub(super) fn observe(self, frame: Div, app: Entity<AppView>) -> Div {
        let site = match self.scene.site {
            RelatedCardSite::PageContent(_) => RelatedSite::PageContent,
            RelatedCardSite::PageSidebar => RelatedSite::PageSidebar,
            RelatedCardSite::PlayerSidebar => RelatedSite::PlayerSidebar,
        };
        frame.on_children_prepainted(move |children, window, cx| {
            let Some(bounds) = children.first() else {
                return;
            };
            let surface = app.read(cx);
            if surface.content_height().is_none_or(|h| px(h.0) != bounds.size.height) {
                return;
            }
            let mut wrong = false;
            let mut boxes = std::collections::HashMap::new();
            let mut labels = std::collections::HashMap::new();
            surface.visit_element_bounds(|id, area| {
                wrong |= boxes.insert(id.to_owned(), area).is_some();
            });
            surface.visit_visible_text(|name, value| {
                wrong |= labels.insert(name.to_owned(), value.to_owned()).is_some();
            });
            let label = |name: &str| labels.get(name).map(String::as_str);
            let data = &self.scene.data;
            let mut rows = Vec::with_capacity(data.len());
            wrong |= label("related-heading") != self.scene.heading.then_some(DetailView::RELATED_TITLE);
            wrong |= boxes
                .keys()
                .filter(|key| {
                    key.strip_prefix("related-")
                        .is_some_and(|num| num.parse::<usize>().is_ok())
                })
                .count()
                != data.len();
            for i in 0..data.len() {
                let Some(area) = boxes.get(&format!("related-{i}")).copied() else {
                    wrong = true;
                    break;
                };
                let (target, title, subtitle) = match data {
                    Data::Videos(data) => {
                        let card = &data.cards[i];
                        (
                            RelatedTarget::Video(card.bvid.clone()),
                            card.title.as_str(),
                            Some(card.owner.as_str()),
                        )
                    }
                    Data::Seasons(cards) => {
                        let card = &cards[i];
                        wrong |= label(&format!("related-badge-{i}")) != card.badge.as_deref();
                        wrong |= label(&format!("related-meta-{i}")) != season_meta(card).as_deref();
                        (
                            RelatedTarget::Season(card.season_id),
                            card.title.as_str(),
                            card.subtitle.as_deref(),
                        )
                    }
                    _ => unreachable!(),
                };
                wrong |= label(&format!("related-title-{i}")) != Some(title)
                    || label(&format!("related-subtitle-{i}")).unwrap_or_default()
                        != subtitle.unwrap_or_default()
                    || ["cover", "title", "actions"].iter().any(|part| {
                        boxes
                            .get(&format!("related-{part}-{i}"))
                            .is_none_or(|b| b.is_empty() || !area.intersects(b))
                    });
                rows.push((target, area));
            }
            let retry = boxes.get("related-retry").copied();
            let status = boxes.get(content::STATUS).copied();
            let title = label("related-status-title");
            let message = label("related-status-message");
            wrong |= match data {
                Data::Loading(_) => (0..4)
                    .any(|i| boxes.get(&format!("related-skeleton-{i}")).is_none_or(|b| b.is_empty())),
                Data::Notice | Data::Empty => title != Some("暂无相关推荐"),
                Data::Failed(_, e) if e.can_retry() => {
                    title != Some("相关推荐加载失败")
                        || message != Some(e.to_string().as_str())
                        || retry.is_none()
                }
                Data::Failed(_, e) => {
                    title != Some(e.to_string().trim_end_matches('。')) || retry.is_some()
                }
                _ => status.is_some(),
            };
            let sample = cx.global_mut::<RelatedRows>();
            if sample.expected_cards.is_some() {
                return;
            }
            let frame = Some(window.frame_time());
            if sample.frame != frame {
                sample.app_views.clear();
                sample.wrong_renderer = false;
            }
            if !sample.app_views.contains(&app.entity_id()) {
                sample.app_views.push(app.entity_id());
            }
            sample.frame = frame;
            sample.site = Some(site);
            sample.wrong_renderer |= wrong;
            sample.status = status;
            sample.retry = retry;
            sample.rows = rows;
        })
    }
}
