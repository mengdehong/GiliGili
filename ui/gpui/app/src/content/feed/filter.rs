use std::{num::NonZeroU64, rc::Rc};

use app_core::feed::{
    Card,
    preferences::{Filters, append_keywords, contains_keyword},
};
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable, MouseButton, Subscription, WeakEntity, Window,
    assets::IconName,
    base::input::{InputEvent, InputState, TextareaState},
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        menu::PopupMenu,
        input::Textarea,
        notification::{Notification, NotificationDelivery},
    },
    div,
    prelude::*,
    px,
};
use ui_core::{
    feed::{BrowseIdentity, LocalBlocks},
    network::{Priority, ReadExecutor},
    services::{CurrentSettings, DataWork},
    snapshot::Read,
};
use ui_kit::gallery::{VideoCreator, VideoFilter};
use ui_settings::{Filter, SettingsDetail};

use super::{AccountRevision, Feed, MainView};
use crate::{
    navigation::{Library, MineTab, Page, Route, Subpage},
    ui::{
        self,
        settings::{LABEL_SIZE, hint, inset_input, removable_chip, setting_label, toggle_chip},
    },
};

#[derive(Default, Clone)]
struct FilterChange {
    titles: Vec<String>,
    categories: Vec<String>,
    creator: Option<(NonZeroU64, String)>,
}

impl FilterChange {
    fn additions(&self, input: &str, filters: &Filters) -> Self {
        let mut change = self.clone();
        append_keywords(&mut change.titles, input);
        change.titles.retain(|word| !contains_keyword(&filters.titles, word));
        change
            .categories
            .retain(|word| !contains_keyword(&filters.categories, word));
        change
    }

    fn has_keywords(&self) -> bool {
        !self.titles.is_empty() || !self.categories.is_empty()
    }

    fn empty(&self) -> bool {
        self.creator.is_none() && !self.has_keywords()
    }

    fn update(&self, filters: &mut Filters, undo: bool) {
        if undo {
            filters.titles.retain(|word| !self.titles.contains(word));
            filters.categories.retain(|word| !self.categories.contains(word));
        } else {
            filters.titles.extend_from_slice(&self.titles);
            filters.categories.extend_from_slice(&self.categories);
        }
    }

    fn matcher(&self, feed: Feed, exempt_followed: bool) -> impl Fn(&Card) -> bool {
        let mut filters = Filters { exempt_followed, ..Default::default() };
        self.update(&mut filters, false);
        let uid = self.creator.as_ref().map(|(uid, _)| *uid);
        move |card| (uid.is_some() && uid == card.owner_id) || !filters.allows(card, feed.scope())
    }

