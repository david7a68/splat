//! Buttons: `Button` (primary, secondary, quiet, destructive) and `IconButton`.
//!
//! The rules (`docs/design-system.md`, Widgets, Buttons):
//! - One primary action per view, filled with the accent. Secondary has a field-border edge, quiet
//!   has no edge, destructive has a red edge and red words.
//! - A blocked action says why on hover and keyboard focus (`.blocked(Some(reason))`). A page that
//!   blocks one control also shows the reason beside it in `Small` words.
//! - A quiet action that starts a line of text uses `.line_start()`: its words stay at the text
//!   edge and its padding (and icon) hang in the gutter.
//! - Every target is at least 24 px; the default height is `CONTROL_HEIGHT` (30 px), the height
//!   of a one-line text field.
//! - Words that may not fit (a name the DM typed, in `line`) are the button's: `fit()` cuts them
//!   with `…` in the room its parent gives, and the whole words are its hover and its name.
use super::focus::Ring;
use super::{OnClick, target, tooltip::tip};
use crate::gui::kit::wrapping_row;
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, HAIRLINE_WIDTH, ICON_SLOT, M, RADIUS_CONTROL, S, Type, TypeExt, XS,
    colors,
};
use gpui::{
    App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
    Destructive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Normal,
    /// The gutter holds the leading padding and icon.
    Hanging,
    /// A scroll mask starts at the text edge. Keep the whole target inside it.
    Flush,
}

/// One accent per window. A dialog can reserve it before any button draws.
/// In a modal the page is inert, including the strip.
#[derive(Default)]
pub(super) enum Primary {
    #[default]
    Available,
    Reserved(ElementId),
    Taken,
}

impl Primary {
    fn take(&mut self, id: &ElementId) -> bool {
        match self {
            Self::Taken => return false,
            Self::Reserved(owner) if owner != id => return false,
            _ => {}
        }
        *self = Self::Taken;
        true
    }
}

enum ButtonHelp {
    Tooltip(SharedString),
    Inline(SharedString),
}

/// A button with words, and an optional icon before them and key after them.
///
/// ```ignore
/// kit::Button::primary("add-campaign", "Add campaign")
///     .on_click(cx.listener(|root, _, _, cx| root.add_campaign(cx)))
/// ```
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    reserve_label: Option<SharedString>,
    name: Option<SharedString>,
    kind: Kind,
    icon: Option<&'static str>,
    icon_after: Option<&'static str>,
    blocked: Option<SharedString>,
    help: Option<ButtonHelp>,
    height: Pixels,
    key: Option<(SharedString, bool)>,
    key_before: Option<(SharedString, bool)>,
    selected: Option<bool>,
    expanded: Option<bool>,
    plain: bool,
    compact: bool,
    start: Start,
    full_width: bool,
    /// Its words cut with `…` in the room its parent gives (`fit`).
    fit: bool,
    focus: Option<gpui::FocusHandle>,
    /// The ring shows while it has the keyboard however it came (`focus_handle`), not only
    /// after a key (`track`).
    ring_always: bool,
    on_click: Option<OnClick>,
    /// A part that takes no room, over the button (`mark`).
    mark: Option<gpui::AnyElement>,
}

