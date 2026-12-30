use super::*;
use crate::kit::{
    controls::{ButtonVariant, button, switch_row},
    tabs::Swipe,
};
use ui_nsh_widgets::sheet::{dialog, modal_backdrop, modal_scrim};

impl AccountPage {
    fn directory_enabled(self) -> bool {
        !self.reading.get() && !self.mode.with(AccountMode::is_saving)
    }

    fn has_accounts(self) -> bool {
        self.rows.with(|rows| rows.len() > 1)
    }

    fn phone_hint(self) -> String {
        if self.reading.get() && !self.has_accounts() {
            return "正在读取本机账号…".into();
        }
        let message = self.message.get();
        if !message.is_empty() {
            return message;
        }
        if self.has_accounts()
            && let LoginRequest::ForPurpose(target) = self.login_request()
        {
            return format!("添加账号后将用于「{}」", target.purpose.label());
        }
        if self.scope.get() == Some(Purpose::Main)
            && self.snapshot.with(|s| {
                s.as_ref().is_some_and(|saved| {
                    let main = saved.selected[Purpose::Main.index()].1;
                    saved
                        .selected
                        .iter()
                        .any(|(key, value)| *key != Purpose::Main && *value == main)
                })
            })
        {
            return "跟随主账号的用途将同步切换".into();
        }
        String::new()
    }

    fn scope_choices() -> impl Iterator<Item = Option<Purpose>> {
        std::iter::once(None).chain(Purpose::ALL.map(Some))
    }

