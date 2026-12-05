use std::{num::NonZeroU32, rc::Rc};

use app_core::live_browse::LiveArea;
use gpui_kit::{
    Anchor, Context, SharedString,
    assets::IconName,
    component::{
        IndexPath, Sizable, list::ListItem, popover::Popover, searchable_list::SearchableListItem,
    },
    prelude::*,
    px,
};

use super::{AreaSelection, MainView, PageState, Palette};
use crate::ui::{
    browse::{FilterSelection, filter_select},
    search_picker::{self, DismissOnConfirm},
};

#[derive(Clone)]
struct SubareaOption {
    id: Option<NonZeroU32>,
    label: SharedString,
}

impl SearchableListItem for SubareaOption {
    type Value = Option<NonZeroU32>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

impl MainView {
    pub(super) fn live_subarea_picker(
        page: &Rc<PageState>,
        area: &LiveArea,
        child: Option<NonZeroU32>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Popover {
        let selected = area
            .children
            .iter()
            .find(|subarea| Some(subarea.id) == child)
            .map(|subarea| subarea.name.as_str());
        let parent = area.id;
        let items = std::iter::once(SubareaOption {
            id: None,
            label: "全部".into(),
        })
        .chain(area.children.iter().map(|subarea| SubareaOption {
            id: Some(subarea.id),
            label: subarea.name.clone().into(),
        }))
        .collect::<Vec<_>>();
        let view = cx.weak_entity();
        let visit = Rc::downgrade(page);
        Popover::new(("live-subareas-popover", parent.get()))
            .anchor(Anchor::TopRight)
            .p_1()
            .trigger(filter_select(
                "live-subareas",
                FilterSelection::ValueOnly {
                    placeholder: "子分区",
                    selected,
                },
                palette,
                cx,
            ))
            .content(move |_, window, cx| {
                let view = view.clone();
                let visit = visit.clone();
                search_picker::list(
                    ("live-subareas-list", parent.get()),
                    window,
                    cx,
                    || search_picker::Options {
                        items: items.clone(),
                        render_row: move |index: IndexPath, item: &SubareaOption| {
                            ListItem::new(index.row)
                                .rounded_sm()
                                .text_sm()
                                .accessibility_label(item.label.clone())
                                .check_icon(IconName::Check)
                                .confirmed(item.id == child)
                                .child(item.label.clone())
                        },
                        first_visible: None,
                        empty_label: "未找到匹配的子分区",
                        empty_color: None,
                        dismiss: DismissOnConfirm::AfterSelection,
                    },
                    move |child, cx| {
                        let _ = view.update(cx, |view, cx| {
                            if let Some(page) = view.active_page(&visit) {
                                Self::select_live_area(&page, AreaSelection { parent, child }, cx);
                            }
                        });
                    },
                )
                .w(px(246.))
                .max_h(px(300.))
                .small()
                .search_placeholder("搜索子分区")
            })
    }
}
