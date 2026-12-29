use std::{collections::HashSet, num::NonZeroU64};

use app_core::{
    pgc::Rating,
    pgc_reviews::{Review, ReviewCursor, ReviewId, ReviewKind, ReviewSort},
};

use super::*;
use crate::kit::{
    controls::{SegmentedControl, SegmentedItem},
    focus::focus_ring_only,
    sheet::{SheetConfig, adaptive_sheet},
    status::Notice,
};

#[derive(Clone, Copy)]
pub(in crate::features::detail) struct Reviews {
    open: Signal<bool>,
    media_id: Stored<Option<NonZeroU64>>,
    rating: Stored<Option<Rating>>,
    kind: Signal<ReviewKind>,
    sort: Signal<ReviewSort>,
    totals: Signal<[Option<u64>; 2]>,
    items: Signal<Vec<Review>>,
    seen: Stored<HashSet<ReviewId>>,
    next: Signal<Option<ReviewCursor>>,
    loading: Signal<bool>,
    loading_more: Signal<bool>,
    error: Signal<Option<String>>,
    more_error: Signal<Option<String>>,
    auto_page: Signal<bool>,
    selected: Signal<Option<Review>>,
    request: Task,
    focus: Signal<usize>,
    list: ElementRef,
}

impl Reviews {
    pub(in crate::features::detail) fn new() -> Self {
        Self {
            open: signal(false),
            media_id: stored(None),
            rating: stored(None),
            kind: signal(ReviewKind::Long),
            sort: signal(ReviewSort::Default),
            totals: signal([None, None]),
            items: signal_with(Vec::new(), SignalEquals::Never),
            seen: stored(HashSet::new()),
            next: signal(None),
            loading: signal(false),
            loading_more: signal(false),
            error: signal(None),
            more_error: signal(None),
            auto_page: signal(true),
            selected: signal_with(None, SignalEquals::Never),
            request: Task::new(),
            focus: signal(0),
            list: element_ref(),
        }
    }

    pub(in crate::features::detail) fn visible(self) -> bool {
        self.open.get() || self.selected.with(Option::is_some)
    }

    pub(in crate::features::detail) fn reset(self) {
        self.request.cancel();
        self.open.set(false);
        self.selected.set(None);
        self.media_id.replace(None);
        self.rating.replace(None);
        self.kind.set(ReviewKind::Long);
        self.sort.set(ReviewSort::Default);
        self.totals.set([None, None]);
        self.items.set(Vec::new());
        self.seen.with(HashSet::clear);
        self.next.set(None);
        self.loading.set(false);
        self.loading_more.set(false);
        self.error.set(None);
        self.more_error.set(None);
        self.auto_page.set(true);
        self.focus.set(0);
    }

    pub(in crate::features::detail) fn close(self) {
        self.request.cancel();
        self.loading.set(false);
        self.loading_more.set(false);
        self.selected.set(None);
        self.open.set(false);
    }

    pub(in crate::features::detail) fn open(self, d: Details) {
        let data = d.data.get();
        let Some(series) = data.series() else {
            return;
        };
        let Some(media_id) = series.info.media_id else {
            return;
        };
        if self.media_id.get() != Some(media_id) {
            self.request.cancel();
            self.media_id.replace(Some(media_id));
            self.rating.replace(series.info.rating);
            self.kind.set(ReviewKind::Long);
            self.sort.set(ReviewSort::Default);
            self.totals.set([None, None]);
            self.items.set(Vec::new());
            self.seen.with(HashSet::clear);
            self.next.set(None);
            self.loading.set(false);
            self.loading_more.set(false);
            self.error.set(None);
            self.more_error.set(None);
            self.auto_page.set(true);
            self.selected.set(None);
            self.focus.set(0);
        }
        self.open.set(true);
        if self.items.with_untracked(Vec::is_empty) && !self.loading.get_untracked() {
            self.fetch(d, false);
        }
    }

    pub(super) fn refresh_short(self, d: Details) {
        self.kind.set(ReviewKind::Short);
        self.fetch(d, false);
    }

