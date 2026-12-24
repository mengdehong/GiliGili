use gpui_kit::{App, Entity, EntityId};
use ui_core::playback::SuspendedVisit;

use crate::{
    detail::DetailView,
    navigation::{DetailSubscriptions, Route},
};

pub(crate) struct SuspendedDetail {
    pub(crate) view: Entity<DetailView>,
    pub(crate) subscriptions: DetailSubscriptions,
}

impl From<SuspendedDetail> for Route {
    fn from(detail: SuspendedDetail) -> Self {
        Self::Detail {
            view: detail.view,
            _subscriptions: detail.subscriptions,
        }
    }
}

impl SuspendedVisit for SuspendedDetail {
    fn entity_id(&self) -> EntityId {
        self.view.entity_id()
    }

    fn can_resume(&self, cx: &App) -> bool {
        self.view.read(cx).is_suspended_for_history()
    }

    fn stop(self: Box<Self>, cx: &mut App) {
        self.view.update(cx, |view, cx| view.stop(None, cx));
    }
}
