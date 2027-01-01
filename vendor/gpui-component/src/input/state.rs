use crate::root::WindowState;
use gpui::{App, Bounds, Entity, FocusHandle, Focusable as _, Pixels, SharedString, Window};
use gpui_base::OtpState;
use ropey::Rope;
use std::rc::Rc;

use super::overlay::{self, InputOverlays};
use super::{EditorState, InputState, TextareaState};

/// Any input-like state, regardless of which input element renders it.
///
/// [`InputState`], [`TextareaState`], [`EditorState`] and [`OtpState`] are
/// separate types, so an API that refers to “whatever input is here” takes this
/// enum instead of one of them. [`crate::WindowExt::focused_input`] returns it.
///
/// Use [`Self::as_input`] and friends to get the concrete state back, or
/// [`Self::value`] and [`Self::focus_handle`] when the kind does not matter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnyInputState {
    /// A single-line [`crate::input::Input`] state.
    Input(Entity<InputState>),
    /// A multi-line [`crate::input::Textarea`] state.
    Textarea(Entity<TextareaState>),
    /// A source-code [`crate::input::Editor`] state.
    Editor(Entity<EditorState>),
    /// A one-time-code [`crate::input::OtpInput`] state.
    Otp(Entity<OtpState>),
}

/// The three states the [`crate::input::Input`] element can render.
///
/// [`AnyInputState`] also covers `OtpState`, which is a different engine with
/// none of these methods, so the element takes this narrower enum instead.
///
/// The shared methods forward to each mode's editing engine, allowing the
/// element to stay non-generic.
pub(super) struct EditorOps {
    has_selection_focus: fn(&Entity<EditorState>, &Window, &App) -> bool,
    install_token_presentation: fn(
        &Entity<EditorState>,
        Option<gpui_base::input::InlineTokenRenderer>,
        Option<gpui_base::input::InlineTokenClickListener>,
        bool,
        &mut App,
    ),
    install_token_hover_presentation:
        fn(&Entity<EditorState>, Option<gpui_base::input::InlineTokenHoverListener>, &mut App),
    context_menu_misspelling:
        fn(&Entity<EditorState>) -> Rc<dyn Fn(&App) -> Option<gpui_base::input::Misspelling>>,
    presentation: fn(&Entity<EditorState>, &App) -> gpui_base::input::InputPresentation,
    text: for<'a> fn(&Entity<EditorState>, &'a App) -> &'a Rope,
    focus: fn(&Entity<EditorState>, &mut Window, &mut App),
    show_context_menu: fn(&Entity<EditorState>, &mut Window, &mut App) -> bool,
    clean: fn(&Entity<EditorState>, &mut Window, &mut App),
    toggle_masked: fn(&Entity<EditorState>, &mut Window, &mut App),
    set_text_align: fn(&Entity<EditorState>, gpui::TextAlign, &mut App),
    set_disabled: fn(&Entity<EditorState>, bool, &mut App),
    set_readonly: fn(&Entity<EditorState>, bool, &mut App),
    set_editor_style: fn(&Entity<EditorState>, gpui_base::input::InputEditorStyle, &mut App),
    set_accessibility: fn(&Entity<EditorState>, gpui_base::input::InputAccessibility, &mut App),
    set_editor_paddings: fn(&Entity<EditorState>, gpui::Edges<gpui::Pixels>, &mut App),
    ensure_highlighter_factory:
        fn(&Entity<EditorState>, gpui_base::input::InputHighlighterFactory, &mut App),
    on_context_menu: fn(
        &Entity<EditorState>,
        Rc<
            dyn Fn(
                gpui_base::input::NativeMenu,
                gpui_base::input::InputContextMenuCapabilities,
                gpui::Point<gpui::Pixels>,
                &mut Window,
                &mut App,
            ),
        >,
        &mut App,
    ),
    touch_selection: fn(&Entity<EditorState>, &App) -> Option<gpui_base::TouchSelectionSnapshot>,
    context_menu_capabilities:
        fn(&Entity<EditorState>, &App) -> gpui_base::input::InputContextMenuCapabilities,
    is_all_selected: fn(&Entity<EditorState>, &App) -> bool,
    begin_edge_drag:
        fn(&Entity<EditorState>, gpui_base::SelectionEdge, gpui::Point<gpui::Pixels>, &mut App),
    update_edge_drag: fn(&Entity<EditorState>, gpui::Point<gpui::Pixels>, &mut App),
    end_edge_drag: fn(&Entity<EditorState>, &mut App),
    close_edit_menu: fn(&Entity<EditorState>, &mut App),
    select_all_from_edit_menu: fn(&Entity<EditorState>, &mut Window, &mut App),
    render_overlays: fn(&Entity<EditorState>, &mut Window, &mut App) -> InputOverlays,
    replace_next: fn(&Entity<EditorState>, &mut Window, &mut App) -> bool,
    replace_all: fn(&Entity<EditorState>, &mut Window, &mut App) -> bool,
    into_any_element: fn(Entity<EditorState>) -> gpui::AnyElement,
    into_editor_element: fn(Entity<EditorState>, super::GutterStyle) -> gpui::AnyElement,
}

