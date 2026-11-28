//! An entry's actions as tiles: each tile its icon, name and key number,
//! then its numbers and where it lands; its rules text on hover. A press asks for the roll (Shift
//! for advantage, Ctrl for disadvantage), which the run or the preview stream takes
//! (`rolls::take_ask`); a spell's open tile opens its entry. Under the tiles, in a run, the armed
//! action's status and what can follow it; outside a run, the last preview's result.
use super::OnOpen;
use crate::gui::kit;
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt, XS, colors,
};
use crate::rolls::plain::{self, TileView};
use crate::rolls::{Chip, SpellOccurrence};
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
    /// Open the entry at this place in the reader's links.
    Open(usize),
}

/// A row of tiles and what is under them, then `S`. `chips` are the rolled tiles' actions, which
/// say whether one of them is armed or was previewed.
pub fn tile_row(
    id: &ElementId,
    ctx: Option<&StateContext>,
    entry: &str,
    tiles: Vec<(TileView, Press)>,
    chips: &[Chip],
    on_open: Option<OnOpen>,
) -> AnyElement {
    if tiles.is_empty() {
        return div().into_any_element();
    }
    let c = colors();
    let row =
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(S)
            .children(tiles.into_iter().enumerate().map(|(at, (view, press))| {
                tile(
                    super::parts::child(id, format!("tile-{at}")),
                    view,
                    press,
                    (ctx.cloned(), entry.to_owned()),
                    on_open.clone(),
                )
            }));
    let mut block = div()
        .flex()
        .flex_col()
        .pt(XS)
        .child(row)
        .child(kit::gap(XS));
    let refs: Vec<&Chip> = chips.iter().collect();
    if let Some(ctx) = ctx {
        if let Some(view) = plain::armed_under(ctx, &refs) {
            // What to do now, then what can follow, each on its own line.
            block = block
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(XS)
                        .child(kit::icon(crate::gui::icons::ARMED, Type::Body, c.accent))
                        // The status wraps in the room left of the icon.
                        .child(div().flex_1().min_w_0().child(kit::text(
                            Type::Small,
                            c.text,
                            view.status.clone(),
                        ))),
                )
                .child(div().flex().flex_row().flex_wrap().gap(S).children(
                    view.actions.iter().enumerate().map(|(at, (word, action))| {
                        let ctx = ctx.clone();
                        let action = *action;
                        let id = super::parts::child(id, format!("armed-{at}"));
                        // FI9: the step that continues the task is framed; a quiet one at the
                        // line's start hangs its padding in the gutter.
                        let button = if action.continues() {
                            kit::Button::secondary(id, *word)
                        } else if at == 0 {
                            kit::Button::quiet(id, *word).line_start()
                        } else {
                            kit::Button::quiet(id, *word)
                        };
                        button.density(crate::gui::theme::Density::Read).on_click(
                            move |_, window, _| {
                                plain::send_armed_action(&ctx, action);
                                window.refresh();
                            },
                        )
                    }),
                ));
        } else {
            let links: Vec<&RollLink> = chips.iter().map(|chip| &chip.link).collect();
            if let Some(parts) = plain::preview_parts(ctx, entry, &links) {
                // Each total in Strong with its dice (and a run change) in hover, its name the
                // Log's words; the natural words in Body (egui's `outcome_line`).
                let mut line = div().flex().flex_row().flex_wrap().items_center().gap(S);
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
                                // app, as egui named it.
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

/// One tile: its frame, its icon and name, its keys at the right, its numbers and its facts.
fn tile(
    id: ElementId,
    view: TileView,
    press: Press,
    (ctx, entry): (Option<StateContext>, String),
    on_open: Option<OnOpen>,
) -> AnyElement {
    let c = colors();
    let edge = if view.armed { c.accent } else { c.rule };
    let tip = view.tip.join("\n\n");
    let name = view.name.clone();
    // A d20 tile's right-click menu: how it rolls (egui's `mode_menu`).
    let menu_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "menu".into());
    let menu = match (&press, &ctx) {
        (Press::Roll { link, occurrence }, Some(ctx)) => plain::mode_menu(ctx, link)
            .map(|menu| (menu, link.clone(), *occurrence, ctx.clone(), entry.clone())),
        _ => None,
    };
    let element = div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .px(S)
        .py(XS)
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .border_color(edge)
        .bg(if view.armed { c.selected } else { c.page })
        .cursor_pointer()
        .hover(move |s| {
            if view.armed {
                s
            } else {
                s.border_color(c.focus)
            }
        })
        .aria_label(view.label.clone())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(XS)
                .h(Type::Strong.line())
                .child(kit::icon(
                    view.icon,
                    Type::Body,
                    if view.armed { c.accent } else { c.text },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .ty(Type::Strong)
                        .text_color(c.text)
                        .truncate()
                        .child(view.name.clone()),
                )
                .children(
                    view.keys
                        .map(|keys| div().ty(Type::Small).text_color(c.faint).child(keys)),
                ),
        )
        .child(kit::text(Type::Small, c.muted, view.detail))
        .children(
            view.facts
                .map(|facts| kit::text(Type::Small, c.muted, facts)),
        )
        .with_tooltip(tip)
        .when(menu.is_some(), |element| {
            let opener = menu_id.clone();
            element.on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
                kit::menu::open_popup(opener.clone(), window, cx);
            })
        })
        .on_click(move |_, window, cx| match &press {
            Press::Roll { link, occurrence } => {
                if let Some(ctx) = &ctx {
                    // Named at the press: the reader drawn last is not the one pressed.
                    crate::rolls::set_entry(ctx, &entry);
                    let keys = window.modifiers();
                    plain::ask_pressed_at(
                        ctx,
                        link,
                        *occurrence,
                        keys.shift,
                        keys.control || keys.platform,
                    );
                    window.refresh();
                }
            }
            Press::Open(place) => {
                if let Some(on_open) = &on_open {
                    on_open(*place, window, cx);
                }
            }
        });
    let layer = menu.map(
        |((heading, choices), link, occurrence, ctx, entry)| TileMenu {
            id: menu_id,
            heading,
            choices,
            link,
            occurrence,
            ctx,
            entry,
        },
    );
    // As egui's `tile_lines`: as many tiles as fit at their width share a line, and a tile alone
    // on its line takes the line (never wider than the reader measure), so a damage line does
    // not wrap beside an empty half of the panel. The menu opens under the tile.
    div()
        .flex_grow(1.0)
        .flex_basis(px(plain::TILE_WIDTH))
        .min_w(px(48.0))
        .max_w(READER_MEASURE)
        .flex()
        .flex_col()
        .child(kit::target(element, name))
        .children(layer)
        .into_any_element()
}

