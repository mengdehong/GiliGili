use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};
use gpui::{App, AppContext, Context, Div, ElementId, Entity, RenderOnce, Task, Window, div, prelude::*};
use nsh_core::{
    element::EngineContext,
    prelude::{component, engine_context, view, rgb, computed, stored, signal, on_host_event},
};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_kit::ui::Palette;
use ui_nsh_widgets::{
    settings::{self, Control, Row, Tab, Editor, Edit},
    tokens::{self, ControlStyle, UiPalette},
};
use crate::{SettingsView, SettingsDetail, SettingsEvent, Settings};

fn colors(p: Palette) -> UiPalette {
    UiPalette {
        background: rgb(p.background),
        chrome: rgb(p.chrome),
        popover: rgb(p.popover),
        surface: rgb(p.surface).opacity(p.interface_alpha()),
        input: rgb(p.input),
        ink: rgb(p.ink),
        muted: rgb(p.muted),
        meta: rgb(p.meta),
        border: rgb(p.border),
        hover: rgb(p.hover),
        pressed: rgb(p.pressed),
        accent: rgb(p.accent),
        accent_hover: rgb(p.focus_ring()),
        accent_active: rgb(p.primary_fill()),
        selection: rgb(p.selection),
        on_accent: rgb(p.on_accent()),
        divider: rgb(p.ink),
        danger: rgb(p.danger.ink),
        danger_tint: rgb(p.danger.tint),
        warning: rgb(p.warning.ink),
        warning_tint: rgb(p.warning.tint),
        info_tint: rgb(p.info.tint),
        player_accent: rgb(p.accent),
    }
}

#[derive(PartialEq)]
enum Model {
    Editor(Editor, Draft, u64),
    Range(settings::Range),
    Tabs(Vec<Tab>, usize, bool),
    Rows(Vec<Row>, Option<&'static str>, Option<&'static str>, bool),
}

#[derive(Clone, Default)]
pub(super) struct Draft(Arc<Mutex<(String, u64)>>);

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Draft {
    pub fn new(initial: String) -> Self {
        Self(Arc::new(Mutex::new((initial, 0))))
    }
    pub fn read(&self) -> String {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).0.clone()
    }
    pub fn write(&self, value: &str) {
        value.clone_into(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()).0);
    }
    fn revision(&self) -> u64 {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1
    }
    pub fn clear_submitted(&self, value: &str) {
        let mut draft = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if draft.0 == value {
            draft.0.clear();
            draft.1 = draft.1.wrapping_add(1);
        }
    }
}

enum Event {
    Choose(usize),
    Edit(Edit),
    Preview(Option<usize>),
}

type Handler = Box<dyn Fn(Event, &mut Window, &mut App)>;

struct Content {
    model: Arc<Model>,
    palette: Arc<Mutex<UiPalette>>,
    send: async_channel::Sender<(usize, Event)>,
}

#[component]
fn SettingsSurface() -> impl nsh_core::element::IntoElement {
    let Some(content) = engine_context::<Content>() else {
        return view();
    };
    let palette = content.palette.clone();
    let colors = signal(*palette.lock().unwrap_or_else(|e| e.into_inner()));
    on_host_event("settings.palette", move |_| {
        colors.set(*palette.lock().unwrap_or_else(|e| e.into_inner()))
    });
    tokens::provide_palette(computed(move || colors.get()));
    let narrow = matches!(&*content.model, Model::Rows(_, _, _, true));
    let ctx = computed(move || {
        let mut style = ControlStyle {
            sheet_row_height: 40.,
            safe_width: if narrow { 460. } else { 800. },
            ..Default::default()
        };
        style.typography.body = 14.;
        style.typography.label = 13.;
        style.scale.pill_height = 30.;
        style
    });
    let tx = stored(content.send.clone());
    let send = move |row, value| {
        tx.with(|tx| {
            let _ = tx.try_send((row, Event::Choose(value)));
        })
    };
    let selection = |initial: usize| {
        let current = signal(initial);
        on_host_event("settings.selection", move |value| {
            if let Some(index) = value.as_u64().and_then(|i| usize::try_from(i).ok()) {
                current.set(index);
            }
        });
        move || current.get()
    };
    match &*content.model {
        Model::Range(range) => range.clone().view(
            ctx,
            selection(range.selected),
            move |index| {
                tx.with(|tx| {
                    let _ = tx.force_send((0, Event::Preview(index)));
                })
            },
            move |i| {
                tx.with(|tx| {
                    let _ = tx.force_send((0, Event::Choose(i)));
                })
            },
        ),
        Model::Editor(editor, draft, _) => {
            let draft = draft.clone();
            editor.clone().view(
                ctx,
                draft.read(),
                move |s| draft.write(s),
                move |edit| {
                    tx.with(|tx| {
                        let _ = tx.try_send((0, Event::Edit(edit)));
                    })
                },
            )
        }
        Model::Rows(rows, title, note, _) => settings::panel(ctx, *title, rows.clone(), *note, send),
        Model::Tabs(tabs, current, rail) => {
            settings::navigation(ctx, tabs.clone(), *rail, selection(*current), move |i| send(0, i))
        }
    }
}