impl std::fmt::Debug for EditorOps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EditorOps")
    }
}

#[derive(Debug, Clone)]
pub(super) enum TextInputState {
    Input(Entity<InputState>),
    Textarea(Entity<TextareaState>),
    Editor {
        state: Entity<EditorState>,
        ops: &'static EditorOps,
    },
}

macro_rules! dispatch {
    ($self:expr, |$state:ident| $body:expr, |$editor:ident, $ops:ident| $editor_body:expr) => {
        match $self {
            TextInputState::Input($state) => $body,
            TextInputState::Textarea($state) => $body,
            TextInputState::Editor {
                state: $editor,
                ops: $ops,
            } => $editor_body,
        }
    };
}

impl TextInputState {
    pub(crate) fn has_selection_focus(&self, window: &Window, cx: &App) -> bool {
        dispatch!(
            self,
            |state| state.read(cx).has_selection_focus(window, cx),
            |state, ops| (ops.has_selection_focus)(state, window, cx)
        )
    }

    pub(crate) fn install_token_presentation(
        &self,
        renderer: Option<gpui_base::input::InlineTokenRenderer>,
        listener: Option<gpui_base::input::InlineTokenClickListener>,
        secret: bool,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state
                .install_token_presentation(renderer, listener, secret)),
            |state, ops| (ops.install_token_presentation)(state, renderer, listener, secret, cx)
        )
    }

    pub(crate) fn install_token_hover_presentation(
        &self,
        hover_listener: Option<gpui_base::input::InlineTokenHoverListener>,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state
                .install_token_hover_presentation(hover_listener)),
            |state, ops| (ops.install_token_hover_presentation)(state, hover_listener, cx)
        )
    }

    /// Reads the misspelled word the context menu was opened on. It holds the
    /// state weakly, so a handler the state keeps can own it without keeping
    /// the state alive.
    pub(crate) fn context_menu_misspelling(
        &self,
    ) -> Rc<dyn Fn(&App) -> Option<gpui_base::input::Misspelling>> {
        dispatch!(
            self,
            |state| {
                let state = state.downgrade();
                Rc::new(move |cx: &App| state.upgrade()?.read(cx).context_menu_misspelling(cx))
            },
            |state, ops| (ops.context_menu_misspelling)(state)
        )
    }

    pub(crate) fn entity_id(&self) -> gpui::EntityId {
        match self {
            TextInputState::Input(state) => state.entity_id(),
            TextInputState::Textarea(state) => state.entity_id(),
            TextInputState::Editor { state, .. } => state.entity_id(),
        }
    }

    pub(crate) fn presentation(&self, cx: &App) -> gpui_base::input::InputPresentation {
        dispatch!(
            self,
            |state| state.read(cx).presentation(),
            |state, ops| (ops.presentation)(state, cx)
        )
    }

    /// The text of the input, borrowed from the state that owns it.
    ///
    /// The state holds the only copy; nothing on the render path snapshots it.
    pub(crate) fn text<'a>(&self, cx: &'a App) -> &'a Rope {
        dispatch!(
            self,
            |state| state.read(cx).text(),
            |state, ops| (ops.text)(state, cx)
        )
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.focus(window, cx)),
            |state, ops| (ops.focus)(state, window, cx)
        )
    }

    /// Opens the input's context menu at its caret. Returns `false` when the
    /// input has no menu to show, so the key can reach an enclosing one.
    pub(crate) fn show_context_menu(&self, window: &mut Window, cx: &mut App) -> bool {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.show_context_menu(window, cx)),
            |state, ops| (ops.show_context_menu)(state, window, cx)
        )
    }

    pub(crate) fn clean(&self, window: &mut Window, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.clean(window, cx)),
            |state, ops| (ops.clean)(state, window, cx)
        )
    }

    pub(crate) fn toggle_masked(&self, window: &mut Window, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.toggle_masked(window, cx)),
            |state, ops| (ops.toggle_masked)(state, window, cx)
        )
    }

    pub(crate) fn set_text_align(&self, align: gpui::TextAlign, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.set_text_align(align, cx)),
            |state, ops| (ops.set_text_align)(state, align, cx)
        )
    }

    pub(crate) fn set_disabled(&self, disabled: bool, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.set_disabled(disabled, cx)),
            |state, ops| (ops.set_disabled)(state, disabled, cx)
        )
    }

    pub(crate) fn set_readonly(&self, readonly: bool, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.set_readonly(readonly, cx)),
            |state, ops| (ops.set_readonly)(state, readonly, cx)
        )
    }

    pub(crate) fn set_editor_style(&self, style: gpui_base::input::InputEditorStyle, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state.set_editor_style(style)),
            |state, ops| (ops.set_editor_style)(state, style, cx)
        )
    }

    pub(crate) fn set_accessibility(
        &self,
        accessibility: gpui_base::input::InputAccessibility,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state.set_accessibility(accessibility)),
            |state, ops| (ops.set_accessibility)(state, accessibility, cx)
        )
    }
    pub(crate) fn set_editor_paddings(&self, paddings: gpui::Edges<gpui::Pixels>, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state.set_editor_paddings(paddings)),
            |state, ops| (ops.set_editor_paddings)(state, paddings, cx)
        )
    }

    pub(crate) fn ensure_highlighter_factory(
        &self,
        factory: gpui_base::input::InputHighlighterFactory,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state.ensure_highlighter_factory(factory)),
            |state, ops| (ops.ensure_highlighter_factory)(state, factory, cx)
        )
    }

    pub(crate) fn on_context_menu(
        &self,
        handler: std::rc::Rc<
            dyn Fn(
                gpui_base::input::NativeMenu,
                gpui_base::input::InputContextMenuCapabilities,
                gpui::Point<gpui::Pixels>,
                &mut Window,
                &mut App,
            ),
        >,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, _| state.on_context_menu(handler)),
            |state, ops| (ops.on_context_menu)(state, handler, cx)
        )
    }

    /// The selection a long press made, laid out for its handles and menu.
    pub(crate) fn touch_selection(&self, cx: &App) -> Option<gpui_base::TouchSelectionSnapshot> {
        dispatch!(
            self,
            |state| state.read(cx).touch_selection(),
            |state, ops| (ops.touch_selection)(state, cx)
        )
    }

    pub(crate) fn context_menu_capabilities(
        &self,
        cx: &App,
    ) -> gpui_base::input::InputContextMenuCapabilities {
        dispatch!(
            self,
            |state| state.read(cx).context_menu_capabilities(),
            |state, ops| (ops.context_menu_capabilities)(state, cx)
        )
    }

    /// Whether every character is already selected, so Select All has nothing
    /// left to offer.
    pub(crate) fn is_all_selected(&self, cx: &App) -> bool {
        dispatch!(
            self,
            |state| {
                let state = state.read(cx);
                state.selected_range() == (0..state.text().len())
            },
            |state, ops| (ops.is_all_selected)(state, cx)
        )
    }

    pub(crate) fn begin_edge_drag(
        &self,
        edge: gpui_base::SelectionEdge,
        finger: gpui::Point<gpui::Pixels>,
        cx: &mut App,
    ) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.begin_edge_drag(edge, finger, cx)),
            |state, ops| (ops.begin_edge_drag)(state, edge, finger, cx)
        )
    }

    pub(crate) fn update_edge_drag(&self, finger: gpui::Point<gpui::Pixels>, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.update_edge_drag(finger, cx)),
            |state, ops| (ops.update_edge_drag)(state, finger, cx)
        )
    }

    pub(crate) fn end_edge_drag(&self, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.end_edge_drag(cx)),
            |state, ops| (ops.end_edge_drag)(state, cx)
        )
    }

    pub(crate) fn close_edit_menu(&self, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.close_edit_menu(cx)),
            |state, ops| (ops.close_edit_menu)(state, cx)
        )
    }

    pub(crate) fn select_all_from_edit_menu(&self, window: &mut Window, cx: &mut App) {
        dispatch!(
            self,
            |state| state.update(cx, |state, cx| state.select_all_from_edit_menu(window, cx)),
            |state, ops| (ops.select_all_from_edit_menu)(state, window, cx)
        )
    }

    /// Builds and syncs this input's overlays. See [`super::overlay`].
    pub(super) fn render_overlays(&self, window: &mut Window, cx: &mut App) -> InputOverlays {
        match self {
            Self::Input(state) => overlay::render_overlays(state, window, cx),
            Self::Textarea(state) => overlay::render_overlays(state, window, cx),
            Self::Editor { state, ops } => (ops.render_overlays)(state, window, cx),
        }
    }

    /// Clicks the search panel's Replace button. Returns `false` unless the
    /// panel is open in replace mode.
    pub(super) fn replace_next(&self, window: &mut Window, cx: &mut App) -> bool {
        dispatch!(
            self,
            |state| super::overlay::replace_panel(state, cx)
                .map(|panel| panel.update(cx, |panel, cx| panel.replace_next(window, cx)))
                .is_some(),
            |state, ops| (ops.replace_next)(state, window, cx)
        )
    }

    /// Clicks the search panel's Replace All button. Returns `false` unless
    /// the panel is open in replace mode.
    pub(super) fn replace_all(&self, window: &mut Window, cx: &mut App) -> bool {
        dispatch!(
            self,
            |state| super::overlay::replace_panel(state, cx)
                .map(|panel| panel.update(cx, |panel, cx| panel.replace_all(window, cx)))
                .is_some(),
            |state, ops| (ops.replace_all)(state, window, cx)
        )
    }

    /// The text element itself, as a child to place in the frame.
    pub(crate) fn into_any_element(self) -> gpui::AnyElement {
        use gpui::IntoElement as _;
        dispatch!(
            self,
            |state| state.into_any_element(),
            |state, ops| (ops.into_any_element)(state)
        )
    }

    pub(super) fn into_editor_element(self, gutter_style: super::GutterStyle) -> gpui::AnyElement {
        match self {
            Self::Editor { state, ops } => (ops.into_editor_element)(state, gutter_style),
            state => state.into_any_element(),
        }
    }
}