    fn set_kind(self, d: Details, kind: ReviewKind) {
        if self.kind.get_untracked() == kind {
            return;
        }
        self.kind.set(kind);
        self.fetch(d, false);
    }

    fn set_sort(self, d: Details, sort: ReviewSort) {
        if self.sort.get_untracked() == sort {
            return;
        }
        self.sort.set(sort);
        self.fetch(d, false);
    }

    fn fetch(self, d: Details, more: bool) {
        let Some(media) = self.media_id.get() else {
            return;
        };
        let kind = self.kind.get_untracked();
        let sort = self.sort.get_untracked();
        let cursor = if more {
            if self.loading.get_untracked() || self.loading_more.get_untracked() {
                return;
            }
            let Some(next) = self.next.get_untracked() else {
                return;
            };
            self.loading_more.set(true);
            self.more_error.set(None);
            self.auto_page.set(true);
            Some(next)
        } else {
            self.request.cancel();
            self.loading.set(true);
            self.loading_more.set(false);
            self.error.set(None);
            self.more_error.set(None);
            self.items.set(Vec::new());
            self.seen.with(HashSet::clear);
            self.next.set(None);
            self.auto_page.set(true);
            self.focus.set(0);
            None
        };
        let epoch = d.shell.identity_epoch.get_untracked();
        d.shell.load(
            self.request,
            Priority::Interactive,
            move |app| mobile_client::series::reviews(app, media, kind, sort, cursor),
            move |result| {
                if epoch != d.shell.identity_epoch.get_untracked()
                    || !self.open.get_untracked()
                    || self.kind.get_untracked() != kind
                    || self.sort.get_untracked() != sort
                {
                    return;
                }
                self.apply_result(kind, more, result);
            },
        );
    }

    pub(in crate::features::detail) fn apply_result(
        self,
        kind: ReviewKind,
        more: bool,
        result: Result<app_core::pgc_reviews::ReviewPage, RequestError>,
    ) {
        if more {
            self.loading_more.set(false);
        } else {
            self.loading.set(false);
        }
        match result {
            Ok(page) => {
                if more {
                    self.more_error.set(None);
                } else {
                    self.error.set(None);
                }
                let slot = usize::from(kind == ReviewKind::Short);
                if let Some(total) = page.total {
                    self.totals.update(|totals| totals[slot] = Some(total));
                }
                let mut added = 0usize;
                self.items.update(|items| {
                    for item in page.items {
                        if item
                            .id
                            .is_none_or(|id| self.seen.with(|set| set.insert(id)))
                        {
                            items.push(item);
                            added += 1;
                        }
                    }
                });
                self.next.set(page.next);
                if more && added == 0 {
                    self.auto_page.set(false);
                }
                if !more {
                    self.list.scroll_to_offset(px(0.), false);
                }
            }
            Err(err) => {
                let message = describe(&err);
                if more {
                    self.more_error.set(Some(message));
                } else {
                    self.error.set(Some(message));
                }
            }
        }
    }

    fn open_review(self, d: Details, index: usize) {
        let Some(review) = self.items.with_untracked(|items| items.get(index).cloned()) else {
            return;
        };
        if !d.shell.tv
            && self.kind.get_untracked() == ReviewKind::Long
            && let Some(source) = review.article
        {
            self.close();
            d.text_action(mobile_client::rich::Action::Open(Target::Reading(
                source.into(),
            )));
        } else {
            self.selected.set(Some(review));
        }
    }

