use super::*;
use crate::policy::DeviceKind;
use nsh_core::element::ClipboardWrite;

impl Editor {
    fn environment(self) -> [(&'static str, String); 7] {
        let ctx = self.shell.ui_ctx.get();
        let (major, minor) = os_version();
        let system = match (ctx.device, platform_name()) {
            (DeviceKind::AppleTv, _) => format!("tvOS {major}.{minor}"),
            (_, "ios") => format!("iOS {major}.{minor}"),
            (_, "android") if major > 0 => format!("Android API {major}"),
            (_, "android") => "Android".into(),
            (_, platform) => platform.to_owned(),
        };
        let input = match ctx.input {
            InputMode::Touch => "触控",
            InputMode::PointerKeyboard => "键盘与指针",
            InputMode::DpadRemote => "方向键遥控器",
            InputMode::SiriRemote => "Siri Remote",
        };
        let codecs = self.shell.codecs.with(|values| {
            values
                .iter()
                .map(|c| c.label())
                .collect::<Vec<_>>()
                .join(" / ")
        });
        [
            (app_core::APP_NAME, env!("CARGO_PKG_VERSION").into()),
            ("系统", system),
            ("架构", std::env::consts::ARCH.into()),
            (
                "窗口",
                format!(
                    "{:.0} × {:.0} pt",
                    ctx.viewport.width.0, ctx.viewport.height.0
                ),
            ),
            ("文字缩放", format!("{:.0}%", font_scale() * 100.)),
            ("输入方式", input.into()),
            ("候选视频编码", codecs),
        ]
    }

    pub(super) fn diagnostics(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .w_full()
            .items_center()
            .pt(px(tokens::space::MD))
            .child(grouped_surface(
                ctx,
                dynamic(move || {
                    let rows = self.environment();
                    let count = rows.len();
                    view().w_full().children(rows.into_iter().enumerate().map(
                        move |(i, (key, value))| {
                            let size = move || px(TypeScale::for_distance(ctx.get().distance).body);
                            view()
                                .w_full()
                                .child(
                                    view()
                                        .w_full()
                                        .flex_row()
                                        .items_center()
                                        .min_h(move || px(ctx.get().sheet_row_height()))
                                        .py(px(tokens::space::XS))
                                        .px(px(tokens::space::MD))
                                        .gap(px(tokens::space::MD))
                                        .child(text(key).text_color(tokens::MUTED).text_size(size))
                                        .child(view().flex_1().min_w_0().items_end().child(
                                            text(value).text_color(tokens::INK).text_size(size),
                                        )),
                                )
                                .children((i + 1 < count).then(crate::kit::controls::divider))
                        },
                    ))
                }),
            ))
    }

    pub(super) fn copy_info(self) {
        if !self.shell.clipboard {
            return;
        }
        let data = self
            .environment()
            .map(|(key, value)| format!("{key}  {value}"))
            .join("\n");
        let answer = set_clipboard_text(data);
        spawn(async move {
            let message = match answer.await {
                ClipboardWrite::Written => "诊断信息已复制",
                ClipboardWrite::Requested => "已请求复制诊断信息",
                ClipboardWrite::Failed => "无法复制诊断信息",
            };
            self.message.set(message.into());
        });
    }

    pub(super) fn open_project(self, setting: Setting) {
        let url = if setting == Setting::Feedback {
            format!("{}/issues", app_core::REPOSITORY_URL)
        } else {
            app_core::REPOSITORY_URL.into()
        };
        spawn(async move {
            if !open_url(url).await {
                self.message.set("无法打开浏览器".into());
            }
        });
    }
}