impl From<&TextInputState> for AnyInputState {
    fn from(state: &TextInputState) -> Self {
        match state {
            TextInputState::Input(state) => Self::Input(state.clone()),
            TextInputState::Textarea(state) => Self::Textarea(state.clone()),
            TextInputState::Editor { state, .. } => Self::Editor(state.clone()),
        }
    }
}

impl From<Entity<InputState>> for TextInputState {
    fn from(state: Entity<InputState>) -> Self {
        Self::Input(state)
    }
}

impl From<Entity<TextareaState>> for TextInputState {
    fn from(state: Entity<TextareaState>) -> Self {
        Self::Textarea(state)
    }
}

fn editor_text<'a>(state: &Entity<EditorState>, cx: &'a App) -> &'a Rope {
    state.read(cx).text()
}

fn editor_into_any_element(state: Entity<EditorState>) -> gpui::AnyElement {
    use gpui::IntoElement as _;
    state.into_any_element()
}

fn editor_into_editor_element(
    state: Entity<EditorState>,
    gutter_style: super::GutterStyle,
) -> gpui::AnyElement {
    use gpui::IntoElement as _;
    gpui_base::input::Editor::new(&state)
        .with_line_number_renderer(gutter_style)
        .into_any_element()
}

static EDITOR_OPS: EditorOps = EditorOps {
    has_selection_focus: |state, window, cx| state.read(cx).has_selection_focus(window, cx),
    install_token_presentation: |state, renderer, listener, secret, cx| {
        state.update(cx, |state, _| {
            state.install_token_presentation(renderer, listener, secret)
        })
    },
    install_token_hover_presentation: |state, hover_listener, cx| {
        state.update(cx, |state, _| {
            state.install_token_hover_presentation(hover_listener)
        })
    },
    context_menu_misspelling: |state| {
        let state = state.downgrade();
        Rc::new(move |cx: &App| state.upgrade()?.read(cx).context_menu_misspelling(cx))
    },
    presentation: |state, cx| state.read(cx).presentation(),
    text: editor_text,
    focus: |state, window, cx| state.update(cx, |state, cx| state.focus(window, cx)),
    show_context_menu: |state, window, cx| {
        state.update(cx, |state, cx| state.show_context_menu(window, cx))
    },
    clean: |state, window, cx| state.update(cx, |state, cx| state.clean(window, cx)),
    toggle_masked: |state, window, cx| state.update(cx, |state, cx| state.toggle_masked(window, cx)),
    set_text_align: |state, align, cx| {
        state.update(cx, |state, cx| state.set_text_align(align, cx))
    },
    set_disabled: |state, disabled, cx| {
        state.update(cx, |state, cx| state.set_disabled(disabled, cx))
    },
    set_readonly: |state, readonly, cx| {
        state.update(cx, |state, cx| state.set_readonly(readonly, cx))
    },
    set_editor_style: |state, style, cx| state.update(cx, |state, _| state.set_editor_style(style)),
    set_accessibility: |state, accessibility, cx| {
        state.update(cx, |state, _| state.set_accessibility(accessibility))
    },
    set_editor_paddings: |state, paddings, cx| {
        state.update(cx, |state, _| state.set_editor_paddings(paddings))
    },
    ensure_highlighter_factory: |state, factory, cx| {
        state.update(cx, |state, _| state.ensure_highlighter_factory(factory))
    },
    on_context_menu: |state, handler, cx| {
        state.update(cx, |state, _| state.on_context_menu(handler))
    },
    touch_selection: |state, cx| state.read(cx).touch_selection(),
    context_menu_capabilities: |state, cx| state.read(cx).context_menu_capabilities(),
    is_all_selected: |state, cx| {
        let state = state.read(cx);
        state.selected_range() == (0..state.text().len())
    },
    begin_edge_drag: |state, edge, finger, cx| {
        state.update(cx, |state, cx| state.begin_edge_drag(edge, finger, cx))
    },
    update_edge_drag: |state, finger, cx| {
        state.update(cx, |state, cx| state.update_edge_drag(finger, cx))
    },
    end_edge_drag: |state, cx| state.update(cx, |state, cx| state.end_edge_drag(cx)),
    close_edit_menu: |state, cx| state.update(cx, |state, cx| state.close_edit_menu(cx)),
    select_all_from_edit_menu: |state, window, cx| {
        state.update(cx, |state, cx| state.select_all_from_edit_menu(window, cx))
    },
    render_overlays: overlay::render_overlays,
    replace_next: |state, window, cx| {
        super::overlay::replace_panel(state, cx)
            .map(|panel| panel.update(cx, |panel, cx| panel.replace_next(window, cx)))
            .is_some()
    },
    replace_all: |state, window, cx| {
        super::overlay::replace_panel(state, cx)
            .map(|panel| panel.update(cx, |panel, cx| panel.replace_all(window, cx)))
            .is_some()
    },
    into_any_element: editor_into_any_element,
    into_editor_element: editor_into_editor_element,
};

