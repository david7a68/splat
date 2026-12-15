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
    let element = tile(id.clone(), view, press, Some(ctx), entry, Layout::Compact);
    kit::focus::stop(element, id, None, kit::focus::Ring::Edge).into_any_element()
}

pub fn tile(
    id: ElementId,
    view: TileView,
    press: Press,
    ctx: Option<&StateContext>,
    entry: &RollSource,
    layout: Layout<'_>,
) -> gpui::Stateful<gpui::Div> {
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
    let edge = if highlighted { c.accent } else { c.rule };
    let tip = view.tip.join("\n\n");
    let name = match &press {
        Press::Disclosure { .. } => view.label.clone(),
        _ => view.name.clone(),
    };
    let ctx = ctx.cloned();
    let entry = entry.clone();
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
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .border_color(edge)
        .bg(if highlighted {
            c.selected
        } else if compact {
            c.raised
        } else {
            c.page
        })
        .cursor_pointer()
        // Tab reaches it (its own focus handle and ring, `Out::keyboard`); Enter or Space
        // presses it.
        .hover(move |s| {
            if highlighted {
                s
            } else {
                s.border_color(c.focus)
            }
        })
        .aria_label(view.label.clone())
        .when_some(
            match &press {
                Press::Disclosure { open, .. } => Some(*open),
                _ => None,
            },
            |tile, open| tile.aria_expanded(open),
        )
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
                .h(Type::Strong.line_px())
                .child(kit::icon(
                    view.icon,
                    Type::Body,
                    if highlighted { c.accent } else { c.text },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ty(Type::Strong)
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
            tile.child(kit::secondary_text(view.detail))
        })
        .children(view.facts.map(kit::secondary_text))
        .with_tooltip(tip)
        .on_click(move |event, window, cx| match &press {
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
        });
    kit::target(element, name)
}
