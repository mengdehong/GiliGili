use super::*;

impl Details {
    pub(super) fn large_workspace(self) -> View {
        let frame = self.inline;
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .test_id("large-detail")
            .child(when(
                move || !self.player.fills_window() && !self.player.showing_story(),
                move || self.summary(frame),
            ))
            .child(
                self.inspector(
                    self.detail_tabs(),
                    self.browser_body(std::convert::identity, move |tab| self.section(tab)),
                    when(
                        move || !self.player.fills_window(),
                        move || self.discussion.replies(),
                    ),
                )
                .test_id("detail-browser"),
            )
    }

    fn summary(self, g: Memo<Layout>) -> View {
        let ctx = self.shell.ui_ctx;
        let data = self.data.get();
        let video = &data.video;
        let local = data.local().is_some();
        let owner = if local {
            "离线播放".to_owned()
        } else {
            video.owner.clone()
        };
        let stats = format_stats_line(video.stats.as_ref());
        let has_stats = !stats.is_empty();
        let preview = intro_preview(&video.description);
        let compact = move || g.get().summary_h < 100.;
        let tv = ctx.get_untracked().is_tv();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let avatar = video.owner_avatar.clone();
        let show_profile = self.author().is_some();
        let author = view()
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(tokens::space::SM))
            .when(show_profile, |v| {
                v.role(AccessibilityRole::Button)
                    .label("UP 主空间")
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    })
            })
            .child((!local).then(|| rich::avatar(avatar.as_deref(), if tv { 32. } else { 26. })))
            .child(
                text(owner)
                    .text_size(px(scale.label))
                    .text_color(rgb(tokens::INK))
                    .number_of_lines(1)
                    .flex_shrink(1.)
                    .min_w_0(),
            );
        let actions = view()
            .test_id("detail-action-bar")
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(tv.then(|| {
                action_pill(
                    ctx,
                    PLAY,
                    "全屏播放",
                    || false,
                    move || self.focus.get() == Focus::Fullscreen,
                    move || self.player.set_full(true),
                )
                .test_id("detail-play-fullscreen")
            }))
            .child(data.is_upload().then(|| self.saved.view(self)))
            .child(self.can_download().then(|| {
                icon_button(
                    ctx,
                    DOWNLOAD,
                    "下载",
                    move || self.focus.get() == Focus::Download,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.request_download();
                    },
                )
                .test_id("download-open")
            }))
            .child(show_profile.then(|| {
                icon_button(
                    ctx,
                    PROFILE,
                    "UP 主空间",
                    move || self.focus.get() == Focus::Author,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.open_author();
                    },
                )
                .test_id("detail-creator")
            }))
            .child((!tv && !local).then(|| {
                icon_button(
                    ctx,
                    SHARE,
                    "分享",
                    || false,
                    || false,
                    move || {
                        self.shell.note_touch_input();
                        self.player.share_video();
                    },
                )
                .test_id("detail-share")
            }));
        view()
            .test_id("detail-left-info")
            .absolute()
            .left(move || px(g.get().x))
            .top(move || px(g.get().y + g.get().player_h))
            .w(move || px(g.get().player_w))
            .h(move || px(g.get().summary_h))
            .overflow_hidden()
            .bg(rgb(tokens::BG))
            .border_b_1()
            .border_color(tokens::hairline())
            .px(px(tokens::space::MD))
            .pt(move || px(if compact() { 0. } else { tokens::space::SM }))
            .gap(px(tokens::space::XS))
            .child(when(
                move || g.get().summary_h >= 70.,
                move || {
                    text(move || self.player.display_title())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(tokens::INK))
                        .text_size(px(scale.section))
                        .number_of_lines(move || if g.get().summary_h >= 150. { 2_u32 } else { 1 })
                },
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(author)
                    .child(actions),
            )
            .child(when(move || !compact() && has_stats, {
                move || {
                    text(stats.clone())
                        .test_id("detail-stats-line")
                        .text_size(px(scale.meta))
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(1)
                }
            }))
            .child((!preview.is_empty()).then(|| {
                when(
                    move || g.get().summary_h >= 190.,
                    move || {
                        text(preview.clone())
                            .test_id("detail-intro-preview")
                            .text_size(px(scale.body))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(2)
                    },
                )
            }))
    }
}
