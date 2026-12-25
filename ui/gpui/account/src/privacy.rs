use app_core::space::account::{PrivacyKey, PrivacySetting};
use gpui_kit::{Context, Div, Window, div, prelude::*};
use ui_nsh_widgets::account;
use super::{Scene, Memo, ControlStyle, View, surface};
pub const TITLE: &str = account::PRIVACY;

#[derive(PartialEq)]
struct Draft {
    items: Vec<PrivacySetting>,
    changed: bool,
    saving: bool,
}
impl Scene for Draft {
    type Event = Option<PrivacySetting>;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(Self::Event) + Copy + 'static) -> View {
        let items = self.items.iter().map(|s| (s.key, s.key.label(), s.enabled)).collect();
        account::privacy(
            ctx,
            items,
            self.changed,
            self.saving,
            move |key, enabled| send(Some(PrivacySetting { key, enabled })),
            move || send(None),
        )
    }
}

pub struct PrivacyForm {
    saved: Vec<PrivacySetting>,
    draft: Vec<PrivacySetting>,
}

impl PrivacyForm {
    pub fn new(saved: Vec<PrivacySetting>) -> Self {
        Self { draft: saved.clone(), saved }
    }

    pub fn summary(&self) -> String {
        if self.saved.is_empty() {
            return "暂无可编辑项".into();
        }
        let enabled = self.saved.iter().filter(|setting| setting.enabled).count();
        format!("已开启 {enabled} / {} 项", self.saved.len())
    }

    pub fn changes(&self) -> Vec<PrivacySetting> {
        self.draft
            .iter()
            .zip(&self.saved)
            .filter_map(|(current, saved)| (current != saved).then_some(*current))
            .collect()
    }

    pub fn commit(&mut self) {
        self.saved.clone_from(&self.draft);
    }

    pub fn set(&mut self, key: PrivacyKey, value: bool) {
        if let Some(setting) = self.draft.iter_mut().find(|setting| setting.key == key) {
            setting.enabled = value;
        }
    }

    pub fn render<V: 'static>(
        &self,
        saving: bool,
        change: fn(&mut V, PrivacyKey, bool),
        save: fn(&mut V, &Window, &mut Context<V>),
        cx: &Context<V>,
    ) -> Div {
        let owner = cx.weak_entity();
        let draft = Draft {
            items: self.draft.clone(),
            changed: self.draft != self.saved,
            saving,
        };
        div()
            .w_full()
            .child(surface(("privacy", cx.entity_id()), draft, move |event, window, cx| {
                let _ = owner.update(cx, |view, cx| match event {
                    Some(setting) => {
                        change(view, setting.key, setting.enabled);
                        cx.notify();
                    }
                    None => save(view, window, cx),
                });
            }))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    pub(crate) fn privacy_switch(app: &mut gpui_kit::TestAppContext) {
        crate::host::verify_switch(
            app,
            PrivacyKey::Fans.label(),
            |enabled| Draft {
                items: vec![PrivacySetting { key: PrivacyKey::Fans, enabled }],
                changed: enabled,
                saving: false,
            },
            |event| event.unwrap().enabled,
        );
    }

    #[test]
    fn summary_distinguishes_no_settings_from_disabled_settings() {
        assert_eq!(PrivacyForm::new(vec![]).summary(), "暂无可编辑项");
        let form = PrivacyForm::new(vec![PrivacySetting { key: PrivacyKey::Fans, enabled: false }]);
        assert_eq!(form.summary(), "已开启 0 / 1 项");
    }

    #[test]
    fn saving_only_updates_changed_space_preferences() {
        let mut form = PrivacyForm::new(vec![
            PrivacySetting { key: PrivacyKey::Favorites, enabled: true },
            PrivacySetting { key: PrivacyKey::Fans, enabled: false },
        ]);
        form.set(PrivacyKey::Fans, true);
        form.set(PrivacyKey::Games, true);
        assert!(form.changes() == [PrivacySetting { key: PrivacyKey::Fans, enabled: true }]);
        assert_eq!(form.summary(), "已开启 1 / 2 项");
        form.commit();
        assert_eq!(form.summary(), "已开启 2 / 2 项");
        assert!(form.changes().is_empty());
    }
}