    fn set_block(&self, undo: bool, cx: &mut App) -> Result<(), String> {
        if let Some((uid, name)) = &self.creator {
            if undo {
                LocalBlocks::unblock(*uid, cx)?;
            } else {
                LocalBlocks::block(*uid, name, cx)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
enum FilterOrigin {
    Feed(Feed, Rc<Card>),
    Video { video: VideoFilter, scope: Option<&'static str> },
}

impl FilterOrigin {
    fn feed(&self) -> Option<Feed> {
        match self {
            Self::Feed(feed, _) => Some(*feed),
            Self::Video { .. } => None,
        }
    }

    fn categories(&self) -> &[String] {
        match self {
            Self::Feed(_, card) => &card.categories,
            Self::Video { .. } => &[],
        }
    }
}

struct FilterEditor {
    main: WeakEntity<MainView>,
    menu: WeakEntity<PopupMenu>,
    accounts: AccountRevision,
    origin: FilterOrigin,
    creator: Read<VideoCreator>,
    title: Entity<TextareaState>,
    input: Entity<InputState>,
    _events: Subscription,
    draft: FilterChange,
    hidden: usize,
    error: Option<String>,
}

impl FilterEditor {
    fn panel(
        menu: PopupMenu,
        main: WeakEntity<MainView>,
        origin: FilterOrigin,
        cx: &Context<PopupMenu>,
    ) -> PopupMenu {
        let submenu = cx.weak_entity();
        let accounts = AccountRevision::read(cx);
        menu.panel(move |window, cx| {
            if origin.feed().is_some() {
                let _ = main.update(cx, |main, cx| main.clear_feed_preview(Some(window), cx));
            }
            cx.new(|cx| Self::new(main.clone(), submenu.clone(), accounts, origin.clone(), window, cx))
        })
    }

    fn new(
        main: WeakEntity<MainView>,
        menu: WeakEntity<PopupMenu>,
        accounts: AccountRevision,
        origin: FilterOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title, creator) = match &origin {
            FilterOrigin::Feed(_, card) => {
                (card.title.clone(), VideoCreator::known(card.owner_id, &card.owner))
            }
            FilterOrigin::Video { video, .. } => (video.title.clone(), video.creator.clone()),
        };
        let title = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 2).default_value(title));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("划选标题或输入关键词"));
        let events = cx.subscribe_in(&input, window, |editor, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => editor.add_input(window, cx),
            InputEvent::Change => editor.changed(cx),
            _ => {}
        });
        let mut editor = Self {
            main,
            accounts,
            menu,
            origin,
            creator: creator.map_or(Read::Idle, Read::Ready),
            title,
            input,
            _events: events,
            draft: FilterChange::default(),
            hidden: 0,
            error: None,
        };
        if editor.creator.needs_load() {
            editor.load_creator(cx);
        }
        editor
    }

