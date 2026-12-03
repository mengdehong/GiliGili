use app_core::{
    comments::Source as CommentSource,
    links::{LinkTarget, VideoId},
    messages::{ShareCard, ShareSource},
    space::content::{ContentItem, ContentKind, ItemTarget, Medal, Profile, SpaceTab},
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, ElementId, FontWeight, ObjectFit, Window,
    assets::IconName,
    base::{Tab, Tabs},
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb, transparent_black,
};

use crate::{
    ShareMessage,
    gallery::{OpenGallery, Photo, VideoCardMenu, VideoCreator},
    relations_view::OwnRelationsTab,
    ui::{self, Load, Read},
};

use super::{Content, Copied, Mode, Panel, SpaceEvent, SpaceView, search_label};

impl Render for SpaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match &self.profile {
            Load::Loading => ui::notice(self.palette, "正在加载用户空间…", None),
            Load::Failed(error) => {
                ui::notice(self.palette, "用户空间加载失败", Some(&error.to_string())).child(
                    Button::new("retry-space")
                        .label("重试")
                        .on_click(cx.listener(|view, _, window, cx| view.activate(window, cx))),
                )
            }
            Load::Ready(profile) => self.profile_page(profile, cx),
        };
        div()
            .id("user-space")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(self.layout.inset))
            .py_4()
            .child(
                div()
                    .w_full()
                    .max_w(px(self.layout.width))
                    .mx_auto()
                    .child(page),
            )
    }
}

