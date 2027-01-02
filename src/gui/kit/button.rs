use super::focus::Ring;
use super::layer::Side;
use super::message::{Choices, MessageAction};
use super::{OnClick, target, target_as};
use crate::gui::kit::wrapping_row;
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, HAIRLINE_WIDTH, ICON_SLOT, M, MIN_TARGET, RADIUS_CONTROL, S, Type,
    TypeExt, XS, colors,
};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

pub fn undo_button(button: Button, press: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    let mut button = button
        .icon(crate::gui::icons::UNDO)
        .on_click(move |_, window, cx| {
            let in_bar = super::results::pressed_in_bar(window, cx);
            press(window, cx);
            if in_bar {
                super::results::undone(window, cx);
            }
        });
    button.undo = true;
    button
}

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
    Hanging,
    Flush,
    AfterLink,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Shown,
    CenterLabel,
    KeepSlot,
}

#[derive(IntoElement)]
pub struct Button {
    pub(super) press: Press,
    label: SharedString,
    pair: Option<std::rc::Rc<crate::design::acts::NamePair>>,
    /// The label is one glyph.
    glyph: bool,
    kind: Kind,
    height: Pixels,
    start: Start,
    listed: bool,
    reserve_label: Option<SharedString>,
    icon: Option<&'static str>,
    icon_after: Option<&'static str>,
    suffix: Option<SharedString>,
    key: Option<(SharedString, Key)>,
    selected: Option<bool>,
    expanded: Option<bool>,
    compact: bool,
    small: bool,
    /// The words say that something needs the DM.
    warns: bool,
    full_width: bool,
    fit: bool,
    /// The label is a value: it is read as text, and it wraps.
    value: bool,
    mark: Option<gpui::AnyElement>,
    /// `undo_button` made it.
    pub(super) undo: bool,
    no_return: bool,
}

pub type IconButton = Button;

