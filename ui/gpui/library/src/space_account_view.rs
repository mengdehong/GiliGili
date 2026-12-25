use std::num::NonZeroU64;
use crate::relations_view::host;
use ui_nsh_widgets::relations::{AccountAction as A, ProfileForm, Records};

use app_core::{
    RequestError,
    space::account::{OwnSpace, Profile, ProfileFields, Sex, BalanceRecord, LoginDevice, LoginRecord},
};
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, PathPromptOptions, Subscription, Task, Window,
    base::input::{InputState, TextareaState},
    component::{input::Textarea},
    div,
    prelude::*,
    rgb,
};

use ui_account::privacy::PrivacyForm;
use ui_core::snapshot::{Load, Read};
use ui_kit::ui::{
    self, Palette,
    settings::{self, hint},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    Profile,
    Privacy,
    Security,
    Balance(BalanceKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BalanceKind {
    Coins,
    Experience,
}

impl Section {
    pub fn menu_sections(self) -> [Self; 3] {
        let balance = match self {
            Self::Balance(kind) => kind,
            _ => BalanceKind::Coins,
        };
        [Self::Privacy, Self::Security, Self::Balance(balance)]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Profile => "账号资料",
            Self::Privacy => "空间隐私",
            Self::Security => "登录与安全",
            Self::Balance(_) => "硬币与经验",
        }
    }
}

enum SectionData {
    Profile(Profile),
    Privacy(PrivacyForm),
    Security {
        devices: Read<Vec<LoginDevice>>,
        logins: Read<Vec<LoginRecord>>,
    },
    Balance(Vec<BalanceRecord>),
}

pub enum SpaceAccountEvent {
    ProfileChanged,
    SelectSection(Section),
}

pub struct SpaceAccountView {
    events: async_channel::Sender<A>,
    uid: NonZeroU64,
    avatar: Option<String>,
    palette: Palette,
    section: Section,
    pending_section: Option<Section>,
    data: Load<SectionData>,
    pending: Option<Task<()>>,
    status: Option<String>,
    nickname: Entity<InputState>,
    signature: Entity<TextareaState>,
    birthday: Entity<InputState>,
    sex: Sex,
    _input_changes: [Subscription; 3],
}

impl EventEmitter<SpaceAccountEvent> for SpaceAccountView {}

impl SpaceAccountView {
    pub fn new(uid: NonZeroU64, section: Section, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nickname = cx.new(|cx| InputState::new(window, cx).placeholder("输入昵称"));
        let signature = cx.new(|cx| TextareaState::new(window, cx).placeholder("输入个性签名"));
        let birthday = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD"));
        let input_changes = [
            cx.observe(&nickname, |_, _, cx| cx.notify()),
            cx.observe(&signature, |_, _, cx| cx.notify()),
            cx.observe(&birthday, |_, _, cx| cx.notify()),
        ];
        let mut view = Self {
            events: host::events(window, cx, Self::dispatch),
            uid,
            avatar: None,
            palette: Palette::LIGHT,
            section,
            pending_section: None,
            data: Load::Loading,
            pending: None,
            status: None,
            nickname,
            signature,
            birthday,
            sex: Sex::default(),
            _input_changes: input_changes,
        };
        view.load(section, window, cx);
        view
    }

    pub fn set_avatar(&mut self, avatar: Option<String>, cx: &mut Context<Self>) {
        self.avatar = avatar;
        cx.notify();
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn restore_section(&mut self, section: Section, window: &Window, cx: &mut Context<Self>) {
        if self.busy() {
            self.pending_section = (self.section != section).then_some(section);
        } else if self.section != section {
            self.load(section, window, cx);
        }
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    fn client(&self, cx: &App) -> Result<OwnSpace, RequestError> {
        ui_core::services::application(cx).own_space_client(self.uid)
    }

    fn busy(&self) -> bool {
        self.pending.is_some() && !matches!(self.data, Load::Loading)
    }

    fn request<T: Send + 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(OwnSpace) -> Result<T, RequestError> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<T, RequestError>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let client = self.client(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx.background_executor().spawn(async move { run(client?) }).await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                finish(this, result, window, cx);
                this.apply_pending_section(window, cx);
                cx.notify();
            });
        });
        self.pending = Some(task);
        cx.notify();
    }

    fn apply_pending_section(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.busy()
            && let Some(section) = self.pending_section.take()
        {
            self.load(section, window, cx);
        }
    }

    fn load(&mut self, section: Section, window: &Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.section = section;
        self.status = None;
        if section == Section::Security {
            self.pending = None;
            self.data = Load::Ready(SectionData::Security { devices: Read::Idle, logins: Read::Idle });
            self.load_devices(cx);
            self.load_logins(cx);
            return;
        }
        self.data = Load::Loading;
        self.request(
            window,
            cx,
            move |client| match section {
                Section::Profile => client.profile().map(SectionData::Profile),
                Section::Privacy => client.privacy().map(PrivacyForm::new).map(SectionData::Privacy),
                Section::Balance(BalanceKind::Coins) => client.coin_history().map(SectionData::Balance),
                Section::Balance(BalanceKind::Experience) => {
                    client.experience_history().map(SectionData::Balance)
                }
                Section::Security => unreachable!(),
            },
            |this, result, window, cx| {
                if let Ok(SectionData::Profile(profile)) = &result {
                    this.fill_profile(&profile.fields, window, cx);
                }
                this.data = result.into();
            },
        );
    }

    fn load_devices(&mut self, cx: &mut Context<Self>) {
        self.load_security(
            |client| client.devices(),
            |data| match data {
                SectionData::Security { devices, .. } => Some(devices),
                _ => None,
            },
            cx,
        );
    }

    fn load_logins(&mut self, cx: &mut Context<Self>) {
        self.load_security(
            |client| client.login_history(),
            |data| match data {
                SectionData::Security { logins, .. } => Some(logins),
                _ => None,
            },
            cx,
        );
    }

    fn load_security<T: Send + 'static>(
        &mut self,
        fetch: fn(OwnSpace) -> Result<Vec<T>, RequestError>,
        field: fn(&mut SectionData) -> Option<&mut Read<Vec<T>>>,
        cx: &mut Context<Self>,
    ) {
        let client = self.client(cx);
        if let Load::Ready(data) = &mut self.data
            && let Some(state) = field(data)
        {
            let task = cx.spawn(async move |view, cx| {
                let result = cx.background_executor().spawn(async move { fetch(client?) }).await;
                let _ = view.update(cx, |this, cx| {
                    if let Load::Ready(data) = &mut this.data
                        && let Some(state) = field(data)
                    {
                        *state = result.into();
                        cx.notify();
                    }
                });
            });
            *state = Read::Loading { _task: task };
            cx.notify();
        }
    }

    fn fill_profile(&mut self, fields: &ProfileFields, window: &mut Window, cx: &mut Context<Self>) {
        self.nickname
            .update(cx, |input, cx| input.set_value(fields.uname.clone(), window, cx));
        self.signature.update(cx, |input, cx| {
            input.set_value(fields.sign.as_deref().unwrap_or_default(), window, cx)
        });
        self.birthday.update(cx, |input, cx| {
            let birthday = fields.birthday.as_deref().filter(|date| *date != "0000-00-00");
            input.set_value(birthday.unwrap_or_default(), window, cx)
        });
        self.sex = fields.sex;
    }

    fn profile_draft(&self, cx: &App) -> ProfileFields {
        let sign = self.signature.read(cx).value().to_string();
        let birthday = self.birthday.read(cx).value().trim().to_string();
        ProfileFields {
            uname: self.nickname.read(cx).value().trim().to_string(),
            sign: (!sign.is_empty()).then_some(sign),
            birthday: (!birthday.is_empty()).then_some(birthday),
            sex: self.sex,
        }
    }

    fn save_profile(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Load::Ready(SectionData::Profile(profile)) = &self.data else {
            return;
        };
        let fields = self.profile_draft(cx);
        if fields.birthday.is_none()
            && profile
                .fields
                .birthday
                .as_deref()
                .is_some_and(|date| !date.is_empty() && date != "0000-00-00")
        {
            self.status = Some("出生日期须采用 YYYY-MM-DD 格式。".into());
            cx.notify();
            return;
        }
        self.status = None;
        self.request(
            window,
            cx,
            move |client| {
                client.save_profile(&fields)?;
                Ok(fields)
            },
            |this, result, window, cx| match result {
                Ok(fields) => {
                    this.fill_profile(&fields, window, cx);
                    if let Load::Ready(SectionData::Profile(profile)) = &mut this.data {
                        profile.fields = fields;
                    }
                    cx.emit(SpaceAccountEvent::ProfileChanged);
                }
                Err(error) => this.status = Some(error.to_string()),
            },
        );
    }

    fn choose_avatar(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.status = None;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择头像图片".into()),
        });
        self.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.request(
                                window,
                                cx,
                                move |client| client.upload_avatar(&path),
                                |this, result, _, cx| match result {
                                    Ok(()) => {
                                        cx.emit(SpaceAccountEvent::ProfileChanged);
                                    }
                                    Err(error) => this.status = Some(error.to_string()),
                                },
                            );
                        }
                    }
                    Ok(Err(_)) => this.status = Some("无法打开头像文件选择器。".into()),
                    _ => {}
                }
                this.apply_pending_section(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn save_privacy(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Load::Ready(SectionData::Privacy(form)) = &self.data else {
            return;
        };
        let changes = form.changes();
        if changes.is_empty() {
            return;
        }
        self.status = None;
        self.request(
            window,
            cx,
            move |client| client.save_privacy(&changes),
            |this, result, _, cx| match result {
                Ok(()) => {
                    if let Load::Ready(SectionData::Privacy(form)) = &mut this.data {
                        form.commit();
                    }
                    cx.emit(SpaceAccountEvent::ProfileChanged);
                }
                Err(error) => this.status = Some(error.to_string()),
            },
        );
    }

    fn render_profile(&self, profile: &Profile, cx: &Context<Self>) -> Div {
        let palette = self.palette;
        let locked = self.busy();
        let draft = self.profile_draft(cx);
        let changed = draft.uname != profile.fields.uname
            || draft.sign.as_deref().unwrap_or_default()
                != profile.fields.sign.as_deref().unwrap_or_default()
            || draft.birthday.as_deref().unwrap_or_default()
                != profile
                    .fields
                    .birthday
                    .as_deref()
                    .filter(|date| *date != "0000-00-00")
                    .unwrap_or_default()
            || draft.sex != profile.fields.sex;
        let data = ProfileForm {
            avatar: self
                .avatar
                .as_ref()
                .or(profile.face.as_ref())
                .filter(|url| !url.is_empty())
                .cloned(),
            sex: Sex::ALL.map(|sex| (sex.label(), self.sex == sex)),
            changed,
            name_changed: draft.uname != profile.fields.uname,
            busy: locked,
            status: self.status.clone(),
        };
        let slots = vec![
            settings::inset_input(&self.nickname, cx)
                .w_full()
                .disabled(locked)
                .into_any_element(),
            Textarea::new(&self.signature)
                .w_full()
                .h_full()
                .disabled(locked)
                .into_any_element(),
            settings::inset_input(&self.birthday, cx)
                .w_full()
                .disabled(locked)
                .into_any_element(),
        ];
        div().w_full().child(host::panel(
            "space-profile",
            palette,
            data,
            &self.events,
            slots,
            |data, ctx, s, tx| {
                use nsh_core::prelude::*;
                data.render(
                    ctx,
                    s,
                    |i| {
                        view().flex_1().min_w_0().max_w(px(320. * s)).child(
                            ui::nsh_host::slot(i).w_full().h(px(if i == 1 { 70. } else { 34. } * s)),
                        )
                    },
                    move |a| tx.send(a),
                )
            },
        ))
    }

    fn dispatch(&mut self, event: A, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            A::Devices => self.load_devices(cx),
            A::Logins => self.load_logins(cx),
            A::Retry => self.load(self.section, window, cx),
            A::Experience(experience) => {
                let section = Section::Balance(if experience {
                    BalanceKind::Experience
                } else {
                    BalanceKind::Coins
                });
                if section != self.section {
                    cx.emit(SpaceAccountEvent::SelectSection(section));
                }
            }
            _ if self.busy() || self.section != Section::Profile => (),
            A::Avatar => self.choose_avatar(window, cx),
            A::Save => self.save_profile(window, cx),
            A::Sex(i) => {
                if let Some(sex) = Sex::ALL.get(i) {
                    self.sex = *sex;
                    cx.notify();
                }
            }
        }
    }

    fn records(&self, id: &'static str, data: Records, retry: A) -> Div {
        div().w_full().child(host::panel(
            id,
            self.palette,
            (data, retry),
            &self.events,
            vec![],
            |(data, retry), ctx, s, tx| data.render(ctx, s, *retry, move |a| tx.send(a)),
        ))
    }

    fn security_card<T>(
        &self,
        title: &'static str,
        data: &Read<Vec<T>>,
        retry: A,
        row: impl Fn(&T) -> (String, String, Option<String>),
    ) -> Div {
        let mut records = Records {
            title: Some(title),
            rows: vec![],
            loading: false,
            error: None,
        };
        match data {
            Read::Ready(rows) => records.rows = rows.iter().map(row).collect(),
            Read::Failed(error) => records.error = Some(error.to_string()),
            _ => records.loading = true,
        }
        self.records(title, records, retry)
    }
    fn security(&self, devices: &Read<Vec<LoginDevice>>, logins: &Read<Vec<LoginRecord>>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(settings::SECTION_GAP)
            .child(self.security_card("已登录设备", devices, A::Devices, |device| {
                let name = device
                    .device_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未知设备");
                let details = [device.source.as_deref(), device.latest_login_at.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                (
                    name.into(),
                    details,
                    (device.is_current_device == Some(true)).then(|| "当前设备".into()),
                )
            }))
            .child(self.security_card("近期登录记录", logins, A::Logins, |login| {
                (
                    login.time_at.clone().unwrap_or_else(|| "—".into()),
                    login.geo.clone().unwrap_or_default(),
                    login.ip.clone(),
                )
            }))
    }
    fn balance(&self, records: &[BalanceRecord]) -> Div {
        let rows = records
            .iter()
            .map(|entry| {
                let delta = if entry.delta.parse::<f64>().is_ok_and(|n| n > 0.) {
                    format!("+{}", entry.delta)
                } else {
                    entry.delta.clone()
                };
                (entry.reason.clone(), entry.time.clone(), Some(delta))
            })
            .collect();
        self.records(
            "balance",
            Records { title: None, rows, error: None, loading: false },
            A::Retry,
        )
    }
}