    fn load_creator(&mut self, cx: &mut Context<Self>) {
        let FilterOrigin::Video { video, .. } = &self.origin else {
            return;
        };
        let id = video.id.clone();
        let identity = BrowseIdentity::playback(cx);
        let api = crate::application(cx);
        let task = cx.spawn(async move |editor, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    let detail = identity.detail(&api, &id)?;
                    if !detail.matches_id(&id) {
                        return Err(app_core::RequestError::InvalidResponse("视频信息不匹配。".into()));
                    }
                    VideoCreator::known(detail.owner_id, &detail.owner).ok_or_else(|| {
                        app_core::RequestError::Unavailable("无法识别该视频的 UP 主。".into())
                    })
                })
                .await;
            let _ = editor.update(cx, |editor, cx| {
                editor.creator = result.into();
                cx.notify();
            });
        });
        self.creator = Read::Loading { _task: task };
        cx.notify();
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.menu.update(cx, |menu, cx| menu.close(window, cx));
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let change = self.additions(cx);
        if change.empty() {
            return;
        }
        let _ = self.main.update(cx, |main, cx| {
            if !main.card_accounts_current(self.accounts, window, cx) {
                let _ = self.menu.update(cx, |menu, cx| menu.close(window, cx));
                return;
            }
            let before = self.origin.feed().map(|feed| (feed, main.visible_feed_count(feed)));
            match main.save_feed_filter(&change, false, window, cx) {
                Ok(()) => {
                    let _ = self.menu.update(cx, |menu, cx| menu.close(window, cx));
                    let hidden =
                        before.map(|(feed, count)| count.saturating_sub(main.visible_feed_count(feed)));
                    main.offer_filter_undo(change, hidden, window, cx);
                }
                Err(error) => self.error = Some(error),
            }
        });
        cx.notify();
    }

    fn add_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        append_keywords(&mut self.draft.titles, &self.input.read(cx).value());
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.changed(cx);
    }

    fn additions(&self, cx: &App) -> FilterChange {
        self.draft
            .additions(&self.input.read(cx).value(), &cx.global::<CurrentSettings>().0.feed.filters)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let change = self.additions(cx);
        self.hidden = match (self.origin.feed(), self.main.upgrade()) {
            (Some(feed), Some(main)) if !change.empty() => main.read(cx).filter_matches(feed, &change),
            _ => 0,
        };
        cx.notify();
    }

    fn platform_block(&self, cx: &Context<Self>) -> Div {
        let pending = self
            .main
            .upgrade()
            .is_none_or(|main| main.read(cx).home_feeds.actions.pending());
        let block = ui::action_button("platform-block")
            .ghost()
            .w_full()
            .px_2()
            .accessibility_label("在 B 站拉黑 UP 主")
            .child(ui::icons::menu_icon(IconName::Ban))
            .child(div().flex_1().child("在 B 站拉黑 UP 主"))
            .disabled(pending)
            .on_click(cx.listener(|editor, _, window, cx| {
                let Some(creator) = editor.creator.ready() else {
                    return;
                };
                editor.close(window, cx);
                let _ = editor.main.update(cx, |main, cx| {
                    if main.card_accounts_current(editor.accounts, window, cx) {
                        main.confirm_creator_block(creator.id, &creator.name, window, cx);
                    }
                });
            }));
        div()
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .p_1()
            .child(block)
    }

    fn title_options(&self, cx: &Context<Self>) -> Div {
        let manage = ui::page::icon_button("manage-filter", IconName::Settings, "管理过滤规则")
            .size(ui::rem(22.))
            .on_click(cx.listener(|editor, _, window, cx| {
                editor.close(window, cx);
                let _ = editor.main.update(cx, |main, cx| {
                    let detail = SettingsDetail::Filter(Filter::Video);
                    main.open_page_with_subpage(
                        Page::Settings(detail.section()),
                        Subpage::Settings(detail),
                        window,
                        cx,
                    );
                });
            }));
        let title = div()
            .flex_1()
            .min_w_0()
            .child(
                Textarea::new(&self.title)
                    .appearance(false)
                    .readonly(true)
                    .small()
                    .text_size(LABEL_SIZE)
                    .aria_label("视频标题"),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|editor, _, _, cx| {
                    let selected = editor.title.read(cx).selected_value();
                    if !selected.trim().is_empty() {
                        append_keywords(&mut editor.draft.titles, &selected);
                        editor.changed(cx);
                    }
                }),
            );
        let input = inset_input(&self.input, cx).w_full().aria_label("标题关键词").suffix(
            ui::page::icon_button("add-title", IconName::Plus, "添加关键词")
                .size(ui::rem(22.))
                .disabled(self.input.read(cx).value().trim().is_empty())
                .on_click(cx.listener(|editor, _, window, cx| editor.add_input(window, cx))),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().items_center().gap_1().child(title).child(manage))
            .child(input)
            .when(!self.draft.titles.is_empty(), |body| {
                body.child(div().flex().flex_wrap().gap_1().children(
                    self.draft.titles.iter().enumerate().map(|(i, word)| {
                        removable_chip(("remove-title", i), word, format!("移除关键词 {word}")).on_click(
                            cx.listener(move |editor, _, _, cx| {
                                editor.draft.titles.remove(i);
                                editor.changed(cx);
                            }),
                        )
                    }),
                ))
            })
    }

    fn creator_choice(&self, palette: ui::Palette, cx: &Context<Self>) -> Div {
        let mut row = div().flex().flex_1().min_w_0().items_center().gap_1p5();
        if matches!(self.creator, Read::Idle) {
            return row;
        }
        row = row.child(div().flex_none().child(setting_label("UP 主", None, cx)));
        if let Read::Ready(creator) = &self.creator {
            let uid = creator.id;
            let name = if creator.name.trim().is_empty() {
                format!("UID {uid}")
            } else {
                creator.name.clone()
            };
            let blocked = self
                .main
                .upgrade()
                .is_some_and(|main| main.read(cx).home_feeds.local_blocks.contains(uid));
            let action = if blocked {
                "已在本地屏蔽"
            } else {
                "本地屏蔽"
            };
            let author = toggle_chip(
                "filter-author",
                name.clone(),
                format!("{action} UP 主「{name}」"),
                blocked || self.draft.creator.is_some(),
                palette,
            )
            .disabled(blocked)
            .px_2()
            .min_w_0()
            .flex_shrink_1()
            .tooltip(format!("{action} {name}"))
            .on_click(cx.listener(move |editor, _, _, cx| {
                editor.draft.creator = editor.draft.creator.is_none().then(|| (uid, name.clone()));
                editor.changed(cx);
            }));
            row.child(author)
        } else if let Read::Failed(error) = &self.creator {
            row.child(
                ui::action_button("retry-filter-creator")
                    .ghost()
                    .label("重试")
                    .tooltip(error.to_string())
                    .on_click(cx.listener(|editor, _, _, cx| editor.load_creator(cx))),
            )
        } else {
            row.child(hint("正在加载…", cx))
        }
    }

    fn categories(&self, palette: ui::Palette, filters: &Filters, cx: &Context<Self>) -> Div {
        let categories = self.origin.categories().iter().enumerate().map(|(i, name)| {
            let blocked = contains_keyword(&filters.categories, name);
            let keyword = name.to_lowercase();
            let selected = blocked || self.draft.categories.contains(&keyword);
            toggle_chip(("filter-category", i), name.clone(), name.clone(), selected, palette)
                .disabled(blocked)
                .max_w_full()
                .on_click(cx.listener(move |editor, _, _, cx| {
                    if editor.draft.categories.contains(&keyword) {
                        editor.draft.categories.retain(|word| word != &keyword);
                    } else {
                        append_keywords(&mut editor.draft.categories, &keyword);
                    }
                    editor.changed(cx);
                }))
        });
        div()
            .flex()
            .items_start()
            .gap_1p5()
            .child(
                div()
                    .flex_none()
                    .h(ui::CONTROL_HEIGHT)
                    .flex()
                    .items_center()
                    .child(setting_label("分区", None, cx)),
            )
            .child(div().flex_1().min_w_0().flex().flex_wrap().gap_1().children(categories))
    }

    fn impact(&self, change: &FilterChange, cx: &Context<Self>) -> Option<String> {
        let message = if change.empty() {
            if self.draft.titles.is_empty() && self.input.read(cx).value().trim().is_empty() {
                return None;
            }
            "已包含在现有规则中".to_owned()
        } else if let FilterOrigin::Video { scope, .. } = &self.origin {
            scope
                .unwrap_or(match (change.creator.is_some(), change.has_keywords()) {
                    (true, true) => "符合任一项即过滤",
                    (true, false) => "仅在本地屏蔽 UP 主",
                    _ => "标题关键词用于视频推荐",
                })
                .to_owned()
        } else if self.hidden == 0 {
            "当前列表无匹配".to_owned()
        } else if change.titles.len() + change.categories.len() + usize::from(change.creator.is_some())
            > 1
        {
            format!("匹配任一项，将隐藏 {} 条", self.hidden)
        } else {
            format!("当前列表将隐藏 {} 条", self.hidden)
        };
        Some(message)
    }

    fn footer(&self, palette: ui::Palette, change: &FilterChange, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(self.creator_choice(palette, cx))
            .child(
                ui::action_button("cancel-filter")
                    .ghost()
                    .flex_none()
                    .label("取消")
                    .on_click(cx.listener(|editor, _, window, cx| editor.close(window, cx))),
            )
            .child(
                ui::submit_button("apply-filter", "应用", DataWork::busy(cx) || change.empty())
                    .flex_none()
                    .on_click(cx.listener(|editor, _, window, cx| editor.apply(window, cx))),
            )
    }
}

