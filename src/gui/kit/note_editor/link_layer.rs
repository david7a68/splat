//! The layer of the link picker at the caret.
use super::commands::{Command, previews, table_command};
use super::links::{Open, Stage};
use super::state::NoteState;
use crate::gui::kit::{self, Button, Message, TextField, Tone, npc_card};
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::FocusTrapElement as _;
use splat_content_ui::note_editor::table::Size;
use splat_content_ui::npc_generator::Reroll;

const WIDTH: Pixels = px(320.0);

fn child(id: &ElementId, part: &str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into())
}

fn note(words: impl Into<gpui::SharedString>) -> Div {
    kit::text(Type::Small, colors().muted, words)
}

/// `short`: the layer stays in the column's view.
pub(super) fn layer(
    state: &Entity<NoteState>,
    id: &ElementId,
    short: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let mut open = state.read(cx).picker.open.clone()?;
    if open.focus_field {
        state.update(cx, |state, _| {
            if let Some(open) = &mut state.picker.open {
                open.focus_field = false;
            }
        });
    }
    let editor = state.read(cx);
    let (model, viewport) = (&editor.model, editor.scroll.clone());
    let anchor = model.read(&open.range).and_then(|range| {
        let at = model.shown(model.seat()?.seat(range.start)?);
        editor.input.read(cx).range_to_bounds(&(at..at))
    });
    let commands = matches!(open.stage, Stage::Command(_));
    let naming = matches!(open.stage, Stage::Types { .. });
    let card = matches!(open.stage, Stage::Npc(Ok(_)));
    let creating = open.place.is_some();
    let picker = open.picker.clone();
    let mut column = kit::v_flex()
        .gap(XS)
        .min_h_0()
        .children(fields(&open, id, cx));
    if let Some(list) = open.list.clone() {
        column = column.children(list.list(cx)).children(hints(&open, cx));
    }
    match open.stage.clone() {
        Stage::Npc(Ok(npc)) => {
            let shortcut = picker.focus.contains_focused(window, cx);
            column = column.children(npc_fields(&mut open, &npc, id, shortcut, cx));
        }
        Stage::Npc(Err(problem)) => {
            column = column.child(Message::new(Tone::Error, problem));
        }
        _ => {}
    }
    if let Some(error) = open.error {
        column = column.child(Message::new(Tone::Error, error).small());
    }
    let width = if creating || card {
        theme::FORM_WIDTH
    } else {
        WIDTH
    };
    let padding = if commands { theme::FOCUS_WIDTH } else { S };
    let escapes = picker.on(|state, (), window, cx| state.links_dismiss(window, cx));
    let closes = picker.on(|state, (), _, cx| state.links_close(cx));
    let layer = kit::raised()
        .id(child(id, "links"))
        .when(card, |layer| {
            layer.on_action(picker.on(|state, _: &crate::gui::Save, window, cx| {
                state.save_npc(window, cx);
            }))
        })
        .relative()
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .flex()
        .flex_col()
        .px(S)
        .py(padding)
        .capture_key_down(move |event, window, cx| {
            let plain = !event.keystroke.modifiers.modified();
            if event.keystroke.key == "escape" && plain && !kit::menu::any_open(window, cx) {
                escapes(&(), window, cx);
                cx.stop_propagation();
            }
        })
        .child(column)
        .child(kit::menu::dismiss_outside(move |window, cx| {
            closes(&(), window, cx);
        }))
        .focus_trap(child(id, "links-trap"), &picker.focus);
    let below = anchor.map(|at| viewport.bounds().bottom() - at.bottom() - XS);
    Some(kit::layer::at_line(
        &child(id, "links"),
        anchor,
        viewport,
        short,
        move |widest, tallest| {
            let frame = (padding + theme::HAIRLINE_WIDTH + theme::FOCUS_WIDTH) * 2.;
            let tallest = if commands {
                let page = frame + theme::MIN_TARGET * kit::picker::PAGE as f32;
                let below = below.filter(|space| *space >= page);
                let limit = below.map_or(tallest, |space| space.min(tallest));
                whole_rows(limit, frame, theme::MIN_TARGET)
            } else if creating {
                let name = if naming {
                    theme::CONTROL_HEIGHT + XS
                } else {
                    px(0.)
                };
                let fields = theme::CONTROL_HEIGHT + Density::Read.control() + XS * 2. + name;
                whole_rows(tallest, frame + fields, Density::Glance.row())
            } else {
                tallest
            };
            let layer = layer.w(width.min(widest)).max_h(tallest);
            kit::surface::raised(kit::target(layer, "Link picker")).into_any_element()
        },
    ))
}

