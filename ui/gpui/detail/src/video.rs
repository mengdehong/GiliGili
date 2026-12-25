mod actions;
mod finished;
mod panels;

use ui_core::network::{Priority, ReadExecutor};
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use app_core::{
    Application, RequestError, VideoCard, VideoDetail,
    links::{Bvid, SpaceLink, VideoLink},
    video::{Tag, VideoTarget},
};
use chrono::{DateTime, Local};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, AvailableSpace, ClipboardItem, Context, Div, FocusHandle,
    FontWeight, Task, Window,
    component::{
        ActiveTheme, Disableable, Icon, WindowExt,
        button::{Button, ButtonVariants},
    },
    div, size,
    prelude::*,
    px, rgb,
};

use ui_core::{
    accounts::VideoIdentity,
    actions::OpenSpace,
    preferences::feed::Filters,
    snapshot::Load,
    design::{ActionLeading, VideoActionLayout},
    shortcuts::Shortcut,
};
use ui_kit::ui::{
    self,
    player::shell::{details_chevron, details_drawer},
};

use super::{DetailView, OpenRelated, Playback, SearchText, join_metadata};
use actions::{ActionState, Change};
pub(super) use panels::PanelOrigin;
use panels::{Panel, PanelLayout};

use ui_kit::ui::nsh_host::{self, Surface, Widget};
use ui_nsh_widgets::detail as widgets;

#[derive(PartialEq)]
pub(super) enum Face {
    Title(String, f32),
    Metadata(String, Option<String>),
    Identifier(String, bool),
    Loading(Option<String>, bool, nsh_core::Rgba),
    Season(Vec<String>),
    Episode(widgets::Episode),
    Coin(widgets::CoinChoice, u8),
    Tab(String, bool),
    Badge(&'static str),
    Creator(String, &'static str),
    Label(String, ui_nsh_widgets::tokens::Tone),
    Reaction(widgets::ReactionFace),
}

impl Widget for Face {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let s = nsh_host::desktop_scale();
        match self {
            Self::Title(title, size) => widgets::heading(title.clone(), size * s),
            Self::Loading(owner, inline, fill) => widgets::loading(owner.clone(), *inline, s, *fill),
            Self::Identifier(label, copied) => {
                widgets::identifier(label.clone(), 11. * s, true, *copied)
            }
            Self::Metadata(line, warning) => widgets::metadata(line.clone(), warning.clone(), 13. * s),
            Self::Season(items) => widgets::season_info(items, s),
            Self::Episode(item) => item.render(s),
            Self::Coin(choice, count) => choice.render(*count, s),
            Self::Tab(label, selected) => {
                let selected = *selected;
                widgets::sidebar_tab(label.clone(), move || selected, 13. * s).h(px(24. * s))
            }
            Self::Badge(label) => widgets::offline_badge(label, s),
            Self::Creator(name, role) => {
                widgets::creator(name.clone(), nsh_host::slot(0).size_full(), 28., 14. * s, Some(role))
            }
            Self::Reaction(face) => face.render(s, nsh_host::slot(0).size_full()),
            Self::Label(label, tone) => widgets::action_label(label.clone(), *tone, s),
        }
    }
}

impl Face {
    pub(super) fn surface(self, id: impl Into<gpui::ElementId>, palette: ui::Palette) -> Surface<Self> {
        Surface {
            id: id.into(),
            palette,
            model: self,
            slots: Vec::new(),
        }
    }
    pub(super) fn fitted(self, id: impl Into<gpui::ElementId>, palette: ui::Palette) -> Fitted {
        Fitted(self.surface(id, palette))
    }
}

#[derive(IntoElement)]
pub(super) struct Fitted(Surface<Face>);

impl gpui_kit::RenderOnce for Fitted {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let scale = ui::scale(window);
        let mut sample_text = String::new();
        let (sample, font, padding) = match &self.0.model {
            Face::Tab(v, _) | Face::Label(v, _) => (v.as_str(), 13., 3. * scale),
            Face::Reaction(face) => {
                let mut gap = 0.;
                if !face.compact {
                    sample_text.push_str(face.kind.action().info().1);
                    gap += 4.;
                }
                if let Some(count) = &face.count {
                    sample_text.push_str(count);
                    gap += 4.;
                }
                (sample_text.as_str(), 13., 18. + (gap + 1.) * scale)
            }
            Face::Identifier(v, copied) => {
                (v.as_str(), 11., if *copied { 5. } else { 17. * scale + 6. })
            }
            Face::Badge(v) => (*v, 12., 34. * scale),
            Face::Creator(v, role) => {
                (v.as_str(), 14., 36. + (role.chars().count() as f32 * 12. + 18.) * scale)
            }
            _ => return div().w_full().child(self.0),
        };
        let mut font_style = window.text_style().font();
        font_style.weight = FontWeight::MEDIUM;
        let run = gpui_kit::TextRun {
            len: sample.len(),
            font: font_style,
            ..Default::default()
        };
        let width = window
            .text_system()
            .shape_line(sample.to_owned().into(), px(font * scale), &[run], None)
            .width;
        div().w(width + px(padding)).min_w_0().max_w_full().child(self.0)
    }
}

pub(super) fn tab_button(
    id: impl Into<gpui::ElementId>,
    title: impl Into<String>,
    selected: bool,
    palette: ui::Palette,
) -> Button {
    let title = title.into();
    ui::chip(id, "", false, palette)
        .h(ui::rem(26.))
        .py_0()
        .aria_selected(selected)
        .accessibility_label(title.clone())
        .child(Face::Tab(title, selected).fitted("detail-tab", palette))
}

#[derive(PartialEq)]
struct ActionBar {
    inline: bool,
    owner: bool,
    reactions: bool,
    sizes: Vec<gpui::Size<gpui::Pixels>>,
}

