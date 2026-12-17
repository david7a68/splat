//! One roll or readable spell, shared by stat blocks and character sheets.
//! Readers supply their own Find and keyboard handling. Each reference spell has
//! separate controls for reading and rolling, in that order.
use crate::gui::kit::{self, WithTooltip};
use crate::gui::theme::{
    HAIRLINE_WIDTH, LINE_GAP, M, MIN_TARGET, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt,
    TypeFace, XS, colors,
};
use crate::rolls::plain::{self, TileView};
use crate::rolls::{RollSource, SpellOccurrence};
use crate::state_context::StateContext;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use splat::content::dice_text::RollLink;

/// A roll is always separate from opening a spell.
#[derive(Clone)]
pub struct Press {
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
}

/// Sheet actions and inline combat rolls share the same emphasis, even when
/// a page puts its own controls or printed rules around the action.
pub struct Appearance {
    pub title: Type,
    pub icon: gpui::Hsla,
    highlighted: bool,
}

impl Appearance {
    /// Keep the frame the same size when an attack is armed or disarmed.
    pub fn frame(&self, tile: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
        let c = colors();
        let tile = tile
            .rounded(RADIUS_CONTROL)
            .border(HAIRLINE_WIDTH)
            .cursor_pointer();
        if self.highlighted {
            tile.border_color(c.accent).bg(c.selected)
        } else {
            tile.border_color(c.hairline)
                .hover(|s| s.border_color(c.focus))
        }
    }
}

pub fn appearance(highlighted: bool) -> Appearance {
    Appearance {
        title: if highlighted {
            Type::Strong
        } else {
            Type::Body
        },
        icon: colors().accent,
        highlighted,
    }
}

pub enum Layout<'a> {
    Row(Option<&'a kit::FindHandle>),
    Compact,
}

pub fn compact(
    id: ElementId,
    view: TileView,
    press: Press,
    ctx: &StateContext,
    entry: &RollSource,
) -> AnyElement {
    tile(id, view, press, Some(ctx), entry, Layout::Compact).into_any_element()
}

/// One focus handle drives both the tile's keyboard actions and its spell card.
/// A reader supplies the handle and its reveal behaviour. Other tiles own a Tab stop.
#[derive(IntoElement)]
pub struct Tile {
    id: ElementId,
    element: gpui::Stateful<gpui::Div>,
    focus: Focus,
    card: Option<kit::link_card::Subject>,
}

enum Focus {
    Own(kit::focus::Ring),
    Tracked(gpui::FocusHandle),
}

impl Tile {
    fn with_rules(
        id: ElementId,
        element: gpui::Stateful<gpui::Div>,
        name: String,
        rules: plain::Rules,
        mut tip: Vec<String>,
        press: Option<&Press>,
    ) -> Self {
        match rules {
            plain::Rules::Text(text) => tip.insert(0, text),
            plain::Rules::Instructions => {}
            plain::Rules::Spell { display, numbers } => {
                let preview = match press {
                    Some(Press { link, .. }) => kit::spell::Preview {
                        action: kit::spell::Action::PreviewRoll,
                        roll: numbers,
                        hint: match link {
                            RollLink::SaveDc { .. } => "Rolls damage only.".into(),
                            _ => tip.join("\n"),
                        },
                    },
                    _ => kit::spell::Preview::read(numbers),
                };
                return Self::spell(id, element, name, display, preview);
            }
        }
        Self {
            id,
            element: element.with_tooltip(tip.join("\n\n")),
            focus: Focus::Own(kit::focus::Ring::Edge),
            card: None,
        }
    }

    fn on_click(
        mut self,
        click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.element = self.element.on_click(move |event, window, cx| {
            kit::link_card::followed(window, cx);
            click(event, window, cx);
        });
        self
    }

    pub fn tracked(
        mut self,
        focus: gpui::FocusHandle,
        track: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
    ) -> Self {
        self.focus = Focus::Tracked(focus);
        self.element = track(self.element);
        self
    }

    /// A live spell uses a short label with its own controls next to it.
    pub fn spell(
        id: ElementId,
        element: gpui::Stateful<gpui::Div>,
        name: String,
        display: std::sync::Arc<crate::library::reader::SpellDisplay>,
        preview: kit::spell::Preview,
    ) -> Self {
        Self {
            id,
            element,
            focus: Focus::Own(kit::focus::Ring::Edge),
            card: Some(kit::link_card::Subject::Spell {
                name,
                display,
                preview,
            }),
        }
    }
}