impl Button {
    fn new(kind: Kind, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            reserve_label: None,
            name: None,
            kind,
            icon: None,
            icon_after: None,
            blocked: None,
            help: None,
            height: CONTROL_HEIGHT,
            key: None,
            key_before: None,
            selected: None,
            expanded: None,
            plain: false,
            compact: false,
            start: Start::Normal,
            full_width: false,
            fit: false,
            focus: None,
            ring_always: false,
            on_click: None,
            mark: None,
        }
    }

    /// Its element id.
    pub(super) fn element_id(&self) -> &ElementId {
        &self.id
    }

    /// Whether it shows a key after its words (`key`).
    pub(super) fn has_key(&self) -> bool {
        matches!(self.key, Some((_, true)))
    }

    /// A part that takes no room, laid over the button: an absolute element that tells the
    /// window where the button was painted (`kit::undo_key::Undo`).
    pub(crate) fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some(mark.into_any_element());
        self
    }

    /// Keep its keyboard focus in `handle`, so the caller can give it the keyboard (a dialog's
    /// safe action when the dialog opens). While it has the keyboard it shows the focus ring,
    /// however the keyboard came to it (a press opened the dialog), so the DM sees what Enter
    /// does.
    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self.ring_always = true;
        self
    }

    /// Keep its keyboard focus in `handle`, so the caller can ask whether it has the keyboard
    /// (a Reader keeps the row that holds it drawn). Its ring is any button's: after a key.
    pub fn track(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// The one main action of a view: accent fill, `Heading` words.
    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(Kind::Primary, id, label)
    }

    /// Any other action: a field-border edge, `Strong` words.
    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(Kind::Secondary, id, label)
    }

    /// The main action when this view gives it that role, otherwise a secondary action.
    pub fn primary_when(
        primary: bool,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::new(
            if primary {
                Kind::Primary
            } else {
                Kind::Secondary
            },
            id,
            label,
        )
    }

    /// A light action among words or in a row: no edge, `S` padding.
    pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(Kind::Quiet, id, label)
    }

    /// An action that loses data. In a dialog it comes last, `L` after the others.
    pub fn destructive(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(Kind::Destructive, id, label)
    }

    /// An icon after the words: a menu button's caret.
    pub fn icon_after(mut self, icon: &'static str) -> Self {
        self.icon_after = Some(icon);
        self
    }

    /// An icon before the words (`gui::icons`).
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    properties! {
        /// The accessible name, when it says more than the words.
        name(text),
        /// Keep room for a longer label after a press, so adjacent buttons stay in place.
        reserve_label(text),
        /// Disabled with a reason on hover and keyboard focus. `None` leaves it enabled.
        blocked(reason),
    }

    /// Words on hover and keyboard focus that say more than the label.
    pub fn hint(mut self, words: impl Into<SharedString>) -> Self {
        self.help = Some(ButtonHelp::Tooltip(words.into()));
        self
    }

    /// Describe the action to a screen reader without covering its visible help.
    pub fn inline_help(mut self, words: impl Into<SharedString>) -> Self {
        self.help = Some(ButtonHelp::Inline(words.into()));
        self
    }

    /// The control's height for its density (default `Scan`).
    pub fn density(mut self, density: Density) -> Self {
        self.height = density.control();
        self
    }

    /// The key that also presses it, shown after the words (`Ctrl+S`).
    pub fn key(self, key: impl Into<SharedString>) -> Self {
        self.key_when(key, true)
    }

    /// A shortcut whose owner follows the keyboard. Keep the button in place
    /// while another control owns the key, including between press and release.
    pub fn key_when(mut self, key: impl Into<SharedString>, shown: bool) -> Self {
        self.key = Some((key.into(), shown));
        self
    }

    /// The key that presses it among buttons that are pressed by number (a DM screen tile's `1`
    /// to `9`), before the words in `Small`: muted while that key presses it (`shown`), else
    /// faint. It is always there, so nothing moves when the keyboard comes or goes (a press gives
    /// a button the keyboard, and a button that moved under the pointer would miss the release).
    pub fn key_before(mut self, key: Option<impl Into<SharedString>>, shown: bool) -> Self {
        self.key_before = key.map(|key| (key.into(), shown));
        self
    }

    /// A toggle describes both states. Ordinary buttons have no toggle state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    /// Align the words to the text edge. A wrapping line respects an explicit flush edge.
    pub fn line_start(mut self) -> Self {
        if self.start == Start::Normal {
            self.start = Start::Hanging;
        }
        self
    }

    /// Start at the text edge in a pane or tile with no gutter.
    pub fn flush_start(mut self) -> Self {
        self.start = Start::Flush;
        self
    }

    properties! {
        /// `Body` words instead of `Strong`.
        plain,
        /// At most as wide as its flex parent gives it: words that do not fit are cut with `…`, and once a frame
        /// cut them, the whole words are its hover (its accessible name always is). A reason it is
        /// blocked, or a hint, stays the hover. `line` gives this to every action.
        fit,
        /// As wide as its parent.
        full_width,
    }

    event_handler!(
        /// What a press does.
        on_click(&gpui::ClickEvent)
    );

    /// Whether it is the view's one primary action (a dialog gives the keyboard to a safe one).
    pub(super) fn is_primary(&self) -> bool {
        self.kind == Kind::Primary
    }

    pub(super) fn is_destructive(&self) -> bool {
        self.kind == Kind::Destructive
    }

    pub(super) fn font(&self) -> Type {
        if self.kind == Kind::Primary {
            Type::Heading
        } else if self.plain {
            Type::Body
        } else {
            Type::Strong
        }
    }

    /// Keep the digit and label together inside a narrow tile.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self.plain()
    }

    /// Opening a form or question is safe to explore. Keep the action's spoken name.
    pub fn opens_form(mut self) -> Self {
        self.name.get_or_insert_with(|| self.label.clone());
        self.label = format!("{}…", self.label).into();
        self
    }

    fn padding(&self) -> Pixels {
        if self.compact {
            XS
        } else if self.kind == Kind::Quiet {
            S
        } else {
            M
        }
    }

    /// Its frame's width: its padding, its icon's slot and its words, at least its height.
    pub fn width(&self, window: &gpui::Window) -> Pixels {
        let key = self.key.as_ref().map_or(px(0.), |(key, _)| {
            Self::key_room(super::measure::width(window, Type::Small, key))
        });
        let width = |words| super::measure::width(window, self.font(), words);
        let mut words = width(&self.label);
        if let Some(reserve) = &self.reserve_label {
            words = words.max(width(reserve));
        }
        self.measured_width(words + key)
    }

    /// Its frame's width with words `words` wide in its font (measured before, and kept:
    /// `kit::messages::UndoWidths`).
    pub(super) fn width_of(&self, words: Pixels) -> Pixels {
        debug_assert!(self.key.is_none() && self.key_before.is_none());
        self.measured_width(words)
    }

    fn measured_width(&self, words: Pixels) -> Pixels {
        let icon = if self.icon.is_some() {
            ICON_SLOT
        } else {
            px(0.0)
        };
        debug_assert!(self.key_before.is_none());
        let sides = if self.start == Start::Flush {
            self.padding()
        } else {
            self.padding() * 2.0
        };
        (sides + icon + words).max(self.height)
    }

    /// The room a key (`key`) takes after the words, its words `words` wide in `Small`.
    pub(super) fn key_room(words: Pixels) -> Pixels {
        S + words
    }

    /// How far a `line_start` button hangs left of its frame's place: its padding, and its
    /// icon's slot, so its words start at the text edge. A row of actions that may start a line
    /// (`kit::Message`'s band) adds it to the gap before them.
    pub fn hang(&self) -> Pixels {
        if self.start != Start::Hanging {
            return px(0.0);
        }
        self.padding()
            + if self.icon.is_some() {
                ICON_SLOT
            } else {
                px(0.0)
            }
    }
}

