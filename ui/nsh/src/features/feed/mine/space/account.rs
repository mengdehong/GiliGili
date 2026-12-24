use super::*;
use crate::kit::status::Notice;
use app_core::space::account::{OwnSpace, PrivacySetting, ProfileFields, Sex};

enum Data {
    Profile(ProfileFields),
    Privacy(Vec<PrivacySetting>),
    Records(Vec<(String, String)>),
}

fn read(client: OwnSpace, section: AccountSection) -> Result<Data, RequestError> {
    match section {
        AccountSection::Profile => client.profile().map(|p| Data::Profile(p.fields)),
        AccountSection::Privacy => client.privacy().map(Data::Privacy),
        AccountSection::Security => {
            let mut rows = vec![];
            match client.devices() {
                Ok(devices) => rows.extend(devices.into_iter().map(|d| {
                    (
                        d.device_name.unwrap_or_else(|| "登录设备".into()),
                        [
                            d.is_current_device
                                .unwrap_or(false)
                                .then(|| "当前设备".into()),
                            d.source,
                            d.latest_login_at,
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · "),
                    )
                })),
                Err(e) => rows.push(("登录设备".into(), describe(&e))),
            }
            match client.login_history() {
                Ok(history) => rows.extend(history.into_iter().map(|h| {
                    (
                        h.time_at.unwrap_or_else(|| "登录记录".into()),
                        [h.geo, h.ip]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                })),
                Err(e) => rows.push(("登录记录".into(), describe(&e))),
            }
            Ok(Data::Records(rows))
        }
        AccountSection::Coins | AccountSection::Experience => {
            let records = if section == AccountSection::Coins {
                client.coin_history()?
            } else {
                client.experience_history()?
            };
            Ok(Data::Records(
                records
                    .into_iter()
                    .map(|r| (r.reason, format!("{}   {}", r.time, r.delta)))
                    .collect(),
            ))
        }
    }
}

#[derive(Clone, Copy)]
struct Form {
    b: Browser,
    owner: Owner,
    uid: NonZeroU64,
    busy: Signal<bool>,
    status: Signal<String>,
}

impl Form {
    fn save(self, write: impl FnOnce(OwnSpace) -> Result<(), RequestError> + Send + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.status.set("正在保存…".into());
        let client = self.b.shell.client.get();
        let owner = self.owner;
        let uid = self.uid;
        let b = self.b;
        let epoch = b.shell.identity_epoch.get_untracked();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| write(app.own_space_client(uid)?))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                if result.is_ok() {
                    b.refresh_mine();
                    b.space.load(b, uid, true);
                }
                if owner.is_live() {
                    self.busy.set(false);
                    match result {
                        Ok(()) => b.space.refresh_account(),
                        Err(e) => self.status.set(describe(&e)),
                    }
                }
            });
        });
    }

    fn submit(
        self,
        caption: &'static str,
        changed: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .child(
                label(
                    move || {
                        let msg = self.status.get();
                        if msg.is_empty() && changed() {
                            "保存后同步至哔哩哔哩".into()
                        } else {
                            msg
                        }
                    },
                    13.,
                    tokens::MUTED,
                )
                .flex_1()
                .min_w_0(),
            )
            .child(controls::button(
                self.b.shell.ui_ctx,
                None,
                caption,
                controls::ButtonVariant::Primary,
                || false,
                || false,
                move || !self.busy.get() && changed(),
                press,
            ))
    }

    fn profile(self, fields: &ProfileFields) -> View {
        let ctx = self.b.shell.ui_ctx;
        let name = signal(fields.uname.clone());
        let sign = signal(fields.sign.clone().unwrap_or_default());
        let date = signal(
            fields
                .birthday
                .clone()
                .filter(|d| d != "0000-00-00")
                .unwrap_or_default(),
        );
        let sex = signal(fields.sex);
        let draft = move || ProfileFields {
            uname: name.get().trim().into(),
            sign: Some(sign.get()).filter(|s| !s.is_empty()),
            birthday: Some(date.get().trim().to_owned()).filter(|s| !s.is_empty()),
            sex: sex.get(),
        };
        let original = stored(untracked(draft));
        let row = |title: &'static str| {
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(8.))
                .child(label(title, 14., tokens::INK).w(px(68.)))
        };
        let field = |title: &'static str, placeholder: &'static str, value: Signal<String>| {
            row(title).child(
                view()
                    .flex_1()
                    .min_w_0()
                    .bg(tokens::POPOVER)
                    .border_1()
                    .border_color(tokens::hairline_strong)
                    .px(px(10.))
                    .rounded(px(tokens::radius::SM))
                    .child(
                        nsh_core::element::input()
                            .w_full()
                            .h(px(36.))
                            .text_color(tokens::INK)
                            .caret_color(Hsla::from(tokens::ACCENT.rgba()))
                            .text_size(px(14.))
                            .placeholder(placeholder)
                            .placeholder_color(Hsla::from(tokens::META.rgba()))
                            .value(move || value.get())
                            .disabled(move || self.busy.get())
                            .on_change(move |v: &str| {
                                value.set(v.into());
                                self.status.set(String::new());
                            }),
                    ),
            )
        };
        let avatar = self.b.mine_state.user.with_untracked(|u| u.avatar.clone());
        view()
            .w_full()
            .child(
                row("头像")
                    .child(crate::kit::media::avatar(avatar.as_deref(), 44.))
                    .child(controls::button(
                        ctx,
                        None,
                        "选择并更换头像",
                        controls::ButtonVariant::Ghost,
                        || false,
                        || false,
                        move || !self.busy.get() && original.with(|v| *v == draft()),
                        move || {
                            let mut request = nsh_core::picker::PickRequest::default();
                            request.max_dimension = Some(DevicePixels(1024));
                            let answer = nsh_core::element::pick_images(request);
                            spawn(async move {
                                if let Some(file) = answer.await.into_iter().next() {
                                    self.save(move |client| {
                                        client.upload_avatar_bytes(file.data.bytes())
                                    });
                                }
                            });
                        },
                    )),
            )
            .child(field("昵称", "输入昵称", name))
            .child(field("个性签名", "输入个性签名", sign))
            .child(row("性别").children(Sex::ALL.map(|s| {
                controls::pill_button(
                    ctx,
                    None,
                    s.label(),
                    || false,
                    move || sex.get() == s,
                    move || {
                        if !self.busy.get_untracked() {
                            sex.set(s);
                        }
                    },
                )
            })))
            .child(field("出生日期", "YYYY-MM-DD", date))
            .child(controls::divider())
            .child(self.submit(
                "保存资料",
                move || original.with(|v| *v != draft()),
                move || {
                    let fields = untracked(draft);
                    if fields.birthday.is_none() && original.with(|v| v.birthday.is_some()) {
                        self.status.set("出生日期须采用 YYYY-MM-DD 格式".into());
                        return;
                    }
                    self.save(move |client| client.save_profile(&fields));
                },
            ))
    }

    fn privacy(self, initial: &[PrivacySetting]) -> View {
        let ctx = self.b.shell.ui_ctx;
        if initial.is_empty() {
            return Notice::Empty.inline(ctx, "暂无可编辑项");
        }
        let original = stored(initial.to_vec());
        let values = signal(initial.to_vec());
        view()
            .w_full()
            .child(self.submit(
                "保存空间隐私",
                move || original.with(|old| values.with(|v| old != v)),
                move || {
                    let changes: Vec<_> = original.with(|old| {
                        values.with_untracked(|v| {
                            v.iter()
                                .zip(old)
                                .filter_map(|(new, old)| (new != old).then_some(*new))
                                .collect()
                        })
                    });
                    self.save(move |client| client.save_privacy(&changes));
                },
            ))
            .child(controls::divider())
            .children(initial.iter().enumerate().map(|(i, setting)| {
                controls::switch_row(
                    ctx,
                    None,
                    setting.key.label(),
                    None,
                    || false,
                    move || values.with(|v| v[i].enabled),
                    move || !self.busy.get(),
                    move || values.update(|v| v[i].enabled = !v[i].enabled),
                )
            }))
    }
}

