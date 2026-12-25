use std::{collections::BTreeMap, ops::Range};

use app_core::{
    links::LinkTarget,
    pgc_browse::BrowseKind,
    search::{Category, SearchItem, SearchKind, SearchSeason, SearchUser, SearchVideo},
};
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, FontWeight, HighlightStyle, IntoElement, Stateful,
    StyledText, Window, accesskit::Role, div, prelude::*, px, rems, rgb,
};

use ui_kit::{
    gallery::{CardMenu, CardOverlay, SeasonAction, VideoTile, VideoCardMenu, VideoCreator},
    ui::{
        self,
        grid::{CardGrid, Region, selection_outline},
        page::{MediaRail, section_more_link},
    },
};

use super::{Results, SearchView};
use ui_core::{content_links::NativePageLink, card_follow::FollowTarget};

const TILE_DENSITY: f32 = 0.875;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CardKind {
    User,
    Season,
    Live,
    Video,
    Article,
}

impl CardKind {
    fn of(item: &SearchItem) -> Self {
        match item.kind {
            SearchKind::User(_) => Self::User,
            SearchKind::Season(_) => Self::Season,
            SearchKind::Live(_) => Self::Live,
            SearchKind::Video(_) => Self::Video,
            SearchKind::Article { .. } => Self::Article,
        }
    }
}

struct ResultCard<'a> {
    pub index: usize,
    pub item: &'a SearchItem,
    pub keyword: &'a str,
    pub focus: Option<FocusHandle>,
    pub selected: bool,
}

struct ResultGroup<'a> {
    kind: CardKind,
    grid: CardGrid,
    heading: Option<&'static str>,
    more: Option<Category>,
    items: Vec<(usize, &'a SearchItem)>,
}

pub(super) const LIVE_PREVIEW_LIMIT: usize = 15;

pub(super) fn live_preview(
    items: &mut Vec<(usize, &SearchItem)>,
    followed: impl Fn(&SearchItem) -> bool,
) {
    items.sort_by_key(|(_, item)| !followed(item));
    items.truncate(LIVE_PREVIEW_LIMIT);
}