/// The fill, edge and word colours of a kind, at rest and on hover and press.
struct Look {
    fill: Hsla,
    hover: Hsla,
    pressed: Hsla,
    edge: Option<Hsla>,
    words: Hsla,
}

fn look(kind: Kind, selected: bool, enabled: bool) -> Look {
    let c = colors();
    let clear = gpui::transparent_black();
    let plain = Look {
        fill: clear,
        hover: c.hover,
        pressed: c.selected,
        edge: None,
        words: c.text,
    };
    if selected {
        return Look {
            fill: c.selected,
            hover: c.selected,
            edge: Some(c.field_border),
            ..plain
        };
    }
    match kind {
        Kind::Primary if !enabled => Look {
            edge: Some(c.field_border),
            words: c.muted,
            ..plain
        },
        Kind::Primary => Look {
            fill: c.accent_fill,
            hover: c.accent_hover,
            pressed: c.accent_hover,
            edge: None,
            words: c.on_accent,
        },
        Kind::Secondary => Look {
            edge: Some(c.field_border),
            ..plain
        },
        Kind::Quiet => plain,
        Kind::Destructive => Look {
            edge: Some(c.destructive),
            words: c.destructive,
            ..plain
        },
    }
}

type Control = gpui::Stateful<gpui::Div>;

/// An enabled control gives the keyboard the same information as a hover.
pub(super) fn with_hint(control: Control, hint: SharedString, focused: bool) -> Control {
    control
        .aria_description(hint.clone())
        .tooltip(tip(hint.clone()))
        .when(focused, |button| {
            button
                .relative()
                .child(super::tooltip::anchored("button-hint", hint))
        })
}