#[derive(gpui::IntoElement)]
struct Surface {
    id: ElementId,
    model: Arc<Model>,
    actions: Vec<Handler>,
}

struct Mounted {
    scale: f32,
    actions: Rc<RefCell<Vec<Handler>>>,
    palette: Arc<Mutex<UiPalette>>,
    app: Entity<AppView>,
    model: Arc<Model>,
    _events: Task<()>,
}

impl Surface {
    fn mount(self, palette: Palette, window: &mut Window, cx: &mut App) -> Mounted {
        let (send, receive) = async_channel::bounded(32);
        let colors = colors(palette);
        let palette = Arc::new(Mutex::new(colors));
        let model = self.model;
        let scale = crate::ui::scale(window);
        let app = cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(Content {
                    model: model.clone(),
                    palette: palette.clone(),
                    send,
                }),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = AppView::new(options, window, cx);
            let host = if matches!(*model, Model::Tabs(_, _, true)) {
                host.hosted(window)
            } else {
                host.fit_content_height(window)
            };
            let host = host.with_host_colors([colors.surface, colors.hover, colors.selection]);
            host.set_ui_scale(scale, cx);
            host.on_error(|_| eprintln!("无法显示设置面板"));
            host.load(nsh_platform_gpui::App::Rust(Root::of::<SettingsSurface>()));
            host
        });
        let actions = Rc::new(RefCell::new(self.actions));
        let dispatch = actions.clone();
        let events = window.spawn(cx, async move |cx| {
            while let Ok((row, value)) = receive.recv().await {
                if cx
                    .update(|window, cx| {
                        if let Some(change) = dispatch.borrow().get(row) {
                            change(value, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Mounted {
            scale,
            actions,
            palette,
            app,
            model,
            _events: events,
        }
    }
}

impl Model {
    fn can_refresh(&self, next: &Self) -> bool {
        match (self, next) {
            (Self::Tabs(a, _, rail), Self::Tabs(b, _, r)) => a == b && rail == r,
            (Self::Range(a), Self::Range(b)) => {
                a.title == b.title
                    && a.values == b.values
                    && a.stacked == b.stacked
                    && a.reset == b.reset
            }
            _ => self == next,
        }
    }
}

impl RenderOnce for Surface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let palette = Palette::current(window, cx);
        window.with_global_id(self.id.clone(), |id, window| {
            window.with_element_state(id, |previous: Option<Mounted>, window| {
                let mounted = if let Some(mut m) = previous.filter(|m| m.model.can_refresh(&self.model))
                {
                    if m.model != self.model
                        && let Model::Tabs(_, index, _)
                        | Model::Range(settings::Range { selected: index, .. }) = &*self.model
                    {
                        m.app.update(cx, |app, _| {
                            let _ = app.send_host_event_now(
                                "settings.selection",
                                nsh_core::JsonValue::from(*index),
                            );
                        });
                        m.model = self.model;
                    }
                    let scale = crate::ui::scale(window);
                    if scale != m.scale {
                        m.app.update(cx, |app, cx| app.set_ui_scale(scale, cx));
                        m.scale = scale;
                    }
                    let next = colors(palette);
                    let old = std::mem::replace(
                        &mut *m.palette.lock().unwrap_or_else(|e| e.into_inner()),
                        next,
                    );
                    if old != next {
                        m.app.update(cx, |app, cx| {
                            app.set_host_colors([next.surface, next.hover, next.selection], cx);
                            let _ =
                                app.send_host_event_now("settings.palette", nsh_core::JsonValue::Null);
                        });
                    }
                    *m.actions.borrow_mut() = self.actions;
                    m
                } else {
                    self.mount(palette, window, cx)
                };
                (mounted.app.clone(), mounted)
            })
        })
    }
}

pub(super) fn navigation(
    tabs: Vec<Tab>,
    active: usize,
    rail: bool,
    change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    div().w_full().when(rail, |v| v.h_full()).child(Surface {
        id: if rail {
            "settings-categories"
        } else {
            "settings-tabs"
        }
        .into(),
        model: Arc::new(Model::Tabs(tabs, active, rail)),
        actions: vec![Box::new(move |event, window, cx| {
            if let Event::Choose(i) = event {
                change(i, window, cx)
            }
        })],
    })
}

pub(super) enum Block {
    Form(&'static str, Form),
    Native(gpui::AnyElement),
}

impl Block {
    pub fn native(row: impl gpui::IntoElement) -> Self {
        Self::Native(row.into_any_element())
    }

    pub fn section(card: crate::Card, mut blocks: Vec<Self>, narrow: bool, cx: &App) -> Div {
        let title = card.heading();
        if blocks.len() == 1
            && matches!(blocks.first(), Some(Self::Form(..)))
            && let Some(Self::Form(id, form)) = blocks.pop()
        {
            return form.render(id, Some(title), card.note(), narrow);
        }
        let note = card.note().map(|text| crate::hint(text, cx).into_any_element());
        crate::section(
            title,
            note,
            blocks.into_iter().map(|item| match item {
                Self::Form(id, form) => form.render(id, None, None, narrow).into_any_element(),
                Self::Native(row) => row,
            }),
            cx,
        )
    }
}

#[derive(Default)]
pub(super) struct Form {
    rows: Vec<Row>,
    actions: Vec<Handler>,
}

impl Form {
    pub fn append(&mut self, other: Self) {
        self.rows.extend(other.rows);
        self.actions.extend(other.actions);
    }

    pub fn bind<V: 'static>(
        &mut self,
        row: Row,
        cx: &Context<V>,
        change: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) {
        let owner = cx.weak_entity();
        self.rows.push(row);
        self.actions.push(Box::new(move |event, window, cx| {
            let Event::Choose(i) = event else { return };
            let _ = owner.update(cx, |view, cx| change(view, i, window, cx));
        }));
    }

    pub fn entry<V: gpui::EventEmitter<SettingsEvent> + 'static>(
        &mut self,
        detail: SettingsDetail,
        value: impl Into<String>,
        cx: &Context<V>,
    ) {
        self.bind(
            Row::new(detail.entry_title(), Control::entry(value)),
            cx,
            move |_, _, _, cx| cx.emit(SettingsEvent::OpenDetail(detail)),
        );
    }

    pub fn toggle(
        &mut self,
        title: &'static str,
        checked: bool,
        field: fn(&mut Settings) -> &mut bool,
        cx: &Context<SettingsView>,
    ) {
        self.bind(
            Row::new(title, Control::Toggle(checked)),
            cx,
            move |view, value, window, cx| view.edit_settings(window, cx, |s| *field(s) = value != 0),
        );
    }

    pub fn choice<T: PartialEq + Copy + 'static>(
        &mut self,
        title: &'static str,
        help: &'static str,
        values: impl IntoIterator<Item = (T, &'static str)>,
        current: T,
        cx: &Context<SettingsView>,
        change: impl Fn(&mut SettingsView, T, &mut Window, &mut Context<SettingsView>) + 'static,
    ) {
        let (values, labels): (Vec<_>, _) = values.into_iter().map(|(v, l)| (v, l.to_owned())).unzip();
        let selected = values.iter().position(|v| *v == current);
        let mut row = Row::new(title, Control::Choice { labels, selected });
        row.help = help;
        self.bind(row, cx, move |view, index, window, cx| {
            if let Some(&value) = values.get(index) {
                change(view, value, window, cx)
            }
        });
    }

    pub fn picker<T: PartialEq + Copy + 'static>(
        &mut self,
        title: &'static str,
        help: &'static str,
        values: impl IntoIterator<Item = (T, impl Into<String>)>,
        current: (T, impl Into<String>),
        cx: &Context<SettingsView>,
        change: impl Fn(&mut SettingsView, T, &mut Window, &mut Context<SettingsView>) + 'static,
    ) {
        let (values, labels): (Vec<_>, _) = values.into_iter().map(|(v, l)| (v, l.into())).unzip();
        let selected = values.iter().position(|v| *v == current.0);
        let mut row = Row::new(
            title,
            Control::Picker {
                labels,
                selected,
                value: current.1.into(),
                action: None,
            },
        );
        row.help = help;
        self.bind(row, cx, move |view, index, window, cx| {
            if let Some(&value) = values.get(index) {
                change(view, value, window, cx)
            }
        });
    }

    pub fn pickers<T: Copy + PartialEq + 'static, const N: usize>(
        &mut self,
        title: &'static str,
        help: &'static str,
        fields: [(&'static str, T); N],
        options: impl Fn(usize) -> Vec<(T, String)>,
        cx: &Context<SettingsView>,
        change: impl Fn(&mut SettingsView, usize, T, &mut Window, &mut Context<SettingsView>) + 'static,
    ) {
        let mut choices = Vec::new();
        let controls = fields
            .into_iter()
            .enumerate()
            .map(|(i, (label, current))| {
                let options = options(i);
                let selected = options.iter().position(|(value, _)| *value == current);
                let value = selected.map(|index| options[index].1.clone()).unwrap_or_default();
                let labels = options
                    .into_iter()
                    .map(|(value, label)| {
                        choices.push((i, value));
                        label
                    })
                    .collect();
                settings::Picker { label, value, labels, selected }
            })
            .collect();
        let mut row = Row::new(title, Control::Pickers(controls));
        row.help = help;
        self.bind(row, cx, move |view, index, window, cx| {
            if let Some(&(i, value)) = choices.get(index) {
                change(view, i, value, window, cx)
            }
        });
    }

    pub fn step(
        &mut self,
        title: &'static str,
        value: u16,
        (min, max, step): (u16, u16, u16),
        display: String,
        cx: &Context<SettingsView>,
        change: impl Fn(&mut SettingsView, u16, &mut Window, &mut Context<SettingsView>) + 'static,
    ) {
        let lower = value.saturating_sub(step).max(min);
        let upper = value.saturating_add(step).min(max);
        self.bind(
            Row::new(
                title,
                Control::Step {
                    value: display,
                    decrease: lower != value,
                    increase: upper != value,
                    reset: None,
                },
            ),
            cx,
            move |view, i, window, cx| change(view, if i == 0 { lower } else { upper }, window, cx),
        );
    }

    pub fn help(&mut self, help: &'static str) {
        if let Some(row) = self.rows.last_mut() {
            row.help = help;
        }
    }

    pub fn titles(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.rows.iter().map(|row| row.title)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn render(
        self,
        id: impl Into<ElementId>,
        title: Option<&'static str>,
        note: Option<&'static str>,
        narrow: bool,
    ) -> Div {
        div().w_full().child(Surface {
            id: id.into(),
            model: Arc::new(Model::Rows(self.rows, title, note, narrow)),
            actions: self.actions,
        })
    }
}

pub(super) fn editor(
    editor: Editor,
    draft: &Draft,
    cx: &Context<SettingsView>,
    apply: impl Fn(&mut SettingsView, Edit, &mut Window, &mut Context<SettingsView>) + 'static,
) -> Div {
    let owner = cx.weak_entity();
    let id = editor.title.into();
    div().w_full().child(Surface {
        id,
        model: Arc::new(Model::Editor(editor, draft.clone(), draft.revision())),
        actions: vec![Box::new(move |event, window, cx| {
            if let Event::Edit(edit) = event {
                let _ = owner.update(cx, |view, cx| apply(view, edit, window, cx));
            }
        })],
    })
}

pub(super) enum Adjustment {
    Preview(Option<u8>),
    Save(u8),
}

pub(super) fn range<V: 'static>(
    slider: settings::Range,
    minimum: u8,
    cx: &Context<V>,
    change: impl Fn(&mut V, Adjustment, &mut Window, &mut Context<V>) + 'static,
) -> Div {
    let owner = cx.weak_entity();
    let id = slider.title.into();
    let handler = move |event, window: &mut Window, cx: &mut App| {
        let value = |i| u8::try_from(i).ok().and_then(|n| minimum.checked_add(n));
        let adjustment = match event {
            Event::Preview(index) => Adjustment::Preview(index.and_then(value)),
            Event::Choose(i) => {
                if let Some(n) = value(i) {
                    Adjustment::Save(n)
                } else {
                    return;
                }
            }
            _ => return,
        };
        let _ = owner.update(cx, |view, cx| change(view, adjustment, window, cx));
    };
    div().w_full().child(Surface {
        id,
        model: Arc::new(Model::Range(slider)),
        actions: vec![Box::new(handler)],
    })
}

#[cfg(all(test, debug_assertions))]
pub(super) mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, component::Root, Modifiers, px};

    struct Preferences(bool, Option<u8>, Vec<u8>, usize, f32);

    impl gpui::Render for Preferences {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
            let mut form = Form::default();
            form.bind(Row::new("开启", Control::Toggle(self.0)), cx, |state, i, _, cx| {
                state.0 = i != 0;
                cx.notify();
            });
            let slider = settings::Range {
                title: "高度",
                values: (0..=10).map(|i| i.to_string()).collect(),
                selected: self.2.last().copied().unwrap_or_default() as usize,
                reset: None,
                stacked: false,
            };
            let slider = range(slider, 0, cx, |view, event, _, cx| {
                match event {
                    Adjustment::Preview(i) => view.1 = i,
                    Adjustment::Save(i) => view.2.push(i),
                }
                cx.notify();
            });
            let owner = cx.weak_entity();
            let tabs = navigation(
                ["播放", "弹幕", "字幕"].map(|label| Tab { id: label, label }).to_vec(),
                self.3,
                false,
                move |index, _, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        view.3 = index;
                        cx.notify()
                    });
                },
            );
            crate::ui::page::scaled_content(
                self.4,
                div()
                    .w(px(500.))
                    .child(tabs.debug_selector(|| "tabs".into()))
                    .child(slider.debug_selector(|| "slider".into()))
                    .child(
                        form.render("preferences", None, None, false)
                            .debug_selector(|| "switch".into()),
                    ),
            )
        }
    }

    #[test]
    fn clearing_a_submitted_keyword_preserves_later_edits() {
        let draft = Draft::new("first".into());
        draft.write("second");
        draft.clear_submitted("first");
        assert_eq!(draft.read(), "second");
        assert_eq!(draft.revision(), 0);
        draft.clear_submitted("second");
        assert_eq!(draft.read(), "");
        assert_eq!(draft.revision(), 1);
    }

    #[test]
    fn hosted_settings_interactions() -> Result<(), &'static str> {
        let mut app = TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(crate::CurrentSettings(crate::Settings::default()));
            cx.set_reduce_motion(true)
        });
        verify_form_events(&mut app)?;
        crate::playback::interaction_tests::mini_player_triggers_are_independent(&mut app)?;
        crate::network_data::interaction_tests::clicking_a_summary_opens_its_own_settings_page(
            &mut app,
        )?;
        crate::diagnostics::interaction_tests::diagnostics_open_general_subpages_and_copy_only_environment_fields(&mut app)?;
        crate::details::tests::privacy_list_scrolls_without_moving_the_breadcrumb(&mut app)?;
        Ok(())
    }

    fn verify_form_events(app: &mut TestAppContext) -> Result<(), &'static str> {
        let page = app.update(|cx| cx.new(|_| Preferences(false, None, Vec::new(), 0, 1.)));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(page.clone(), window, cx));
        cx.run_until_parked();
        let mut first = cx.debug_bounds("tabs").ok_or("tabs")?.center();
        first.x = px(30.);
        cx.simulate_click(first, Modifiers::default());
        cx.run_until_parked();
        for (key, index) in [("right", 1), ("right", 2), ("left", 1), ("home", 0)] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_eq!(cx.read(|cx| page.read(cx).3), index, "{key}");
        }
        for expected in [true, false] {
            let bounds = cx.debug_bounds("switch").ok_or("switch")?;
            assert!((px(42.)..=px(56.)).contains(&bounds.size.height), "{bounds:?}");
            cx.simulate_click(bounds.center(), Modifiers::default());
            cx.run_until_parked();
            assert_eq!(cx.read(|cx| page.read(cx).0), expected);
        }
        let normal = cx.debug_bounds("switch").ok_or("switch")?.size.height;
        for zoom in [1.25, 1.] {
            page.update(cx, |view, cx| {
                view.4 = zoom;
                cx.notify();
            });
            cx.run_until_parked();
            let height = cx.debug_bounds("switch").ok_or("switch")?.size.height;
            assert!(
                (f32::from(height) - f32::from(normal) * zoom).abs() <= 1.,
                "{height:?} at {zoom}, default {normal:?}"
            );
        }
        let mut point = cx.debug_bounds("slider").ok_or("slider")?.center();
        let mouse = gpui::MouseButton::Left;
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(point, mouse, modifiers);
        cx.run_until_parked();
        let first = cx.read(|cx| page.read(cx).1);
        assert!(first.is_some());
        point.x += px(100.);
        cx.simulate_mouse_move(point, mouse, modifiers);
        cx.run_until_parked();
        let last = cx.read(|cx| page.read(cx).1);
        assert!(last > first);
        assert!(cx.read(|cx| page.read(cx).2.is_empty()));
        cx.simulate_mouse_up(point, mouse, modifiers);
        cx.run_until_parked();
        cx.read(|cx| {
            let prefs = page.read(cx);
            assert!(prefs.1.is_none());
            assert_eq!(prefs.2, last.into_iter().collect::<Vec<_>>());
        });
        for delta in [1, 2] {
            cx.simulate_keystrokes("left");
            cx.run_until_parked();
            assert_eq!(cx.read(|cx| page.read(cx).2.last().copied()), last.map(|i| i - delta));
        }
        Ok(())
    }
}