pub(super) fn measure_controls(
    items: &mut [AnyElement],
    window: &mut Window,
    cx: &mut App,
) -> Vec<gpui::Size<gpui::Pixels>> {
    let available = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
    items
        .iter_mut()
        .enumerate()
        .map(|(i, item)| {
            window.with_element_namespace(("desktop-slot", i), |window| {
                item.layout_as_root(available, window, cx)
            })
        })
        .collect()
}

impl Widget for ActionBar {
    fn measure_slots(&mut self, items: &mut [AnyElement], window: &mut Window, cx: &mut App) {
        self.sizes = measure_controls(items, window, cx);
    }

    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        let s = nsh_host::desktop_scale();
        let mut items = self.sizes.iter().enumerate();
        let owner = if self.owner {
            items
                .next()
                .map(|(i, size)| view().h(px(size.height.into())).child(nsh_host::slot(i).size_full()))
        } else {
            None
        };
        let mut items = items.map(|(i, size)| {
            view()
                .w(px(size.width.into()))
                .max_w_full()
                .h(px(size.height.into()))
                .flex_none()
                .child(nsh_host::slot(i).size_full())
        });
        let reactions = if self.reactions { items.next() } else { None };
        widgets::action_bar(owner, reactions, items, self.inline, s)
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum InlineContent {
    Story {
        cid: NonZeroU64,
        question: usize,
        panel: widgets::ChoicePanel,
    },
    Staff(Vec<(String, Option<NonZeroU64>)>),
    Tags(Vec<String>, bool),
}

#[derive(IntoElement)]
pub(super) struct InlinePanel {
    pub(super) content: InlineContent,
    pub(super) owner: gpui::WeakEntity<DetailView>,
    pub(super) palette: ui::Palette,
    pub(super) remaining: Option<u64>,
}

mod inline {
    use super::{DetailView, InlineContent, InlinePanel, nsh_host};
    use gpui::{App, AppContext, Entity, Focusable, IntoElement, WeakEntity, Window};
    use nsh_core::JsonValue;
    use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
    use std::{rc::Rc, sync::Arc};
    use ui_nsh_widgets::detail as widgets;

    const COMMAND: &str = "detail-activate";
    const TIMER: &str = "detail-remaining";

    struct Dispatch(WeakEntity<DetailView>, Arc<InlineContent>);

    impl NativeComponent for Dispatch {
        fn takes_pointer(&self) -> bool {
            false
        }
        fn set_prop(&mut self, _: &str, _: Option<&JsonValue>, _: &mut Window, _: &mut App) {}
        fn command(&mut self, name: &str, args: &JsonValue, window: &mut Window, cx: &mut App) {
            let Some(index) = args
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .filter(|_| name == COMMAND)
            else {
                return;
            };
            let _ = self.0.update(cx, |view, cx| match self.1.as_ref() {
                InlineContent::Story { cid, question, .. }
                    if view.interaction.active_cid() == Some(*cid) =>
                {
                    view.choose_interaction(*question, index, window, cx)
                }
                InlineContent::Staff(staff) => {
                    if let Some((_, Some(mid))) = staff.get(index) {
                        window.dispatch_action(
                            Box::new(super::OpenSpace(super::SpaceLink::home(*mid))),
                            cx,
                        );
                    }
                }
                InlineContent::Tags(tags, _) => {
                    if let Some(name) = tags.get(index) {
                        cx.emit(super::SearchText(name.clone()));
                    }
                }
                _ => {}
            });
        }
    }

    struct Data(Arc<InlineContent>, Option<u64>, Vec<f32>);

    mod root {
        use super::{COMMAND, TIMER, Data, InlineContent, nsh_host, widgets};
        use nsh_core::{JsonValue, prelude::*};
        #[component]
        pub(super) fn Inline() -> impl IntoElement {
            let style = nsh_host::provide_desktop_theme();
            let Some(data) = engine_context::<Data>() else {
                return view();
            };
            let target = element_ref();
            let send = move |i: usize| target.command(COMMAND, JsonValue::from(i));
            let s = nsh_host::desktop_scale();
            let body = match data.0.as_ref() {
                InlineContent::Story { panel, .. } => {
                    let timer = signal(data.1);
                    on_host_event(TIMER, move |v| timer.set(v.as_u64()));
                    panel.controls(style, timer, send)
                }
                InlineContent::Staff(staff) => widgets::staff_strip(
                    staff.iter().map(|(name, mid)| (name.clone(), mid.is_some())),
                    s,
                    send,
                ),
                InlineContent::Tags(tags, _) => widgets::tags(tags.clone(), data.2.clone(), s, send),
            };
            view()
                .w_full()
                .flex_none()
                .child(body)
                .child(native(COMMAND).element_ref(&target).absolute().size(px(1.)))
        }
    }

    struct Mounted {
        data: Arc<InlineContent>,
        remaining: Option<u64>,
        scale: f32,
        font: gpui::Font,
        density: f32,
        theme: nsh_host::DesktopTheme,
        app: Entity<AppView>,
    }

