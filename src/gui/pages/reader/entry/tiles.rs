//! An entry's actions as tiles: each tile its icon, name and key number,
//! then its numbers and where it lands; its rules text on hover. A press asks for the roll (Shift
//! for advantage, Ctrl for disadvantage), which the run or the preview stream takes
//! (`rolls::take_ask`); a spell's open tile opens its entry. Under the tiles, in a run, the armed
//! action's status and what can follow it; outside a run, the last preview's result.
use crate::gui::kit::{
    self,
    action_tile::{self, Layout, Press},
};
use crate::gui::theme::{S, Type, XS, colors};
use crate::rolls::plain::{self, TileView};
use crate::rolls::{Chip, RollSource};
use crate::state_context::StateContext;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div,
};
use splat::content::dice_text::RollLink;

/// A row of tiles and what is under them, then `S`. `chips` are the rolled tiles' actions, which
/// say whether one of them is armed or was previewed.
pub fn tile_row(
    id: &ElementId,
    ctx: Option<&StateContext>,
    entry: &RollSource,
    (tiles, keys): (Vec<(TileView, Press)>, Vec<super::Keyboard>),
    chips: &[Chip],
) -> AnyElement {
    if tiles.is_empty() {
        return div().into_any_element();
    }
    let row = kit::flex_row().flex_wrap().gap(S).children(
        tiles
            .into_iter()
            .zip(
                keys.into_iter()
                    .map(Some)
                    .chain(std::iter::repeat_with(|| None)),
            )
            .enumerate()
            .map(|(at, ((view, press), keys))| {
                let id = super::parts::child(id, format!("tile-{at}"));
                let name = view.name.clone();
                let find = keys.as_ref().and_then(|keys| keys.find.as_ref());
                let tile = action_tile::tile(id, view, press, ctx, entry, Layout::Row(find));
                match keys {
                    Some(keys) => {
                        tile.tracked(keys.focus.clone(), |element| keys.on(element, &name))
                    }
                    None => tile,
                }
            }),
    );
    with_result(row, id, ctx, entry, chips)
}

pub(super) fn with_result(
    row: gpui::Div,
    id: &ElementId,
    ctx: Option<&StateContext>,
    entry: &RollSource,
    chips: &[Chip],
) -> AnyElement {
    let c = colors();
    let mut block = kit::v_flex().pt(XS).child(row).child(kit::gap(XS));
    let refs: Vec<&Chip> = chips.iter().collect();
    if let Some(ctx) = ctx {
        if let Some(view) = plain::armed_under(ctx, &refs) {
            block = block.child(kit::roll_link::armed_line(
                &view,
                |at| super::parts::child(id, format!("armed-{at}")),
                |button, action| {
                    let ctx = ctx.clone();
                    button.on_click(move |_, window, _| {
                        plain::send_armed_action(&ctx, action);
                        window.refresh();
                    })
                },
            ));
        } else if entry.sheet_id().is_none() {
            let links: Vec<&RollLink> = chips.iter().map(|chip| &chip.link).collect();
            if let Some(parts) = plain::preview_parts(ctx, entry, &links) {
                // Each total in Strong with its dice (and a run change) in hover, its name the
                // Log's words; the natural words in Body.
                let mut line =
                    kit::wrapping_row()
                        .gap(S)
                        .child(kit::text(Type::Body, c.muted, "Preview"));
                for (at, part) in parts.into_iter().enumerate() {
                    if at > 0 {
                        line = line.child(kit::text(Type::Body, c.muted, "·"));
                    }
                    let ty = if part.name.is_some() {
                        Type::Strong
                    } else {
                        Type::Body
                    };
                    let words = kit::text(ty, c.text, part.words);
                    line = match (part.name, part.hover) {
                        (Some(name), Some(hover)) => line.child(kit::target(
                            kit::WithTooltip::with_tooltip(
                                // The Log's words are the total's accessible name in the
                                // app.
                                div()
                                    .id(ElementId::Name(format!("roll-preview-part-{at}").into()))
                                    .role(gpui::Role::Label)
                                    .aria_label(name.clone())
                                    .child(words),
                                hover,
                            ),
                            name,
                        )),
                        _ => line.child(words),
                    };
                }
                block = block.child(line);
            }
        }
    }
    block.child(kit::gap(S)).into_any_element()
}