impl SearchView {
    pub(super) fn results_grid(
        &self,
        results: &Results,
        interactive: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let combined = results.key.category == Category::All && !self.filters.has_changes(Category::All);
        let scale = ui::scale(window);
        let width = f32::from(self.layout.width);
        let columns = |minimum: f32, maximum: u16| {
            let gap = self.layout.grid.gap;
            let columns = ui_core::design::grid_columns(width, minimum * scale, gap).min(maximum);
            CardGrid::fit(width, gap, columns)
        };
        let mut by_kind = BTreeMap::new();
        for (index, item) in results.ready.visible_items(self.visibility()) {
            by_kind
                .entry(CardKind::of(item))
                .or_insert_with(Vec::new)
                .push((index, item));
        }
        let groups: Vec<_> = by_kind
            .into_iter()
            .map(|(kind, mut items)| {
                let grid = match (kind, combined) {
                    (CardKind::User, true) => columns(width / scale, 1),
                    (CardKind::User, false) => {
                        columns(ui_core::design::SEARCH_USER_MIN, ui_core::design::SEARCH_USER_COLUMNS)
                    }
                    (CardKind::Season, true) => columns(266., 2),
                    (CardKind::Season, false) => self.layout.posters,
                    _ => self.layout.grid,
                };
                let heading = combined.then_some(match kind {
                    CardKind::Season => "番剧 / 影视",
                    CardKind::Live => "相关直播",
                    CardKind::Video => "相关视频",
                    CardKind::Article => "相关专栏",
                    CardKind::User => "相关用户",
                });
                let more = match (kind, combined) {
                    (CardKind::User, true) => {
                        items.truncate(1);
                        Some(Category::User)
                    }
                    (CardKind::Live, true) => {
                        live_preview(&mut items, |item| {
                            results
                                .ready
                                .following
                                .as_ref()
                                .is_some_and(|state| state.contains(item, cx))
                        });
                        Some(Category::Live)
                    }
                    (CardKind::Season, true) => {
                        let limit = usize::from(grid.columns) * 2;
                        let more =
                            items.get(limit).or_else(|| items.get(limit - 1)).and_then(|(_, item)| {
                                match &item.kind {
                                    SearchKind::Season(season) => Some(match season.category {
                                        BrowseKind::Anime => Category::Bangumi,
                                        BrowseKind::Film => Category::Film,
                                    }),
                                    _ => None,
                                }
                            });
                        items.truncate(limit);
                        more
                    }
                    _ => None,
                };
                ResultGroup { kind, grid, heading, more, items }
            })
            .collect();
        let keyboard = &results.ready.keyboard;
        keyboard.borrow_mut().layout(
            groups
                .iter()
                .flat_map(|group| group.items.iter().map(|(index, _)| *index)),
        );
        let active = keyboard.borrow().active().copied();
        let mut start = 0;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(groups.into_iter().map(|group| {
                let first = start;
                start += group.items.len();
                let grid = group.grid;
                let keyboard = keyboard.clone();
                let scroll = self.scroll.clone();
                let rail = (group.more == Some(Category::Live)).then(|| {
                    MediaRail::from_grid(
                        grid,
                        scale * TILE_DENSITY,
                        &results.ready.live_scroll,
                        group.items.len(),
                    )
                });
                let columns = if rail.is_some() {
                    group.items.len()
                } else {
                    usize::from(grid.columns)
                };
                let width = rail.as_ref().map_or(grid.width, MediaRail::width);
                let section = if group.kind == CardKind::Video {
                    self.video_grid(group.items, first, results, interactive, window, cx)
                } else {
                    let section = if let Some(rail) = &rail {
                        let selected = group.items.iter().position(|(index, _)| Some(*index) == active);
                        let selection = selected.map(|index| (index, width));
                        if results.ready.live_selection.replace(selection) != selection
                            && let Some(position) = selected
                        {
                            rail.reveal(position);
                        }
                        div().flex().flex_none().gap_x(px(rail.gap()))
                    } else {
                        grid.container()
                    }
                    .items_stretch()
                    .gap_y(px(grid.gap))
                    .on_children_prepainted({
                        let keyboard = keyboard.clone();
                        move |bounds, _, _| {
                            keyboard
                                .borrow_mut()
                                .track_measured_segment(first, columns, &scroll, &bounds);
                        }
                    })
                    .children(group.items.into_iter().map(|(index, item)| {
                        let result = ResultCard {
                            index,
                            item,
                            keyword: &results.key.keyword,
                            focus: interactive.then(|| keyboard.borrow_mut().card_focus(&index, cx)),
                            selected: active == Some(index),
                        };
                        let card = match &item.kind {
                            SearchKind::Article { subtitle } => {
                                self.result_row(result, subtitle, scale, cx)
                            }
                            _ => self.distinct_card(
                                result,
                                VideoTile::new(width, scale * TILE_DENSITY, window),
                                combined,
                                window,
                                cx,
                            ),
                        };
                        if rail.is_some() {
                            div().flex_none().w(px(width)).child(card).into_any_element()
                        } else {
                            card
                        }
                    }));
                    match &rail {
                        Some(rail) => rail.row([section]).into_any_element(),
                        None => section.into_any_element(),
                    }
                };
                let more = group.more.map(|category| {
                    section_more_link(
                        format!("more-search-results-{}", category.label()),
                        "查看更多",
                        self.palette,
                        cx,
                    )
                    .tooltip(format!("查看更多{}", category.label()))
                    .on_click(cx.listener(move |view, _, _, cx| view.select_category(category, cx)))
                });
                let heading = (group.heading.is_some() || more.is_some()).then(|| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(self.palette.muted))
                                .font_weight(FontWeight::MEDIUM)
                                .children(group.heading),
                        )
                        .child(
                            rail.as_ref()
                                .map_or_else(div, |rail| rail.controls(div()))
                                .children(more),
                        )
                });
                div().flex().flex_col().gap_2().children(heading).child(section)
            }))
    }

    fn video_grid(
        &self,
        videos: Vec<(usize, &SearchItem)>,
        first: usize,
        results: &Results,
        interactive: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let grid = self.layout.grid;
        let scale = ui::scale(window);
        let positions = videos.into_iter().map(|(index, _)| index).collect::<Vec<_>>();
        let tile = VideoTile::feed(grid.width, scale, window);
        let gap = window.pixel_snap(px(tile.row_gap()));
        let title_height = tile.title_line * tile.title_lines as f32;
        let height = tile.height_without_title() + title_height;
        let owner = cx.weak_entity();
        let keys = results.ready.keyboard.clone();
        let active = keys.borrow().active().copied();
        let items = results.ready.items.clone();
        let keyword = results.key.keyword.clone();
        grid.uniform_rows(positions.len(), height, gap, move |rows, window, cx| {
            let visible = rows.card_range();
            keys.borrow_mut().retain_segment_focus(
                first..first + positions.len(),
                first + visible.start..first + visible.end,
                window,
            );
            if rows.is_empty() {
                return Vec::new();
            }
            owner
                .update(cx, |view, cx| {
                    let size = gpui_kit::size(px(tile.width), tile.cover_height);
                    rows.preload_covers(
                        tile.cover_height,
                        ui::reveal::CoverStyle::Feed(size),
                        |position| items[positions[position]].cover.as_ref(),
                        window,
                        cx,
                    );
                    let background = ui::wallpaper::card_backgrounds(view.palette);
                    let region = Region::new(("search-videos", first), cx);
                    rows.render_titles(region, |position, _, slot| {
                        let index = positions[position];
                        let item = &items[index];
                        let Some(video) = item.video() else {
                            return div().into_any_element();
                        };
                        let result = ResultCard {
                            index,
                            item,
                            keyword: &keyword,
                            focus: interactive.then(|| keys.borrow_mut().card_focus(&index, cx)),
                            selected: active == Some(index),
                        };
                        let text = item.title.as_str();
                        let labels = slot
                            .highlight(match_ranges(text, &keyword), view.palette.accent)
                            .render_with_owner(
                                tile,
                                text,
                                title_height,
                                video.author.as_deref().unwrap_or_default(),
                                || view.highlighted_title(text, &keyword),
                            );
                        view.video_result(result, video, tile, background(), labels, cx)
                    })
                })
                .unwrap_or_default()
        })
        .keyboard(first, &self.scroll, &mut results.ready.keyboard.borrow_mut())
        .into_any_element()
    }

    pub(super) fn highlighted_title(&self, title: &str, keyword: &str) -> StyledText {
        let color = rgb(self.palette.accent).into();
        ui::inline_text(
            title.to_owned(),
            match_ranges(title, keyword)
                .into_iter()
                .map(|range| (range, HighlightStyle { color: Some(color), ..Default::default() }))
                .collect(),
            Vec::new(),
        )
    }

    fn open_card(
        &self,
        card: Stateful<Div>,
        ResultCard { index, item, focus, .. }: ResultCard<'_>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = self.palette;
        let colors = match &item.kind {
            SearchKind::Live(_) | SearchKind::Season(_) => Some(palette.card_colors()),
            _ => None,
        };
        let card =
            card.when_some(colors, |card, (fill, _)| card.rounded_md().bg(palette.card_material(fill)));
        let Some(focus) = focus else {
            return card;
        };
        let card = card.when_some(self.results.as_ref(), |card, results| {
            results.ready.keyboard.borrow().track_hover(card, index)
        });
        let target = item.target.clone();

        card.role(Role::Link)
            .aria_label(format!("打开 {}", item.title))
            .track_focus(&focus)
            .cursor_pointer()
            .when(item.video().is_none(), |card| {
                let hover = colors
                    .map_or(palette.hover_fill().into(), |(_, hover)| palette.card_material(hover));
                let article = matches!(item.kind, SearchKind::Article { .. });
                card.hover(move |card| {
                    let card = card.bg(hover);
                    if article {
                        card.border_color(rgb(palette.accent))
                    } else {
                        card
                    }
                })
            })
            .focus_visible(move |card| card.bg(palette.selection_fill()))
            .on_click(cx.listener(move |view, event, _, cx| {
                let mode = (ui_kit::gallery::WindowOpener::modified(event, cx)
                    && ui_kit::gallery::WindowOpener::for_target(&target).is_some())
                .then_some(ui_core::actions::WindowMode::Browser);
                view.open_result(index, &target, false, mode, cx);
            }))
    }

    pub(super) fn video_menu(
        index: usize,
        item: &SearchItem,
        video: &SearchVideo,
        cx: &Context<Self>,
    ) -> Option<VideoCardMenu> {
        let target = item.target.clone();
        let creator = VideoCreator::known(item.uid, video.author.as_deref().unwrap_or_default());
        let menu = VideoCardMenu::from_link(&target, &item.title, item.cover.as_deref(), creator)?;
        Some(
            menu.metrics(video.duration, video.views, None)
                .on_window(cx.listener({
                    let target = target.clone();
                    move |view, mode, _, cx| view.open_result(index, &target, false, Some(*mode), cx)
                }))
                .on_play(
                    cx.listener(move |view, _, _, cx| view.open_result(index, &target, true, None, cx)),
                ),
        )
    }

    fn video_result(
        &self,
        result: ResultCard<'_>,
        video: &SearchVideo,
        tile: VideoTile,
        background: Div,
        (title, author): (AnyElement, AnyElement),
        cx: &Context<Self>,
    ) -> AnyElement {
        let ResultCard { index, item, ref focus, selected, .. } = result;
        let palette = self.palette;
        let menu = focus.as_ref().and_then(|_| Self::video_menu(index, item, video, cx));
        let cover = tile.cover(item.cover.as_deref(), None, video.duration);
        let later = menu
            .as_ref()
            .map(|video| video.later(cx).overlay(tile.scale).selected(selected));
        let menu = menu.map(VideoCardMenu::menu);
        let metadata = tile.video_metadata(palette, author, video.views, video.published, menu.as_ref());
        let element = div();
        #[cfg(feature = "playback-test")]
        let element = ui_kit::gallery::probe::Grid::track_region(
            element,
            &item.target,
            item.uid,
            palette.has_wallpaper(),
            selected,
            cx,
        );
        let card = tile
            .card(
                element.id(("search-video", index)),
                palette,
                background,
                cover,
                (&item.title, title),
                metadata,
            )
            .children(later)
            .when(selected, |card| card.child(selection_outline(palette)));
        let card = self.open_card(card, result, cx);
        match menu {
            Some(menu) => menu.bind(card),
            None => card.into_any_element(),
        }
    }

    fn result_row(
        &self,
        result: ResultCard<'_>,
        subtitle: &str,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ResultCard { index, item, keyword, ref focus, selected } = result;
        let external = matches!(&item.target, LinkTarget::Page(url)
            if NativePageLink::from_url(url).is_none());
        let width = self.layout.grid.width;
        let stacked = width < 320. * scale;
        let model = Article {
            row: ui_nsh_widgets::search::ResultRow {
                title: item.title.clone(),
                matches: match_ranges(&item.title, keyword),
                subtitle: subtitle.to_owned(),
                scale,
            },
            stacked,
            external,
            selected,
            width,
            cover: item.cover.clone(),
        };
        let element = div().w_full().min_w_0().child(ui::nsh_host::Surface {
            id: "article-result".into(),
            palette: self.palette,
            model,
            slots: vec![],
        });
        let card = element
            .id(("search-result", index))
            .when(!subtitle.is_empty(), |row| row.aria_description(subtitle.to_owned()));
        let menu = focus
            .as_ref()
            .and_then(|_| CardMenu::managed(None, Some(&item.target), None));
        let card = self.open_card(card, result, cx);
        match menu {
            Some(menu) => menu.attach(card.pr(ui::rem(26.))),
            None => card.into_any_element(),
        }
    }

    fn distinct_card(
        &self,
        result: ResultCard<'_>,
        tile: VideoTile,
        combined: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ResultCard { index, item, keyword, ref focus, selected } = result;
        let palette = self.palette;
        let interactive = focus.is_some();
        let mut menu = match &item.kind {
            SearchKind::Live(live) => Some(CardMenu::live(live.room)),
            _ => CardMenu::managed(None, Some(&item.target), None),
        };
        let card = match &item.kind {
            SearchKind::User(user) => {
                let avatar_size = rems(if combined { 4.0 } else { 3.3 }).to_pixels(window.rem_size());
                let follow = focus.as_ref().and(item.uid).map(|uid| {
                    card_action("search-user-follow-action", self.follow_control(uid, cx))
                        .into_any_element()
                });
                let model = User {
                    diameter: avatar_size.into(),
                    name: item.title.clone(),
                    avatar: item.cover.clone(),
                    stats: user_metadata(user).collect::<Vec<_>>().join(" · "),
                    bio: user.bio.clone(),
                    action_height: None,
                    scale: ui::scale(window),
                };
                div().rounded_md().bg(palette.surface_fill()).child(nsh_host::Surface {
                    id: "search-user".into(),
                    palette,
                    model,
                    slots: follow.into_iter().collect(),
                })
            }
            SearchKind::Season(season) => {
                let cover_width = if combined {
                    px(88. * tile.scale)
                } else {
                    px(tile.width)
                };
                let cover_height = cover_width * (4. / 3.);
                let size = ui::cover_size(cover_width, cover_height, window.scale_factor());
                let cover = ui::sized_cover_with_radius(item.cover.as_ref(), size, px(7. * tile.scale))
                    .flex_none()
                    .w(cover_width)
                    .h(cover_height);
                let follow = if let Some(FollowTarget::Season(id, kind)) =
                    FollowTarget::season(&item.target, season.category)
                {
                    let card = app_core::pgc_browse::PgcCard {
                        target: app_core::pgc::SeasonLink::Season(id),
                        season_id: Some(id),
                        title: item.title.clone(),
                        cover: item.cover.clone(),
                        badge: None,
                        details: Vec::new(),
                    };
                    let follow = SeasonAction::new(&card, kind, false, cx);
                    let action = follow.clone();
                    let link = card.target.address();
                    menu = Some(
                        CardMenu::new(None, move |mut menu, _, _| {
                            if let Some(action) = &action {
                                menu = menu.item(action.item()).separator();
                            }
                            menu.item(ui::feedback::copy_text_item("复制链接", link.clone()))
                        })
                        .with_target(Some(&item.target)),
                    );
                    follow
                } else {
                    None
                };
                let cover = cover.relative().children(
                    follow
                        .filter(|_| interactive)
                        .map(|action| action.overlay(palette, tile.scale).selected(selected)),
                );
                let row = ResultRow {
                    title: item.title.clone(),
                    matches: match_ranges(&item.title, keyword),
                    subtitle: season_metadata(season).collect::<Vec<_>>().join(" · "),
                    scale: tile.scale,
                };
                let model = Poster {
                    row,
                    combined,
                    width: cover_width.into(),
                    synopsis: season.synopsis.clone(),
                    kind: season.kind.clone().unwrap_or_else(|| {
                        if season.category == BrowseKind::Anime {
                            "番剧"
                        } else {
                            "影视"
                        }
                        .to_owned()
                    }),
                };
                div().child(nsh_host::Surface {
                    id: "search-poster".into(),
                    palette,
                    model,
                    slots: vec![cover.into_any_element()],
                })
            }
            SearchKind::Live(live) => {
                let model = crate::host::Live(ui_nsh_widgets::browse::LiveCard {
                    title: item.title.clone(),
                    streamer: live.author.clone(),
                    area: live.category.clone(),
                    status: live.is_live,
                    audience: live.viewers.map(|n| format!("{} 人观看", ui::abbreviated_count(n))),
                    scale: tile.scale,
                    height: tile.cover_height.into(),
                    title_size: tile.title_size.into(),
                    title_line: tile.title_line.into(),
                    artwork_opacity: 1.,
                    text_opacity: 1.,
                });
                let art = tile.cover(item.cover.as_deref(), None, None).card;
                div().child(nsh_host::Surface {
                    id: "search-live".into(),
                    palette,
                    model,
                    slots: vec![art.into_any_element()],
                })
            }
            _ => unreachable!(),
        };
        let card = card
            .id(("search-card", index))
            .relative()
            .min_w_0()
            .w_full()
            .when(selected, |card| card.child(selection_outline(palette)));
        let card = self.open_card(card.group(CardOverlay::GROUP), result, cx);
        match menu.filter(|_| interactive) {
            Some(menu) => menu.attach(card),
            None => card.into_any_element(),
        }
    }
}