impl Focusable for FilterEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for FilterEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let filters = &cx.global::<CurrentSettings>().0.feed.filters;
        let change = self.additions(cx);
        let palette = ui::Palette::current(window, cx);
        let exempt = matches!(&self.origin, FilterOrigin::Feed(Feed::Recommended(_), card) if card.followed && filters.exempt_followed);
        let body = div()
            .id("filter-choices")
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.title_options(cx))
            .children(self.impact(&change, cx).map(|message| hint(message, cx)))
            .when(!self.origin.categories().is_empty(), |body| {
                body.child(self.categories(palette, filters, cx))
            })
            .when(exempt && change.has_keywords() && change.creator.is_none(), |body| {
                body.child(hint("已关注这位 UP 主，标题和分区过滤不会隐藏这条推荐。", cx))
            })
            .children(
                self.error
                    .as_ref()
                    .map(|error| hint(error.clone(), cx).text_color(cx.theme().danger)),
            );
        div()
            .flex()
            .flex_col()
            .text_size(LABEL_SIZE)
            .w(ui::rem(288.).to_pixels(window.rem_size()).min(viewport.width - px(16.)))
            .max_h(viewport.height - px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .child(ui::nested_vertical_scroll(body))
                    .child(self.footer(palette, &change, cx)),
            )
            .when(self.creator.ready().is_some(), |panel| panel.child(self.platform_block(cx)))
    }
}