    impl gpui::RenderOnce for InlinePanel {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            let scale = super::ui::scale(window);
            let font = window.text_style().font();
            let density = window.scale_factor();
            let key = match self.content {
                InlineContent::Story { .. } => "interactive",
                InlineContent::Staff(_) => "staff",
                InlineContent::Tags(..) => "tags",
            };
            window.with_global_id((key, self.owner.entity_id()).into(), |id, window| {
                window.with_element_state(id, |previous: Option<Mounted>, window| {
                    if let Some(mut old) = previous.filter(|old| {
                        old.data.as_ref() == &self.content
                            && old.scale == scale
                            && old.font == font
                            && old.density == density
                            && old.theme.sync(&old.app, self.palette, scale, cx).is_ok()
                    }) && (old.remaining == self.remaining
                        || old
                            .app
                            .read(cx)
                            .send_host_event_now(
                                TIMER,
                                self.remaining.map_or(JsonValue::Null, JsonValue::from),
                            )
                            .is_ok())
                    {
                        old.remaining = self.remaining;
                        return (old.app.clone(), old);
                    }
                    let widths = if let InlineContent::Tags(tags, true) = &self.content {
                        tags.iter()
                            .take(10)
                            .map(|label| {
                                let label = format!("# {label}");
                                let run = gpui::TextRun {
                                    len: label.len(),
                                    font: font.clone(),
                                    ..Default::default()
                                };
                                f32::from(
                                    window
                                        .text_system()
                                        .shape_line(label.into(), gpui::px(13. * scale), &[run], None)
                                        .width,
                                ) + 24. * scale
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let data = Arc::new(self.content);
                    let theme = nsh_host::DesktopTheme::new(self.palette, scale);
                    let app = cx.new(|cx| {
                        let options = AppOptions {
                            context: nsh_core::element::EngineContext::default().with(Data(
                                data.clone(),
                                self.remaining,
                                widths,
                            )),
                            cache: CacheOptions::off(),
                            transparent: true,
                            ..Default::default()
                        };
                        let app = theme.view(options, window, cx).fit_content_height(window);
                        let owner = self.owner;
                        let data = data.clone();
                        let interactive = match data.as_ref() {
                            InlineContent::Story { panel, .. } => {
                                !panel.choices.is_empty() || panel.retry.is_some()
                            }
                            InlineContent::Staff(items) => items.iter().any(|(_, id)| id.is_some()),
                            InlineContent::Tags(items, _) => !items.is_empty(),
                        };
                        let _ = app.focus_handle(cx).tab_stop(interactive);
                        app.register_component(
                            COMMAND,
                            Rc::new(move |_| Box::new(Dispatch(owner.clone(), data.clone()))),
                        );
                        app.on_error(|_| eprintln!("详情控件渲染失败"));
                        app.load(nsh_platform_gpui::App::Rust(Root::of::<root::Inline>()));
                        app
                    });
                    (
                        app.clone(),
                        Mounted {
                            data,
                            remaining: self.remaining,
                            scale,
                            font,
                            density,
                            theme,
                            app,
                        },
                    )
                })
            })
        }
    }
    #[test]
    fn tag_click_crosses_the_host_bridge_with_the_displayed_index() {
        use gpui::{ParentElement, Styled, div, point, px};
        use gpui_kit::{TestAppContext, TestDispatcher};
        use std::cell::Cell;

        struct Probe(Rc<Cell<Option<u64>>>);
        impl NativeComponent for Probe {
            fn takes_pointer(&self) -> bool {
                false
            }
            fn set_prop(&mut self, _: &str, _: Option<&JsonValue>, _: &mut Window, _: &mut App) {}
            fn command(&mut self, name: &str, args: &JsonValue, _: &mut Window, _: &mut App) {
                if name == COMMAND {
                    self.0.set(args.as_u64());
                }
            }
        }
        struct Page(Entity<AppView>);
        impl gpui::Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div().w(px(300.)).child(self.0.clone())
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let received = Rc::new(Cell::new(None));
        let sink = received.clone();
        let (_page, cx) = app.add_window_view(move |window, cx| {
            Page(cx.new(|cx| {
                let data = Arc::new(InlineContent::Tags(vec!["音乐".into(), "创作".into()], false));
                let options = AppOptions {
                    context: nsh_core::element::EngineContext::default().with(Data(
                        data,
                        None,
                        Vec::new(),
                    )),
                    transparent: true,
                    cache: CacheOptions::off(),
                    ..Default::default()
                };
                let host = nsh_host::DesktopTheme::new(super::ui::Palette::LIGHT, 1.)
                    .view(options, window, cx)
                    .fit_content_height(window);
                host.register_component(COMMAND, Rc::new(move |_| Box::new(Probe(sink.clone()))));
                host.load(nsh_platform_gpui::App::Rust(Root::of::<root::Inline>()));
                host
            }))
        });
        cx.run_until_parked();
        let at = point(px(17.), px(13.));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.simulate_mouse_move(at, None, Default::default());
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert_eq!(received.get(), Some(0));
    }
}

pub(super) fn related_videos(
    api: &Application,
    bvid: &Bvid,
    identity: ui_core::feed::BrowseIdentity,
    filters: &Filters,
    local: &BTreeMap<NonZeroU64, String>,
) -> Result<Vec<VideoCard>, RequestError> {
    Ok(identity
        .reader(api)?
        .related(api, bvid, filters, local)?
        .into_iter()
        .filter_map(|card| card.preview())
        .collect())
}

const ONLINE_VIEWERS_REFRESH: Duration = Duration::from_secs(30);

fn video_metadata_text(
    published: Option<String>,
    views: Option<u64>,
    danmaku: Option<u64>,
    part: Option<String>,
) -> Option<String> {
    join_metadata([
        published,
        views.map(|count| format!("{} 播放", ui::abbreviated_count(count))),
        danmaku.map(|count| format!("{} 弹幕", ui::grouped_count(count))),
        part,
    ])
}

struct OnlineViewers {
    cid: NonZeroU64,
    total: Option<String>,
    _refresh: Task<()>,
}

pub(super) struct RelatedVideos {
    pub(super) cards: Vec<VideoCard>,
}

impl RelatedVideos {
    fn new(cards: Vec<VideoCard>) -> Self {
        Self { cards }
    }
}

#[derive(Default)]
pub(super) struct VideoTools {
    pub(super) load_secondary_content: bool,
    online_viewers: Option<OnlineViewers>,
    tags: Option<Load<Vec<Tag>>>,
    tags_request: Option<Task<()>>,
    panel: Option<Panel>,
    panel_origin: Option<PanelOrigin>,
    panel_focus: OnceCell<FocusHandle>,
    panel_close: OnceCell<FocusHandle>,
    action_buttons: OnceCell<ActionButtons>,
    fullscreen_buttons: OnceCell<ActionButtons>,
    action_layout: Rc<Cell<Option<PanelLayout>>>,
    panel_request: Option<Task<()>>,
    folder_create_request: Option<Task<()>>,
    panel_revision: usize,
    cover_request: Option<Task<()>>,
    copied_id: Option<&'static str>,
    copy_feedback: Option<Task<()>>,
    error: Option<String>,
    related: Option<Load<Arc<RelatedVideos>>>,
    related_focus: std::cell::RefCell<BTreeMap<(bool, String), FocusHandle>>,
    related_request: Option<Task<()>>,
    finished_recommendations_warmed: bool,
    actions: ActionState,
}

impl VideoTools {
    pub(super) fn history_related(&self) -> Option<Arc<RelatedVideos>> {
        match &self.related {
            Some(Load::Ready(related)) => Some(related.clone()),
            _ => None,
        }
    }