impl Button {
    fn make(kind: Kind, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            press: Press::new(id, label.clone(), gpui::Role::Button),
            label,
            glyph: false,
            pair: None,
            kind,
            height: CONTROL_HEIGHT,
            start: Start::Normal,
            listed: false,
            reserve_label: None,
            icon: None,
            icon_after: None,
            suffix: None,
            key: None,
            selected: None,
            expanded: None,
            compact: false,
            small: false,
            warns: false,
            full_width: false,
            fit: false,
            value: false,
            mark: None,
            undo: false,
            no_return: false,
        }
    }

    pub(super) fn element_id(&self) -> &ElementId {
        &self.press.id
    }

    pub fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some(mark.into_any_element());
        self
    }

    /// Show the ring while this button has the keyboard, even after a mouse press.
    pub fn always_show_focus(mut self) -> Self {
        self.press.ring_always = true;
        self
    }

    pub fn focus_handle(self, handle: &gpui::FocusHandle) -> Self {
        self.always_show_focus().track(handle)
    }

    pub fn track(mut self, handle: &gpui::FocusHandle) -> Self {
        self.press.keyboard = Some(handle.clone());
        self
    }

    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Primary, id, label)
    }

    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Secondary, id, label)
    }

    pub fn primary_when(
        primary: bool,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Self {
        let kind = if primary {
            Kind::Primary
        } else {
            Kind::Secondary
        };
        Self::make(kind, id, label)
    }

    pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Quiet, id, label)
    }

    /// A quiet action that gives each of two names a share of the available width.
    pub fn pair(
        id: impl Into<ElementId>,
        pair: std::rc::Rc<crate::design::acts::NamePair>,
    ) -> Self {
        let label = pair.label();
        Self {
            pair: Some(pair),
            ..Self::quiet(id, label.clone()).hint(label).fit()
        }
    }

    /// A value in its text, which a press changes in its place. Its words start at the edge.
    pub fn value(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            value: true,
            fit: true,
            compact: true,
            start: Start::Flush,
            ..Self::quiet(id, words)
        }
    }

    pub fn row_add(id: impl Into<ElementId>) -> Self {
        Self::quiet(id, "Add")
            .icon(crate::gui::icons::ADD)
            .density(Density::Read)
    }

    pub fn destructive(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Destructive, id, label)
    }

    properties! { icon_after(&'static str), icon(&'static str), }
    properties! { in press: name(words), blocked(reason), hint(text), on_click(fn(&gpui::ClickEvent)), }
    properties! { suffix(reason), reserve_label(text), selected(bool), fit, full_width, compact, small, warns, }

    /// Keep the values under a heading visible when the keyboard reaches this button.
    pub fn hint_above(mut self) -> Self {
        self.press.hint_position = HintPosition::Focus(Side::Above);
        self
    }

    /// Keep the keyboard hint clear of the whole pane of closely spaced controls.
    pub fn hint_beside_pane(mut self) -> Self {
        self.press.hint_position = HintPosition::Focus(Side::BesidePane);
        self
    }

    /// Keep a warning below this button visible on hover as well as on keyboard focus.
    pub fn warning_below(mut self) -> Self {
        self.press.hint_position = HintPosition::Above;
        self
    }

    pub fn density(mut self, density: Density) -> Self {
        self.height = density.control();
        self
    }

    /// It stands in a line of prose and does not make the line taller.
    pub fn in_line(mut self) -> Self {
        self.height = MIN_TARGET;
        self.compact()
    }

    pub fn key(self, key: impl Into<SharedString>) -> Self {
        self.key_when(key, true)
    }

    pub fn key_when(mut self, key: impl Into<SharedString>, shown: bool) -> Self {
        self.key = Some((
            key.into(),
            if shown { Key::Shown } else { Key::CenterLabel },
        ));
        self
    }

    /// Keep the label and suffix in place as a shortcut appears and disappears.
    pub fn key_slot(mut self, key: impl Into<SharedString>, shown: bool) -> Self {
        self.key = Some((key.into(), if shown { Key::Shown } else { Key::KeepSlot }));
        self
    }

    /// A wrapper around a fitting button can shrink down to the same square target.
    pub(super) fn minimum_width(&self) -> Option<Pixels> {
        self.fit.then_some(self.height)
    }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.kind == Kind::Quiet
    }

    /// The two looks of a page header.
    pub(super) fn framed(mut self, framed: bool) -> Self {
        self.kind = if framed { Kind::Secondary } else { Kind::Quiet };
        self
    }

    pub(super) fn at_text_edge(mut self) -> Self {
        if self.lead_in() > px(0.) {
            self.start = Start::Hanging;
        }
        self
    }

    pub fn flush(mut self) -> Self {
        if self.is_quiet() && !self.full_width {
            self.start = Start::Flush;
        }
        self
    }

    pub(super) fn is_primary(&self) -> bool {
        self.kind == Kind::Primary
    }

    pub(super) fn is_destructive(&self) -> bool {
        self.kind == Kind::Destructive
    }

    fn font(&self) -> Type {
        match self.kind {
            Kind::Primary => Type::Heading,
            Kind::Destructive => Type::Strong,
            Kind::Quiet if self.small => Type::Small,
            Kind::Quiet | Kind::Secondary => Type::Body,
        }
    }

    /// A second press acts again, such as `Next turn` or a rest. The keyboard never comes back to it
    /// by itself, so an Enter that the DM means for something else ends no turn.
    pub fn no_return(mut self) -> Self {
        self.no_return = true;
        self
    }

    /// The id is a place in a list, and these words say which line stands there. When the act takes
    /// the line out, a double click does not take the next line too. The keyboard stays at the place.
    pub fn of_line(mut self, words: impl Into<SharedString>) -> Self {
        self.press.line = Some(words.into());
        self
    }

    pub fn opens_form(mut self) -> Self {
        self.label = format!("{}…", self.label).into();
        self
    }

    pub fn copied(mut self, copied: bool) -> Self {
        let mut alternate = SharedString::new_static("Copied");
        if copied {
            std::mem::swap(&mut self.label, &mut alternate);
        }
        self.reserve_label(alternate)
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

    pub fn width(&self, window: &gpui::Window) -> Pixels {
        use super::measure::{icon_width, width};
        let words = [Some(&self.label), self.reserve_label.as_ref()].into_iter();
        let words = words
            .flatten()
            .map(|words| width(window, self.font(), words));
        let suffix = self
            .suffix
            .as_ref()
            .map(|words| XS + width(window, Type::Small, words));
        let key = self.key.as_ref();
        let key = key.map(|(key, _)| S + width(window, Type::Small, key));
        let after = self.icon_after;
        let after = after.map(|icon| XS + icon_width(window, Type::Body, icon));
        let icon = self.icon.map(|_| ICON_SLOT);
        let edged = self.reserve_label.is_some() || self.outside_border();
        let edges = edged.then_some(HAIRLINE_WIDTH * 2.);
        let around = [suffix, key, after, icon, edges].into_iter().flatten();
        // The width that a button keeps is the same at a text edge and with a fill.
        let one_side = self.start == Start::Flush && self.reserve_label.is_none();
        let sides = self.padding() * if one_side { 1. } else { 2. };
        let whole = words.fold(px(0.), Pixels::max) + sides;
        around.fold(whole, |sum, part| sum + part).max(self.height)
    }

    fn outside_border(&self) -> bool {
        matches!(self.kind, Kind::Secondary | Kind::Destructive)
    }

    pub(super) fn hang(&self) -> Pixels {
        match self.start {
            Start::Hanging => self.lead_in(),
            _ => px(0.0),
        }
    }

    fn lead_in(&self) -> Pixels {
        if self.glyph || !self.is_quiet() || self.full_width || self.start == Start::Flush {
            return px(0.);
        }
        self.padding() + self.icon.map_or(px(0.), |_| ICON_SLOT)
    }
}

