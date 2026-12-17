//! One roll or readable spell, shared by stat blocks and character sheets.
//! Readers supply their own Find and keyboard handling. Compact tiles share
//! their width with a separate reading control when a spell can also roll.
use crate::gui::kit::{self, WithTooltip};
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt, TypeFace, XS, colors,
};
use crate::rolls::plain::{self, TileView};
use crate::rolls::{RollSource, SpellOccurrence};
use crate::state_context::StateContext;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use splat::content::dice_text::RollLink;

/// What a tile's press does.
#[derive(Clone)]
pub enum Press {
    /// Ask for a roll, with the spell it casts.
    Roll {
        link: RollLink,
        occurrence: Option<SpellOccurrence>,
    },
    /// Open the linked entry.
    Open(kit::OnClick),
    /// Show the sheet's own description, including spells absent from Lookup.
    Disclosure { open: bool, toggle: kit::OnClick },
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
    focus: Option<gpui::FocusHandle>,
    card: Option<kit::link_card::Subject>,
}

impl Tile {
    pub fn tracked(
        mut self,
        focus: gpui::FocusHandle,
        track: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
    ) -> Self {
        self.focus = Some(focus);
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
            focus: None,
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
            Some(focus) => focus,
            None => {
                let focus = kit::focus::own_stop(&id, window, cx);
                element = kit::focus::tab_stop(element, &focus, kit::focus::Ring::Edge, window, cx);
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
    let highlighted = view.armed
        || (compact
            && matches!((&press, ctx),
                (Press::Roll { link, .. },Some(ctx)) if plain::preview_parts(ctx,entry,&[link]).is_some()
            ));
    let style = appearance(highlighted);
    let (glyph, icon_color, title_color) = match &press {
        Press::Roll { .. } => (view.icon, style.icon, c.text),
        Press::Disclosure { open: true, .. } => (crate::gui::icons::LIBRARY, c.accent, c.accent),
        Press::Disclosure { open: false, .. } | Press::Open(_) => (view.icon, c.muted, c.text),
    };
    let view = if matches!(press, Press::Disclosure { open: true, .. }) {
        view.without_spell_card()
    } else {
        view
    };
    let mut tip = view.tip;
    let name = match &press {
        Press::Disclosure { open, .. } => {
            let action = if *open { "Hide" } else { "Read" };
            tip.push(format!("{action} the description of {}.", view.name));
            view.label.clone()
        }
        _ => view.name.clone(),
    };
    let card = match view.rules {
        plain::Rules::Text(text) => {
            tip.insert(0, text);
            None
        }
        plain::Rules::Instructions => None,
        plain::Rules::Spell { display, numbers } => {
            let preview = match &press {
                Press::Roll { link, .. } => kit::spell::Preview {
                    action: kit::spell::Action::PreviewRoll,
                    roll: numbers,
                    hint: match link {
                        RollLink::SaveDc { .. } => "Rolls damage only.".into(),
                        _ => tip.join("\n"),
                    },
                },
                _ => kit::spell::Preview::read(numbers),
            };
            Some((display, preview))
        }
    };
    let ctx = ctx.cloned();
    let entry = entry.clone();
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
        .map(|tile| match &press {
            Press::Disclosure { open, .. } => tile
                .aria_expanded(*open)
                .when(*open, |tile| tile.bg(c.selected)),
            _ => tile,
        })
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
                .child(kit::icon(glyph, Type::Body, icon_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ty(style.title)
                        .text_color(title_color)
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
        .children(view.facts.map(summary))
        .on_click(move |event, window, cx| {
            kit::link_card::followed(window, cx);
            match &press {
                Press::Disclosure { toggle, .. } => toggle(event, window, cx),
                Press::Roll { link, occurrence } => {
                    if let Some(ctx) = &ctx {
                        // Named at the press: the reader drawn last is not the one pressed.
                        let keys = window.modifiers();
                        plain::ask_pressed_at(
                            ctx,
                            &entry,
                            link,
                            *occurrence,
                            keys.shift,
                            keys.control || keys.platform,
                        );
                        window.refresh();
                    }
                }
                Press::Open(open) => open(event, window, cx),
            }
        });
    let element = kit::target(element, name);
    if let Some((display, preview)) = card {
        Tile::spell(id, element, view.name, display, preview)
    } else {
        Tile {
            id,
            element: element.with_tooltip(tip.join("\n\n")),
            focus: None,
            card: None,
        }
    }
}