    pub(super) fn set_history_related(&mut self, related: Arc<RelatedVideos>) {
        self.related = Some(Load::Ready(related));
    }

    fn hide_related_creator(&mut self, creator: NonZeroU64) -> bool {
        let Some(Load::Ready(related)) = &mut self.related else {
            return false;
        };
        if !related.cards.iter().any(|card| card.owner_id == Some(creator)) {
            return false;
        }
        let cards = related
            .cards
            .iter()
            .filter(|card| card.owner_id != Some(creator))
            .cloned()
            .collect();
        *related = Arc::new(RelatedVideos::new(cards));
        self.finished_recommendations_warmed = false;
        true
    }

    pub(super) fn panel_open(&self) -> bool {
        self.panel.is_some()
    }

    pub(super) fn close_panel(&mut self) {
        self.panel_revision = self.panel_revision.wrapping_add(1);
        self.panel_request = None;
        self.panel = None;
        self.panel_origin = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionSite {
    Video,
    Fullscreen,
}

struct ActionButtons {
    more: FocusHandle,
    details: FocusHandle,
    share: FocusHandle,
    like: FocusHandle,
    coin: FocusHandle,
    favorite: FocusHandle,
    folders: FocusHandle,
}

impl DetailView {
    #[cfg(feature = "playback-test")]
    pub fn sampled_related_focus(
        &self,
        target: &crate::playback_test::RelatedTarget,
    ) -> Option<FocusHandle> {
        self.sampled_focus_at(target, matches!(target, crate::playback_test::RelatedTarget::Finished(_)))
    }

    #[cfg(feature = "playback-test")]
    pub fn sampled_player_related_focus(
        &self,
        target: &crate::playback_test::RelatedTarget,
    ) -> Option<FocusHandle> {
        self.sampled_focus_at(target, true)
    }

    #[cfg(feature = "playback-test")]
    fn sampled_focus_at(
        &self,
        target: &crate::playback_test::RelatedTarget,
        player: bool,
    ) -> Option<FocusHandle> {
        use crate::playback_test::RelatedTarget;
        let id = match target {
            RelatedTarget::Video(id) => format!("related-{id}"),
            RelatedTarget::Season(id) => format!("related-season-{id}"),
            RelatedTarget::Finished(id) => format!("after-play-{id}"),
        };
        self.tools.related_focus.borrow().get(&(player, id)).cloned()
    }

    #[cfg(feature = "playback-test")]
    pub fn sample_related_state(
        &mut self,
        state: crate::playback_test::RelatedState,
        cx: &mut Context<Self>,
    ) {
        use crate::{pgc::SeasonRecommendations, playback_test::RelatedState};
        let error = || match state {
            RelatedState::Restricted => RequestError::PermissionDenied,
            _ => RequestError::Retryable(
                "加载相关推荐时网络连接中断。请检查当前设备的网络连接，恢复连接后再点击下方的重试按钮。"
                    .into(),
            ),
        };
        if let Some(season) = self.mode.season_mut() {
            season.recommendations = match state {
                RelatedState::Loading => SeasonRecommendations::Loading { _task: Task::ready(()) },
                RelatedState::Empty => SeasonRecommendations::Ready { cards: Arc::from([]) },
                _ => SeasonRecommendations::Failed(error()),
            };
        } else {
            self.tools.related = Some(match state {
                RelatedState::Loading => Load::Loading,
                RelatedState::Empty => Load::Ready(Arc::new(RelatedVideos::new(Vec::new()))),
                _ => Load::Failed(error()),
            });
        }
        cx.notify();
    }

    fn action_buttons(&self, site: ActionSite, cx: &App) -> &ActionButtons {
        let buttons = match site {
            ActionSite::Video => &self.tools.action_buttons,
            ActionSite::Fullscreen => &self.tools.fullscreen_buttons,
        };
        buttons.get_or_init(|| ActionButtons {
            more: cx.focus_handle(),
            details: cx.focus_handle(),
            share: cx.focus_handle(),
            like: cx.focus_handle(),
            coin: cx.focus_handle(),
            favorite: cx.focus_handle(),
            folders: cx.focus_handle(),
        })
    }

    pub(super) fn shortcut_panel_origin(&self, window: &Window) -> PanelOrigin {
        let site = if self.is_player_fullscreen(window) {
            ActionSite::Fullscreen
        } else {
            ActionSite::Video
        };
        PanelOrigin::new(site)
    }

    fn video(&self) -> Option<&VideoDetail> {
        match &self.detail {
            Load::Ready(video) if self.playback_kind().is_online() => Some(&video.detail),
            _ => None,
        }
    }

    pub(super) fn owner_profile_available(&self) -> bool {
        self.video().and_then(|video| video.owner_id).is_some()
    }

    pub(super) fn open_owner_profile(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mid) = self.video().and_then(|video| video.owner_id) else {
            return false;
        };
        window.dispatch_action(Box::new(OpenSpace(SpaceLink::home(mid))), cx);
        true
    }

    pub(super) fn owner_follow_shortcut_available(&self) -> bool {
        self.video()
            .and_then(|video| video.owner_id)
            .is_some_and(|owner| self.can_follow_owner(owner))
            && !self.owner_follow_pending()
    }

    pub(super) fn video_details_available(&self) -> bool {
        self.video().is_some()
    }

    pub(super) fn toggle_video_details(
        &mut self,
        origin: PanelOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.video_panel_at(ActionSite::Video), Some(Panel::Details)) {
            self.dismiss_video_panel(window, cx);
            false
        } else {
            self.show_video_panel(Panel::Details, Some(origin), window, cx);
            true
        }
    }