impl From<Entity<EditorState>> for TextInputState {
    fn from(state: Entity<EditorState>) -> Self {
        Self::Editor {
            state,
            ops: &EDITOR_OPS,
        }
    }
}

impl AnyInputState {
    pub(crate) fn input_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        match self {
            Self::Input(state) => Some(state.read(cx).input_bounds()),
            Self::Textarea(state) => Some(state.read(cx).input_bounds()),
            Self::Editor(state) => Some(state.read(cx).input_bounds()),
            Self::Otp(_) => None,
        }
    }

    pub(crate) fn set_selection_focus(&self, focus: Option<FocusHandle>, cx: &mut App) {
        match self {
            Self::Input(state) => {
                state.update(cx, |state, cx| state.set_selection_focus(focus, cx))
            }
            Self::Textarea(state) => {
                state.update(cx, |state, cx| state.set_selection_focus(focus, cx))
            }
            Self::Editor(state) => {
                state.update(cx, |state, cx| state.set_selection_focus(focus, cx))
            }
            Self::Otp(_) => {}
        }
    }

    /// Returns the [`InputState`], if this is an `Input` state.
    pub fn as_input(&self) -> Option<&Entity<InputState>> {
        match self {
            Self::Input(state) => Some(state),
            _ => None,
        }
    }

    /// Returns the [`TextareaState`], if this is a `Textarea` state.
    pub fn as_textarea(&self) -> Option<&Entity<TextareaState>> {
        match self {
            Self::Textarea(state) => Some(state),
            _ => None,
        }
    }

    /// Returns the [`EditorState`], if this is an `Editor` state.
    pub fn as_editor(&self) -> Option<&Entity<EditorState>> {
        match self {
            Self::Editor(state) => Some(state),
            _ => None,
        }
    }

    /// Returns the [`OtpState`], if this is an `OtpInput` state.
    pub fn as_otp(&self) -> Option<&Entity<OtpState>> {
        match self {
            Self::Otp(state) => Some(state),
            _ => None,
        }
    }

    /// Returns the value of the input.
    ///
    /// A masked input returns its masked value, the same as what is rendered.
    pub fn value(&self, cx: &App) -> SharedString {
        match self {
            Self::Input(state) => state.read(cx).value(),
            Self::Textarea(state) => state.read(cx).value(),
            Self::Editor(state) => state.read(cx).value(),
            Self::Otp(state) => state.read(cx).value().clone(),
        }
    }

    /// Returns the focus handle of the input.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Input(state) => state.focus_handle(cx),
            Self::Textarea(state) => state.focus_handle(cx),
            Self::Editor(state) => state.focus_handle(cx),
            Self::Otp(state) => state.focus_handle(cx),
        }
    }
}

