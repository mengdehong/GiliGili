use super::*;

fn related_list() -> Div {
    div().flex().flex_col().gap_2().min_w_0()
}

fn related_loading(site: RelatedCardSite, cover: impl Fn() -> Div, cx: &Context<DetailView>) -> Div {
    related_grid(related_list(), &PLACEHOLDER_WIDTHS, site.columns(), |_, width| {
        ui::player::shell::loading_row(cover(), [*width, 0.4], cx)
            .items_center()
            .p_1()
    })
}

fn related_copy(title: &str, subtitle: Option<&str>, palette: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .font_weight(palette.title_weight())
                .line_clamp(2)
                .text_ellipsis()
                .text_size(ui::rem(14.))
                .line_height(ui::rem(22.))
                .child(title.to_owned()),
        )
        .children(subtitle.map(|subtitle| {
            ui::caption(palette)
                .text_sm()
                .font_features(ui::tabular_numbers())
                .text_color(rgb(palette.meta))
                .truncate()
                .child(subtitle.to_owned())
        }))
}

fn related_grid<T, E: IntoElement>(
    list: Div,
    cards: &[T],
    columns: usize,
    render_card: impl Fn(usize, &T) -> E,
) -> Div {
    if columns == 1 {
        return list.children(cards.iter().enumerate().map(|(index, card)| render_card(index, card)));
    }
    list.children(cards.chunks(columns).enumerate().map(|(row, cards)| {
        let cell = || div().flex_1().min_w_0();
        div()
            .flex()
            .gap_2()
            .min_w_0()
            .children(
                cards
                    .iter()
                    .enumerate()
                    .map(|(column, card)| cell().child(render_card(row * columns + column, card))),
            )
            .children((cards.len()..columns).map(|_| cell()))
    }))
}

impl DetailView {
    fn related_heading() -> Div {
        div()
            .text_size(ui::rem(16.))
            .line_height(ui::rem(24.))
            .font_weight(FontWeight::MEDIUM)
            .child(Self::RELATED_TITLE)
    }

    pub(super) fn reference_related(
        &self,
        site: RelatedCardSite,
        heading: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let content = self.related_content(site, window, cx);
        match site {
            RelatedCardSite::PageSidebar => {
                let sidebar = related_list()
                    .child(Self::related_heading().relative().children(self.related_hint(cx)))
                    .child(content?)
                    .on_children_prepainted(|children, _, cx| {
                        cx.global_mut::<crate::playback_test::RelatedRows>().status =
                            children.last().copied();
                    });
                Some(sidebar)
            }
            RelatedCardSite::PageContent(_) => Some(
                related_list()
                    .children(heading.then(Self::related_heading))
                    .child(content?),
            ),
            RelatedCardSite::PlayerSidebar => Some(content.unwrap_or_else(|| {
                if matches!(self.detail, Load::Loading) {
                    related_loading(site, || ui::related_cover(None, window), cx)
                } else {
                    ui::notice(self.palette.player(), "暂无相关推荐", None)
                }
            })),
        }
    }

    fn related_content(
        &self,
        site: RelatedCardSite,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if self.mode.season().is_some() {
            return self.season_related(site, window, cx);
        }
        Some(match self.tools.related.as_ref()? {
            Load::Loading => related_loading(site, || ui::related_cover(None, window), cx),
            Load::Ready(cards) => self.related_video_cards(cards, site, window, cx),
            Load::Failed(error) => {
                self.related_error(Source::Videos, site.palette(self.palette), error, cx)
            }
        })
    }