impl Render for SpaceAccountView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let locked = self.busy();
        let section = self.section;
        let content = match &self.data {
            Load::Loading => self.records(
                "account-loading",
                Records {
                    title: Some("正在读取账号信息…"),
                    rows: vec![],
                    loading: true,
                    error: None,
                },
                A::Retry,
            ),
            Load::Failed(error) => self.records(
                "account-error",
                Records {
                    title: Some("无法读取账号信息"),
                    rows: vec![],
                    loading: false,
                    error: Some(error.to_string()),
                },
                A::Retry,
            ),
            Load::Ready(SectionData::Profile(profile)) => self.render_profile(profile, cx),
            Load::Ready(SectionData::Privacy(form)) => form
                .render(
                    locked,
                    |view, key, value| {
                        if let Load::Ready(SectionData::Privacy(form)) = &mut view.data {
                            form.set(key, value);
                        }
                    },
                    Self::save_privacy,
                    cx,
                )
                .children(self.status.clone().map(|message| hint(message, cx))),
            Load::Ready(SectionData::Security { devices, logins }) => self.security(devices, logins),
            Load::Ready(SectionData::Balance(records)) => self.balance(records),
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .text_color(rgb(palette.ink))
            .when(matches!(section, Section::Balance(_)), |col| {
                col.child(host::panel(
                    "space-balance-kind",
                    palette,
                    section == Section::Balance(BalanceKind::Experience),
                    &self.events,
                    vec![],
                    |&exp, ctx, _, tx| {
                        use nsh_core::prelude::*;
                        view()
                            .flex_row()
                            .children(["硬币记录", "经验记录"].into_iter().enumerate().map(
                                |(i, title)| {
                                    ui_nsh_widgets::controls::pill_button(
                                        ctx,
                                        None,
                                        title,
                                        || false,
                                        move || exp == (i == 1),
                                        move || tx.send(A::Experience(i == 1)),
                                    )
                                },
                            ))
                    },
                ))
            })
            .child(content)
    }
}