/// A blocked action keeps its Tab stop and its name. Only an enabled action registers a press.
pub(super) fn action(
    element: Control,
    focus: gpui::FocusHandle,
    ring: Ring,
    blocked: Option<SharedString>,
    window: &Window,
    cx: &App,
    enabled: impl FnOnce(Control) -> Control,
) -> Control {
    let focus = focus.tab_stop(true);
    let element = super::focus::tab_stop(element, &focus, ring, window, cx);
    let Some(reason) = blocked else {
        return enabled(element);
    };
    let element = element
        .aria_description(reason.clone())
        .tooltip(tip(reason.clone()));
    if focus.is_focused(window) && window.last_input_was_keyboard() {
        // Keep the focus ring and the reason at full contrast.
        element
            .relative()
            .child(super::tooltip::anchored("blocked-reason", reason))
    } else {
        element.opacity(DISABLED_OPACITY)
    }
}

impl RenderOnce for Button {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let enabled = self.blocked.is_none();
        let selected = self.selected.unwrap_or_default();
        if self.kind == Kind::Primary
            && enabled
            && !selected
            && !super::layer::of(window, cx).primary.take(&self.id)
        {
            self.kind = Kind::Secondary;
        }
        // Whether the last frame cut the words (`fit`): then the whole words are the hover.
        let cut = self.fit.then(|| {
            window.use_keyed_state(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "cut".into()),
                cx,
                |_, _| false,
            )
        });
        let look = look(self.kind, selected, enabled);
        let primary = self.kind == Kind::Primary && enabled && !selected;
        let ring = if primary { c.on_accent } else { c.focus };
        // Primary and quiet buttons only gain a border in some states.
        // Draw it inside the padding so neighbouring controls stay in place.
        let padding = if matches!(self.kind, Kind::Primary | Kind::Quiet) && look.edge.is_some() {
            self.padding() - HAIRLINE_WIDTH
        } else {
            self.padding()
        };
        // Lay out the same key in both states. Replacing it with measured
        // padding can change the frame by a pixel when the glyphs round.
        // For a hidden key, shift the label by half the room and take back
        // exactly that shift at the far edge. Keep line starts aligned.
        let shift = match &self.key {
            Some((key, false)) if self.start == Start::Normal => {
                Self::key_room(super::measure::width(window, Type::Small, key)) / 2.0
            }
            _ => px(0.0),
        };
        let name = self.name.clone().unwrap_or_else(|| self.label.clone());
        // A `line_start` action hangs its padding, and its icon, left of the text edge.
        let hang = self.hang();
        // The caller's handle, or the button's own, kept under its id (`focus::tab_stop`).
        let keyboard = self
            .focus
            .clone()
            .unwrap_or_else(|| super::focus::own_handle(&self.id, window, cx));
        let mut button = div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            // In a flex parent it gives up width to the parent's room (`fit`).
            .when(self.fit, |button| button.flex_shrink(1.0))
            .h(self.height)
            .min_w(self.height)
            .pr(padding)
            .pl(if self.start == Start::Flush {
                px(0.0)
            } else {
                padding + shift
            })
            .ml(-hang)
            .rounded(RADIUS_CONTROL)
            .bg(look.fill)
            .ty(self.font())
            .text_color(look.words)
            .whitespace_nowrap()
            .overflow_hidden()
            .when(
                self.ring_always
                    && keyboard.is_focused(window)
                    && !window.last_input_was_keyboard(),
                |button| button.child(super::focus::stroke(ring)),
            )
            .role(gpui::Role::Button)
            .when_some(self.selected, |button, on| button.aria_toggled(on.into()))
            .when_some(self.expanded, super::menu::trigger)
            .aria_label(name);
        if self.full_width {
            button = button.w_full().ml(px(0.0));
        } else if self.reserve_label.is_some() {
            button = button
                .w(self.width(window) + HAIRLINE_WIDTH * 2.0)
                .justify_center();
        }
        if let Some(edge) = look.edge {
            button = button.border(HAIRLINE_WIDTH).border_color(edge);
        }
        if let Some(icon) = self.icon {
            button = button.child(
                div()
                    .icon_font(Type::Body)
                    .w(ICON_SLOT)
                    .flex_none()
                    .child(SharedString::new_static(icon)),
            );
        }
        if let Some((key, shown)) = self.key_before.clone() {
            let ink = if shown { c.muted } else { c.faint };
            button = button.child(div().pr(S).ty(Type::Small).text_color(ink).child(key));
        }
        let label = super::markdown::select::label(self.label.clone());
        button = match &cut {
            Some(cut) => {
                // The words' own room: what they need is measured once here, and what they were
                // given is read where they are painted; a change asks for one more frame.
                let needs = super::measure::width(window, self.font(), &self.label);
                let cut = cut.clone();
                button.child(div().relative().min_w_0().truncate().child(label).child(
                    super::on_paint(move |bounds, window, cx| {
                        let now = bounds.size.width + px(0.5) < needs;
                        if *cut.read(cx) != now {
                            cut.update(cx, |cut, _| *cut = now);
                            window.refresh();
                        }
                    }),
                ))
            }
            None => button.child(label),
        };
        if let Some(icon) = self.icon_after {
            button = button.child(
                div()
                    .icon_font(Type::Body)
                    .pl(XS)
                    .flex_none()
                    .child(SharedString::new_static(icon)),
            );
        }
        if let Some((key, visible)) = self.key.clone() {
            // On the accent fill the key takes the words' colour, a little lighter, so it reads
            // (faint on the accent did not); elsewhere it is faint.
            let key_color = if primary {
                look.words.opacity(KEY_ON_ACCENT_OPACITY)
            } else {
                c.faint
            };
            let shown = div()
                .pl(S)
                .mr(-shift)
                .ty(Type::Small)
                .text_color(key_color)
                .when(!visible, |hint| hint.invisible());
            #[cfg(test)]
            let shown = shown.when(visible, |hint| super::shown_text(hint, &key));
            button = button.child(shown.child(key));
        }
        let truncated = cut.is_some_and(|cut| *cut.read(cx));
        let stroke = if primary {
            Ring::OnAccent
        } else {
            Ring::Border
        };
        let focused = keyboard.is_focused(window) && window.last_input_was_keyboard();
        let mut button = action(
            button,
            keyboard,
            stroke,
            self.blocked,
            window,
            cx,
            |mut button| {
                button = match self.help {
                    Some(ButtonHelp::Tooltip(words)) => with_hint(button, words, focused),
                    Some(ButtonHelp::Inline(words)) => button.aria_description(words),
                    None if truncated => with_hint(button, self.label.clone(), focused),
                    None => button,
                };
                let (hover, pressed) = (look.hover, look.pressed);
                button = button
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed));
                if let Some(on_click) = self.on_click {
                    button = button.on_click(move |event, window, cx| on_click(event, window, cx));
                }
                button
            },
        );
        if let Some(mark) = self.mark {
            button = button.relative().child(mark);
        }
        #[cfg(test)]
        let button = if primary {
            target(button, format!("primary:{}", self.label))
        } else {
            button
        };
        let button = target(button, self.label.clone());
        // A button whose accessible name says more than its words (`Add Long rest`, `Change
        // Place`) is found by that name too.
        let button = match self.name.clone().filter(|name| *name != self.label) {
            Some(name) => target(button, name),
            None => button,
        };
        target(button, element_name(&self.id))
    }
}