impl MainView {
    pub(crate) fn video_filter_menu(
        video: VideoFilter,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(main) = window
            .root::<gpui_kit::base::Root>()
            .flatten()
            .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
        else {
            return menu.label("当前窗口无法设置过滤规则");
        };
        let view = main.read(cx);
        let scope = match view.history.current() {
            Route::List(Page::Mine(MineTab::Library(Library::History)), _) => Some("不会删除观看记录"),
            Route::List(Page::Mine(MineTab::Library(Library::WatchLater)), _) => {
                Some("不会移出稍后再看")
            }
            Route::Favorites { .. } => Some("不会移出收藏夹"),
            Route::List(Page::Mine(MineTab::Media | MineTab::Library(_)), _) => Some("不会移除列表内容"),
            Route::Detail { .. } if view.settings.feed.filters.apply_to_related => {
                Some("同时过滤相关推荐")
            }
            _ => None,
        };
        FilterEditor::panel(menu, main.downgrade(), FilterOrigin::Video { video, scope }, cx)
    }

    pub(super) fn feed_filter_menu(
        main: WeakEntity<Self>,
        accounts: AccountRevision,
        feed: Feed,
        card: Rc<Card>,
        menu: PopupMenu,
        cx: &Context<PopupMenu>,
    ) -> PopupMenu {
        if accounts != AccountRevision::read(cx) {
            return menu.label("账号已切换，请重新打开菜单");
        }
        FilterEditor::panel(menu, main, FilterOrigin::Feed(feed, card), cx)
    }

    fn filter_matches(&self, feed: Feed, change: &FilterChange) -> usize {
        self.visible_feed_count_where(
            feed,
            change.matcher(feed, self.settings.feed.filters.exempt_followed),
        )
    }

    fn visible_feed_count(&self, feed: Feed) -> usize {
        self.visible_feed_count_where(feed, |_| true)
    }

    fn visible_feed_count_where(&self, feed: Feed, matches: impl Fn(&Card) -> bool) -> usize {
        self.feed_page()
            .and_then(|page| {
                let home = page.feed().borrow();
                home.lists.get(&feed).map(|state| {
                    state
                        .cards
                        .iter()
                        .filter(|card| {
                            matches(card) && self.home_feeds.allows(&self.settings.feed, feed, card)
                        })
                        .count()
                })
            })
            .unwrap_or_default()
    }

    fn save_feed_filter(
        &mut self,
        change: &FilterChange,
        undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if DataWork::busy(cx) {
            return Err("应用数据操作正在进行，请稍候。".into());
        }
        if let Some((uid, _)) = &change.creator
            && !undo
            && LocalBlocks::current(cx)
                .result()
                .map_err(|error| error.to_string())?
                .contains(uid)
        {
            self.refresh_video_blocks(Some(*uid), cx);
            return Err("该 UP 主已被本地屏蔽。".into());
        }
        change.set_block(undo, cx)?;
        if change.has_keywords() {
            let mut next = cx.global::<CurrentSettings>().0.clone();
            change.update(&mut next.feed.filters, undo);
            if let Err(error) = self.save_settings(next, window, cx) {
                if let Err(rollback) = change.set_block(!undo, cx) {
                    self.refresh_video_blocks(None, cx);
                    return Err(format!("{error}。恢复本地屏蔽失败：{rollback}"));
                }
                return Err(error);
            }
        }
        if let Some((uid, _)) = &change.creator {
            self.refresh_video_blocks((!undo).then_some(*uid), cx);
        }
        cx.notify();
        Ok(())
    }