/// A d20 tile's menu, as egui's `mode_menu`: headed in muted Small with what it rolls, then each
/// way to roll it, whose words start at the heading's. It draws only while it is open.
#[derive(IntoElement)]
struct TileMenu {
    id: ElementId,
    heading: String,
    choices: Vec<plain::ModeChoice>,
    link: RollLink,
    occurrence: Option<SpellOccurrence>,
    ctx: StateContext,
    entry: String,
}

impl gpui::RenderOnce for TileMenu {
    fn render(self, _: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        if !kit::menu::is_open(&self.id, cx) {
            return div().into_any_element();
        }
        let c = colors();
        let mut content = div().flex().flex_col().min_w(px(plain::TILE_WIDTH)).child(
            div()
                .px(S)
                .py(XS)
                .child(kit::text(Type::Small, c.muted, self.heading)),
        );
        for (at, choice) in self.choices.into_iter().enumerate() {
            let (ctx, link, entry) = (self.ctx.clone(), self.link.clone(), self.entry.clone());
            let occurrence = self.occurrence;
            content = content.child(
                kit::Button::quiet(
                    ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        format!("{at}").into(),
                    ),
                    choice.words.clone(),
                )
                .plain()
                .density(crate::gui::theme::Density::Read)
                .full_width()
                .on_click(move |_, window, cx| {
                    kit::menu::close_open_popup(window, cx);
                    plain::ask_chosen(&ctx, &link, occurrence, &entry, &choice);
                    window.refresh();
                }),
            );
        }
        kit::menu::layer_for_wide(&self.id, content).into_any_element()
    }
}

use kit::WithTooltip;