use ui_kit::ui::nsh_host;
use ui_nsh_widgets::search::ResultRow;

#[derive(PartialEq)]
struct User {
    name: String,
    avatar: Option<String>,
    diameter: f32,
    stats: String,
    bio: Option<String>,
    action_height: Option<f32>,
    scale: f32,
}

impl nsh_host::Widget for User {
    fn measure_slots(&mut self, items: &mut [AnyElement], window: &mut Window, cx: &mut gpui_kit::App) {
        use gpui_kit::gpui::{AvailableSpace, size};
        if let Some(item) = items.first_mut() {
            let width = px(88. * self.scale);
            let bounds = window.with_element_namespace(("desktop-slot", 0usize), |window| {
                item.layout_as_root(
                    size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
                    window,
                    cx,
                )
            });
            self.action_height = Some(f32::from(bounds.height).max(30. * self.scale));
        }
    }

    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let scale = self.scale;
        let avatar = ui_nsh_widgets::UserCard::avatar(self.avatar.clone(), self.diameter);
        view()
            .w_full()
            .min_w_0()
            .flex_row()
            .items_center()
            .gap(px(7. * scale))
            .p(px(10. * scale))
            .pr(px(24. * scale))
            .rounded(px(6. * scale))
            .child(
                ui_nsh_widgets::search::user(
                    self.diameter,
                    14. * scale,
                    12. * scale,
                    avatar,
                    self.name.clone(),
                    self.stats.clone(),
                    self.bio.clone(),
                )
                .flex_1(),
            )
            .children(
                self.action_height
                    .map(|height| nsh_host::slot(0).w(px(88. * scale)).h(px(height)).flex_none()),
            )
    }
}