/// Keep the way out first, then the named commit, including on a wrapped line.
pub fn form_actions(cancel: impl IntoElement, commit: Button) -> gpui::Div {
    wrapping_row().gap(S).child(cancel).child(commit)
}

/// A new file has one destination or one reason it cannot be created.
/// That same decision supplies the visible line and enables the button.
pub fn create_actions(
    cancel: impl IntoElement,
    create: Button,
    destination: Result<String, String>,
) -> gpui::Div {
    use super::WithTooltip as _;
    let (line, create) = match destination {
        Ok(path) => {
            let id = ElementId::NamedChild(std::sync::Arc::new(create.id.clone()), "path".into());
            let words = format!("Will create {path}");
            let preview = super::text::path_line(Type::Small, colors().muted, words.clone())
                .id(id)
                .with_tooltip(words);
            (preview.into_any_element(), create)
        }
        Err(reason) => (
            super::secondary_text(reason.clone()).into_any_element(),
            create.blocked(Some(reason)),
        ),
    };
    super::v_flex()
        .gap(S)
        .child(line)
        .child(form_actions(cancel, create))
}

/// Actions on one line that wraps (Lookup's `New NPC “…”` and `New location “…”`, World's
/// `Make NPC` and `Make location`). Every action that starts a line, the first line or one it
/// wrapped to, stands at the text edge: a quiet one is `line_start` (its words at the edge, its
/// padding and icon in the gutter), a bordered one has its frame there. On a line the actions
/// stand at least `S` apart (exactly `S` between actions that hang alike). Where a line wraps is
/// the layout's: no action's place in the list says that it starts a line. An action wider than
/// a whole line ends at the line's end, its words cut with `…` (`Button::fit`).
pub fn line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    let actions: Vec<Button> = actions
        .into_iter()
        .map(|action| {
            let action = action.fit();
            if action.kind == Kind::Quiet && !action.full_width {
                action.line_start()
            } else {
                action
            }
        })
        .collect();
    // The line reaches `reach` into the gutter, and each action takes it back less its own
    // hang: at a line's start the action stands where `line_start` puts it, and after another
    // it stands `reach - hang` (at least `S`) after that one's frame.
    let reach = actions.iter().map(Button::hang).fold(px(0.0), Pixels::max) + S;
    wrapping_row().gap_y(S).ml(-reach).children(
        actions
            .into_iter()
            // An action shrinks only when it is alone on its line and still too wide.
            // (A flex box, so the action shrinks with it; its own hang stays a margin.)
            .map(|action| {
                div()
                    .flex()
                    .flex_shrink(1.0)
                    .min_w_0()
                    .ml(reach)
                    .child(action)
            }),
    )
}