    pub(in crate::features::detail) fn key(self, d: Details, key: &str) -> bool {
        if self.selected.with_untracked(Option::is_some) {
            if matches!(key, "back" | "left") {
                self.selected.set(None);
            }
            return true;
        }
        if !self.open.get_untracked() {
            return false;
        }
        match key {
            "back" => self.close(),
            "left" => self.set_kind(d, ReviewKind::Long),
            "right" => self.set_kind(d, ReviewKind::Short),
            "tab" => {
                let next = match self.sort.get_untracked() {
                    ReviewSort::Default => ReviewSort::Newest,
                    ReviewSort::Newest => ReviewSort::Default,
                };
                self.set_sort(d, next);
            }
            "up" | "down" | "pageUp" | "pageDown" => {
                let count = self.items.with_untracked(Vec::len);
                if count == 0 {
                    return true;
                }
                let step = if key.starts_with("page") { 4 } else { 1 };
                let current = self.focus.get_untracked().min(count - 1);
                let next = if matches!(key, "up" | "pageUp") {
                    current.saturating_sub(step)
                } else {
                    (current + step).min(count - 1)
                };
                self.focus.set(next);
                self.list
                    .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
            }
            "ok" => {
                if self.error.with_untracked(Option::is_some) {
                    self.fetch(d, false);
                } else {
                    let count = self.items.with_untracked(Vec::len);
                    if count > 0 {
                        let at = self.focus.get_untracked().min(count - 1);
                        self.open_review(d, at);
                    } else if !self.loading.get_untracked() {
                        self.fetch(d, false);
                    }
                }
            }
            _ => {}
        }
        true
    }