impl Space {
    pub(in crate::features::feed) fn refresh_account(self) {
        self.refresh.update(|n| *n = n.wrapping_add(1));
    }

    pub(in crate::features::feed) fn account(
        self,
        b: Browser,
        uid: NonZeroU64,
        section: AccountSection,
    ) -> View {
        let ctx = b.shell.ui_ctx;
        let data = signal_with(None, SignalEquals::Never);
        let task = Task::new();
        effect(move || {
            self.refresh.get();
            data.set(None);
            b.shell.load(
                task,
                Priority::Interactive,
                move |app| {
                    let result = read(app.own_space_client(uid)?, section)?;
                    app.verify_reader(
                        app_core::accounts::Purpose::Main,
                        app_core::accounts::Identity::Saved(uid),
                    )?;
                    Ok(result)
                },
                move |result| data.set(Some(Rc::new(result))),
            );
        });
        view()
            .flex_1()
            .min_h_0()
            .test_id("space-account")
            .child(dynamic(move || {
                let Some(result) = data.get() else {
                    return Notice::Loading.panel(ctx, "正在加载…", None);
                };
                let content = match result.as_ref() {
                    Err(e) => {
                        return Notice::Error.action(
                            ctx,
                            describe(e),
                            "重试",
                            || false,
                            move || self.refresh_account(),
                        );
                    }
                    Ok(Data::Records(items)) if items.is_empty() => {
                        return Notice::Empty.panel(ctx, "暂无记录", None);
                    }
                    Ok(Data::Records(items)) => {
                        let rows = stored(items.clone());
                        return view().flex_1().child(
                            list(
                                move || rows.with(|v| v.len()),
                                move |at| {
                                    let index = at.index();
                                    let (title, desc) =
                                        rows.with(|v| v.get(index).cloned().unwrap_or_default());
                                    view().w_full().items_center().child(
                                        view()
                                            .w_full()
                                            .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                                            .p(px(12.))
                                            .border_b_1()
                                            .border_color(tokens::hairline)
                                            .gap(px(4.))
                                            .child(label(title, 14., tokens::INK))
                                            .child(label(desc, 13., tokens::MUTED)),
                                    )
                                },
                            )
                            .flex_1()
                            .estimated_item_size(px(64.)),
                        );
                    }
                    Ok(data) => {
                        let form = Form {
                            b,
                            uid,
                            owner: Owner::current(),
                            busy: signal(false),
                            status: signal(String::new()),
                        };
                        match data {
                            Data::Profile(fields) => form.profile(fields),
                            Data::Privacy(settings) => form.privacy(settings),
                            Data::Records(_) => unreachable!(),
                        }
                    }
                };
                view().flex_1().min_h_0().child(
                    scroll().flex_1().child(
                        view()
                            .w_full()
                            .items_center()
                            .p(px(16.))
                            .child(controls::grouped_surface(ctx, content)),
                    ),
                )
            }))
    }
}
