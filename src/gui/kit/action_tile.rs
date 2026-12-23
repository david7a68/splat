use crate::gui::kit::{self, WithTooltip, markdown::Host};
use crate::gui::theme::{
    HAIRLINE_WIDTH, LINE_GAP, M, MIN_TARGET, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt,
    TypeFace, XS, colors,
};
use crate::rolls::plain::{self, TileView};
use crate::rolls::{RollSource, SpellOccurrence};
use crate::state_context::StateContext;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use splat::content::dice_text::RollLink;

type Control = gpui::Stateful<gpui::Div>;

/// A roll that a tile previews.
pub struct Roll<'a> {
    pub view: TileView,
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    pub ctx: Option<&'a StateContext>,
    pub source: &'a RollSource,
}

impl Roll<'_> {
    fn armed(&self) -> bool {
        let parts = |ctx| plain::preview_parts(ctx, self.source, &[&self.link]);
        self.view.armed || self.ctx.and_then(parts).is_some()
    }

    fn tile(self, id: ElementId, element: Control) -> Tile {
        let ask = crate::rolls::Ask::action(self.ctx, self.source, self.link, self.occurrence);
        let hint = match ask.link {
            RollLink::SaveDc { .. } => "Rolls damage only.".into(),
            _ => self.view.tip.join("\n"),
        };
        let inspired = self.ctx.is_some_and(crate::rolls::inspired);
        Tile {
            roll: Some((ask, inspired)),
            ..Tile::with_rules(id, element, self.view, Some(hint))
        }
    }
}

pub fn title(armed: bool, words: impl Into<SharedString>) -> gpui::Div {
    let ty = if armed { Type::Strong } else { Type::Body };
    kit::text::one_line(ty, colors().text, words)
}

pub fn frame(tile: Control, armed: bool) -> Control {
    let c = colors();
    let tile = tile
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .cursor_pointer();
    if armed {
        tile.border_color(c.accent).bg(c.selected)
    } else {
        tile.border_color(c.hairline)
            .hover(|s| s.border_color(c.focus))
    }
}

fn found(view: &TileView, find: Option<&kit::FindHandle>, id: &ElementId) -> Option<AnyElement> {
    kit::find::row_mark(find, id, || {
        let facts = view.facts.as_deref().unwrap_or("");
        format!("{} {} {facts}", view.name, view.detail)
    })
}

#[derive(IntoElement)]
pub struct Tile {
    id: ElementId,
    element: Control,
    /// The page's own stop. A tile without one makes its own.
    focus: Option<gpui::FocusHandle>,
    take_keyboard: bool,
    card: Option<kit::link_card::Subject>,
    tip: Option<String>,
    roll: Option<(crate::rolls::Ask, bool)>,
}

impl Tile {
    /// `roll`: what a press on the tile rolls. Without it, a press reads the rules.
    fn with_rules(id: ElementId, element: Control, view: TileView, roll: Option<String>) -> Self {
        let mut tip = view.tip;
        match view.rules {
            plain::Rules::Text(text) => tip.insert(0, text),
            plain::Rules::Instructions => {}
            plain::Rules::Spell { display, numbers } => {
                let mut preview = kit::spell::Preview::read(numbers);
                if let Some(hint) = roll {
                    preview.press = kit::spell::PREVIEW_ROLL;
                    preview.hint = hint;
                }
                return Self::spell(id, element, view.name, display, preview);
            }
        }
        Self {
            id,
            element,
            focus: None,
            take_keyboard: false,
            card: None,
            tip: Some(tip.join("\n\n")),
            roll: None,
        }
    }

    /// The tile takes the keyboard now, when the text that it opened closes.
    pub fn take_keyboard(mut self, take: bool) -> Self {
        self.take_keyboard = take;
        self
    }

    pub fn tracked(
        mut self,
        focus: gpui::FocusHandle,
        track: impl FnOnce(Control) -> Control,
    ) -> Self {
        self.focus = Some(focus);
        self.element = track(self.element);
        self
    }

