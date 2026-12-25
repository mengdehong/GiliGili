use std::collections::BTreeMap;
use app_core::{
    comments::{Emote, EmoteSize},
    links::SpaceLink,
};
use gpui_kit::{AnyElement, App, Pixels, Window};
use ui_core::actions::{OpenContentLink, OpenSpace};
use ui_kit::ui::Palette;
use ui_nsh_widgets::{
    icons,
    rich_text::{self, Marker, Run},
};
use super::{
    SeekTimestamp,
    format::{emote_parts, Fragment, InlineAction, InlineIcon},
};
#[cfg(test)]
use gpui_kit::{div, prelude::*};

pub(super) fn activate(
    action: &InlineAction,
    seek: Option<&SeekTimestamp>,
    target: Option<&gpui_kit::FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut dispatch = |action: Box<dyn gpui_kit::Action>| {
        if let Some(target) = target.cloned() {
            window.defer(cx, move |window, cx| target.dispatch_action(action.as_ref(), window, cx));
        } else {
            window.dispatch_action(action, cx);
        }
    };
    match action {
        InlineAction::Open(url) => dispatch(Box::new(OpenContentLink(url.clone()))),
        InlineAction::Mention(uid) => dispatch(Box::new(OpenSpace(SpaceLink::home(*uid)))),
        InlineAction::Seek(seconds) => {
            if let Some(seek) = seek {
                seek(*seconds, window, cx);
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Message {
    pub(super) runs: Vec<Run<InlineAction>>,
    font: f32,
    #[cfg(test)]
    text: gpui_kit::SharedString,
}

fn reference(label: &str) -> Option<InlineAction> {
    if let Some(article) = label.strip_prefix("cv") {
        return Some(InlineAction::Open(
            app_core::article::ArticleSource::Read(article.parse().ok()?).url(),
        ));
    }
    let mut url = url::Url::parse("https://search.bilibili.com/all").ok()?;
    url.query_pairs_mut().append_pair("keyword", label.trim_matches('#'));
    Some(InlineAction::Open(url))
}

impl Message {
    pub fn new(message: &str, emotes: &BTreeMap<String, Emote>, rem_size: Pixels) -> Self {
        Self::from_fragments(emote_parts(message, emotes), rem_size)
    }

    pub(super) fn from_fragments(fragments: Vec<Fragment<'_>>, rem_size: Pixels) -> Self {
        let mut runs = Vec::new();
        for part in fragments {
            match part {
                Fragment::Text(value) => runs.extend(rich_text::references(value, reference)),
                Fragment::Emote(e) => runs.push(Run::Emote {
                    source: e.url.clone(),
                    label: e.token.clone(),
                    large: e.size == EmoteSize::Large,
                }),
                Fragment::Link { label, icon, action } => {
                    let marker = icon.map(|icon| match icon {
                        InlineIcon::Remote(url) => Marker::Image(url.to_owned()),
                        InlineIcon::Video => Marker::Before(icons::PLAY),
                        InlineIcon::Comment => Marker::Before(icons::CHAT),
                        InlineIcon::Link => Marker::Before(icons::SHARE),
                        InlineIcon::Search => Marker::After(icons::SEARCH),
                    });
                    let preview = match &action {
                        InlineAction::Open(url) => Some(url.to_string()),
                        _ => None,
                    };
                    runs.push(Run::Link { label: label.into_owned(), action, marker, preview });
                }
            }
        }
        #[cfg(test)]
        let text = rendered_text(&runs);
        Self {
            runs,
            font: rem_size.into(),
            #[cfg(test)]
            text,
        }
    }

    pub(super) fn actions(&self) -> impl Iterator<Item = (&str, &InlineAction)> {
        self.runs
            .iter()
            .filter_map(|run| run.action().map(|a| (run.label(), a)))
    }
    #[cfg(test)]
    pub(super) fn text(&self) -> &gpui_kit::SharedString {
        &self.text
    }
    #[cfg(test)]
    pub(super) fn has_images(&self) -> bool {
        self.text.contains(nsh_core::ATTACHMENT_CHAR)
    }
    pub(super) fn line_height(&self) -> Pixels {
        gpui_kit::px(self.font * 1.56)
    }

    pub fn into_text(mut self, tokens: Vec<String>, hints: bool, palette: Palette) -> AnyElement {
        if !tokens.is_empty() {
            let mut runs = Vec::new();
            for run in self.runs {
                if let Run::Plain(s) = run {
                    let mut at = 0;
                    let mut ranges = tokens
                        .iter()
                        .filter(|t| !t.is_empty())
                        .flat_map(|t| s.match_indices(t).map(|(at, value)| at..at + value.len()))
                        .collect::<Vec<_>>();
                    ranges.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
                    for range in ranges {
                        if range.start < at {
                            continue;
                        }
                        if range.start > at {
                            runs.push(Run::Plain(s[at..range.start].to_owned()));
                        }
                        runs.push(Run::Highlight(s[range.clone()].to_owned()));
                        at = range.end;
                    }
                    if at < s.len() {
                        runs.push(Run::Plain(s[at..].to_owned()));
                    }
                } else {
                    runs.push(run)
                }
            }
            self.runs = runs;
        }
        if !hints {
            for run in &mut self.runs {
                if let Run::Link { preview, .. } = run {
                    *preview = None;
                }
            }
        }
        super::surface::region(
            "comment-message",
            palette,
            self,
            |message, send, _| {
                use nsh_core::prelude::*;
                view().w_full().child(rich_text::paragraph(
                    message.runs.clone(),
                    message.font,
                    true,
                    move |action| {
                        let _ = send.try_send(action);
                    },
                ))
            },
            |action, target, window, cx| activate(&action, None, Some(target), window, cx),
        )
    }
}
#[cfg(test)]
fn rendered_text(runs: &[Run<InlineAction>]) -> gpui_kit::SharedString {
    use nsh_core::{
        ApproxTextEngine, Core, MountItem,
        element::{EngineContext, Root},
        prelude::*,
    };
    #[component]
    fn Body() -> impl IntoElement {
        let runs = engine_context::<Vec<Run<InlineAction>>>().unwrap();
        rich_text::paragraph(runs.iter().cloned(), 16., true, |_| {}).test_id("body")
    }
    let context = EngineContext::default().with(runs.to_vec());
    let _scope = context.enter();
    let mut core = Core::new(ApproxTextEngine, Size { width: px(400.), height: px(600.) });
    core.mount_root(&Root::of::<Body>());
    let items = core.commit().unwrap().items;
    let node = items
        .iter()
        .find_map(|item| match item {
            MountItem::ViewProps { id, props } if props.test_id.as_deref() == Some("body") => Some(*id),
            _ => None,
        })
        .unwrap();
    items
        .into_iter()
        .find_map(|item| match item {
            MountItem::Text { id, text, .. } if id == node => Some(text.text.clone().into()),
            _ => None,
        })
        .unwrap_or_default()
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use app_core::{
        comments::{CommentLink, CommentLinkKind},
        links::PageLink,
    };
    use gpui_kit::{Context, Modifiers, TestAppContext, TestDispatcher, component::Root, point, px};
    use url::Url;

    #[derive(Default)]
    struct TestComment {
        text: &'static str,
        reference: &'static str,
        width: Option<Pixels>,
        mentions: BTreeMap<String, std::num::NonZeroU64>,
        spaces: Vec<SpaceLink>,
        links: BTreeMap<String, CommentLink>,
        opened: Vec<Url>,
    }

    impl Render for TestComment {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let emotes = BTreeMap::new();
            let body =
                crate::format::comment_body(self.text, &emotes, &self.mentions, &self.links, false);
            let message = Message::from_fragments(body.fragments, window.rem_size());
            div()
                .flex()
                .flex_col()
                .items_start()
                .w(px(480.))
                .on_action(cx.listener(|view, event: &OpenContentLink, _, _| {
                    view.opened.push(event.0.clone());
                }))
                .on_action(cx.listener(|view, event: &OpenSpace, _, _| {
                    view.spaces.push(event.0);
                }))
                .child(div().debug_selector(|| "word".into()).child(self.reference))
                .child(
                    div()
                        .debug_selector(|| "message".into())
                        .w(self.width.unwrap_or(px(480.)))
                        .line_height(message.line_height())
                        .child(message.into_text(Vec::new(), false, Palette::LIGHT)),
                )
        }
    }

    #[test]
    fn embedded_rich_text_and_composer() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        crate::editor::test_field(&mut app);
        crate::surface::comment_updates_keep_app_view_and_dispatch_current_state(&mut app);
        external_link_icon_and_wrapped_url_open_the_full_address(&mut app);
        repeated_mentions_open_the_same_space_without_linking_extra_at_signs(&mut app);
        word_and_trailing_icon_open_the_same_search_without_capturing_following_text(&mut app);
    }

    fn external_link_icon_and_wrapped_url_open_the_full_address(app: &mut TestAppContext) {
        let text = "https://game.bilibili.com/bdon/xmascamp1209/?source=comment#details";
        let url = Url::parse(text).unwrap();
        let view = app
            .update(|cx| cx.new(|_| TestComment { text, width: Some(px(170.)), ..Default::default() }));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.run_until_parked();
        let bounds = cx.debug_bounds("message").unwrap();
        let rem_size = cx.update(|window, _| window.rem_size());
        let icon = rem_size * 0.9;
        let line = (rem_size * 1.56).round();
        assert!(bounds.size.height > line);
        for (x, y, count) in [
            (icon / 2., line / 2., 1),
            (icon + px(5.), line / 2., 2),
            (px(4.), line * 1.5, 3),
        ] {
            cx.simulate_click(bounds.origin + point(x, y), Modifiers::default());
            cx.run_until_parked();
            cx.update(|_, cx| assert_eq!(view.read(cx).opened, vec![url.clone(); count]));
        }
    }

    fn repeated_mentions_open_the_same_space_without_linking_extra_at_signs(app: &mut TestAppContext) {
        let uid = std::num::NonZeroU64::new(570041658).unwrap();
        let view = app.update(|cx| {
            cx.new(|_| TestComment {
                text: "@sl星宫六喰 @sl星宫六喰 @@@@@@@@sl星宫六喰",
                reference: "@sl星宫六喰",
                mentions: BTreeMap::from([("sl星宫六喰".into(), uid)]),
                ..Default::default()
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.run_until_parked();
        let word = cx.debug_bounds("word").unwrap();
        let bounds = cx.debug_bounds("message").unwrap();
        let width = word.size.width;
        let right = bounds.left() + width * 3. + px(8.) * 9.;
        for (x, count) in [
            (word.center().x, 1),
            (bounds.left() + width * 1.5, 2),
            (right - width - px(6.), 2),
            (right - width / 2., 3),
        ] {
            cx.simulate_click(point(x, bounds.center().y), Modifiers::default());
            cx.run_until_parked();
            cx.update(|_, cx| assert_eq!(view.read(cx).spaces, vec![SpaceLink::home(uid); count]));
        }
    }

    fn word_and_trailing_icon_open_the_same_search_without_capturing_following_text(
        app: &mut TestAppContext,
    ) {
        let url = Url::parse("https://search.bilibili.com/all?keyword=Rust+GPUI").unwrap();
        assert_eq!(PageLink::from_url(&url), Some(PageLink::Search("Rust GPUI".into())));
        let link = CommentLink {
            url: url.clone(),
            title: None,
            icon: None,
            kind: CommentLinkKind::WordSearch { match_once: true },
        };
        let view = app.update(|cx| {
            cx.new(|_| TestComment {
                text: "徽剑案后文",
                reference: "徽剑案",
                links: BTreeMap::from([("徽剑案".into(), link)]),
                ..Default::default()
            })
        });
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.run_until_parked();
        let word = cx.debug_bounds("word").unwrap();
        let y = cx.debug_bounds("message").unwrap().center().y;
        let rem_size = cx.update(|window, _| window.rem_size());
        let icon = rem_size * 0.72;
        let icon_y = y;
        for (position, count) in [
            (point(word.center().x, y), 1),
            (point(word.right() + icon / 2., icon_y), 2),
            (point(word.right() + icon + px(4.), y), 2),
        ] {
            cx.simulate_click(position, Modifiers::default());
            cx.run_until_parked();
            cx.update(|_, cx| assert_eq!(view.read(cx).opened, vec![url.clone(); count]));
        }
    }
}