#[derive(PartialEq)]
struct Article {
    row: ui_nsh_widgets::search::ResultRow,
    stacked: bool,
    external: bool,
    selected: bool,
    width: f32,
    cover: Option<String>,
}
impl ui::nsh_host::Widget for Article {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::{element::ImageSrc, prelude::*};
        let scale = self.row.scale;
        let cover = self.cover.clone().map(|s| {
            image(ImageSrc::from(s))
                .object_fit(ResizeMode::Cover)
                .w(px(if self.stacked {
                    self.width - 14. * scale
                } else {
                    108. * scale
                }))
                .h(px(if self.stacked {
                    (self.width * 9. / 16.).min(160. * scale)
                } else {
                    64. * scale
                }))
                .rounded(px(6. * scale))
        });
        self.row.article(cover, self.stacked, self.external, self.selected)
    }
}

#[derive(PartialEq)]
struct Poster {
    row: ResultRow,
    kind: String,
    synopsis: Option<String>,
    combined: bool,
    width: f32,
}
impl nsh_host::Widget for Poster {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        self.row.season(
            nsh_host::slot(0).size_full(),
            self.kind.clone(),
            self.synopsis.clone(),
            self.combined,
            self.width,
        )
    }
}

pub(super) fn card_action(id: &'static str, child: impl IntoElement) -> Stateful<Div> {
    div().id(id).on_click(|_, _, cx| cx.stop_propagation()).child(child)
}