    pub fn spell(
        id: ElementId,
        element: Control,
        name: String,
        display: std::sync::Arc<crate::library::reader::SpellDisplay>,
        preview: kit::spell::Preview,
    ) -> Self {
        Self {
            id,
            element,
            focus: None,
            take_keyboard: false,
            card: Some(kit::link_card::Subject::Spell {
                name,
                display,
                preview,
            }),
            tip: None,
            roll: None,
        }
    }
}

impl gpui::RenderOnce for Tile {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let element = self.element.relative();
        let (element, focus) = match self.focus {
            Some(focus) => (element, focus),
            None => {
                let ring = kit::focus::Ring::Border;
                let focus = kit::focus::own_stop(&self.id, window, cx);
                if self.take_keyboard {
                    window.focus(&focus, cx);
                }
                let element = kit::focus::tab_stop(element, &focus, ring, window, cx);
                (element, focus)
            }
        };
        // The answer stands beside the tile, in place of what hover says.
        let (element, answer) = match self.roll {
            Some((ask, inspired)) => {
                let answer = cx.try_global::<Host>();
                let answer = answer
                    .and_then(|host| kit::roll_link::result(Some(&host.0), &focus, &ask.link));
                let key = (ask.roller.is_none() && ask.answers()).then(|| focus.clone());
                let id = self.id.clone();
                let element = kit::roll_link::bind(element, id, ask, key, inspired);
                (element, answer)
            }
            None => (element, None),
        };
        if let Some(answer) = answer {
            return element.child(answer);
        }
        let element = element.when_some(self.tip, |tile, tip| tile.with_tooltip(tip));
        let Some(card) = self.card else {
            return element;
        };
        let keyboard = kit::link_card::keyboard_on(&focus, window);
        kit::link_card::with_card(element, &self.id, card, keyboard, window, cx)
    }
}

pub fn tile(id: ElementId, roll: Roll<'_>, find: Option<&kit::FindHandle>) -> Tile {
    let c = colors();
    let (view, armed) = (&roll.view, roll.armed());
    let keys = view.keys.clone();
    let heading = kit::h_flex()
        .gap(XS)
        .h(Type::Body.line_px())
        .child(kit::icon(view.icon, Type::Body, c.accent))
        .child(title(armed, view.name.clone()).flex_1().min_w_0())
        .children(keys.map(|keys| kit::text(Type::Small, c.faint, keys)));
    let element = kit::v_flex()
        .id(id.clone())
        .flex_grow(1.0)
        .flex_basis(px(plain::TILE_WIDTH))
        .min_w(px(48.0))
        .max_w(READER_MEASURE)
        .px(S)
        .py(XS)
        .bg(c.raised)
        .map(|tile| frame(tile, armed))
        .relative()
        .children(found(view, find, &id))
        .child(heading)
        .when(!view.detail.is_empty(), |tile| {
            tile.child(kit::fact::secondary_summary(view.detail.clone()))
        })
        .children(view.facts.clone().map(kit::fact::secondary_summary))
        .role(gpui::Role::Button)
        .aria_label(view.label.clone());
    let element = kit::target(element, view.name.clone());
    roll.tile(id, element)
}

pub enum SpellHost<'a> {
    Sheet(bool),
    Reader(Option<&'a kit::FindHandle>),
}