impl gpui::RenderOnce for Tile {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let Self {
            id,
            mut element,
            focus,
            card,
        } = self;
        let focus = match focus {
            Focus::Tracked(focus) => focus,
            Focus::Own(ring) => {
                let focus = kit::focus::own_stop(&id, window, cx);
                element = kit::focus::tab_stop(element, &focus, ring, window, cx);
                focus
            }
        };
        if let Some(to) = card {
            let keyboard = kit::link_card::keyboard_on(&focus, window);
            let drawn = kit::link_card::prepare(&id, &to, keyboard, window, cx);
            element = kit::link_card::hook(element, id.clone(), id, to, &drawn)
                .relative()
                .children(kit::link_card::layer(&drawn, None, false));
        }
        element
    }
}

pub fn tile(
    id: ElementId,
    view: TileView,
    press: Press,
    ctx: Option<&StateContext>,
    entry: &RollSource,
    layout: Layout<'_>,
) -> Tile {
    let compact = matches!(layout, Layout::Compact);
    let find = match layout {
        Layout::Row(find) => find,
        Layout::Compact => None,
    };
    let c = colors();
    let style = appearance(view.armed || (compact && press.preview(ctx, entry)));
    let icon_color = style.icon;
    let summary = |words: String| {
        if compact {
            kit::fact::secondary_summary(words)
        } else {
            kit::secondary_text(words)
        }
    };
    let element = div()
        .id(id.clone())
        .role(gpui::Role::Button)
        // As many tiles as fit at their width share a line, and a tile alone on its line takes the
        // line (never wider than the reader measure), so a damage line does not wrap beside an
        // empty half of the panel.
        .flex_grow(1.0)
        .flex_basis(if compact {
            px(0.)
        } else {
            px(plain::TILE_WIDTH)
        })
        .min_w(px(48.0))
        .max_w(READER_MEASURE)
        .flex()
        .flex_col()
        .px(if compact { XS } else { S })
        .py(XS)
        .bg(if compact { c.raised } else { c.page })
        .map(|tile| style.frame(tile))
        .aria_label(view.label.clone())
        .relative()
        .children(kit::find::row_mark(find, &id, || {
            format!(
                "{} {} {}",
                view.name,
                view.detail,
                view.facts.as_deref().unwrap_or("")
            )
        }))
        .child(
            kit::h_flex()
                .gap(XS)
                .h(style.title.line_px())
                .child(kit::icon(view.icon, Type::Body, icon_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ty(style.title)
                        .text_color(c.text)
                        .truncate()
                        .child({
                            let shown =
                                div().child(kit::markdown::select::label(view.name.clone()));
                            #[cfg(test)]
                            let shown = kit::shown_text(shown, &view.name);
                            shown
                        }),
                )
                .children(
                    view.keys
                        .map(|keys| div().ty(Type::Small).text_color(c.faint).child(keys)),
                ),
        )
        .when(!compact || !view.detail.is_empty(), |tile| {
            tile.child(summary(view.detail))
        })
        .children(view.facts.map(summary));
    let element = kit::target(element, view.name.clone());
    Tile::with_rules(id, element, view.name, view.rules, view.tip, Some(&press))
        .on_click(press.click(ctx, entry))
}

impl Press {
    fn preview(&self, ctx: Option<&StateContext>, entry: &RollSource) -> bool {
        ctx.is_some_and(|ctx| plain::preview_parts(ctx, entry, &[&self.link]).is_some())
    }

    fn click(
        self,
        ctx: Option<&StateContext>,
        entry: &RollSource,
    ) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let ctx = ctx.cloned();
        let entry = entry.clone();
        move |_, window, _| {
            if let Some(ctx) = &ctx {
                // Named at the press: the reader drawn last is not the one pressed.
                let keys = window.modifiers();
                plain::ask_pressed_at(
                    ctx,
                    &entry,
                    &self.link,
                    self.occurrence,
                    keys.shift,
                    keys.control || keys.platform,
                );
                window.refresh();
            }
        }
    }
}

/// A separate roll for one effect of a spell.
pub struct SpellRoll<'a> {
    pub view: TileView,
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    pub ctx: &'a StateContext,
    pub source: RollSource,
}

/// Three spells fit one reader measure. Reading and rolling are sibling stops,
/// so activating a spell name can never request a roll.
pub fn spell(
    id: ElementId,
    view: TileView,
    open: bool,
    toggle: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    roll: Option<SpellRoll<'_>>,
) -> gpui::Div {
    spell_for(id, view, SpellHost::Sheet(open), toggle, roll, |tile, _| {
        tile
    })
}

pub enum SpellHost<'a> {
    Sheet(bool),
    Reader(Option<&'a kit::FindHandle>),
}