/// A disabled control is drawn at this opacity.
pub const DISABLED_OPACITY: f32 = 0.6;

/// A primary button's key (`Ctrl+S`) in its words' colour at this opacity.
const KEY_ON_ACCENT_OPACITY: f32 = 0.8;

/// The harness name of an element id (`id:<id>`).
pub fn element_name(id: &ElementId) -> SharedString {
    SharedString::from(format!("id:{id}"))
}

/// An icon target (a row's `⋯`, a close `×`), one `Read` control square. Its name is its
/// accessible name and its hover words; an icon button never stands for an action that needs
/// words (`design::icon_button`).
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: &'static str,
    name: SharedString,
    listed: bool,
    hint: Option<SharedString>,
    on: Option<bool>,
    expanded: Option<bool>,
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl IconButton {
    /// The rail and Lookup use paired history arrows. A link to a parent
    /// instead names that destination on the button.
    pub fn history(
        id: impl Into<ElementId>,
        step: crate::history::Step,
        name: impl Into<SharedString>,
    ) -> Self {
        let icon = match step {
            crate::history::Step::Back => crate::gui::icons::HISTORY_BACK,
            crate::history::Step::Forward => crate::gui::icons::phosphor::ARROW_RIGHT,
        };
        Self::new(id, icon, name)
    }

    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        name: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            name: name.into(),
            listed: false,
            hint: None,
            on: None,
            expanded: None,
            blocked: None,
            on_click: None,
        }
    }

    properties! {
        /// A blocked icon explains why it cannot act, just like a button with words.
        blocked(reason),
        /// Hover words that say more than the name (its key).
        hint(text),
    }

    /// The list owns the one Tab stop. Its Menu key opens this same popup.
    pub(super) fn listed(mut self, _: super::list::Listed) -> Self {
        self.listed = true;
        self
    }

    /// A view toggle: shown on (selected fill) or off.
    pub fn toggled(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let size = Density::Read.control();
        let on = self.on == Some(true);
        let hint = self.hint.clone().unwrap_or_else(|| self.name.clone());
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
        let button = div()
            .id(self.id.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .rounded(RADIUS_CONTROL)
            .icon_font(Type::Heading)
            .text_color(if on { c.text } else { c.muted })
            .when(on, |s| s.bg(c.selected))
            .role(gpui::Role::Button)
            .when_some(self.on, |button, on| button.aria_toggled(on.into()))
            .when_some(self.expanded, super::menu::trigger)
            .aria_label(self.name.clone())
            .child(SharedString::new_static(self.icon));
        let focused = keyboard.is_focused(window) && window.last_input_was_keyboard();
        let enable = |button| {
            let mut button = with_hint(button, hint, focused)
                .cursor_pointer()
                .hover(|s| s.bg(c.hover).text_color(c.text));
            if let Some(on_click) = self.on_click {
                button = button.on_click(move |event, window, cx| on_click(event, window, cx));
            }
            button
        };
        let button = if self.listed && self.blocked.is_none() {
            enable(button)
        } else {
            action(
                button,
                keyboard,
                Ring::Border,
                self.blocked,
                window,
                cx,
                enable,
            )
        };
        let button = target(button, self.name.clone());
        target(button, element_name(&self.id))
    }
}