pub fn spell<'a>(
    id: ElementId,
    mut view: TileView,
    host: SpellHost<'_>,
    toggle: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    rolls: impl IntoIterator<Item = Roll<'a>>,
    mut track: impl FnMut(Tile, &str) -> Tile,
) -> gpui::Div {
    let c = colors();
    let (open, reader) = match host {
        SpellHost::Sheet(open) => (open, false),
        SpellHost::Reader(_) => (false, true),
    };
    if open {
        view = view.without_spell_card();
        view.tip
            .push(format!("Hide the description of {}.", view.name));
    }
    let mut armed = false;
    let mut effects = Vec::new();
    for (at, mut roll) in rolls.into_iter().enumerate() {
        if let plain::Rules::Spell { numbers, .. } = &mut view.rules {
            numbers.get_or_insert_with(|| roll.view.plain_detail());
        }
        armed |= roll.armed();
        let roll_id = ElementId::from((id.clone(), format!("roll-{at}")));
        let verb = if reader { "Preview roll" } else { "Roll" };
        let branch = if at == 0 { "" } else { "Hit or miss · " };
        let subject = if reader { &roll.view.name } else { &view.name };
        let name = format!("{verb} {subject}");
        let (bonus, damage) = match roll.view.detail.split_once(" · ") {
            Some((bonus, damage)) => (bonus, Some(damage.replace('\u{a0}', " "))),
            None => (roll.view.detail.as_str(), None),
        };
        let words = |words: String| kit::text(Type::Small, c.accent, words);
        let label = kit::roll_link::roll_label(words(format!("{branch}{verb} {bonus}")));
        let line = kit::wrapping_row()
            .id(roll_id.clone())
            .min_h(MIN_TARGET)
            .mx(HAIRLINE_WIDTH)
            .px(S - HAIRLINE_WIDTH)
            .justify_between()
            .gap_x(XS)
            .cursor_pointer()
            .hover(|s| s.bg(c.selected))
            .role(gpui::Role::Button)
            .aria_label(format!("{verb} {}", roll.view.label))
            .child(label.max_w_full())
            .children(damage.map(|damage| words(damage).max_w_full()));
        let line = kit::target(line, name.clone());
        if !reader {
            roll.view.name.clone_from(&view.name);
            roll.view.rules = view.rules.clone();
        }
        effects.push((roll.tile(roll_id, line), name));
    }
    let fill = if open || armed { c.selected } else { c.raised };
    let find = match host {
        SpellHost::Reader(find) => find,
        SpellHost::Sheet(_) => None,
    };
    let ty = if armed { Type::Strong } else { Type::Body };
    let heading = kit::text::lines(ty, c.text, view.name.clone(), 2);
    let read = kit::v_flex()
        .id(id.clone())
        .flex_grow(1.)
        .min_h(MIN_TARGET + HAIRLINE_WIDTH * 2.)
        .px(S - HAIRLINE_WIDTH)
        .py(XS)
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .border_color(if armed { c.accent } else { fill })
        .cursor_pointer()
        .hover(|s| s.border_color(c.focus))
        .when(!reader, |tile| tile.aria_expanded(open))
        .relative()
        .children(found(&view, find, &id))
        .child(kit::target(heading, format!("Spell name {}", view.name)))
        .when(!view.detail.is_empty(), |read| {
            read.child(kit::fact::secondary_summary(view.detail.clone()))
        })
        .children(view.facts.clone().map(kit::fact::secondary_summary))
        .on_click(move |event, window, cx| {
            kit::link_card::escape(window, cx);
            toggle(event, window, cx);
        });
    let read = kit::named_target(read, gpui::Role::Button, view.label.clone());
    let name = view.name.clone();
    let read = read.when(view.label != name, |read| kit::target(read, name.clone()));
    let read = track(Tile::with_rules(id, read, view, None), &name);
    kit::v_flex()
        .w((READER_MEASURE - XS * 2.) / 3.)
        .max_w_full()
        .flex_none()
        .rounded(RADIUS_CONTROL)
        .bg(fill)
        .relative()
        .when(open, |tile| tile.child(kit::selected_mark()))
        .child(read)
        .children(effects.into_iter().map(|(tile, name)| track(tile, &name)))
}

pub fn spell_heading(name: impl Into<SharedString>, level: impl Into<SharedString>) -> gpui::Div {
    let c = colors();
    kit::h_flex()
        .flex_none()
        .bg(c.hairline)
        .px(M)
        .py(XS)
        .gap(S)
        .child(kit::text::one_line(Type::Section, c.text, name).min_w_0())
        .child(kit::secondary_text(level).flex_none())
}

/// A spell's text, open below the tiles of its level.
pub fn spell_reader(heading: gpui::Div, words: gpui::Div) -> gpui::Div {
    kit::v_flex()
        .bg(colors().raised)
        .gap(LINE_GAP)
        .child(kit::target(heading, "Spell reader heading"))
        .child(words.pl(M).pb(S))
}