/// The tallest height up to `limit` that cuts no row.
fn whole_rows(limit: Pixels, fixed: Pixels, row: Pixels) -> Pixels {
    let rows = ((limit - fixed) / row).floor().max(1.);
    limit.min(fixed + row * rows)
}

/// The fields over the list, for a picker that has its own search or name.
fn fields(open: &Open, id: &ElementId, cx: &mut App) -> Vec<AnyElement> {
    let (picker, view) = (&open.picker, &open.view);
    let mut fields = Vec::new();
    let (prompt, search) = match &open.stage {
        Stage::Create { definition, .. } => (definition.prompt, false),
        Stage::Types { .. } => ("Find a type", true),
        Stage::Selection { changing: true, .. } => ("Choose existing", true),
        Stage::Selection { .. } => ("Find a note", true),
        _ => return fields,
    };
    if matches!(open.stage, Stage::Types { .. }) {
        let name = TextField::new(child(id, "name"), view.read(cx).subject.clone());
        let names = picker.on(|state, words: &str, _, cx| {
            if let Some(open) = &mut state.picker.open {
                open.error = None;
                open.view.update(cx, |view, cx| {
                    words.clone_into(&mut view.subject);
                    cx.notify();
                });
            }
        });
        let name = name.name("New note name").placeholder("Note name…");
        fields.push(name.on_change(names).into_any_element());
    }
    if let Some(heading) = &open.heading {
        let clear = Button::quiet(child(id, "clear-heading"), format!("Clear #{heading}"));
        let clear = clear.on_click(picker.on(|state, _, _, _| {
            if let Some(open) = &mut state.picker.open {
                open.heading = None;
                open.error = None;
                open.focus_field = true;
            }
        }));
        fields.push(kit::button::line([clear]).into_any_element());
    }
    let place = open.place.clone();
    if let Some(list) = &open.list {
        let (stage, place) = (open.stage.clone(), place.clone());
        let (view, editor) = (view.clone(), picker.clone());
        let changed = move |words: &str, cx: &mut App| {
            if let Stage::Create {
                definition, task, ..
            } = &stage
            {
                let place = place.as_ref().and_then(|place| place.get());
                let links = view.read(cx).links.clone();
                links.set_entry_name(definition.kind(), task, words, place);
            }
            editor.clear_error(cx);
        };
        fields.push(list.hosted_field(prompt, open.focus_field, search, changed, cx));
    }
    let entry = match &open.stage {
        Stage::Create {
            definition, task, ..
        } => Some((definition.kind(), task.clone())),
        _ => None,
    };
    let links = view.read(cx).links.clone();
    let menu = place.and_then(|place| links.place_picker(child(id, "place"), place, entry, cx));
    fields.extend(menu.map(|menu| {
        let menu = div().flex_1().min_w_0().child(menu);
        let row = kit::h_flex().gap(S).child(kit::secondary_text("Place"));
        row.child(menu).into_any_element()
    }));
    fields
}

