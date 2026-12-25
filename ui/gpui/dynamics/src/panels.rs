use app_core::{
    accounts::Purpose,
    dynamics::{DYNAMIC_REPORT_REASONS, Reaction, Source},
};
use gpui_kit::{
    Context, Div,
    base::h_virtual_list,
    size,
    assets::IconName,
    component::{
        Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    px,
};
use ui_core::snapshot::Load;
use ui_kit::ui;
use ui_nsh_widgets::{
    dynamics::{Author, Card, Tool},
    rich_text::Run,
};
use crate::{
    Body, DynamicsView, Pages,
    actions::{Panel, ReactionKind, vote_ended},
    cards::{Command, Content},
    feed::Feed,
};
impl DynamicsView {
    pub(super) fn followed_rail(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        let scroll = &feed.followed_scroll;
        let sizes = feed.followed_sizes.get_or_init(|| {
            let sizes = followed
                .rows
                .iter()
                .map(|author| {
                    let units = author
                        .person
                        .name
                        .chars()
                        .take(18)
                        .map(|c| if c.is_ascii() { 7. } else { 14. })
                        .sum::<f32>();
                    size(px((54. + units.min(120.)) * self.scale), px(30. * self.scale))
                })
                .collect::<Vec<_>>();
            std::rc::Rc::new(sizes)
        });
        let rail =
            h_virtual_list(cx.entity(), "dynamic-followed-rail", sizes.clone(), |view, range, _, _| {
                let Body::Feed(feed) = &view.body else {
                    return Vec::new();
                };
                let source = feed.active.listing.source;
                range
                    .filter_map(|index| {
                        let author = feed.followed.rows.get(index)?;
                        let person = &author.person;
                        let id = person.id;
                        let chip = view.surface(
                            format!("dynamic-up-{id}"),
                            Content::Author(
                                Author {
                                    name: person.name.clone(),
                                    avatar: person.avatar.clone(),
                                    updated: author.has_update,
                                    selected: source == Source::Followed(id),
                                },
                                Command::Follow(Some(id)),
                            ),
                        );
                        let minimum = px(72. * view.scale);
                        Some(ui::deferred_content(move |bounds, window, _| {
                            let viewport = window.content_mask().bounds;
                            let width = (viewport.right() - bounds.left()).min(bounds.size.width);
                            if width < minimum.min(bounds.size.width).min(viewport.size.width) {
                                return div();
                            }
                            div().w(width).min_w_0().overflow_hidden().pr_1().child(chip)
                        }))
                    })
                    .collect()
            })
            .track_scroll(scroll)
            .h(ui::rem(30.))
            .w_full();

        followed_row()
            .child(div().flex_none().w(ui::rem(42.)).child(self.surface(
                "dynamic-all-followed",
                Content::Tools(vec![Tool {
                    label: "全部".into(),
                    glyph: None,
                    active: feed.active.listing.source == Source::All,
                    action: Some(Command::Follow(None)),
                }]),
            )))
            .child(ui::browse::with_horizontal_wheel(
                div()
                    .id("dynamic-followed-scroll")
                    .overflow_hidden()
                    .relative()
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(rail),
                scroll,
            ))
            .child(self.followed_status(feed, cx))
            .child(div().flex_none().w(px(1.)).h_4().bg(self.palette.panel_border()))
            .child(div().flex_none().w(ui::rem(70.)).child(
                self.surface("dynamic-mine", Content::Tools(vec![Tool::new("我的动态", Command::Mine)])),
            ))
    }
    fn followed_status(&self, feed: &Feed, cx: &Context<Self>) -> Div {
        let followed = &feed.followed;
        div()
            .flex()
            .items_center()
            .min_w_0()
            .children(followed.error.as_ref().map(|error| {
                let append = error.append;
                let message = error.error.to_string();
                let retry = if error.error.needs_sign_in() {
                    ui_account::login_button(
                        "dynamic-up-login",
                        Purpose::Main,
                        cx,
                        move |view, _, cx| view.load_followed(append, cx),
                    )
                    .secondary()
                    .into_any_element()
                } else {
                    Button::new("dynamic-up-retry")
                        .ghost()
                        .small()
                        .label("重试")
                        .tooltip(message.clone())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.load_followed(append, cx);
                        }))
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(self.muted(message).max_w(ui::rem(160.)).truncate())
                    .child(retry)
            }))
            .when(followed.request.is_some(), |rail| {
                rail.child(self.muted("正在加载关注列表…").flex_none())
            })
            .when(
                followed.loaded
                    && followed.rows.is_empty()
                    && followed.request.is_none()
                    && followed.error.is_none(),
                |rail| rail.child(self.muted("关注列表为空").flex_none()),
            )
            .when(
                followed.next.is_some() && followed.request.is_none() && followed.error.is_none(),
                |rail| {
                    rail.child(
                        chevron_button("dynamic-more-up", "更多")
                            .on_click(cx.listener(|view, _, _, cx| view.load_followed(true, cx))),
                    )
                },
            )
    }

    pub(super) fn reaction_row(&self, index: usize, r: &Reaction, _: &Context<Self>) -> Div {
        let a = &r.person;
        let card = Card {
            author: Some((a.name.clone(), a.avatar.clone(), Command::User(a.id))),
            byline: r.action.clone(),
            topic: None,
            title: String::new(),
            runs: r.text.clone().map(Run::Plain).into_iter().collect(),
            pictures: vec![],
            media: vec![],
            original: None,
            expand: None,
            open: r.post.map(Command::Open),
            actions: r
                .post
                .map(|id| Tool::new("查看转发", Command::Open(id)))
                .into_iter()
                .collect(),
            menu: vec![],
        };
        self.section()
            .child(self.surface(("reaction", index), Content::Reaction(Box::new(card))))
    }
    pub(super) fn reaction_status(
        &self,
        kind: ReactionKind,
        people: &Pages<Reaction>,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(people.error.as_ref().map(|error| self.muted(error.error.to_string())))
            .when(people.request.is_some(), |body| body.child(self.muted("正在加载…")))
            .when(people.loaded && people.rows.is_empty() && people.next.is_none(), |body| {
                body.child(ui::notice(self.palette, "暂无记录", None))
            })
            .when(
                people.request.is_none() && (people.next.is_some() || people.error.is_some()),
                |body| {
                    let append = people
                        .error
                        .as_ref()
                        .map_or(people.next.is_some(), |error| error.append);
                    body.child(
                        Button::new("dynamic-reactions-next")
                            .label(if people.error.is_some() {
                                "重试"
                            } else {
                                "继续加载"
                            })
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.load_reactions(kind, append, cx)),
                            ),
                    )
                },
            )
    }

    pub(super) fn panel(&self, panel: &Panel, cx: &Context<Self>) -> Div {
        let busy = self.work.is_some();
        match panel {
            Panel::Folded(items) => match items {
                Load::Loading => ui::notice(self.palette, "正在加载折叠动态…", None),
                Load::Failed(error) => {
                    ui::notice(self.palette, "无法加载折叠动态", Some(&error.to_string()))
                }
                Load::Ready(items) => {
                    let mut visible = items.iter().filter(|post| self.allows_post(post)).peekable();
                    if visible.peek().is_none() {
                        return ui::notice(self.palette, "暂无动态", None);
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(visible.map(|post| self.post_card(post, false, cx)))
                }
            },
            Panel::Report { reason, details, .. } => {
                let choices = DYNAMIC_REPORT_REASONS
                    .iter()
                    .map(|&(code, label)| Tool {
                        label: label.into(),
                        glyph: None,
                        active: *reason == Some(code),
                        action: (!busy).then_some(Command::Reason(code)),
                    })
                    .collect();
                self.section()
                    .child(self.surface("report-options", Content::Tools(choices)))
                    .child(Input::new(details).accessibility_id("dynamic-report-detail"))
                    .child(self.surface(
                        "report-actions",
                        Content::Tools(vec![
                            Tool::new("本地屏蔽", Command::Block).enabled(!busy),
                            Tool::new("提交举报", Command::Report).enabled(!busy && reason.is_some()),
                        ]),
                    ))
            }
            Panel::Vote { details, selected, .. } => match details {
                Load::Loading => ui::notice(self.palette, "正在加载投票…", None),
                Load::Failed(error) => ui::request_notice(
                    self.palette,
                    "无法加载投票",
                    error,
                    Button::new("dynamic-retry-vote")
                        .label("重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load_vote(cx))),
                ),
                Load::Ready(vote) => {
                    let voted = !vote.selected.is_empty();
                    let ended = vote_ended(vote);
                    let closed = voted || ended;
                    let summary = if ended {
                        "投票已结束".into()
                    } else if voted {
                        "你已参与投票".into()
                    } else if vote.max_choices == 1 {
                        "单选".into()
                    } else {
                        format!("最多可选 {} 项", vote.max_choices)
                    };
                    let mut choices = vote
                        .options
                        .iter()
                        .map(|option| {
                            let id = option.id;
                            let label = option.count.map_or_else(
                                || option.text.clone(),
                                |n| format!("{} · {n} 票", option.text),
                            );
                            (
                                Tool {
                                    label,
                                    glyph: None,
                                    active: vote.selected.contains(&id) || selected.contains(&id),
                                    action: (!closed && !busy).then_some(Command::Choice(id)),
                                },
                                option.image.clone(),
                            )
                        })
                        .collect::<Vec<_>>();
                    if !closed {
                        choices.push((
                            Tool::new("提交投票", Command::SubmitVote)
                                .enabled(!selected.is_empty() && !busy),
                            None,
                        ));
                    }
                    let end = vote
                        .ends_at
                        .and_then(|end| chrono::DateTime::from_timestamp(end, 0))
                        .map(|t| {
                            format!(
                                " · 截止 {}",
                                t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
                            )
                        })
                        .unwrap_or_default();
                    self.section().child(
                        self.surface("vote", Content::Vote(vote.title.clone(), summary + &end, choices)),
                    )
                }
            },
        }
    }
}
fn followed_row() -> Div {
    div().flex().w_full().min_w_0().h(ui::rem(40.)).items_center().gap_2()
}

fn chevron_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .child(Icon::new(IconName::ChevronRight).size(ui::rem(12.)))
}
