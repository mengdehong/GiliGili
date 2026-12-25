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
            .child(settings_card(dynamic(move || {
                settings::diagnostics(ctx, self.environment())
            })))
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