    fn scopes(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("account-scopes")
            .flex_row()
            .flex_none()
            .px(px(tokens::space::SM))
            .py(px(tokens::space::SM))
            .children(Self::scope_choices().enumerate().map(|(index, key)| {
                let (glyph, short) = match key {
                    None => (VIEW_GRID, "全部"),
                    Some(Purpose::Main) => (PROFILE, "主账号"),
                    Some(Purpose::History) => (HISTORY, "历史"),
                    Some(Purpose::Recommendations) => (SEARCH, "推荐搜索"),
                    Some(Purpose::Playback) => (PLAY, "取流"),
                };
                let title = key.map_or("所有用途", Purpose::label);
                let selected = move || self.scope.get() == key;
                let ink = move || {
                    if selected() {
                        tokens::ACCENT.rgba()
                    } else {
                        tokens::MUTED.rgba()
                    }
                };
                view()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_center()
                    .min_h(move || px(if ctx.get().is_landscape() { 44. } else { 70. }))
                    .gap(px(tokens::space::XS))
                    .rounded(px(tokens::radius::MD))
                    .bg(move || {
                        if selected() {
                            tokens::active_fill_rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .active(|v| v.bg(tokens::PRESSED))
                    .test_id(&format!("account-scope-{index}"))
                    .role(AccessibilityRole::Tab)
                    .label(title)
                    .disabled(move || !self.directory_enabled())
                    .accessibility_state(move || AccessibilityState {
                        selected: selected(),
                        disabled: !self.directory_enabled(),
                        ..Default::default()
                    })
                    .on_press(move || self.perform(Command::Scope(key)))
                    .child(when(
                        move || !ctx.get().is_landscape(),
                        move || icon(glyph, 25., ink),
                    ))
                    .child(
                        text(move || {
                            if ctx.get().content_width() < 380. {
                                short
                            } else {
                                title
                            }
                        })
                        .text_size(px(TypeScale::HANDHELD.label))
                        .text_color(ink)
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1),
                    )
            }))
    }

    pub(super) fn phone_directory(self) -> View {
        let ctx = self.shell.ui_ctx;
        let hint = computed(move || self.phone_hint());
        let columns = computed(move || {
            if ctx.get().content_width() >= 600. {
                2
            } else {
                1
            }
        });
        let directory = crate::kit::tabs::swipe_tabs(self.shell, move |swipe| {
            if matches!(
                self.mode.get_untracked(),
                AccountMode::Directory { remove: None }
            ) && !self.reading.get_untracked()
                && untracked(|| self.has_accounts())
                && let Some(scope) =
                    swipe.neighbor(Self::scope_choices(), self.scope.get_untracked())
            {
                self.perform(Command::Scope(scope));
            }
        });
        directory.flex_1().min_h_0().items_center().child(
            view()
                .w_full()
                .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                .flex_1()
                .min_h_0()
                .child(when(move || self.has_accounts(), move || self.scopes()))
                .child(when(
                    move || !hint.with(String::is_empty),
                    move || {
                        text(move || hint.get())
                            .px(px(tokens::space::LG))
                            .text_size(px(TypeScale::HANDHELD.meta))
                            .text_color(tokens::MUTED)
                            .number_of_lines(2)
                    },
                ))
                .child(
                    list(
                        move || self.rows.with(|rows| rows.len().div_ceil(columns.get())),
                        move |at| {
                            view().child(dynamic(move || {
                                let count = columns.get();
                                let start = at.index() * count;
                                let items = self.rows.with(|rows| {
                                    rows.get(start..(start + count).min(rows.len()))
                                        .map(<[_]>::to_vec)
                                })?;
                                Some(view().flex_row().gap(px(tokens::space::MD)).children(
                                    items.into_iter().filter_map(|row| {
                                        let Command::Select(mid) = row.command else {
                                            return None;
                                        };
                                        Some(self.phone_card(row, mid))
                                    }),
                                ))
                            }))
                        },
                    )
                    .flex_1()
                    .min_h_0()
                    .estimated_item_size(px(102.))
                    .on_scroll_drag_start(move |_: &Point<Points>| self.revealed.set(None))
                    .content_padding_x(px(tokens::space::LG))
                    .content_padding_y(px(tokens::space::SM))
                    .row_gap(px(tokens::space::SM)),
                )
                .child(self.phone_actions()),
        )
    }

    fn phone_actions(self) -> View {
        let ctx = self.shell.ui_ctx;
        let action = move |glyph, title: &'static str, command| {
            let primary = command == Command::Login;
            let ink = move || {
                if primary {
                    tokens::ACCENT.rgba()
                } else {
                    tokens::INK.rgba()
                }
            };
            view()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .min_h(move || px(if ctx.get().is_landscape() { 56. } else { 104. }))
                .style_when(move || ctx.get().is_landscape(), |s| s.flex_row())
                .gap(px(tokens::space::SM))
                .rounded(px(tokens::radius::XL))
                .border(tokens::hairline_width)
                .border_color(tokens::hairline)
                .bg(if primary {
                    tokens::SELECTION
                } else {
                    tokens::SURFACE
                })
                .active(|v| v.bg(tokens::PRESSED))
                .role(AccessibilityRole::Button)
                .label(title)
                .disabled(move || !self.directory_enabled())
                .on_press(move || self.perform(command))
                .child(icon(glyph, 38., ink))
                .child(
                    text(title)
                        .text_color(ink)
                        .text_size(px(TypeScale::HANDHELD.body))
                        .font_weight(FontWeight::MEDIUM),
                )
        };
        view()
            .flex_row()
            .flex_none()
            .gap(px(tokens::space::MD))
            .px(px(tokens::space::LG))
            .py(px(tokens::space::MD))
            .child(when(
                move || self.has_accounts() && self.can_authorize_device(),
                move || {
                    action(SCAN_LINE, "扫码授权", Command::AuthorizeDevice)
                        .test_id("account-authorize")
                },
            ))
            .child(action(PLUS, "添加账号", Command::Login).test_id("account-add"))
    }

    fn phone_card(self, row: Row<Purpose>, mid: Option<NonZeroU64>) -> View {
        let ctx = self.shell.ui_ctx;
        let id = mid.map_or_else(|| "guest".to_owned(), |mid| mid.to_string());
        let selected = row.selected;
        let enabled = move || self.directory_enabled();
        let health = computed(move || {
            self.profiles
                .with(|profiles| Some(profiles.get(&mid?)?.health))
        });
        let account = mid.map_or_else(
            || row.label.clone(),
            |mid| format!("{}，UID {mid}", row.label),
        );
        let description = if row.detail.is_empty() {
            account.clone()
        } else {
            format!("{account}，{}", row.detail)
        };
        let size = if mid.is_some() { 68. } else { 48. };
        let avatar = match mid {
            Some(mid) => self
                .avatar(mid, size)
                .test_id(&format!("account-avatar-{mid}")),
            None => view()
                .size(px(size))
                .flex_none()
                .rounded(px(size / 2.))
                .items_center()
                .justify_center()
                .bg(tokens::RAISED)
                .child(icon(HIDDEN, size * 0.5, || tokens::MUTED.rgba())),
        };
        let identity = view()
            .test_id(&format!("account-select-{id}"))
            .role(AccessibilityRole::Button)
            .label(move || match health.get() {
                Some(LoginHealth::Valid) => format!("{description}，本机登录有效"),
                Some(LoginHealth::SignIn) => format!("{description}，需重新登录"),
                Some(LoginHealth::Unknown) => format!("{description}，暂未验证"),
                _ => description.clone(),
            })
            .disabled(move || !enabled())
            .accessibility_state(move || AccessibilityState {
                selected,
                disabled: !enabled(),
                ..Default::default()
            })
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .min_h(move || {
                px(if mid.is_none() {
                    76.
                } else if ctx.get().is_landscape() {
                    84.
                } else {
                    100.
                })
            })
            .pl(px(tokens::space::LG))
            .pr(px(tokens::space::LG))
            .py(px(tokens::space::SM))
            .gap(px(tokens::space::LG))
            .active(|v| v.bg(tokens::PRESSED))
            .on_press(move || {
                if self.revealed.get_untracked().is_some() {
                    self.revealed.set(None);
                } else if !selected && enabled() {
                    self.perform(Command::Select(mid));
                }
            })
            .child(
                view()
                    .flex_none()
                    .w(px(68.))
                    .items_center()
                    .child(avatar)
                    .child(when(
                        move || health.get() == Some(LoginHealth::Valid),
                        || {
                            view()
                                .absolute()
                                .right(px(3.))
                                .bottom(px(3.))
                                .size(px(15.))
                                .rounded(px(7.5))
                                .bg(tokens::status::SUCCESS)
                                .border(px(2.))
                                .border_color(tokens::SURFACE)
                        },
                    )),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(tokens::space::XS))
                    .child(
                        label(row.label, TypeScale::HANDHELD.section, PRIMARY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .max_w_full(),
                    )
                    .child(dynamic(move || {
                        let (detail, tone) = match health.get() {
                            Some(LoginHealth::SignIn) => {
                                ("需重新登录".to_owned(), tokens::status::DANGER)
                            }
                            Some(LoginHealth::Unknown) => ("暂未验证".to_owned(), tokens::MUTED),
                            _ => (row.detail.clone(), tokens::MUTED),
                        };
                        (!detail.is_empty()).then(|| {
                            text(detail)
                                .text_size(px(TypeScale::HANDHELD.meta))
                                .text_color(tone)
                                .number_of_lines(2)
                        })
                    })),
            )
            .children(selected.then(|| icon(CHECK_CIRCLE, 22., || tokens::ACCENT.rgba())));
        let card = view()
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .rounded(px(tokens::radius::XL))
            .border_1()
            .border_color(move || {
                if selected {
                    tokens::ACCENT.rgba()
                } else {
                    tokens::hairline()
                }
            })
            .bg(if selected {
                tokens::SELECTION
            } else {
                tokens::SURFACE
            })
            .overflow_hidden();
        let Some(mid) = mid else {
            return card.child(identity);
        };
        const WIDTH: f32 = 84.;
        let open = computed(move || self.revealed.get() == Some(mid));
        let x = animated_value(0.);
        let slide = x.interpolate(&[-WIDTH, 0.], &[-WIDTH, 0.]);
        let settle = move |show| {
            let target = if show { -WIDTH } else { 0. };
            if untracked(reduce_motion) {
                x.set(target);
            } else {
                let _ = x.timing(target, 140., Easing::EaseOut);
            }
        };
        effect(move || settle(open.get()));
        let remove = move || {
            if enabled() {
                self.perform(Command::Remove(mid));
            }
        };
        card.pan_activation(PanActivation::horizontal(px(10.), px(12.)))
            .pan_values(Some(&x), None)
            .pan_enabled(enabled)
            .on_pan_start(move |_: &PanEvent| {
                if !open.get_untracked() {
                    self.revealed.set(None);
                }
            })
            .on_pan_end(move |event: &PanEvent| {
                let visible = open.get_untracked();
                let show = enabled()
                    && match Swipe::from_drag(event, WIDTH * 0.4) {
                        Some(Swipe::Next) => true,
                        Some(Swipe::Previous) => false,
                        None => visible,
                    };
                if show == visible {
                    settle(show);
                } else {
                    self.revealed.set(show.then_some(mid));
                }
            })
            .child(
                identity
                    .bind_translate_x(&slide)
                    .accessibility_actions(vec![nsh_core::AccessibilityActionDef {
                        name: "remove".into(),
                        label: Some("移除账号".into()),
                    }])
                    .on_accessibility_action(move |name: &str| {
                        if name == "remove" {
                            remove();
                        }
                    }),
            )
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(WIDTH))
                    .bind_translate_x(&slide.add(WIDTH))
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::XS))
                    .bg(tokens::status::DANGER_TINT)
                    .active(|v| v.bg(tokens::PRESSED))
                    .role(AccessibilityRole::Button)
                    .label(format!("移除账号，{account}"))
                    .test_id(&format!("account-remove-{mid}"))
                    .accessibility_elements_hidden(move || !open.get())
                    .disabled(move || !open.get() || !enabled())
                    .on_press(move || {
                        if open.get_untracked() {
                            remove();
                        }
                    })
                    .child(icon(ERASE, 24., || tokens::status::DANGER.rgba()))
                    .child(label(
                        "移除",
                        TypeScale::HANDHELD.label,
                        tokens::status::DANGER,
                    )),
            )
    }

    pub(super) fn confirm_removal(self, mid: NonZeroU64) -> View {
        let ctx = self.shell.ui_ctx;
        let cloud = signal(false);
        let name = self
            .snapshot
            .with(|s| {
                s.as_ref()?
                    .accounts
                    .iter()
                    .find(|a| a.mid == mid)
                    .map(|a| a.name.clone())
            })
            .unwrap_or_else(|| format!("UID {mid}"));
        let used = self.snapshot.with(|s| {
            s.as_ref().is_some_and(|saved| {
                saved
                    .selected
                    .iter()
                    .any(|(_, value)| *value == Identity::Saved(mid))
            })
        });
        let detail = if used {
            format!("移除「{name}」后，相关用途改用游客模式。")
        } else {
            format!("从本机移除「{name}」？")
        };
        let confirm = move || {
            self.perform(if cloud.get_untracked() {
                Command::ConfirmCloudLogout(mid)
            } else {
                Command::ConfirmLocalRemove(mid)
            })
        };
        let actions = view()
            .flex_row()
            .gap(px(tokens::space::MD))
            .px(px(tokens::space::MD))
            .child(
                button(
                    ctx,
                    None,
                    "取消",
                    ButtonVariant::Outlined,
                    || false,
                    || false,
                    || true,
                    move || self.leave(),
                )
                .flex_1()
                .min_h(px(tokens::MIN_TOUCH_TARGET)),
            )
            .child(
                button(
                    ctx,
                    None,
                    "移除",
                    ButtonVariant::Destructive,
                    || false,
                    || false,
                    || true,
                    confirm,
                )
                .flex_1()
                .min_h(px(tokens::MIN_TOUCH_TARGET))
                .test_id("account-remove-confirm"),
            );
        let options = view()
            .gap(px(tokens::space::MD))
            .child(
                switch_row(
                    ctx,
                    None,
                    "同时退出云端登录",
                    None,
                    || false,
                    move || cloud.get(),
                    || true,
                    move || cloud.update(|value| *value = !*value),
                )
                .test_id("account-cloud-logout"),
            )
            .child(actions);
        modal_backdrop(modal_scrim, move || self.leave())
            .pt(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
            .pb(move || px(ctx.get().overscan_padding().bottom + tokens::space::SM))
            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::LG))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
            .items_center()
            .justify_center()
            .child(dialog(
                view()
                    .test_id("account-remove-dialog")
                    .map(crate::kit::transition::dialog(ctx)),
                ctx,
                "移除账号",
                Some(detail.into()),
                options,
            ))
    }
}