    fn offer_filter_undo(
        &self,
        change: FilterChange,
        hidden: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let main = cx.weak_entity();
        let message = match hidden {
            Some(0) => "已添加过滤规则，当前列表没有变化".to_owned(),
            Some(count) => format!("已隐藏 {count} 条内容"),
            None if change.creator.is_some() && !change.has_keywords() => {
                "已在本地屏蔽该 UP 主".to_owned()
            }
            None => "已添加过滤规则".to_owned(),
        };
        window.push_notification(
            Notification::success(message)
                .id::<FilterChange>()
                .delivery(NotificationDelivery::InApp)
                .action(move |_, _, cx| {
                    let main = main.clone();
                    let change = change.clone();
                    Button::new("undo-filter")
                        .small()
                        .ghost()
                        .label("撤销")
                        .on_click(cx.listener(move |note, _, window, cx| {
                            if let Ok(result) = main
                                .update(cx, |main, cx| main.save_feed_filter(&change, true, window, cx))
                            {
                                match result {
                                    Ok(()) => note.dismiss(window, cx),
                                    Err(error) => window.push_notification(error, cx),
                                }
                            }
                        }))
                })
                .autohide(true),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_counts_overlapping_rules_once_and_respects_followed_creators() {
        use app_core::feed::Source;
        use super::super::tests::card;

        let feed = Feed::Recommended(Source::Web);
        let mut cards = [card(1), card(2), card(3), card(4)];
        cards[0].title = "钓鱼".into();
        cards[0].categories.push("户外".into());
        cards[1].categories.push("户外".into());
        cards[1].followed = true;
        cards[2].owner_id = Some(NonZeroU64::MIN);
        cards[2].followed = true;
        let change = FilterChange {
            titles: vec!["钓鱼".into()],
            categories: vec!["户外".into()],
            creator: Some((NonZeroU64::MIN, "钓什么鱼".into())),
        };
        assert_eq!(cards.each_ref().map(change.matcher(feed, true)), [true, false, true, false]);
        assert_eq!(cards.each_ref().map(change.matcher(feed, false)), [true, true, true, false]);
        assert_eq!(
            cards.each_ref().map(change.matcher(Feed::Popular, true)),
            [true, true, true, false]
        );
    }

    #[test]
    fn applying_then_undoing_only_removes_new_rules() {
        let mut filters = Filters {
            titles: vec!["直播".into()],
            categories: vec!["电竞".into()],
            ..Default::default()
        };
        let mut draft = FilterChange::default();
        append_keywords(&mut draft.titles, "直播回放，钓鱼");
        append_keywords(&mut draft.categories, "电竞,户外");
        let change = draft.additions("钓鱼，VLOG", &filters);
        change.update(&mut filters, false);
        assert_eq!(filters.titles, ["直播", "钓鱼", "vlog"]);
        assert_eq!(filters.categories, ["电竞", "户外"]);
        append_keywords(&mut filters.titles, "音乐");
        change.update(&mut filters, true);
        assert_eq!(filters.titles, ["直播", "音乐"]);
        assert_eq!(filters.categories, ["电竞"]);
    }

    #[test]
    fn covered_keywords_do_not_prevent_blocking_a_specific_creator() {
        let filters = Filters {
            titles: vec!["钓鱼".into()], ..Default::default()
        };
        let mut draft = FilterChange::default();
        assert!(draft.additions("钓鱼视频", &filters).empty());
        draft.creator = Some((NonZeroU64::MIN, "钓什么鱼".to_owned()));
        let change = draft.additions("钓鱼视频", &filters);
        assert!(!change.empty());
        assert!(!change.has_keywords());
    }
}