    fn header(self, d: Details) -> View {
        let ctx = d.shell.ui_ctx;
        let close = move || {
            d.shell.note_touch_input();
            self.close();
        };
        view()
            .test_id("reviews-header")
            .w_full()
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::SM))
            .min_h(move || px(if ctx.get().is_tv() { 60. } else { 48. }))
            .px(px(tokens::space::MD))
            .border_b(move || px(1. / pixel_ratio().max(1.)))
            .border_b_color(tokens::hairline)
            .child(when(
                move || !ctx.get().is_tv(),
                move || {
                    view()
                        .test_id("reviews-close")
                        .size(move || px(ControlScale::for_distance(ctx.get().distance).button))
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens::radius::MD))
                        .role(AccessibilityRole::Button)
                        .label("关闭")
                        .hover(|s| s.bg(tokens::HOVER))
                        .active(|s| s.opacity(0.75))
                        .on_press(close)
                        .child(dynamic(move || {
                            let size = ControlScale::for_distance(ctx.get().distance).icon;
                            icon(CLOSE, size, || tokens::INK.rgba())
                        }))
                },
            ))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .pl(move || {
                        px(if ctx.get().is_tv() {
                            tokens::space::XS
                        } else {
                            0.
                        })
                    })
                    .child(
                        text("作品评价")
                            .flex_none()
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).section)
                            })
                            .text_color(tokens::INK)
                            .font_weight(FontWeight::SEMIBOLD)
                            .number_of_lines(1),
                    )
                    .child(dynamic(move || {
                        let rating = self.rating.get()?;
                        Some(
                            view()
                                .test_id("reviews-header-rating")
                                .flex_row()
                                .items_center()
                                .gap(px(4.))
                                .min_w_0()
                                .flex_shrink(1.)
                                .child(icon(STAR, 13., || tokens::ACCENT.rgba()))
                                .child(
                                    label(format!("{:.1}", rating.score), 14., tokens::ACCENT)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .flex_none(),
                                )
                                .child(rating.count.filter(|&c| c > 0).map(|count| {
                                    label(format!("{}人", number(count)), 12., tokens::MUTED)
                                        .min_w_0()
                                        .flex_shrink(1.)
                                })),
                        )
                    })),
            )
            .child(when(
                move || !ctx.get().is_tv(),
                move || {
                    view()
                        .test_id("reviews-edit-short")
                        .role(AccessibilityRole::Button)
                        .label("写短评")
                        .h(px(36.))
                        .items_center()
                        .justify_center()
                        .on_press(move || {
                            if let Some(panel) = d.workspace.actions() {
                                panel.open_review_editor(d);
                            }
                        })
                        .child(label("写短评", 13., tokens::ACCENT))
                },
            ))
    }

    fn controls(self, d: Details) -> View {
        let ctx = d.shell.ui_ctx;
        let tab = move |kind: ReviewKind, id: &'static str, base_label: &'static str| {
            let slot = usize::from(kind == ReviewKind::Short);
            let selected = move || self.kind.get() == kind;
            view()
                .test_id(id)
                .h(px(44.))
                .px(px(8.))
                .items_center()
                .justify_center()
                .role(AccessibilityRole::Tab)
                .label(base_label)
                .accessibility_state(move || selection(selected()))
                .on_press(move || {
                    d.shell.note_touch_input();
                    self.set_kind(d, kind);
                })
                .child(
                    text(move || {
                        self.totals.get()[slot].map_or_else(
                            || base_label.to_owned(),
                            |total| format!("{base_label} {}", number(total)),
                        )
                    })
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        (if selected() {
                            tokens::ACCENT
                        } else {
                            tokens::MUTED
                        })
                        .rgba()
                    })
                    .number_of_lines(1),
                )
                .child(when(selected, move || {
                    view()
                        .absolute()
                        .bottom_0()
                        .w(px(22.))
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(tokens::ACCENT)
                }))
        };
        let sort_group = SegmentedControl::new()
            .compact(ctx.get_untracked().is_phone())
            .view(
                ctx,
                vec![
                    SegmentedItem::new("默认").with_test_id("reviews-sort-default"),
                    SegmentedItem::new("最新").with_test_id("reviews-sort-newest"),
                ],
                move || match self.sort.get() {
                    ReviewSort::Default => 0,
                    ReviewSort::Newest => 1,
                },
                |_| false,
                || true,
                move |index| {
                    d.shell.note_touch_input();
                    self.set_sort(
                        d,
                        if index == 0 {
                            ReviewSort::Default
                        } else {
                            ReviewSort::Newest
                        },
                    );
                },
            )
            .test_id("reviews-sort-group");
        view()
            .test_id("reviews-controls")
            .w_full()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(12.))
            .h(move || px(if ctx.get().is_tv() { 52. } else { 44. }))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .test_id("reviews-tabs")
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .flex_shrink(1.)
                    .child(tab(ReviewKind::Long, "reviews-tab-long", "长评"))
                    .child(tab(ReviewKind::Short, "reviews-tab-short", "短评")),
            )
            .child(sort_group)
    }

    fn card(self, d: Details, index: usize) -> View {
        let ctx = d.shell.ui_ctx;
        let Some(review) = self.items.with_untracked(|items| items.get(index).cloned()) else {
            return view();
        };
        let is_long = self.kind.get_untracked() == ReviewKind::Long;
        let has_article = !d.shell.tv && is_long && review.article.is_some();
        let title = review.title.filter(|t| !t.trim().is_empty());
        let excerpt = review.content.trim().to_owned();
        let truncated_short =
            !has_article && (excerpt.chars().count() > 140 || excerpt.lines().count() > 4);
        let stars = review.score.map(|s| format!("{}星", s.stars()));
        let date = review.date.filter(|s| !s.trim().is_empty());
        let likes = review.likes.filter(|&n| n > 0).map(number);
        let hint = if has_article {
            Some("阅读全文")
        } else if truncated_short {
            Some("查看全文")
        } else {
            None
        };
        let show_footer = likes.is_some() || hint.is_some();
        let focused = move || d.shell.keys.get() && self.focus.get() == index;
        let base = view()
            .test_id(&format!("review-item-{index}"))
            .w_full()
            .flex_col()
            .gap(px(4.))
            .px(px(14.))
            .py(px(10.))
            .border_b_1()
            .border_color(tokens::hairline)
            .role(AccessibilityRole::Button)
            .label(title.clone().unwrap_or_else(|| review.author.clone()))
            .on_press(move || {
                d.shell.note_touch_input();
                self.focus.set(index);
                self.open_review(d, index);
            })
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(rich::avatar(review.avatar.as_deref(), 22.))
                            .child(
                                label(review.author, 13., tokens::MUTED)
                                    .font_weight(FontWeight::MEDIUM)
                                    .min_w_0()
                                    .flex_shrink(1.),
                            )
                            .child(date.map(|value| {
                                label(format!("· {value}"), 11., tokens::META).flex_none()
                            })),
                    )
                    .child(stars.map(|value| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .flex_none()
                            .child(icon(STAR, 12., || tokens::ACCENT.rgba()))
                            .child(label(value, 12., tokens::ACCENT))
                    })),
            )
            .child(title.map(|heading| {
                text(heading)
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK)
                    .number_of_lines(2)
            }))
            .child((!excerpt.is_empty()).then(|| {
                let body = text(excerpt)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(tokens::INK);
                if has_article {
                    body.number_of_lines(3)
                } else if truncated_short {
                    body.number_of_lines(4)
                } else {
                    body
                }
            }))
            .child(show_footer.then(|| {
                view()
                    .test_id(&format!("review-footer-{index}"))
                    .pt(px(2.))
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(likes.map(|count| {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(icon(THUMB, 12., || tokens::META.rgba()))
                                    .child(label(count, 11., tokens::META))
                            })),
                    )
                    .child(hint.map(|caption| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(label(caption, 12., tokens::ACCENT))
                            .child(icon(CHEVRON_RIGHT, 12., || tokens::ACCENT.rgba()))
                    }))
            }));
        focus_ring_only(base, ctx, focused, tokens::radius::SM)
    }

    fn footer(self, d: Details) -> View {
        view().w_full().child(dynamic(move || {
            if self.items.with(Vec::is_empty) {
                return None;
            }
            if self.loading_more.get() {
                return Some(
                    view()
                        .test_id("reviews-loading-more")
                        .h(px(48.))
                        .items_center()
                        .justify_center()
                        .child(label("正在加载更多…", 13., tokens::MUTED)),
                );
            }
            if let Some(err) = self.more_error.get() {
                return Some(
                    view()
                        .test_id("reviews-more-retry")
                        .h(px(48.))
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label("重试加载更多评价")
                        .on_press(move || {
                            d.shell.note_touch_input();
                            self.fetch(d, true);
                        })
                        .child(label(format!("{err} · 重试"), 13., tokens::ACCENT)),
                );
            }
            if self.next.with(Option::is_some) {
                return (!self.auto_page.get()).then(|| {
                    view()
                        .test_id("reviews-load-more")
                        .h(px(48.))
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label("加载更多评价")
                        .on_press(move || {
                            d.shell.note_touch_input();
                            self.fetch(d, true);
                        })
                        .child(label("加载更多", 13., tokens::ACCENT))
                });
            }
            Some(
                view()
                    .test_id("reviews-end")
                    .h(px(44.))
                    .items_center()
                    .justify_center()
                    .child(label("已显示全部评价", 12., tokens::META)),
            )
        }))
    }

    fn body(self, d: Details) -> View {
        let ctx = d.shell.ui_ctx;
        view()
            .test_id("reviews-panel")
            .flex_1()
            .min_h_0()
            .flex_col()
            .child(self.header(d))
            .child(self.controls(d))
            .child(
                crate::kit::tabs::swipe_tabs(d.shell, move |swipe| {
                    if !self.open.get_untracked() || self.selected.with_untracked(Option::is_some) {
                        return;
                    }
                    const KINDS: [ReviewKind; 2] = [ReviewKind::Long, ReviewKind::Short];
                    if let Some(index) = swipe.index(&KINDS, self.kind.get_untracked()) {
                        self.set_kind(d, KINDS[index]);
                    }
                })
                .map(crate::kit::transition::changes(
                    ctx,
                    move || self.kind.get() as usize,
                    crate::kit::transition::ordered,
                ))
                .test_id("reviews-content")
                .flex_1()
                .min_h_0()
                .child(
                    when(self.loading, move || {
                        Notice::Loading
                            .panel(ctx, "正在加载评价…", None)
                            .test_id("reviews-loading")
                    })
                    .otherwise(move || {
                        when(
                            move || self.error.with(Option::is_some),
                            move || {
                                Notice::Error
                                    .action(
                                        ctx,
                                        move || self.error.get().unwrap_or_default(),
                                        "重试",
                                        || false,
                                        move || {
                                            d.shell.note_touch_input();
                                            self.fetch(d, false);
                                        },
                                    )
                                    .test_id("reviews-error")
                            },
                        )
                        .otherwise(move || {
                            when(
                                move || self.items.with(Vec::is_empty),
                                move || {
                                    Notice::Empty
                                        .action(
                                            ctx,
                                            move || match self.kind.get() {
                                                ReviewKind::Long => "暂无长评",
                                                ReviewKind::Short => "暂无短评",
                                            },
                                            "重新加载",
                                            || false,
                                            move || {
                                                d.shell.note_touch_input();
                                                self.fetch(d, false);
                                            },
                                        )
                                        .test_id("reviews-empty")
                                },
                            )
                            .otherwise(move || {
                                list(
                                    move || self.items.with(Vec::len),
                                    move |at| self.card(d, at.index()),
                                )
                                .key_at(move |index| {
                                    let id = self.items.with_untracked(|items| {
                                        items
                                            .get(index)
                                            .and_then(|item| item.id.map(|id| id.0.get()))
                                    });
                                    (
                                        self.kind.get_untracked() as u8,
                                        self.sort.get_untracked() as u8,
                                        id,
                                        index,
                                    )
                                })
                                .test_id("reviews-list")
                                .scrollable(move || self.selected.with(Option::is_none))
                                .element_ref(&self.list)
                                .flex_1()
                                .estimated_item_size(px(108.))
                                .load_more_threshold(0.7)
                                .on_load_more(move || {
                                    if self.auto_page.get_untracked()
                                        && self.more_error.with_untracked(Option::is_none)
                                        && self.next.with_untracked(Option::is_some)
                                    {
                                        self.fetch(d, true);
                                    }
                                })
                                .footer(self.footer(d))
                            })
                        })
                    }),
                ),
            )
    }

    fn detail_body(self) -> impl IntoElement {
        scroll().flex_1().child(dynamic(move || {
            let review = self.selected.get()?;
            let stars = review.score.map(|s| format!("{} 星", s.stars()));
            let date = review.date.filter(|s| !s.trim().is_empty());
            let title = review.title.filter(|t| !t.trim().is_empty());
            Some(
                view()
                    .w_full()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(16.))
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(rich::avatar(review.avatar.as_deref(), 28.))
                            .child(
                                label(review.author, 14., tokens::INK)
                                    .font_weight(FontWeight::MEDIUM)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(stars.map(|value| {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(icon(STAR, 13., || tokens::ACCENT.rgba()))
                                    .child(label(value, 12., tokens::ACCENT))
                            }))
                            .child(date.map(|value| label(value, 12., tokens::META))),
                    )
                    .child(title.map(|heading| {
                        text(heading)
                            .text_size(px(17.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::INK)
                    }))
                    .child(
                        text(review.content)
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .text_color(tokens::INK),
                    ),
            )
        }))
    }

    #[cfg(test)]
    pub(in crate::features::detail) fn test_kind(self) -> ReviewKind {
        self.kind.get_untracked()
    }

    #[cfg(test)]
    pub(in crate::features::detail) fn test_sort(self) -> ReviewSort {
        self.sort.get_untracked()
    }

    #[cfg(test)]
    pub(in crate::features::detail) fn test_cancel_load(self) {
        self.request.cancel();
    }

    #[cfg(test)]
    pub(in crate::features::detail) fn test_mark_loading_more(self) {
        self.loading_more.set(true);
    }

    pub(in crate::features::detail) fn layer(self, d: Details) -> View {
        let ctx = d.shell.ui_ctx;
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(when(self.open, move || {
                let mut config = SheetConfig::new("pgc-reviews", "作品评价").without_header();
                config.alongside_video = true;
                adaptive_sheet(ctx, config, move || self.close(), self.body(d))
            }))
            .child(when(
                move || self.selected.with(Option::is_some),
                move || {
                    let mut config = SheetConfig::new("review-content", "评价详情").with_back();
                    config.alongside_video = true;
                    adaptive_sheet(
                        ctx,
                        config,
                        move || self.selected.set(None),
                        self.detail_body(),
                    )
                },
            ))
    }
}