    fn video_target(&self) -> Option<VideoTarget> {
        if !self.playback_kind().supports_video_actions() {
            return None;
        }
        self.video()?.target()
    }

    pub(super) fn video_preview_byline(&self, logical_width: f32, cx: &Context<Self>) -> Option<Div> {
        if self.playback_kind() != super::PlaybackKind::Vod || !matches!(self.detail, Load::Loading) {
            return None;
        }
        let fill: gpui::Rgba = cx.theme().skeleton.into();
        let layout = VideoActionLayout::new(logical_width, Some(ActionLeading::Owner));
        let owner = self
            .card
            .as_ref()
            .filter(|card| !card.owner.is_empty())
            .map(|c| c.owner.clone());
        Some(
            div().w_full().child(
                Face::Loading(
                    owner,
                    layout.inline,
                    nsh_core::Rgba { r: fill.r, g: fill.g, b: fill.b, a: fill.a },
                )
                .surface("loading-byline", self.palette),
            ),
        )
    }

    pub(super) fn video_actions(
        &self,
        logical_width: f32,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        let video = self.video()?;
        let site = ActionSite::Video;
        let action_buttons = self.action_buttons(site, cx);
        let details_open = matches!(self.video_panel_at(site), Some(Panel::Details));
        let (leading, kind) = match self.mode.season() {
            Some(season) => (
                self.season_byline(cx),
                if season.is_course() {
                    ActionLeading::Instructor
                } else {
                    ActionLeading::Season
                },
            ),
            None => (self.video_byline(video, cx), ActionLeading::Owner),
        };
        let layout = VideoActionLayout::new(logical_width, leading.as_ref().map(|_| kind));
        let details = Button::new("video-info")
            .ghost()
            .h(px(32.))
            .rounded(px(16.))
            .px_2()
            .text_sm()
            .child(
                Face::Label("详情".into(), ui_nsh_widgets::tokens::INK)
                    .fitted("details-caption", self.palette),
            )
            .accessibility_label(if details_open { "收起详情" } else { "详情" })
            .aria_expanded(details_open)
            .child(self.shortcut_hints.icon(
                Shortcut::VideoDetails,
                details_chevron(details_open),
                14.,
                cx,
            ))
            .track_focus(&action_buttons.details)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.toggle_video_details(PanelOrigin::new(site), window, cx);
            }));
        let reactions = self.reaction_buttons(site, layout.compact, cx);
        let model = ActionBar {
            inline: layout.inline,
            owner: leading.is_some(),
            reactions: reactions.is_some(),
            sizes: Vec::new(),
        };
        let slots = leading
            .into_iter()
            .map(IntoElement::into_any_element)
            .chain(reactions.map(IntoElement::into_any_element))
            .chain(self.dislike_button(cx).map(IntoElement::into_any_element))
            .chain(self.download_button(cx).map(IntoElement::into_any_element))
            .chain([
                self.video_share_button(video, cx).into_any_element(),
                self.video_more_button(cx).into_any_element(),
                details.into_any_element(),
            ])
            .collect();
        let buttons = div().w_full().child(Surface {
            id: "video-action-bar".into(),
            palette: self.palette,
            model,
            slots,
        });
        Some(self.video_panel_region(buttons, self.video_metadata(video), cx))
    }

    pub(super) fn video_feedback(&self) -> Option<Div> {
        let notices = [self.season_feedback(), self.tools.error.as_deref()];
        notices.iter().any(Option::is_some).then(|| {
            div().flex().flex_col().gap_1().children(
                notices
                    .into_iter()
                    .flatten()
                    .map(|notice| self.video_caption(notice).text_color(rgb(self.palette.danger.ink))),
            )
        })
    }

    fn video_metadata(&self, video: &VideoDetail) -> Option<Div> {
        let text = match self.mode.season() {
            Some(_) => self.season_caption(),
            None => {
                let published = video
                    .published_at
                    .and_then(|unix| i64::try_from(unix).ok())
                    .and_then(|unix| DateTime::from_timestamp(unix, 0))
                    .map(|date| date.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string());
                let part = self.interaction.active_title().map(str::to_owned).or_else(|| {
                    self.selected_part()
                        .filter(|_| video.parts().len() > 1)
                        .map(|part| format!("第 {part} P"))
                });
                let stats = video.stats.as_ref();
                video_metadata_text(
                    published,
                    stats.and_then(|stats| stats.views),
                    stats.and_then(|stats| stats.danmaku),
                    part,
                )
            }
        };
        (text.is_some() || video.warning.is_some()).then(|| {
            div().w_full().child(
                Face::Metadata(text.unwrap_or_default(), video.warning.clone())
                    .surface("detail-stats", self.palette),
            )
        })
    }