/// Present a single reading target followed by its effects in Tab order.
/// The reader supplies its own focus handles and reveal behaviour.
pub fn spell_for<'a>(
    id: ElementId,
    mut view: TileView,
    host: SpellHost<'_>,
    toggle: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    rolls: impl IntoIterator<Item = SpellRoll<'a>>,
    mut track: impl FnMut(Tile, &str) -> Tile,
) -> gpui::Div {
    let open = matches!(host, SpellHost::Sheet(true));
    let reader = matches!(host, SpellHost::Reader(_));
    let c = colors();
    let mut highlighted = false;
    if open {
        view = view.without_spell_card();
    }
    let mut effects = Vec::new();
    for (at, roll) in rolls.into_iter().enumerate() {
        if let plain::Rules::Spell { numbers, .. } = &mut view.rules {
            numbers.get_or_insert_with(|| roll.view.plain_detail());
        }
        let press = Press {
            link: roll.link,
            occurrence: roll.occurrence,
        };
        highlighted |= roll.view.armed || press.preview(Some(roll.ctx), &roll.source);
        let roll_id =
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), format!("roll-{at}").into());
        let verb = if reader { "Preview roll" } else { "Roll" };
        let label = if at == 0 {
            verb.to_owned()
        } else {
            format!("Hit or miss · {verb}")
        };
        let name = if reader {
            format!("{verb} {}", roll.view.name)
        } else {
            format!("{verb} {}", view.name)
        };
        let (bonus, damage) = roll
            .view
            .detail
            .split_once(" · ")
            .map_or((roll.view.detail.as_str(), None), |(bonus, damage)| {
                (bonus, Some(damage))
            });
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
            .child(
                kit::roll_link::roll_label(kit::text(
                    Type::Small,
                    c.accent,
                    format!("{label} {bonus}"),
                ))
                .max_w_full(),
            )
            .children(damage.map(|words| {
                kit::text(Type::Small, c.accent, words.replace('\u{a0}', " ")).max_w_full()
            }));
        let mut tile = Tile::with_rules(
            roll_id,
            kit::target(line, name.clone()),
            view.name.clone(),
            if reader {
                roll.view.rules
            } else {
                view.rules.clone()
            },
            roll.view.tip,
            Some(&press),
        )
        .on_click(press.click(Some(roll.ctx), &roll.source));
        tile.focus = Focus::Own(kit::focus::Ring::Border);
        effects.push((tile, name));
    }
    if open {
        view.tip
            .push(format!("Hide the description of {}.", view.name));
    }
    let fill = if open || highlighted {
        c.selected
    } else {
        c.raised
    };
    let read = kit::v_flex()
        .id(id.clone())
        .flex_grow(1.)
        .min_h(MIN_TARGET + HAIRLINE_WIDTH * 2.)
        .px(S - HAIRLINE_WIDTH)
        .py(XS)
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .border_color(if highlighted { c.accent } else { fill })
        .cursor_pointer()
        .hover(|s| s.border_color(c.focus))
        .when(!reader, |tile| tile.aria_expanded(open))
        .relative()
        .children(match host {
            SpellHost::Reader(find) => kit::find::row_mark(find, &id, || {
                format!(
                    "{} {} {}",
                    view.name,
                    view.detail,
                    view.facts.as_deref().unwrap_or("")
                )
            }),
            SpellHost::Sheet(_) => None,
        })
        .child(kit::target(
            kit::text::lines(appearance(highlighted).title, c.text, view.name.clone(), 2),
            format!("Spell name {}", view.name),
        ))
        .when(!view.detail.is_empty(), |read| {
            read.child(kit::fact::secondary_summary(view.detail))
        })
        .children(view.facts.map(kit::fact::secondary_summary));
    let read = kit::named_target(read, gpui::Role::Button, view.label.clone())
        .when(view.label != view.name, |read| {
            kit::target(read, view.name.clone())
        });
    let read =
        Tile::with_rules(id, read, view.name.clone(), view.rules, view.tip, None).on_click(toggle);
    let read = track(read, &view.name);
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

/// A fixed title band above the scrolling spell text. Actions follow the level.
pub fn spell_heading(
    name: impl Into<gpui::SharedString>,
    level: impl Into<gpui::SharedString>,
) -> gpui::Div {
    let c = colors();
    kit::h_flex()
        .flex_none()
        .bg(c.hairline)
        .px(M)
        .py(XS)
        .gap(S)
        .child(kit::text::one_line(Type::Section, c.text, name).min_w_0())
        .child(kit::secondary_text(level).flex_none())
        .child(div().flex_1())
}

/// Keep the heading and its controls visible while the text scrolls.
/// The host sets the maximum height to suit the room below the spells.
pub fn spell_reader(id: impl Into<ElementId>, heading: gpui::Div, words: gpui::Div) -> gpui::Div {
    kit::v_flex()
        .flex_none()
        .mt(S)
        .bg(colors().raised)
        .gap(LINE_GAP)
        .child(kit::target(heading, "Spell reader heading"))
        .child(kit::scroll_column(id, words.pl(M).pb(S)).fit().reading())
}