fn season_metadata(season: &SearchSeason) -> impl Iterator<Item = String> {
    [
        season.score.map(|score| format!("{score:.1} 分")),
        season.episodes.clone(),
        season.year.map(|year| year.to_string()),
    ]
    .into_iter()
    .flatten()
}

fn user_metadata(user: &SearchUser) -> impl Iterator<Item = String> {
    [
        user.followers
            .map(|count| format!("{} 粉丝", ui::abbreviated_count(count))),
        user.videos
            .map(|count| format!("{} 视频", ui::abbreviated_count(count))),
    ]
    .into_iter()
    .flatten()
}

fn match_ranges(title: &str, keyword: &str) -> Vec<Range<usize>> {
    let title = title.to_ascii_lowercase();
    let mut matches = Vec::new();
    for term in keyword.split_whitespace() {
        matches.extend(
            title
                .match_indices(&term.to_ascii_lowercase())
                .map(|(start, term)| start..start + term.len()),
        );
    }
    matches.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in matches {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_every_match_with_utf8_ranges() {
        let title = "孤独摇滚 · BOCCHI，孤独";
        let matches = match_ranges(title, "孤独 孤独摇滚 bocchi");
        let matched: Vec<_> = matches.into_iter().map(|range| &title[range]).collect();
        assert_eq!(matched, ["孤独摇滚", "BOCCHI", "孤独"]);
    }

    #[test]
    fn user_follow_and_error_are_visible_above_the_card_background() {
        use gpui_kit::{TestAppContext, TestDispatcher};
        struct Row;
        impl Render for Row {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let follow = crate::host::actions(
                    "follow",
                    ui::Palette::DARK,
                    (),
                    |_, _| {
                        ui_nsh_widgets::UserCard::follow_button(
                            crate::host::style(),
                            || false,
                            || false,
                            || true,
                            || {},
                        )
                    },
                    |(), _, _| {},
                );
                let button = div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(follow)
                    .child(div().w_full().h(px(28.)).bg(rgb(0x10abde)).child("重试"));
                div().w(px(480.)).child(nsh_host::Surface {
                    id: "search-user".into(),
                    palette: ui::Palette::DARK,
                    model: User {
                        diameter: 46.,
                        name: "User".into(),
                        avatar: None,
                        stats: String::new(),
                        bio: None,
                        action_height: None,
                        scale: 1.,
                    },
                    slots: vec![button.into_any_element()],
                })
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Row);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let quads = &window.rendered_scene().quads;
            let button = quads
                .iter()
                .position(|q| q.background == ui::Palette::DARK.selection_fill().into())
                .unwrap();
            let error = quads.iter().position(|q| q.background == rgb(0x10abde).into()).unwrap();
            for i in [button, error] {
                assert!(
                    !quads[i + 1..]
                        .iter()
                        .any(|q| q.bounds.contains(&quads[i].bounds.center())
                            && q.content_mask.bounds.contains(&quads[i].bounds.center())
                            && q.background.as_solid().is_some_and(|c| c.a == 1.))
                );
            }
            assert!(quads[button].bounds.bottom() <= quads[error].bounds.top());
            assert_eq!(quads[button].bounds.top().0, 10. * window.scale_factor());
        });
    }
}