impl SpaceView {
    fn profile_page(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let selected = match &self.panel {
            Panel::Home => Some(SpaceTab::Home),
            Panel::Content(content) => Some(content.tab),
            Panel::Medals(_) | Panel::Account => None,
        };
        let own = self.viewer == Some(profile.uid);
        let about: AnyElement = match &self.panel {
            Panel::Home => self.home(profile, cx).into_any_element(),
            Panel::Content(content) => self.content_panel(profile, content, cx).into_any_element(),
            Panel::Medals(medals) => self.medal_panel(medals, cx).into_any_element(),
            Panel::Account => div()
                .children(self.account.as_ref().map(|(view, _)| view.clone()))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.header(profile, cx))
            .children(self.relations.as_ref().map(|(view, _)| view.clone()))
            .child(
                Tabs::new("space-tabs")
                    .flex()
                    .flex_wrap()
                    .gap_x_1()
                    .border_b_1()
                    .border_color(rgb(self.palette.border))
                    .children(profile.tabs.iter().map(|tab| {
                        let kind = tab.kind;
                        self.profile_tab(
                            ("space-tab", kind as usize),
                            kind.label(),
                            selected == Some(kind),
                        )
                        .on_click(
                            cx.listener(move |view, _, window, cx| view.open_tab(kind, window, cx)),
                        )
                    }))
                    .when(own, |row| {
                        row.child(
                            self.profile_tab(
                                "own-space-account",
                                "空间管理",
                                matches!(self.panel, Panel::Account),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.open_account(window, cx)),
                            ),
                        )
                    }),
            )
            .children(self.live_info(profile, own, cx))
            .when(self.unavailable_tab, |view| {
                view.child(self.muted("此用户空间未开放该栏目"))
            })
            .children(
                self.profile_notice
                    .as_ref()
                    .map(|error| self.muted(error.to_string())),
            )
            .children(
                self.later_notice
                    .as_ref()
                    .map(|notice| self.muted(notice.clone())),
            )
            .child(about)
    }

    fn profile_tab(&self, id: impl Into<ElementId>, label: &'static str, selected: bool) -> Tab {
        let accent = rgb(self.palette.accent);
        let hover = rgb(self.palette.hover);
        Tab::new(id)
            .accessibility_label(label)
            .selected(selected)
            .h_9()
            .px_3()
            .flex_none()
            .cursor_pointer()
            .whitespace_nowrap()
            .border_b_2()
            .border_color(transparent_black())
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .styles(|styles| styles.selected(|tab| tab.border_color(accent).text_color(accent)))
            .hover(move |tab| tab.text_color(accent))
            .focus_visible(move |tab| tab.bg(hover).text_color(accent))
            .child(label)
    }

    fn header(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let scale = self.layout.scale;
        let narrow = self.layout.width / scale < 580.;
        self.card()
            .overflow_hidden()
            .when_some(profile.banner.as_ref(), |card, banner| {
                card.child(
                    div()
                        .w_full()
                        .h(px(144. * scale))
                        .child(ui::original_image(banner, ObjectFit::Cover)),
                )
            })
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_3()
                            .when(narrow, |row| row.flex_col())
                            .child(self.identity(profile, cx))
                            .child(self.profile_actions(profile, cx)),
                    )
                    .when(!profile.description.trim().is_empty(), |card| {
                        card.child(self.muted(profile.description.clone()))
                    })
                    .when(self.mode == Mode::Mine, |card| {
                        card.child(
                            self.flow()
                                .child(self.metric(
                                    "space-followings",
                                    "关注",
                                    profile.following,
                                    OwnRelationsTab::Following,
                                    cx,
                                ))
                                .child(self.metric(
                                    "space-fans",
                                    "粉丝",
                                    profile.followers,
                                    OwnRelationsTab::Fans,
                                    cx,
                                )),
                        )
                    }),
            )
    }

    fn profile_actions(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let uid = profile.uid;
        self.flow()
            .child(
                Button::new("share-space")
                    .ghost()
                    .icon(IconName::Copy)
                    .label("分享主页")
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            LinkTarget::user_home(uid).into(),
                        ));
                        view.copied = Some(Copied::HomeLink);
                        cx.notify();
                    })),
            )
            .children(profile.medals_visible.then(|| {
                Button::new("space-medals")
                    .ghost()
                    .label("粉丝勋章")
                    .selected(matches!(self.panel, Panel::Medals(_)))
                    .on_click(cx.listener(|view, _, _, cx| view.open_medals(cx)))
            }))
            .when(self.copied == Some(Copied::HomeLink), |row| {
                row.child(self.muted("已复制主页链接"))
            })
    }

    fn identity(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let scale = self.layout.scale;
        let uid = profile.uid;
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .max_w_full()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_none()
                    .size(px(82. * scale))
                    .rounded_full()
                    .border_4()
                    .border_color(rgb(self.palette.surface))
                    .overflow_hidden()
                    .when(profile.banner.is_some(), |avatar| {
                        avatar.mt(px(-46. * scale))
                    })
                    .child(ui::avatar(profile.avatar.as_ref())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .truncate()
                                    .child(profile.name.clone()),
                            )
                            .children(profile.level.map(|level| {
                                div()
                                    .flex_none()
                                    .rounded_full()
                                    .px_2()
                                    .py_0p5()
                                    .bg(rgb(self.palette.info.tint))
                                    .text_color(rgb(self.palette.info.ink))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("LV{level}"))
                            })),
                    )
                    .child(
                        self.flow()
                            .gap_y_0()
                            .child(
                                Button::new("copy-space-uid")
                                    .ghost()
                                    .small()
                                    .px_0()
                                    .max_w_full()
                                    .group("space-uid")
                                    .cursor_pointer()
                                    .accessibility_label(format!("复制 UID {uid}"))
                                    .child(
                                        self.muted(format!("UID {uid}"))
                                            .min_w_0()
                                            .truncate()
                                            .font_family(cx.theme().mono_font_family.clone()),
                                    )
                                    .child(
                                        div()
                                            .id("space-uid-icon")
                                            .flex_none()
                                            .opacity(0.)
                                            .group_hover("space-uid", |icon| icon.opacity(1.))
                                            .child(Icon::new(IconName::Copy).size(px(13. * scale))),
                                    )
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            uid.to_string(),
                                        ));
                                        view.copied = Some(Copied::Uid);
                                        cx.notify();
                                    })),
                            )
                            .when(self.copied == Some(Copied::Uid), |row| {
                                row.child(self.muted("已复制 UID"))
                            }),
                    ),
            )
    }

    fn metric(
        &self,
        id: &'static str,
        label: &'static str,
        count: Option<u64>,
        tab: OwnRelationsTab,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .cursor_pointer()
            .accessibility_label(
                count.map_or_else(|| label.to_owned(), |count| format!("{label} {count}")),
            )
            .children(count.map(|count| self.heading(count.to_string())))
            .child(self.muted(label))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SpaceEvent::Relations(tab))))
    }

    fn home(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let preview_count = if self.mode == Mode::Mine {
            usize::from(self.layout.grid.columns)
        } else {
            4
        };
        div()
            .flex()
            .flex_col()
            .gap_5()
            .children(profile.previews.iter().map(|(kind, items)| {
                let kind = *kind;
                let tab = profile
                    .tabs
                    .iter()
                    .find(|tab| tab.sections.contains(&kind))
                    .map_or(SpaceTab::Home, |tab| tab.kind);
                let heading = self
                    .flow()
                    .justify_between()
                    .child(self.heading(kind.label()))
                    .child(
                        Button::new(("space-view-all", kind as usize))
                            .ghost()
                            .label("查看全部")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open_kind(tab, kind, window, cx)
                            })),
                    );
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(heading)
                    .child(self.items(tab, kind, &items[..items.len().min(preview_count)], cx))
            }))
    }

    fn live_info(&self, profile: &Profile, own: bool, cx: &Context<Self>) -> Option<Div> {
        let live = profile.live.as_ref().filter(|_| !own);
        if live.is_none() && profile.reservations.is_empty() {
            return None;
        }
        let profile_live = live.map(|live| {
            let target = LinkTarget::parse(&format!("https://live.bilibili.com/{}", live.room));
            self.flow()
                .child(self.heading("直播间"))
                .child(self.muted(if live.online {
                    "直播中"
                } else {
                    "未开播"
                }))
                .when(!live.title.is_empty(), |row| {
                    row.child(div().min_w_0().line_clamp(2).child(live.title.clone()))
                })
                .children(target.map(|target| {
                    Button::new("open-space-live")
                        .ghost()
                        .label("进入直播间")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SpaceEvent::Content(target.clone()))
                        }))
                }))
        });
        Some(self.card().p_3().gap_3().children(profile_live).when(
            !profile.reservations.is_empty(),
            |card| {
                card.child(self.heading("直播预约")).children(
                    profile
                        .reservations
                        .iter()
                        .enumerate()
                        .map(|(index, item)| {
                            self.flow()
                                .child(div().min_w_0().line_clamp(2).child(item.title.clone()))
                                .children(item.time.as_ref().map(|time| self.muted(time.clone())))
                                .children(item.url.clone().map(|url| {
                                    Button::new(("space-reservation", index))
                                        .ghost()
                                        .label("查看预约")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(SpaceEvent::Content(LinkTarget::Page(
                                                url.clone(),
                                            )))
                                        }))
                                }))
                        }),
                )
            },
        ))
    }

    fn content_panel(&self, profile: &Profile, content: &Content, cx: &Context<Self>) -> Div {
        let kind = content.kind;
        let tab = content.tab;
        let subnav = if let Some((_, title)) = &content.collection {
            self.flow()
                .child(
                    Button::new("back-space-collections")
                        .ghost()
                        .icon(IconName::ArrowLeft)
                        .label("返回列表")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_kind(tab, kind, window, cx)
                        })),
                )
                .child(self.heading(title.clone()))
        } else {
            let sections = profile
                .tabs
                .iter()
                .find(|entry| entry.kind == tab)
                .map(|entry| entry.sections.as_slice())
                .unwrap_or_default();
            if sections.len() > 1 {
                self.flow()
                    .children(sections.iter().copied().map(|section| {
                        Button::new(("space-section", section as usize))
                            .label(section.label())
                            .selected(section == kind)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open_kind(tab, section, window, cx)
                            }))
                    }))
            } else {
                self.flow().child(self.heading(kind.label()))
            }
        };
        let results = match &content.data {
            Read::Idle | Read::Loading { .. } => ui::notice(self.palette, "正在加载…", None),
            Read::Failed(error) => ui::notice(self.palette, "加载失败", Some(&error.to_string()))
                .child(
                    Button::new("retry-space-content")
                        .label("重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load_content(cx))),
                ),
            Read::Ready(page) if page.items.is_empty() => {
                let message = if content.keyword.is_empty() {
                    "暂无内容"
                } else {
                    "没有匹配的内容"
                };
                ui::notice(self.palette, message, None)
            }
            Read::Ready(page) => self.items(tab, kind, &page.items, cx),
        };
        let number = content.cursors.len();
        let next = matches!(&content.data, Read::Ready(page) if page.next.is_some());
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(subnav)
            .when(
                content.collection.is_none() && search_label(kind).is_some(),
                |panel| {
                    panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .max_w(px(440.))
                                    .child(Input::new(&self.input).cleanable(true)),
                            )
                            .child(
                                Button::new("search-space-content")
                                    .label("搜索")
                                    .on_click(cx.listener(|view, _, _, cx| view.search(cx))),
                            ),
                    )
                },
            )
            .when(
                kind == ContentKind::Collections && content.collection.is_none(),
                |panel| {
                    let collections = profile
                        .tabs
                        .iter()
                        .find(|entry| entry.kind == tab)
                        .map(|entry| entry.collections.as_slice())
                        .unwrap_or_default();
                    if collections.is_empty() {
                        return panel;
                    }
                    panel.child(self.flow().children(collections.iter().enumerate().map(
                        |(index, (title, id))| {
                            let id = id.clone();
                            let title = title.clone();
                            Button::new(("space-collection-shortcut", index))
                                .ghost()
                                .label(title.clone())
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.open_collection(tab, kind, id.clone(), &title, cx)
                                }))
                        },
                    )))
                },
            )
            .child(results)
            .when(next || number > 1, |panel| {
                panel.child(
                    self.flow()
                        .justify_center()
                        .child(
                            Button::new("space-prev")
                                .label("上一页")
                                .disabled(number == 1)
                                .on_click(cx.listener(|view, _, _, cx| view.paginate(false, cx))),
                        )
                        .child(self.muted(format!("第 {number} 页")))
                        .child(
                            Button::new("space-next")
                                .label("下一页")
                                .disabled(!next)
                                .on_click(cx.listener(|view, _, _, cx| view.paginate(true, cx))),
                        ),
                )
            })
    }

    fn items(
        &self,
        tab: SpaceTab,
        kind: ContentKind,
        items: &[ContentItem],
        cx: &Context<Self>,
    ) -> Div {
        let grid = self.layout.grid;
        let cover_height = px((grid.width * 9. / 16.).min(200. * self.layout.scale));
        let hover = rgb(self.palette.hover);
        let border = rgb(self.palette.input);
        div().child(
            grid.container()
                .id(("space-items", kind as usize))
                .gap_y(px(grid.gap))
                .children(items.iter().enumerate().map(|(index, item)| {
                    let target = item.target.clone();
                    let title = item.title.clone();
                    let clickable = !matches!(target, ItemTarget::None);
                    let collection = matches!(target, ItemTarget::Collection(_));
                    let accent = self.palette.accent;
                    let share = share_card(kind, item);
                    let creator = match (kind, &self.profile) {
                        (
                            ContentKind::Videos | ContentKind::ChargingVideos,
                            Load::Ready(profile),
                        ) => VideoCreator::known(Some(profile.uid), &profile.name),
                        _ => None,
                    };
                    let video = match &target {
                        ItemTarget::Link(link) => {
                            VideoCardMenu::from_link(link, &title, item.image.as_deref(), creator)
                        }
                        _ => None,
                    };
                    let content = div()
                        .id(("space-item-content", index))
                        .children(item.image.as_ref().map(|image| {
                            div()
                                .w_full()
                                .h(cover_height)
                                .child(ui::cover(Some(image), ObjectFit::Cover))
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .p_3()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .line_clamp(2)
                                        .child(title.clone()),
                                )
                                .when(!item.description.is_empty(), |body| {
                                    body.child(self.muted(item.description.clone()).line_clamp(3))
                                }),
                        )
                        .when(clickable, |card| {
                            card.focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .hover(move |card| card.text_color(rgb(accent)))
                                .focus(move |card| card.text_color(rgb(accent)))
                                .on_click(cx.listener(move |view, _, _, cx| match &target {
                                    ItemTarget::Link(target) => {
                                        cx.emit(SpaceEvent::Content(target.clone()))
                                    }
                                    ItemTarget::Collection(id) => {
                                        view.open_collection(tab, kind, id.clone(), &title, cx)
                                    }
                                    ItemTarget::None => {}
                                }))
                        });
                    self.card()
                        .id(("space-item", index))
                        .min_w_0()
                        .overflow_hidden()
                        .when(collection, |card| {
                            card.bg(rgb(self.palette.chrome).opacity(0.5))
                        })
                        .when(clickable, |card| {
                            card.hover(move |card| card.bg(hover).border_color(border))
                        })
                        .child(VideoCardMenu::bind(content, video))
                        .when(!item.pictures.is_empty(), |card| {
                            let photos = item.pictures.iter().map(Photo::from).collect::<Vec<_>>();
                            let label = if photos.iter().any(|photo| photo.motion.is_some()) {
                                "查看图片 · Live Photo"
                            } else {
                                "查看图片"
                            };
                            card.child(
                                self.flow().px_2().pb_2().child(
                                    Button::new("space-open-gallery")
                                        .ghost()
                                        .label(label)
                                        .on_click(move |_, window, cx| {
                                            OpenGallery {
                                                photos: photos.clone(),
                                                index: 0,
                                            }
                                            .open(window, cx);
                                        }),
                                ),
                            )
                        })
                        .when(share.is_some() || item.dynamic_video.is_some(), |card| {
                            card.child(
                                self.flow()
                                    .justify_end()
                                    .px_2()
                                    .pb_2()
                                    .children(share.map(|share| {
                                        Button::new("share-space-item-message")
                                            .ghost()
                                            .label("分享至站内私信")
                                            .on_click(move |_, window, cx| {
                                                window.dispatch_action(
                                                    Box::new(ShareMessage(share.clone())),
                                                    cx,
                                                );
                                            })
                                    }))
                                    .children(
                                        item.dynamic_video
                                            .clone()
                                            .map(|video| self.dynamic_menu(video, cx)),
                                    ),
                            )
                        })
                })),
        )
    }

    fn dynamic_menu(&self, video: VideoId, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("space-dynamic-menu")
            .ghost()
            .icon(IconName::Ellipsis)
            .accessibility_label("更多动态操作")
            .tooltip("更多")
            .disabled(self.later_request.is_some())
            .dropdown_menu(move |menu, _, _| {
                let view = view.clone();
                let video = video.clone();
                menu.item(
                    PopupMenuItem::new("加入稍后再看").on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| view.add_watch_later(video.clone(), cx));
                    }),
                )
            })
    }

    fn medal_panel(&self, medals: &Read<Vec<Medal>>, cx: &Context<Self>) -> Div {
        let list = match medals {
            Read::Idle | Read::Loading { .. } => {
                ui::notice(self.palette, "正在加载粉丝勋章…", None)
            }
            Read::Failed(error) => {
                ui::notice(self.palette, "粉丝勋章加载失败", Some(&error.to_string())).child(
                    Button::new("retry-space-medals")
                        .label("重试")
                        .on_click(cx.listener(|view, _, _, cx| view.open_medals(cx))),
                )
            }
            Read::Ready(medals) if medals.is_empty() => {
                ui::notice(self.palette, "暂无粉丝勋章", None)
            }
            Read::Ready(medals) => {
                self.flow()
                    .children(medals.iter().enumerate().map(|(index, medal)| {
                        let named = format!("{} · {} 级", medal.name, medal.level);
                        let badge = Button::new(("space-medal", index))
                            .label(named)
                            .disabled(medal.user.is_none());
                        match medal.user {
                            Some(uid) => badge.on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(SpaceEvent::Profile(uid))),
                            ),
                            None => badge,
                        }
                    }))
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.heading("粉丝勋章"))
            .child(list)
    }

    fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
    }

    fn flow(&self) -> Div {
        div().flex().flex_wrap().items_center().gap_2()
    }

    fn heading(&self, text: impl Into<gpui_kit::SharedString>) -> Div {
        div().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }

    fn muted(&self, text: impl Into<gpui_kit::SharedString>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.into())
    }
}

fn share_card(kind: ContentKind, item: &ContentItem) -> Option<ShareCard> {
    let ItemTarget::Link(LinkTarget::Page(url)) = &item.target else {
        return None;
    };
    if !matches!(
        kind,
        ContentKind::Dynamics | ContentKind::Articles | ContentKind::ArticleCollections
    ) {
        return None;
    }
    let source = match CommentSource::from_url(url)? {
        CommentSource::Article(id) => ShareSource::Article(id),
        CommentSource::Dynamic(_) => item
            .article_id
            .map_or(ShareSource::Dynamic, ShareSource::Article),
        _ => return None,
    };
    Some(ShareCard {
        title: item.title.clone(),
        description: item.description.clone(),
        cover: item.image.clone(),
        url: url.to_string(),
        source,
    })
}