/// The same act as a row of a menu.
impl From<Button> for super::MenuItem {
    fn from(button: Button) -> Self {
        let Press { id, name, hint, .. } = button.press;
        let label = if button.glyph { &name } else { &button.label };
        let mut item = Self::keyed(id.to_string(), label.clone())
            .accessible_name(name)
            .blocked(button.press.blocked);
        if let Some(hint) = hint {
            item = item.detail(hint);
        }
        if let Some(on) = button.selected {
            item = item.checked(on);
        }
        item.on_click = button.press.on_click;
        item
    }
}

type Control = gpui::Stateful<gpui::Div>;

pub(super) fn with_hint(control: Control, hint: SharedString, focused: bool) -> Control {
    HintPosition::Focus(Side::Below).show(control, hint, focused)
}

/// For a custom button whose accessible name and description already give the words.
pub fn visual_hint(control: Control, hint: SharedString, focused: bool) -> Control {
    HintPosition::Focus(Side::Below).visual(control, hint, focused)
}

pub(super) enum HintPosition {
    /// The keyboard prefers this side. A pointer hint follows the control.
    Focus(Side),
    /// A warning below the control needs to stay visible for both inputs.
    Above,
}

impl HintPosition {
    fn show(self, control: Control, hint: SharedString, focused: bool) -> Control {
        self.visual(control.aria_description(hint.clone()), hint, focused)
    }

    fn visual(self, control: Control, hint: SharedString, focused: bool) -> Control {
        let (control, side) = match self {
            Self::Focus(side) => (super::tooltip::on_control(control, hint.clone()), side),
            Self::Above => (super::tooltip::above(control, hint.clone()), Side::Above),
        };
        control.when(focused, |button| {
            button
                .relative()
                .child(super::tooltip::anchored_at("button-hint", hint, "", side))
        })
    }
}

/// What every control has: a stop for the keyboard with its ring, a hint or the reason why it is
/// blocked, a press, and the names that find it.
pub(super) struct Press {
    pub id: ElementId,
    pub name: SharedString,
    pub role: gpui::Role,
    pub keyboard: Option<gpui::FocusHandle>,
    pub ring: Ring,
    /// The page moves the keyboard here, so the ring also shows after a mouse press.
    pub ring_always: bool,
    pub hint: Option<SharedString>,
    pub hint_position: HintPosition,
    pub blocked: Option<SharedString>,
    pub on_click: Option<OnClick>,
    /// [`Button::of_line`].
    pub line: Option<SharedString>,
}