/// What the list cannot say itself: that it is empty, cut, or waits for a choice.
fn hints(open: &Open, cx: &mut App) -> Vec<AnyElement> {
    let Some(list) = &open.list else {
        return Vec::new();
    };
    let (words, rows) = (list.words(cx), list.count(cx) > 0);
    let empty = words.trim().is_empty();
    let table = match open.stage {
        Stage::Command(true) => table_command(&words),
        _ => None,
    };
    let view = open.view.read(cx);
    let (shown, found) = view.found.get();
    if !rows {
        let words = match (&open.stage, table) {
            (_, Some(Command::Table(Err(hint)))) => hint.to_owned(),
            (Stage::Create { .. }, _) => return Vec::new(),
            _ if view.links.loading() => "Reading the campaign’s notes…".to_owned(),
            _ if empty => "Type a name, a heading or words from a note.".to_owned(),
            (Stage::Types { .. }, _) => crate::design::no_matches("types"),
            _ => crate::design::no_matches("notes"),
        };
        return vec![note(words).into_any_element()];
    }
    let mut hints = Vec::new();
    if !matches!(open.stage, Stage::Command(_)) && !empty && !list.has_active(cx) {
        hints.push(note("Use the arrow keys to choose a row.").into_any_element());
    }
    if let Some(Command::Table(Ok(size))) = table
        && !empty
        && previews(size)
    {
        hints.push(grid(size).into_any_element());
    }
    if found > shown && shown > 0 {
        let words = format!("The best {shown} of {found}. Type more words to narrow them.");
        hints.push(note(words).into_any_element());
    }
    hints
}

fn grid(size: Size) -> Div {
    let c = colors();
    let row = |row: usize| {
        let color = if row == 0 { c.accent } else { c.field_border };
        let cells = (0..size.columns()).map(|_| div().w(theme::M).h(S).bg(color));
        kit::flex_row().gap(theme::HAIRLINE_WIDTH).children(cells)
    };
    let rows = kit::v_flex().gap(theme::HAIRLINE_WIDTH);
    let words = format!("{} rows × {} columns", size.rows(), size.columns());
    let grid = kit::flex_row().gap(S);
    grid.child(rows.children((0..size.rows()).map(row)))
        .child(note(words))
}

fn npc_fields(
    open: &mut Open,
    card: &super::NpcCard,
    id: &ElementId,
    shortcut: bool,
    cx: &App,
) -> [AnyElement; 2] {
    let (picker, draft) = (&open.picker, card.draft.borrow());
    let npc = draft.current();
    let named = open
        .error
        .take_if(|why| crate::world::entry_name_error(why));
    let destination =
        named.map_or_else(|| open.view.read(cx).links.npc_destination(&npc.name), Err);
    let reroll = |action: Reroll| {
        picker.on(move |state, _: &ClickEvent, _, _| {
            let tables = state.picker.source.as_ref().map(|links| links.npc_tables());
            if let Some(tables) = tables {
                state.change_npc(|draft| draft.reroll(action, tables?));
            }
        })
    };
    let save = picker.on(|state, (), window, cx| state.save_npc(window, cx));
    let parts = npc_card::npc_parts(
        (child(id, "npc-name"), child(id, "npc-reroll")),
        npc,
        &destination,
        picker.on(|state, words: &str, _, _| {
            state.change_npc(|draft| {
                draft.edit().rename(words);
                Ok(())
            });
        }),
        Box::new(move |window, cx| save(&(), window, cx)),
        |at| {
            Box::new(picker.on(move |state, words: &str, _, _| {
                state.change_npc(|draft| {
                    draft.edit().edit_attribute(at, words);
                    Ok(())
                });
            }))
        },
        |part| Box::new(reroll(Reroll::Part(part))),
    );
    let actions = npc_card::actions(
        ["npc-save", "npc-again", "npc-discard", "npc-undo-reroll"].map(|part| child(id, part)),
        &destination,
        shortcut,
        picker.on(|state, _, window, cx| state.save_npc(window, cx)),
        reroll(Reroll::All),
        picker.on(|state, _, window, cx| state.discard_npc(window, cx)),
        draft.can_undo().then(|| {
            picker.on(|state, _: &ClickEvent, window, cx| {
                state.change_npc(|draft| {
                    draft.undo();
                    Ok(())
                });
                state.keyboard_to_note(window, cx);
            })
        }),
    );
    let fields = kit::v_flex().gap(theme::M).children(parts);
    let fields = kit::scroll_column(child(id, "npc-fields"), fields).fit();
    let controls = npc_card::controls(&destination, actions, None);
    [fields.into_any_element(), controls.into_any_element()]
}
