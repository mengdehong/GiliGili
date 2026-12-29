mod hold;
mod motion;

use gpui_kit::component::tooltip::ManagedTooltipExt as _;
use std::time::Instant;

use app_core::{
    RequestError,
    video::{CoinAmount, Relation, Vote},
};
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, Hsla, Stateful, Task,
    base::Button as SurfaceButton,
    canvas,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_core::shortcuts::Shortcut;
use ui_kit::ui::{
    self,
    player::{input::focus_after_pointer, vod},
};

use super::super::{button_row, sidebar_action_button, video_icon};
use super::{
    ActionSite, ActiveLoad, Change, DetailView, Panel, PanelOrigin, PendingReaction, Viewer,
    adjusted_count,
};
use hold::HoldState;
pub(super) use motion::ReactionEffect;
use motion::{
    EffectFrame, NOTICE_FADE, NOTICE_HOLD, ReactionVisual, fraction, reaction_count, reaction_notice,
};

const BUTTON_HEIGHT: f32 = 28.;
const BUTTON_PAD: f32 = 8.;
const ICON_SIZE: f32 = 18.;
const RADIUS: f32 = 6.;

struct PreparedReactions {
    palette: ui::Palette,
    accent: Hsla,
    like: ReactionVisual,
    coin: ReactionVisual,
    favorite: ReactionVisual,
    like_toggled: bool,
    likes: Option<u64>,
    coins: Option<u64>,
    favorites: Option<u64>,
    notice: Option<(Reaction, String, f32)>,
    charging_fill: Option<Div>,
    animate: bool,
}

impl ReactionVisual {
    fn tint(&self) -> f32 {
        if self.selected { 1. } else { self.effect.fade }
    }

    fn foreground(&self, idle: u32, accent: Hsla) -> Hsla {
        Hsla::from(rgb(idle)).blend(accent.opacity(self.tint()))
    }

    fn sidebar_overlay(&self, accent: Hsla) -> Option<Div> {
        self.overlay(accent).map(|layer| layer.w_full())
    }
}

impl PreparedReactions {
    fn show_tooltip(&self, reaction: Reaction) -> bool {
        self.notice.as_ref().map(|(target, _, _)| *target) != Some(reaction)
    }

    fn hint(&self, reaction: Reaction, offset: gpui_kit::Pixels) -> Option<impl IntoElement> {
        self.notice
            .as_ref()
            .filter(|(target, _, _)| *target == reaction)
            .map(|(_, message, opacity)| reaction_notice(message.clone(), *opacity, offset))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::video) enum Reaction {
    Like,
    Coin,
    Favorite,
}

impl Reaction {
    fn selected(self, relation: Relation) -> bool {
        match self {
            Self::Like => relation.vote == Vote::Like,
            Self::Coin => relation.coins > 0,
            Self::Favorite => relation.favorited,
        }
    }