impl Press {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, role: gpui::Role) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            role,
            keyboard: None,
            ring: Ring::Border,
            ring_always: false,
            hint: None,
            hint_position: HintPosition::Focus(Side::Below),
            blocked: None,
            on_click: None,
            line: None,
        }
    }

    pub fn element_id(&self) -> ElementId {
        match &self.line {
            Some(line) => (self.id.clone(), line.clone()).into(),
            None => self.id.clone(),
        }
    }

    /// The control's stop, and whether the keyboard is on it.
    pub fn keyboard(&mut self, window: &mut Window, cx: &mut App) -> (gpui::FocusHandle, bool) {
        let own = || super::focus::own_handle(&self.id, window, cx);
        let keyboard = self.keyboard.get_or_insert_with(own).clone();
        if super::pane_step::requested(&self.id, window, cx) {
            super::focus::jump(&keyboard, window, cx);
        }
        let shown = super::link_card::keyboard_on(&keyboard, window);
        (keyboard.tab_stop(true), shown)
    }

    pub fn on(mut self, element: Control, window: &mut Window, cx: &mut App) -> Control {
        let (keyboard, shown) = self.keyboard(window, cx);
        let marked = self.ring_always && !shown && keyboard.is_focused(window);
        let element = super::focus::tab_stop(element, &keyboard, self.ring, window, cx);
        let element = element.when(marked, |element| element.child(self.ring.stroke()));
        self.without_stop(element, shown)
    }

    /// A control in a list: the list has the keyboard.
    pub fn without_stop(self, element: Control, focused: bool) -> Control {
        let blocked = self.blocked.is_some();
        let press = self.on_click.filter(|_| !blocked);
        let element = element
            .role(self.role)
            .aria_label(self.name.clone())
            .when_some(self.blocked.or(self.hint), |element, words| {
                self.hint_position.show(element, words, focused)
            })
            .when(blocked && !focused, |element| {
                element.opacity(DISABLED_OPACITY)
            })
            .when_some(press, |element, press| {
                element
                    .cursor_pointer()
                    .on_click(move |event, window, cx| press(event, window, cx))
            });
        let element = target_as(element, self.name, Some(self.role));
        target(element, element_name(&self.id))
    }
}