    pub(super) fn video_owner_button(&self, role: &'static str, cx: &Context<Self>) -> Option<Button> {
        let video = self.video()?;
        (!video.owner.trim().is_empty()).then(|| {
            let mut author = Button::new("up-owner")
                .ghost()
                .min_w_0()
                .flex_shrink(1.)
                .overflow_hidden()
                .px_0()
                .h(px(32.))
                .rounded(px(16.))
                .accessibility_label(video.owner.clone())
                .child({
                    let avatar = if let Some(url) = &video.owner_avatar {
                        ui::avatar(self.tools.load_secondary_content.then_some(url)).into_any_element()
                    } else {
                        video_icon("user", 18.).into_any_element()
                    };
                    let mut creator =
                        Face::Creator(video.owner.clone(), role).fitted("detail-owner", self.palette);
                    creator.0.slots.push(
                        self.shortcut_hints
                            .icon(
                                Shortcut::OwnerProfile,
                                div()
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .bg(self.palette.subtle_fill())
                                    .child(avatar),
                                28.,
                                cx,
                            )
                            .into_any_element(),
                    );
                    creator
                });
            if video.owner_id.is_some() {
                author = author.on_click(cx.listener(|view, _, window, cx| {
                    view.open_owner_profile(window, cx);
                }));
            }
            author
        })
    }

    fn video_byline(&self, video: &VideoDetail, cx: &Context<Self>) -> Option<Div> {
        let owner = self.video_owner_button("UP 主", cx);
        let follow = video.owner_id.filter(|&owner| self.can_follow_owner(owner)).map(|_| {
            let following = self.owner_following();
            let busy = self.owner_follow_pending();
            ui::chip("follow-owner", "", following, self.palette)
                .flex_none()
                .accessibility_label(if following { "已关注" } else { "关注" })
                .when(!following, |button| button.primary())
                .child(
                    Face::Label(
                        if following {
                            "已关注".into()
                        } else {
                            "关注".into()
                        },
                        if following {
                            ui_nsh_widgets::tokens::ACCENT
                        } else {
                            ui_nsh_widgets::tokens::ON_ACCENT
                        },
                    )
                    .fitted("owner-follow-label", self.palette),
                )
                .disabled(busy)
                .rounded(px(12.))
                .toggled(following)
                .on_click(cx.listener(|view, event, window, cx| {
                    ui_kit::ui::player::input::focus_after_pointer(event, &view.focus, window, cx);
                    view.toggle_owner_follow(window, cx);
                }))
        });
        (owner.is_some() || follow.is_some()).then(|| {
            div().flex().min_w_0().items_center().gap_1().children(owner).children(
                follow.map(|button| self.shortcut_hints.beside(Shortcut::ToggleOwnerFollow, button, cx)),
            )
        })
    }

    fn video_details(&self, video: &VideoDetail, cx: &Context<Self>) -> Div {
        let mut ids = div()
            .flex()
            .items_center()
            .gap_1()
            .ml_auto()
            .child(self.copy_video_button("copy-bv", video.bvid.as_str(), video.bvid.as_str(), cx));
        if let Some(aid) = video.aid() {
            ids = ids.child(self.copy_video_button("copy-av", "av", &format!("av{aid}"), cx));
        }
        let viewers = self
            .tools
            .online_viewers
            .as_ref()
            .and_then(|viewers| viewers.total.as_ref());
        let shares = video.stats.as_ref().and_then(|stats| stats.shares);
        let meta = viewers
            .map(|total| format!("{total} 人在看"))
            .into_iter()
            .chain(shares.map(|count| format!("分享 {}", ui::grouped_count(count))))
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(Face::Title(self.playback_title(), 16.).surface("video-info-heading", self.palette))
            .children(self.season_metadata(cx))
            .child(self.description(video.description.trim(), cx))
            .when(!video.staff.is_empty(), |panel| {
                panel.child(InlinePanel {
                    content: InlineContent::Staff(
                        video
                            .staff
                            .iter()
                            .map(|staff| {
                                let label = if staff.role.is_empty() {
                                    staff.name.clone()
                                } else {
                                    format!("{} · {}", staff.role, staff.name)
                                };
                                (label, staff.mid)
                            })
                            .collect(),
                    ),
                    owner: cx.weak_entity(),
                    palette: self.palette,
                    remaining: None,
                })
            })
            .children(self.tools.tags.as_ref().map(|tags| {
                match tags {
                    Load::Loading => self.video_caption("正在读取标签…"),
                    Load::Failed(error) => {
                        button_row().child(self.video_caption(&error.to_string())).child(
                            self.video_button("retry-tags", "重试标签", false)
                                .on_click(cx.listener(|view, _, _, cx| view.load_video_tags(cx))),
                        )
                    }
                    Load::Ready(tags) => self.video_tags(tags, cx),
                }
            }))
            .child(
                button_row()
                    .border_t_1()
                    .border_color(self.palette.panel_border())
                    .when(self.is_anime(), |row| {
                        row.border_color(self.palette.panel_border().opacity(0.6))
                    })
                    .pt_2()
                    .children((!meta.is_empty()).then(|| self.video_caption(&meta)))
                    .child(ids),
            )
    }

    fn video_tags(&self, tags: &[Tag], cx: &Context<Self>) -> Div {
        div().w_full().child(InlinePanel {
            content: InlineContent::Tags(
                tags.iter().map(|tag| tag.name.clone()).collect(),
                self.is_anime(),
            ),
            owner: cx.weak_entity(),
            palette: self.palette,
            remaining: None,
        })
    }