impl From<Entity<InputState>> for AnyInputState {
    fn from(state: Entity<InputState>) -> Self {
        Self::Input(state)
    }
}

impl From<Entity<TextareaState>> for AnyInputState {
    fn from(state: Entity<TextareaState>) -> Self {
        Self::Textarea(state)
    }
}

impl From<Entity<EditorState>> for AnyInputState {
    fn from(state: Entity<EditorState>) -> Self {
        Self::Editor(state)
    }
}

impl From<Entity<OtpState>> for AnyInputState {
    fn from(state: Entity<OtpState>) -> Self {
        Self::Otp(state)
    }
}

/// Registers `state` as the window's focused input while it holds focus, and
/// unregisters it once focus moves elsewhere.
pub(super) fn sync_focused_input_registry(
    state: impl Into<AnyInputState>,
    window: &mut Window,
    cx: &mut App,
) {
    let state = state.into();
    let focused = state.focus_handle(cx).is_focused(window);
    // Every input syncs as it renders; only one that gains or loses focus
    // changes the registry, and notifying the window state otherwise would
    // draw the whole window again on every frame an input renders in.
    let unchanged = WindowState::try_read(window, cx)
        .is_some_and(|root| (root.focused_input.as_ref() == Some(&state)) == focused);
    if unchanged {
        return;
    }
    WindowState::try_update(window, cx, |root, _, cx| {
        if focused {
            root.focused_input = Some(state.clone());
        } else if root.focused_input.as_ref() == Some(&state) {
            root.focused_input = None;
        }
        cx.notify();
    });
}