impl RenderOnce for Button {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let enabled = self.press.blocked.is_none();
        let selected = self.selected.unwrap_or_default();
        let mut primary = self.kind == Kind::Primary && enabled && !selected;
        if primary && !takes_primary(&self.press.id, window, cx) {
            (self.kind, primary) = (Kind::Secondary, false);
        }
        let clear = gpui::transparent_black();
        let (fill, edge, words) = match self.kind {
            _ if selected => (c.selected, Some(c.field_border), c.text),
            Kind::Primary if enabled => (c.accent_fill, None, c.on_accent),
            Kind::Primary => (clear, Some(c.field_border), c.muted),
            Kind::Secondary => (clear, Some(c.field_border), c.text),
            Kind::Quiet if self.warns => (clear, None, c.result.warning),
            Kind::Quiet => (clear, None, c.muted),
            Kind::Destructive => (clear, Some(c.destructive), c.destructive),
        };
        let (quiet, value) = (self.is_quiet(), self.value);
        let padding = if !self.outside_border() && edge.is_some() {
            self.padding() - HAIRLINE_WIDTH
        } else {
            self.padding()
        };
        let (_, focused) = self.press.keyboard(window, cx);
        let width = self.width(window);
        // The ring and the ground of a flush button start before its words.
        let before = if self.start == Start::Flush {
            XS
        } else {
            px(0.)
        };
        let glyph = |icon: &'static str| div().icon_font(Type::Body).flex_none().child(icon);
        let mut button = super::h_flex()
            .id(self.press.element_id())
            .flex_none()
            .when(self.fit, |button| button.flex_shrink(1.0))
            .min_h(self.height)
            .when(!value, |button| button.h(self.height).whitespace_nowrap())
            .min_w(self.height)
            .ml(-self.hang() - before)
            .rounded(RADIUS_CONTROL)
            .bg(fill)
            .ty(self.font())
            .text_color(if value || quiet && focused {
                c.text
            } else {
                words
            })
            .when_some(edge, |button, edge| {
                button.border(HAIRLINE_WIDTH).border_color(edge)
            })
            .when_some(self.selected, |button, on| button.aria_toggled(on.into()))
            .when_some(self.expanded, super::menu::trigger)
            .when(self.no_return, |button| {
                button.key_context(super::pane_step::NO_RETURN)
            });
        if self.full_width {
            button = button.w_full().ml(px(0.0));
        } else if self.reserve_label.is_some() || matches!(self.key, Some((_, Key::CenterLabel))) {
            // At a text edge the words stay at the edge, and the room is after them.
            let middle = self.start != Start::Flush;
            button = button
                .w(width + before)
                .when(middle, |button| button.justify_center());
        }
        // GPUI insets an overflow mask by the logical border width, but lays
        // out the ring on device pixels. Clip the contents apart from the
        // press target and ring so a fractional scale cannot cut either.
        let flush = self.start == Start::Flush;
        let mut content = super::h_flex()
            .min_w_0()
            .when(!flush && !self.glyph, |row| {
                row.max_h(self.height).overflow_hidden()
            })
            .children(self.icon.map(|icon| glyph(icon).w(ICON_SLOT)));
        if self.start == Start::AfterLink {
            // The wrapping link already has XS at its right edge, just like icon_after.
            button = button.w(IconButton::SIZE).icon_font(Type::Body);
            content = content.child(self.label.clone());
        } else if self.glyph {
            button = button
                .w(IconButton::SIZE)
                .justify_center()
                .icon_font(Type::Heading);
            let label = self.label.clone();
            #[cfg(feature = "test-support")]
            let label = {
                let text = gpui::StyledText::new(label);
                content = super::drawn_text(content, &text);
                text
            };
            content = content.child(label);
        } else {
            let mut label = super::markdown::select::label(self.label.clone());
            if let Some(pair) = self.pair.take() {
                label = label.cut_hint(super::markdown::select::CutHint::Pair(self.font(), pair));
            }
            button = button.pl(if flush { before } else { padding }).pr(padding);
            let words = div().min_w_0().when(!value, |words| words.truncate());
            #[cfg(feature = "test-support")]
            let words = match value {
                true => super::shown_text(words, &self.label),
                false => target(words, format!("label:{}", self.label)),
            };
            content = content.child(words.child(label));
        }
        content = content.children(self.icon_after.map(|icon| glyph(icon).pl(XS)));
        let suffix = self.suffix.take().map(|words| (words, XS, true));
        let key = self
            .key
            .take()
            .filter(|(_, mode)| *mode != Key::CenterLabel);
        let key = key.map(|(key, mode)| (key, S, mode == Key::Shown));
        for (key, gap, visible) in suffix.into_iter().chain(key) {
            let ink = if primary {
                words.opacity(KEY_ON_ACCENT_OPACITY)
            } else {
                c.faint
            };
            let shown = div().pl(gap).ty(Type::Small).text_color(ink);
            if !visible {
                content = content.child(shown.invisible().child(key));
                continue;
            }
            #[cfg(feature = "test-support")]
            let shown = super::shown_text(shown, &key);
            // The hint is no part of a text that the DM selects.
            content = content.child(shown.child(key));
        }
        button = button.child(content);
        if enabled {
            let (hover, pressed) = if primary {
                (c.accent_hover, c.accent_hover)
            } else if selected {
                (c.selected, c.selected)
            } else {
                (c.hover, c.selected)
            };
            let listed = self.listed;
            button = button
                .cursor_pointer()
                .hover(move |s| {
                    let s = if listed { s } else { s.bg(hover) };
                    if quiet { s.text_color(c.text) } else { s }
                })
                .active(move |s| s.bg(pressed));
        }
        #[cfg(feature = "test-support")]
        if self.kind == Kind::Secondary {
            button = target(button, format!("framed:{}", self.label));
        }
        let (name, hint) = (&self.press.name, &mut self.press.hint);
        if self.glyph {
            hint.get_or_insert_with(|| name.clone());
        } else {
            if *name != self.label {
                button = target_as(button, self.label.clone(), Some(gpui::Role::Button));
            }
        }
        if primary {
            #[cfg(feature = "test-support")]
            {
                button = target(button, format!("primary:{}", self.label));
            }
            self.press.ring = Ring::OnAccent;
        }
        let button = if self.listed {
            self.press.without_stop(button, false)
        } else {
            self.press.on(button, window, cx)
        };
        match self.mark {
            Some(mark) => button.relative().child(mark),
            None => button,
        }
    }
}

pub fn toolbar(first: impl MessageAction) -> gpui::Div {
    super::h_flex().gap(S).child(first.at_text_edge())
}

/// Keep the action short. The full path wraps beside it, with its effect below.
pub fn file_choice(button: Button, path: String, help: Option<String>) -> gpui::Div {
    let button = button.of_line(path.clone());
    let row = toolbar(button)
        .min_w_0()
        .child(super::body_text(path).flex_1().min_w_0());
    super::v_flex()
        .gap(XS)
        .child(row)
        .children(help.map(super::help))
}

pub fn create_actions(
    cancel: impl MessageAction,
    create: Button,
    destination: Result<String, String>,
) -> gpui::Div {
    create_or(cancel, create, destination, None)
}