    fn selected_icon(self) -> &'static str {
        match self {
            Self::Like => "thumbs-up-solid",
            Self::Coin => "coin-single-solid",
            Self::Favorite => "star-fill",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Like => "点赞",
            Self::Coin => "投币",
            Self::Favorite => "收藏",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Like => "video-like",
            Self::Coin => "video-coin",
            Self::Favorite => "video-favorite",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TripleFeedback {
    before: Relation,
    after: Relation,
    coin_unconfirmed: bool,
}

impl TripleFeedback {
    pub(super) fn new(before: Relation, after: Relation, coin_unconfirmed: bool) -> Self {
        Self { before, after, coin_unconfirmed }
    }

    fn coins_added(self) -> u8 {
        self.after.coins.saturating_sub(self.before.coins)
    }

    fn added(self, reaction: Reaction) -> bool {
        if reaction == Reaction::Coin {
            return self.coins_added() > 0;
        }
        reaction.selected(self.after) && !reaction.selected(self.before)
    }

    pub(super) fn changed(self) -> bool {
        self.coin_unconfirmed
            || [Reaction::Like, Reaction::Coin, Reaction::Favorite]
                .into_iter()
                .any(|reaction| self.added(reaction))
    }

    pub(super) fn message(self) -> String {
        let mut added = Vec::new();
        if self.added(Reaction::Like) {
            added.push("已点赞".to_owned());
        }
        if self.coins_added() > 0 {
            added.push(format!("已投 {} 枚硬币", self.coins_added()));
        } else if self.coin_unconfirmed {
            added.push("已投币，枚数待确认".to_owned());
        }
        if self.added(Reaction::Favorite) {
            added.push("已收藏至默认夹".to_owned());
        }
        let title = if self.after.tripled() {
            if self.before.vote == Vote::Like || self.before.coins > 0 || self.before.favorited {
                "已补齐三连"
            } else {
                "三连成功"
            }
        } else {
            "三连部分完成"
        };
        format!("{title} · {}", added.join("、"))
    }
}

#[derive(Default)]
pub(super) struct ReactionState {
    hold: HoldState,
    effect: Option<(ReactionEffect, Instant)>,
    notice: Option<ReactionNotice>,
}

struct ReactionNotice {
    site: ActionSite,
    reaction: Reaction,
    message: String,
    started: Instant,
    _expiry: Task<()>,
}

impl ReactionNotice {
    fn fading(&self) -> bool {
        self.started.elapsed() >= NOTICE_HOLD
    }

    fn opacity(&self) -> f32 {
        1. - fraction(self.started.elapsed().saturating_sub(NOTICE_HOLD), NOTICE_FADE)
    }
}

fn coin_limit_label() -> String {
    format!("已投满 {} 枚", CoinAmount::LIMIT)
}

impl ReactionState {
    pub(super) fn show(&mut self, effect: ReactionEffect) {
        self.effect = Some((effect, Instant::now()));
    }
}

impl DetailView {
    fn reaction_load_error(&self) -> Option<&RequestError> {
        match &self.tools.actions.viewer {
            Viewer::Failed(error) | Viewer::Signed { state: ActiveLoad::Failed(error), .. } => {
                Some(error)
            }
            Viewer::Guest
            | Viewer::Signed {
                state: ActiveLoad::Loading { .. } | ActiveLoad::Ready(_),
                ..
            } => None,
        }
    }

    pub(crate) fn reaction_load_feedback(&self, cx: &Context<Self>) -> Option<gpui_kit::Div> {
        self.reaction_load_feedback_for(self.palette, cx)
    }

    pub(crate) fn reaction_load_feedback_for(
        &self,
        palette: ui::Palette,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let error = self.reaction_load_error()?;
        Some(
            button_row()
                .child(self.video_caption_for(&error.to_string(), palette))
                .child(
                    ui::button("retry-video-relation", "重试互动状态", false).on_click(cx.listener(
                        |view, event, window, cx| {
                            focus_after_pointer(event, &view.focus, window, cx);
                            view.refresh_video_relation(cx);
                        },
                    )),
                ),
        )
    }

    pub(crate) fn fullscreen_reaction_feedback_visible(&self) -> bool {
        let reactions = &self.tools.actions.reactions;
        self.video_panel_at(ActionSite::Fullscreen).is_some()
            || self.tools.error.is_some()
            || (self.options.show_interactions
                && (self.reaction_load_error().is_some()
                    || reactions
                        .notice
                        .as_ref()
                        .is_some_and(|notice| notice.site == ActionSite::Fullscreen)
                    || reactions
                        .effect
                        .is_some_and(|(effect, at)| effect.is_running(at.elapsed()))))
    }

    pub(in crate::video) fn coins_at_limit(&self) -> bool {
        self.relation()
            .is_some_and(|relation| !CoinAmount::One.fits(relation.coins))
    }

    pub(in crate::video) fn show_reaction_notice(
        &mut self,
        site: ActionSite,
        reaction: Reaction,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.tools.actions.reactions.notice = Some(ReactionNotice {
            site,
            reaction,
            message,
            started: Instant::now(),
            _expiry: cx.spawn(async move |view, cx| {
                cx.background_executor().timer(NOTICE_HOLD).await;
                let _ = view.update(cx, |_, cx| cx.notify());
                cx.background_executor().timer(NOTICE_FADE).await;
                let _ = view.update(cx, |view, cx| {
                    view.tools.actions.reactions.notice = None;
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }

    pub(in crate::video) fn show_coin_limit(&mut self, site: ActionSite, cx: &mut Context<Self>) {
        self.tools.actions.reactions.show(ReactionEffect::CoinLimit);
        self.show_reaction_notice(site, Reaction::Coin, coin_limit_label(), cx);
    }

    fn prepare_reactions(&self, site: ActionSite, cx: &Context<Self>) -> Option<PreparedReactions> {
        let video = self.video()?;
        self.video_target()?;
        let state = &self.tools.actions;
        let palette = site.palette(self);
        let accent: Hsla = rgb(palette.accent).into();
        let confirmed = self.relation().unwrap_or_default();
        let displayed = Relation {
            vote: self.displayed_vote(confirmed.vote),
            ..confirmed
        };
        let stats = video.stats.as_ref();
        let likes = adjusted_count(
            stats.and_then(|s| s.likes),
            u8::from(confirmed.vote == Vote::Like),
            u8::from(displayed.vote == Vote::Like),
        );
        let pending = state
            .change_request
            .as_ref()
            .is_some_and(|change| matches!(change.reaction, Some(PendingReaction::Triple)));
        let charge = state.reactions.hold.frame(pending).filter(|_| !cx.reduce_motion());
        let effect = state.reactions.effect.map(|(effect, at)| (effect, at.elapsed()));
        let notice = state.reactions.notice.as_ref().filter(|notice| notice.site == site);
        let notice_target = notice.map(|notice| notice.reaction);
        let effect = effect.filter(|(effect, _)| {
            !matches!(effect, ReactionEffect::CoinLimit) || notice_target == Some(Reaction::Coin)
        });
        let frame = |reaction: Reaction| {
            let selected = reaction.selected(displayed);
            let effect = if cx.reduce_motion() {
                EffectFrame::default()
            } else {
                effect.map_or_else(EffectFrame::default, |(effect, elapsed)| {
                    EffectFrame::sample(reaction, effect, elapsed)
                })
            };
            let charging = charge
                .filter(|_| !selected || site == ActionSite::Sidebar && reaction == Reaction::Like);
            ReactionVisual {
                reaction,
                selected: selected && !effect.before_wave,
                charging,
                effect,
            }
        };
        let charging_fill = charge.filter(|_| site != ActionSite::Sidebar).map(|frame| {
            div().absolute().inset_0().rounded(px(RADIUS)).overflow_hidden().child(
                div()
                    .w(gpui_kit::relative(frame.progress))
                    .h_full()
                    .bg(accent.opacity(0.22 * frame.opacity)),
            )
        });
        let animate = !cx.reduce_motion()
            && (notice.is_some_and(ReactionNotice::fading)
                || charge.is_some_and(|frame| frame.ticking)
                || effect.is_some_and(|(effect, age)| effect.is_running(age)));
        Some(PreparedReactions {
            palette,
            accent,
            like: frame(Reaction::Like),
            coin: frame(Reaction::Coin),
            favorite: frame(Reaction::Favorite),
            like_toggled: displayed.vote == Vote::Like,
            likes,
            coins: stats.and_then(|s| s.coins),
            favorites: stats.and_then(|s| s.favorites),
            notice: notice.map(|notice| {
                (
                    notice.reaction,
                    notice.message.clone(),
                    if cx.reduce_motion() { 1. } else { notice.opacity() },
                )
            }),
            charging_fill,
            animate,
        })
    }

    fn wire_like_button(
        &self,
        site: ActionSite,
        button: Button,
        toggled: bool,
        focus: &FocusHandle,
        cx: &Context<Self>,
    ) -> Button {
        self.hold_button(
            button.toggled(toggled).track_focus(focus).on_click(cx.listener(
                |view, event: &gpui_kit::ClickEvent, window, cx| {
                    if !matches!(event, gpui_kit::ClickEvent::Mouse(_))
                        && !view.tools.actions.reactions.hold.has_key()
                    {
                        view.run_video_change(Change::ToggleLike, window, cx);
                    }
                },
            )),
            site,
            cx,
        )
    }

    pub(crate) fn reaction_buttons(
        &self,
        site: ActionSite,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<Stateful<gpui_kit::Div>> {
        let mut prepared = self.prepare_reactions(site, cx)?;
        let buttons = self.action_buttons(site, cx);
        let fullscreen = site == ActionSite::Fullscreen;
        let offset = px(6. + if fullscreen { vod::TIMELINE_HEIGHT } else { 0. });
        let like_button = self.wire_like_button(
            site,
            self.reaction_button(
                site,
                &prepared.like,
                prepared.likes,
                compact,
                prepared.show_tooltip(Reaction::Like),
                cx,
            ),
            prepared.like_toggled,
            &buttons.like,
            cx,
        );
        Some(
            button_row()
                .id("video-reactions")
                .gap_1()
                .when(fullscreen, |row| row.flex_none().flex_nowrap().gap_0())
                .child(
                    div()
                        .relative()
                        .left(px(prepared.like.effect.shake))
                        .child(like_button)
                        .children(prepared.charging_fill.take())
                        .children(prepared.like.overlay(prepared.accent))
                        .children(prepared.hint(Reaction::Like, offset))
                        .children(self.hold_bounds(site, cx)),
                )
                .child(
                    div()
                        .relative()
                        .left(px(prepared.coin.effect.shake))
                        .child(
                            self.coin_popover(
                                site,
                                self.reaction_button(
                                    site,
                                    &prepared.coin,
                                    prepared.coins,
                                    compact,
                                    prepared.show_tooltip(Reaction::Coin),
                                    cx,
                                )
                                .track_focus(&buttons.coin),
                                cx,
                            ),
                        )
                        .children(prepared.coin.overlay(prepared.accent))
                        .children(prepared.hint(Reaction::Coin, offset)),
                )
                .child(
                    self.favorite_buttons(
                        site,
                        &prepared.favorite,
                        prepared.favorites,
                        compact,
                        prepared.show_tooltip(Reaction::Favorite),
                        cx,
                    )
                    .children(prepared.hint(Reaction::Favorite, offset)),
                )
                .when(prepared.animate, |row| {
                    row.child(
                        canvas(
                            |_, _, _| {},
                            |_, _, window, _| {
                                window.request_animation_frame();
                            },
                        )
                        .absolute()
                        .size_0(),
                    )
                })
                .children((!fullscreen).then(|| self.reaction_load_feedback(cx)).flatten()),
        )
    }

    pub(in crate::video) fn sidebar_reaction_tiles(
        &self,
        cx: &Context<Self>,
    ) -> Option<([AnyElement; 3], bool)> {
        let site = ActionSite::Sidebar;
        let prepared = self.prepare_reactions(site, cx)?;
        let buttons = self.action_buttons(site, cx);
        let offset = px(6.);
        let palette = prepared.palette;
        let accent = prepared.accent;
        let like_button = self.wire_like_button(
            site,
            self.sidebar_reaction_button(
                &prepared.like,
                prepared.likes,
                prepared.show_tooltip(Reaction::Like),
                cx,
            ),
            prepared.like_toggled,
            &buttons.like,
            cx,
        );
        let like_tile = div()
            .flex_1()
            .min_w_0()
            .relative()
            .left(px(prepared.like.effect.shake))
            .child(like_button)
            .children(prepared.like.sidebar_overlay(accent))
            .children(prepared.hint(Reaction::Like, offset))
            .children(self.hold_bounds(site, cx))
            .into_any_element();
        let coin_tile = div()
            .flex_1()
            .min_w_0()
            .relative()
            .left(px(prepared.coin.effect.shake))
            .child(self.coin_popover(
                site,
                self.sidebar_reaction_button(
                    &prepared.coin,
                    prepared.coins,
                    prepared.show_tooltip(Reaction::Coin),
                    cx,
                ),
                cx,
            ))
            .children(prepared.coin.sidebar_overlay(accent))
            .children(prepared.hint(Reaction::Coin, offset))
            .into_any_element();
        let folders_open = matches!(self.video_panel_at(site), Some(Panel::Folders(_)));
        let hover = cx.theme().tokens.button_hover;
        let pressed = cx.theme().tokens.button_active;
        let fav_button = self
            .sidebar_reaction_button(
                &prepared.favorite,
                prepared.favorites,
                prepared.show_tooltip(Reaction::Favorite),
                cx,
            )
            .toggled(self.relation().is_some_and(|relation| relation.favorited))
            .aria_expanded(folders_open)
            .on_click(cx.listener(move |view, event: &gpui_kit::ClickEvent, window, cx| {
                if matches!(view.video_panel_at(site), Some(Panel::Folders(_))) {
                    view.dismiss_video_panel(window, cx);
                    return;
                }
                view.favorite_video(PanelOrigin::new(site), window, cx);
                if !view.tools.panel_open() {
                    focus_after_pointer(event, &view.focus, window, cx);
                }
            }));
        let folders_trigger = self.video_prefs.quick_favorite.then(|| {
            SurfaceButton::new("sidebar-choose-folders")
                .absolute()
                .top(px(4.))
                .right(px(2.))
                .size(px(14.))
                .rounded(px(4.))
                .text_color(rgb(palette.muted))
                .opacity(if folders_open { 1. } else { 0.72 })
                .when(folders_open, |arrow| arrow.text_color(accent))
                .hover(move |style| style.opacity(1.).bg(hover))
                .active(move |style| style.opacity(1.).bg(pressed))
                .focus_visible(move |style| style.opacity(1.).bg(pressed).text_color(accent))
                .child(video_icon(
                    if folders_open {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    },
                    10.,
                ))
                .accessibility_label("选择收藏夹")
                .aria_expanded(folders_open)
                .when(!folders_open, |arrow| {
                    arrow.managed_tooltip(|window, cx| Tooltip::new("选择收藏夹").build(window, cx))
                })
                .disabled(self.video_busy())
                .track_focus(&buttons.folders)
                .on_click(cx.listener(move |view, event, window, cx| {
                    if matches!(view.video_panel_at(site), Some(Panel::Folders(_))) {
                        view.dismiss_video_panel(window, cx);
                    } else {
                        view.open_video_folders(PanelOrigin::new(site), window, cx);
                        if !view.tools.panel_open() {
                            focus_after_pointer(event, &view.focus, window, cx);
                        }
                    }
                }))
        });
        let fav_tile = div()
            .id("sidebar-favorite-tile")
            .flex_1()
            .min_w_0()
            .relative()
            .child(fav_button)
            .children(folders_trigger)
            .children(self.folders_popover(site, cx))
            .children(prepared.favorite.sidebar_overlay(accent))
            .children(prepared.hint(Reaction::Favorite, offset))
            .into_any_element();
        Some(([like_tile, coin_tile, fav_tile], prepared.animate))
    }

    fn styled_reaction_button(
        &self,
        site: ActionSite,
        visual: &ReactionVisual,
        count: Option<u64>,
        show_tooltip: bool,
        cx: &Context<Self>,
        layout: impl FnOnce(Button, AnyElement, ui::Palette, Hsla) -> Button,
    ) -> Button {
        let reaction = visual.reaction;
        let id = match (site, reaction) {
            (ActionSite::Sidebar, Reaction::Like) => "sidebar-video-like",
            (ActionSite::Sidebar, Reaction::Coin) => "sidebar-video-coin",
            (ActionSite::Sidebar, Reaction::Favorite) => "sidebar-video-favorite",
            _ => reaction.id(),
        };
        let shortcut = match reaction {
            Reaction::Like => Shortcut::Like,
            Reaction::Coin => Shortcut::Coin,
            Reaction::Favorite => Shortcut::Favorite,
        };
        let label = reaction.label();
        let palette = site.palette(self);
        let accent: Hsla = rgb(palette.accent).into();
        let hover = cx.theme().tokens.button_hover;
        let tint = visual.tint();
        let color = visual.foreground(palette.ink, accent);
        let accessible_label = count
            .map_or_else(|| label.to_owned(), |count| format!("{label} {}", ui::grouped_count(count)));
        let coin_at_limit = reaction == Reaction::Coin && self.coins_at_limit();
        let tooltip = match reaction {
            Reaction::Like => format!("{accessible_label} · 长按三连"),
            Reaction::Coin if coin_at_limit && site != ActionSite::Video => {
                format!("{accessible_label} · {}", coin_limit_label())
            }
            Reaction::Coin if coin_at_limit => coin_limit_label(),
            _ => accessible_label.clone(),
        };
        let tense = visual.charging.map_or(0., |frame| frame.tense);
        let icon = self.shortcut_hints.icon(
            shortcut,
            visual.effect.artwork(reaction, visual.selected, tense),
            ICON_SIZE,
            cx,
        );
        let style = ButtonCustomVariant::new(cx).foreground(color);
        let style = if site == ActionSite::Sidebar {
            style
        } else {
            style
                .color(accent.opacity(0.6 * tint))
                .hover(hover.blend(accent.opacity(0.12 * tint)))
                .active(cx.theme().tokens.button_active.blend(accent.opacity(0.12 * tint)))
        };
        let button = Button::new(id)
            .small()
            .rounded(px(RADIUS))
            .custom(style)
            .when(show_tooltip, |button| match self.shortcut_label(shortcut, cx) {
                Some(key) => button.tooltip(format!("{tooltip}  [{key}]")),
                None => button.tooltip(tooltip),
            })
            .accessibility_label(accessible_label);
        layout(button, icon, palette, accent).when(self.video_busy() && !coin_at_limit, |button| {
            button
                .disabled(true)
                .text_color(color)
                .when(site != ActionSite::Sidebar, |button| button.bg(accent.opacity(0.12 * tint)))
        })
    }

    fn sidebar_reaction_button(
        &self,
        visual: &ReactionVisual,
        count: Option<u64>,
        show_tooltip: bool,
        cx: &Context<Self>,
    ) -> Button {
        let label = visual.reaction.label();
        self.styled_reaction_button(
            ActionSite::Sidebar,
            visual,
            count,
            show_tooltip,
            cx,
            |button, icon, palette, accent| {
                let buttons = self.action_buttons(ActionSite::Sidebar, cx);
                let focus = match visual.reaction {
                    Reaction::Like => &buttons.like,
                    Reaction::Coin => &buttons.coin,
                    Reaction::Favorite => &buttons.favorite,
                };
                let color = visual.foreground(palette.muted, accent);
                let caption = count.map_or_else(
                    || div().text_color(color).truncate().child(label),
                    |count| reaction_count(count, &visual.effect, color, accent),
                );
                sidebar_action_button(button, focus, palette, icon, caption)
            },
        )
    }

    fn reaction_button(
        &self,
        site: ActionSite,
        visual: &ReactionVisual,
        count: Option<u64>,
        compact: bool,
        show_tooltip: bool,
        cx: &Context<Self>,
    ) -> Button {
        let label = visual.reaction.label();
        let fullscreen = site == ActionSite::Fullscreen;
        self.styled_reaction_button(site, visual, count, show_tooltip, cx, |button, icon, _, accent| {
            button
                .h(px(BUTTON_HEIGHT))
                .px(px(BUTTON_PAD))
                .flex_none()
                .child(icon)
                .when(!compact || (!fullscreen && count.is_none()), |button| button.child(label))
                .when(!compact || !fullscreen, |button| {
                    button.children(count.map(|count| {
                        reaction_count(count, &visual.effect, rgb(self.palette.muted).into(), accent)
                            .when(self.palette.has_wallpaper(), |count| {
                                count.font_weight(gpui_kit::FontWeight::MEDIUM)
                            })
                    }))
                })
        })
    }

    fn favorite_buttons(
        &self,
        site: ActionSite,
        visual: &ReactionVisual,
        count: Option<u64>,
        compact: bool,
        show_tooltip: bool,
        cx: &Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let buttons = self.action_buttons(site, cx);
        let open = matches!(self.video_panel_at(site), Some(Panel::Folders(_)));
        let accent: Hsla = rgb(self.palette.accent).into();
        let hover = cx.theme().tokens.button_hover;
        let pressed = cx.theme().tokens.button_active;
        let favorite = self
            .reaction_button(site, visual, count, compact, show_tooltip, cx)
            .when(site == ActionSite::Video, |button| {
                button.rounded_tr(px(0.)).rounded_br(px(0.))
            })
            .toggled(self.relation().is_some_and(|relation| relation.favorited))
            .when(site == ActionSite::Fullscreen, |button| button.aria_expanded(open))
            .track_focus(&buttons.favorite)
            .on_click(cx.listener(move |view, event: &gpui_kit::ClickEvent, window, cx| {
                if site == ActionSite::Fullscreen
                    && matches!(view.video_panel_at(site), Some(Panel::Folders(_)))
                {
                    view.dismiss_video_panel(window, cx);
                    return;
                }
                view.favorite_video(PanelOrigin::new(site), window, cx);
                if !view.tools.panel_open() {
                    focus_after_pointer(event, &view.focus, window, cx);
                }
            }));
        if site == ActionSite::Fullscreen {
            return div()
                .id("fullscreen-video-favorite")
                .relative()
                .flex_none()
                .child(favorite)
                .children(self.folders_popover(site, cx))
                .children(visual.overlay(accent));
        }
        let arrow = SurfaceButton::new("choose-folders")
            .h(px(BUTTON_HEIGHT))
            .w(px(24.))
            .rounded_tr(px(RADIUS))
            .rounded_br(px(RADIUS))
            .flex_none()
            .text_color(cx.theme().secondary_foreground)
            .when(visual.selected, |arrow| arrow.bg(accent.opacity(0.12)).text_color(accent))
            .when(open, |arrow| arrow.bg(hover))
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .focus_visible(move |style| style.bg(pressed).text_color(accent))
            .child(video_icon(if open { "chevron-up" } else { "chevron-down" }, 14.))
            .accessibility_label("选择收藏夹")
            .aria_expanded(open)
            .when(!open, |arrow| {
                arrow.managed_tooltip(|window, cx| Tooltip::new("选择收藏夹").build(window, cx))
            })
            .disabled(self.video_busy())
            .track_focus(&buttons.folders)
            .on_click(cx.listener(move |view, event, window, cx| {
                if matches!(view.video_panel_at(site), Some(Panel::Folders(_))) {
                    view.dismiss_video_panel(window, cx);
                } else {
                    view.open_video_folders(PanelOrigin::new(site), window, cx);
                    if !view.tools.panel_open() {
                        focus_after_pointer(event, &view.focus, window, cx);
                    }
                }
            }));
        div()
            .id("video-favorite-split")
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .rounded(px(RADIUS))
            .when(open, |split| split.bg(hover.opacity(0.5)))
            .child(favorite)
            .child(div().h(px(14.)).w(px(1.)).flex_none().bg(self.palette.panel_border()))
            .child(arrow)
            .children(self.folders_popover(site, cx))
            .children(visual.overlay(accent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triple_activation_keeps_icons_and_captions_in_the_same_accent() {
        let triple = Relation {
            vote: Vote::Like,
            coins: 2,
            favorited: true,
            ..Default::default()
        };
        for reaction in [Reaction::Like, Reaction::Coin, Reaction::Favorite] {
            for page in [ui::Palette::LIGHT, ui::Palette::DARK] {
                for palette in [page, page.player()] {
                    let accent = rgb(palette.accent).into();
                    let mut visual = ReactionVisual {
                        reaction,
                        selected: reaction.selected(triple),
                        charging: None,
                        effect: EffectFrame::default(),
                    };
                    assert_eq!(visual.foreground(palette.ink, accent), accent);
                    assert_eq!(visual.foreground(palette.muted, accent), accent);
                    visual.selected = false;
                    assert_eq!(visual.foreground(palette.muted, accent), Hsla::from(rgb(palette.muted)));
                }
            }
        }
    }
}