    pub(super) fn browse_context_changed(&mut self, cx: &mut Context<Self>) {
        self.watched_context_changed(cx);
        self.next_episode = None;
        let recommendations = ui_core::feed::BrowseIdentity::recommendations(cx);
        let playback = ui_core::feed::BrowseIdentity::playback(cx);
        if self.recommendations != recommendations {
            let privacy_changed = self.recommendations.privacy_changed(recommendations);
            self.recommendations = recommendations;
            self.episode_queue.cancel_related();
            if !privacy_changed || !matches!(self.tools.related, Some(Load::Ready(_))) {
                self.reset_related_videos();
            }
        }
        if self.metadata_identity != playback {
            self.metadata_identity = playback;
            self.tools.online_viewers = None;
            self.tools.tags = None;
            self.tools.tags_request = None;
            if matches!(self.tools.panel, Some(Panel::Details)) {
                self.load_video_tags(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn sync_online_viewers(&mut self, visible: bool, cx: &mut Context<Self>) {
        let selection = match &self.detail {
            Load::Ready(video)
                if visible
                    && matches!(self.tools.panel, Some(Panel::Details))
                    && self.playback_kind().is_online() =>
            {
                self.interaction
                    .active_cid()
                    .or_else(|| video.start.as_ref().ok().map(|start| start.cid))
                    .map(|cid| (&video.detail.bvid, cid))
            }
            _ => None,
        };
        let Some((bvid, cid)) = selection else {
            self.tools.online_viewers = None;
            return;
        };
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        if self
            .tools
            .online_viewers
            .as_ref()
            .is_some_and(|viewers| viewers.cid == cid)
        {
            return;
        }

        let bvid = bvid.clone();
        let api = self.api.clone();
        self.tools.online_viewers = Some(OnlineViewers {
            cid,
            total: None,
            _refresh: cx.spawn(async move |view, cx| {
                let executor = cx.background_executor().clone();
                loop {
                    let request_bvid = bvid.clone();
                    let api = api.clone();
                    let result = executor
                        .spawn_read(Priority::Background, async move {
                            api.video_actions().video_online_total(
                                &request_bvid,
                                cid,
                                identity.cookie(&api)?.as_ref(),
                            )
                        })
                        .await;
                    match result {
                        Ok(total) => {
                            if view
                                .update(cx, |view, cx| {
                                    if let Some(viewers) = &mut view.tools.online_viewers
                                        && viewers.total.as_ref() != Some(&total)
                                    {
                                        viewers.total = Some(total);
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(error) => {
                            let reason = error.diagnostic();
                            eprintln!("读取 {bvid}（CID {cid}）的在看人数失败。{reason}。");
                        }
                    }
                    executor.timer(ONLINE_VIEWERS_REFRESH).await;
                }
            }),
        });
    }

    fn load_video_tags(&mut self, cx: &mut Context<Self>) {
        let Some(bvid) = self.video().map(|video| video.bvid.clone()) else {
            return;
        };
        self.tools.tags = Some(Load::Loading);
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        self.tools.tags_request = Some(cx.spawn(async move |view, cx| {
            let tags = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    api.video_actions().video_tags(&bvid, identity.cookie(&api)?.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.tools.tags = Some(tags.into());
                view.tools.tags_request = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy_video_button(
        &self,
        id: &'static str,
        label: &str,
        value: &str,
        cx: &Context<Self>,
    ) -> Button {
        let copied = self.tools.copied_id == Some(id);
        let value = value.to_owned();
        Button::new(id)
            .ghost()
            .h(px(26.))
            .px_1p5()
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .tooltip(format!("复制 {value}"))
            .accessibility_label(format!("复制 {value}"))
            .child(
                Face::Identifier(
                    if copied {
                        ui_kit::ui::feedback::COPIED_LABEL.to_owned()
                    } else {
                        label.to_owned()
                    },
                    copied,
                )
                .fitted("identifier", self.palette),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                view.tools.copied_id = Some(id);
                view.tools.copy_feedback = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(Duration::from_millis(950)).await;
                    let _ = view.update(cx, |view, cx| {
                        view.tools.copied_id = None;
                        view.tools.copy_feedback = None;
                        cx.notify();
                    });
                }));
                cx.notify();
            }))
    }

    pub(super) fn copy_video_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.player_hint(ui_kit::ui::feedback::COPIED_LABEL, window, cx);
    }

    fn save_video_cover(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.tools.cover_request.is_some() {
            return;
        }
        let Some(video) = self.video() else { return };
        let Some(cover) = video.cover.clone() else {
            return;
        };
        let name = format!("{}-封面.png", video.bvid);
        let directory = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(&name));
        let api = self.api.clone();
        self.tools.error = None;
        self.tools.cover_request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if !path
                                .extension()
                                .and_then(|value| value.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                            {
                                return Err("文件名需以 .png 结尾。".into());
                            }
                            let bytes = api
                                .catalog()
                                .original_cover(&cover)
                                .map_err(|error| error.to_string())?;
                            let image =
                                image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
                            let directory = path.parent().ok_or("找不到保存目录。")?;
                            let mut file = tempfile::NamedTempFile::new_in(directory)
                                .map_err(|error| error.to_string())?;
                            image
                                .write_to(file.as_file_mut(), image::ImageFormat::Png)
                                .map_err(|error| error.to_string())?;
                            file.persist(&path).map_err(|error| error.to_string())?;
                            Ok::<_, String>(format!("封面已保存到 {}", path.display()))
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                _ => Some(Err("无法打开保存封面对话框。".into())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.tools.cover_request = None;
                match result {
                    Some(Ok(message)) => window.push_notification(message, cx),
                    Some(Err(error)) => view.tools.error = Some(format!("保存封面失败。{error}")),
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn share_link(
        &self,
        part: Option<NonZeroU32>,
        start: Option<Duration>,
    ) -> Option<VideoLink> {
        Some(self.video()?.share_link(part, start))
    }

    pub(super) fn time_link(&self) -> Option<VideoLink> {
        self.share_position()
            .and_then(|position| self.share_link(self.selected_part(), Some(position)))
    }

    pub(super) fn copy_time_link(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(link) = self.time_link() else {
            return false;
        };
        self.copy_video_text(link.to_url().to_string(), window, cx);
        true
    }

    pub(super) fn share_position(&self) -> Option<Duration> {
        match &self.playback {
            Playback::Active { status, .. } if !self.video()?.interactive => status.confirmed_position,
            _ => None,
        }
    }

    fn video_button(&self, id: impl Into<gpui_kit::ElementId>, label: &str, selected: bool) -> Button {
        ui::button(id, label, selected)
    }

    pub(super) fn tool_button(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        icon: &'static str,
        label: &str,
        selected: bool,
    ) -> Button {
        Button::new(id)
            .ghost()
            .rounded(px(16.))
            .h(px(32.))
            .flex_none()
            .icon(video_icon(icon, 18.))
            .tooltip(label.to_owned())
            .accessibility_label(label.to_owned())
            .when(selected, |button| {
                button
                    .bg(self.palette.selection_fill())
                    .text_color(rgb(self.palette.selection_ink()))
            })
    }

    fn video_caption(&self, text: &str) -> Div {
        ui::caption(self.palette)
            .text_sm()
            .font_features(ui::tabular_numbers())
            .text_color(rgb(self.palette.meta))
            .child(text.to_owned())
    }

    fn panel_box(&self) -> Div {
        details_drawer(self.palette).gap_3().rounded_lg()
    }
}

fn fade_in<E: IntoElement + Styled + 'static>(
    element: E,
    id: (&'static str, usize),
    duration: Duration,
) -> AnyElement {
    if duration.is_zero() {
        return element.into_any_element();
    }
    element
        .with_animation(
            id,
            Animation::new(duration).with_easing(gpui_kit::base::animation::ease_out_cubic),
            |element, opacity| element.opacity(opacity),
        )
        .into_any_element()
}

fn button_row() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn video_icon(name: &str, size: f32) -> Icon {
    Icon::empty().path(format!("iconoir/{name}.svg")).size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn related_history_keeps_original_cards_when_a_creator_is_hidden() {
        let cards = ["BV1GJ411x7h7", "BV1et411b73Z"].map(|id| VideoCard {
            bvid: Bvid::parse(id).unwrap(),
            title: "同名视频".to_owned(),
            owner: "作者".to_owned(),
            owner_id: (id == "BV1GJ411x7h7").then_some(NonZeroU64::MIN),
            cover: None,
            duration: None,
            views: None,
        });
        let mut tools = VideoTools::default();
        let original = Arc::new(RelatedVideos::new(cards.to_vec()));
        tools.set_history_related(original.clone());
        let restored = tools.history_related().unwrap();
        assert!(Arc::ptr_eq(&original, &restored));
        assert!(tools.hide_related_creator(NonZeroU64::MIN));
        let visible = tools.history_related().unwrap();
        assert_eq!(visible.cards.len(), 1);
        assert_eq!(visible.cards[0].bvid, cards[1].bvid);
        assert_eq!(original.cards.len(), 2);
        assert_eq!(original.cards[0].bvid, cards[0].bvid);
        assert!(!tools.hide_related_creator(NonZeroU64::MIN));
        let RelatedVideos { cards: restored } = restored.as_ref();
        assert!(
            restored
                .iter()
                .map(|card| &card.bvid)
                .eq(cards.iter().map(|card| &card.bvid))
        );
    }

    #[test]
    fn video_metadata_groups_numbers_and_joins_only_present_fields() {
        assert_eq!(
            video_metadata_text(
                Some("2026-12-09 12:41".into()),
                Some(583_000),
                Some(1259),
                Some("第 2 P".into())
            )
            .as_deref(),
            Some("2026-12-09 12:41 · 58.3万 播放 · 1,259 弹幕 · 第 2 P"),
        );
        assert_eq!(
            video_metadata_text(None, None, Some(0), Some("分支 B".into())).as_deref(),
            Some("0 弹幕 · 分支 B")
        );
        assert_eq!(video_metadata_text(None, None, None, Some("  ".into())), None);
    }
}

#[cfg(all(test, debug_assertions))]
#[test]
fn long_creator_preserves_action_bounds() {
    use gpui_kit::{Render, TestAppContext, TestDispatcher};
    struct Bar;
    impl Render for Bar {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut creator = Face::Creator("超长的创作者名称".repeat(40), "UP 主")
                .fitted("creator", ui::Palette::DARK);
            creator.0.slots.push(div().size(px(28.)).into_any_element());
            let owner = div()
                .min_w_0()
                .flex()
                .debug_selector(|| "owner".into())
                .child(creator)
                .child(div().flex_none().size(px(40.)).debug_selector(|| "follow".into()));
            let button = |id: &'static str, width| {
                div()
                    .w(px(width))
                    .h(px(32.))
                    .debug_selector(move || id.into())
                    .into_any_element()
            };
            div().w(px(620.)).child(Surface {
                id: "bar".into(),
                palette: ui::Palette::DARK,
                model: ActionBar {
                    inline: true,
                    owner: true,
                    reactions: true,
                    sizes: vec![],
                },
                slots: vec![
                    owner.into_any_element(),
                    button("reactions", 300.),
                    button("details", 120.),
                ],
            })
        }
    }
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (_, cx) = app.add_window_view(|_, _| Bar);
    cx.run_until_parked();
    let owner = cx.debug_bounds("owner").unwrap();
    let reactions = cx.debug_bounds("reactions").unwrap();
    let details = cx.debug_bounds("details").unwrap();
    let follow = cx.debug_bounds("follow").unwrap();
    assert!(
        follow.right() <= owner.right() && follow.size.width == px(40.),
        "{follow:?} {owner:?}"
    );
    assert!(owner.right() <= reactions.left(), "{owner:?} {reactions:?}");
    assert!(details.right() <= px(620.) && details.size.width == px(120.), "{details:?}");
}