/// `instead` is what the DM can do while Create waits. It follows the reason.
pub fn create_or(
    cancel: impl MessageAction,
    create: Button,
    destination: Result<String, String>,
    instead: Option<Button>,
) -> gpui::Div {
    let line = match &destination {
        Ok(path) => {
            let words = format!("Will create {path}");
            super::text::path_line(Type::Small, colors().muted, words)
        }
        Err(reason) => super::secondary_text(reason.clone()),
    };
    let create = create.blocked(destination.err());
    super::v_flex()
        .gap(S)
        .child(line)
        .children(instead.map(|instead| self::line([instead])))
        .child(form_actions(cancel, create))
}

/// The same line before the DM typed a name: no fault yet, and the button waits.
pub fn create_untried(
    cancel: impl MessageAction,
    create: Button,
    (place, waits): (String, &'static str),
) -> gpui::Div {
    super::v_flex()
        .gap(S)
        .child(super::text::path_line(
            Type::Small,
            colors().muted,
            format!("Will create a file in {place}"),
        ))
        .child(form_actions(cancel, create.blocked(Some(waits))))
}

/// A toolbar at the edge of a pane that has no gutter. Its first words or icon stand at the edge.
pub fn flush_toolbar(first: Button) -> gpui::Div {
    super::h_flex().gap(S).child(first.flush())
}

pub fn form_actions(cancel: impl MessageAction, commit: Button) -> gpui::Div {
    inline_form_actions(cancel.at_text_edge(), commit.at_text_edge())
}

pub fn inline_form_actions(cancel: impl MessageAction, commit: Button) -> gpui::Div {
    let mut choices = Choices::new();
    choices.push(cancel, |button| button.into_any_element());
    choices.push(commit, |button| button.fit().into_any_element());
    choices.row()
}

pub fn form_with_hint(
    cancel: Option<Button>,
    hint: Option<impl IntoElement>,
    commit: Button,
) -> gpui::Div {
    super::h_flex()
        .gap(S)
        .children(cancel.map(Button::at_text_edge))
        .child(div().flex_1().min_w_0().children(hint))
        .child(commit)
}

pub fn line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    action_line(actions.into_iter().map(Button::at_text_edge))
}

pub fn flush_line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    action_line(actions.into_iter().map(Button::flush))
}

pub fn inline_line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    wrapping_row()
        .gap(S)
        .children(actions.into_iter().map(Button::fit))
}

fn action_line(actions: impl Iterator<Item = Button>) -> gpui::Div {
    let actions: Vec<Button> = actions.map(Button::fit).collect();
    if actions.len() == 1 {
        return super::h_flex().min_w_0().children(actions);
    }
    let reach = actions.iter().map(Button::hang).fold(px(0.0), Pixels::max) + S;
    wrapping_row()
        .gap_y(S)
        .ml(-reach)
        .children(actions.into_iter().map(|action| {
            div()
                .flex()
                .flex_shrink(1.0)
                .min_w_0()
                .ml(reach)
                .child(action)
        }))
}

pub const DISABLED_OPACITY: f32 = 0.6;

const KEY_ON_ACCENT_OPACITY: f32 = 0.8;

pub fn element_name(id: &ElementId) -> SharedString {
    SharedString::from(format!("id:{id}"))
}

/// One control of a window can be the primary one: the first that is drawn, or the one that a
/// dialog named.
fn takes_primary(id: &ElementId, window: &Window, cx: &mut App) -> bool {
    let owner = &mut super::layer::of(window, cx).primary;
    owner.get_or_insert_with(|| id.clone()) == id
}

impl Button {
    pub const SIZE: Pixels = Density::Read.control();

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
        let mut button = Self::quiet(id, icon).name(name).density(Density::Read);
        button.glyph = true;
        button
    }

    /// A separate change target after a wrapping link, aligned like a value's trailing caret.
    pub fn link_caret(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            start: Start::AfterLink,
            ..Self::new(id, crate::gui::icons::DOWN, name)
        }
    }

    /// The icon stands for the words, which stay the name.
    pub fn glyph(mut self, icon: &'static str) -> Self {
        (self.label, self.icon, self.glyph) = (icon.into(), None, true);
        self
    }

    /// The list has the keyboard.
    pub(super) fn listed(mut self) -> Self {
        self.listed = true;
        self
    }
}