    fn season_related(&self, site: RelatedCardSite, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let season = self.mode.season().filter(|season| !season.is_course())?;
        let palette = site.palette(self.palette);
        let caption = |text: &str| self.video_caption(text).text_color(rgb(palette.meta));
        let columns = site.columns();
        let cover_width = ui::rem(48.).to_pixels(window.rem_size());
        let cover_height = ui::rem(64.).to_pixels(window.rem_size());
        Some(match &season.recommendations {
            SeasonRecommendations::Pending => return None,
            SeasonRecommendations::Loading { .. } => {
                related_loading(site, || div().w(cover_width).h(cover_height).rounded_md(), cx)
            }
            SeasonRecommendations::Failed(error) => {
                self.related_error(Source::Seasons, palette, error, cx)
            }
            SeasonRecommendations::Ready { cards, .. } if cards.is_empty() => caption("暂无相关推荐"),
            SeasonRecommendations::Ready { cards } => {
                related_grid(related_list(), cards, columns, |_index, card| {
                    let id = card.season_id;
                    let rating = card.rating_score.map(|score| format!("{score:.1} 分"));
                    let stat = card.stat.map(|stat| match stat {
                        RelatedSeasonStat::Views(count) => {
                            format!("{} 播放", ui::abbreviated_count(count))
                        }
                        RelatedSeasonStat::Followers(count) => {
                            format!("{} 追看", ui::abbreviated_count(count))
                        }
                    });
                    let meta = join_metadata([rating, stat]);
                    let cover = |width: Pixels, height: Pixels| {
                        let size = ui::cover_size(width, height, window.scale_factor());
                        div()
                            .relative()
                            .w(width)
                            .h(height)
                            .flex_none()
                            .rounded_md()
                            .overflow_hidden()
                            .child(ui::sized_cover_with_radius(card.cover.as_ref(), size, px(6.)))
                    };
                    let details = (meta.is_some() || card.badge.is_some()).then(|| {
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .children(
                                card.badge
                                    .as_ref()
                                    .map(|badge| ui::badge(palette, badge.clone(), None, false)),
                            )
                            .children(meta.map(|text| caption(&text).min_w_0().truncate()))
                    });
                    let row = self
                        .related_control(format!("related-season-{id}"), site, cx)
                        .map(|row| related_fill(row, palette, false))
                        .focus_visible(move |row| row.border_color(rgb(palette.accent)))
                        .map(|tile| {
                            tile.child(cover(cover_width, cover_height)).child(
                                related_copy(&card.title, card.subtitle.as_deref(), palette)
                                    .children(details),
                            )
                        });
                    let row = crate::playback_test::track_related(
                        row,
                        _index,
                        crate::playback_test::RelatedTarget::Season(id),
                        #[cfg(feature = "nsh")]
                        false,
                        cx,
                    );
                    row.on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SeasonEvent::Open(SeasonLink::Season(id)));
                    }))
                })
            }
        })
    }

    fn related_video_cards(
        &self,
        related: &super::super::RelatedVideos,
        site: RelatedCardSite,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let cards = &related.cards;
        let palette = site.palette(self.palette);
        if cards.is_empty() {
            return match site {
                RelatedCardSite::PageSidebar | RelatedCardSite::PageContent(_) => {
                    self.video_caption("暂无相关推荐")
                }
                RelatedCardSite::PlayerSidebar => ui::notice(palette, "暂无相关推荐", None),
            };
        }
        let selected = self.selected_video(cards, site, window);
        let columns = site.columns();
        let render_card = |_index: usize, card: &VideoCard| {
            let element = self
                .related_control(format!("related-{}", card.bvid), site, cx)
                .map(|row| related_fill(row, palette, selected == Some(_index)))
                .child(ui::related_cover(card.cover.as_ref(), window))
                .child(related_copy(&card.title, Some(&card.owner), palette))
                .pr(ui::rem(38.));
            let element = crate::playback_test::track_related(
                element,
                _index,
                crate::playback_test::RelatedTarget::Video(card.bvid.clone()),
                #[cfg(feature = "nsh")]
                false,
                cx,
            );
            self.related_actions(element, card, site, selected == Some(_index), cx)
        };
        let list = related_list().when_some(selected, |list, index| {
            let reveal = self.related_reveal(cards[index].bvid.clone(), cx);
            list.on_children_prepainted(move |bounds, window, _| {
                if let Some(bounds) = bounds.get(index) {
                    reveal(*bounds, window);
                }
            })
        });
        related_grid(list, cards, columns, render_card)
    }
}
