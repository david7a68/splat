//! The layer of the link picker at the caret.
use super::commands::{Command, previews, table_command};
use super::links::{Open, Stage};
use super::state::NoteState;
use crate::gui::kit::{self, Button, Message, TextField, Tone, child, npc_card};
use crate::gui::links::{offers::BEST, unread};
use crate::gui::theme::{self, S, XS, colors};
use crate::lookup::IndexRead;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, Pixels, Window, div, prelude::*, px,
};
use gpui_component::FocusTrapElement as _;
use splat_content_ui::npc_generator::Reroll;
use splat_note_editor::table::Size;

const WIDTH: Pixels = px(320.0);

pub(super) fn layer(
    state: &Entity<NoteState>,
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let mut open = state.read(cx).picker.open.clone()?;
    state.update(cx, |state, _| {
        if let Some(open) = &mut state.picker.open {
            open.focus_field = false;
        }
    });
    let editor = state.read(cx);
    let (model, viewport) = (&editor.model, editor.scroll.clone());
    let anchor = model.read(&open.range).and_then(|range| {
        let at = model.shown(model.seat()?.seat(range.start)?);
        editor.input.read(cx).range_to_bounds(&(at..at))
    });
    let commands = matches!(open.stage, Stage::Command(_));

    let card = open.card().is_some();

    let picker = open.picker.clone();
    let mut column = kit::v_flex()
        .gap(XS)
        .min_h_0()
        .children(fields(&open, id, cx));
    if let Some(list) = open.list.clone() {
        column = column
            .children(list.list(window, cx))
            .children(hints(&open, id, cx));
    }
    let selection = matches!(open.stage, Stage::Selection { .. });
    if selection {
        column = column.child(kit::secondary_text(
            "Ctrl+K again searches everything in Lookup.",
        ));
    }
    match open.stage.clone() {
        Stage::Npc(Ok(npc)) => {
            let shortcut = if state.read(cx).owns_keys(window, cx) {
                npc_card::SaveKey::Note
            } else {
                npc_card::SaveKey::on_card(picker.focus.contains_focused(window, cx))
            };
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
    let wide = open.place.is_some() || card;
    let width = if wide { theme::FORM_WIDTH } else { WIDTH };
    let padding = if commands { theme::FOCUS_WIDTH } else { S };
    let escapes = picker.on(|ed, (): &()| ed.links_dismiss());
    let closes = picker.on(|ed, (): &()| ed.links_close());
    let layer = kit::raised()
        .id(child(id, "links"))
        .when(card, |layer| {
            layer.on_action(picker.on(|ed, _: &crate::gui::Save| ed.save_npc()))
        })
        .when(selection, |layer| {
            layer.on_action(picker.on(|ed, _: &crate::gui::ToggleLookup| ed.links_look_up()))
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
        move |widest, tallest| {
            let frame = (padding + theme::HAIRLINE_WIDTH + theme::FOCUS_WIDTH) * 2.;
            let mut tallest = tallest;
            if commands {
                // The commands show whole rows, below the caret when the first of them fit there.
                let row = theme::MIN_TARGET;
                let page = frame + row * super::commands::FIRST as f32;
                let below = below.filter(|space| *space >= page);
                let limit = below.map_or(tallest, |space| space.min(tallest));
                tallest = limit.min(frame + row * ((limit - frame) / row).floor().max(1.));
            }
            let layer = layer.w(width.min(widest)).max_h(tallest);
            kit::target(layer, "Link picker").into_any_element()
        },
    ))
}

fn fields(open: &Open, id: &ElementId, cx: &mut App) -> Vec<AnyElement> {
    let (picker, view) = (&open.picker, &open.view);
    let mut fields = Vec::new();
    let (prompt, search) = match &open.stage {
        Stage::Create(new) => (new.definition.prompt, false),
        Stage::Types(_) => ("Find a type", true),
        Stage::Selection { changing: true, .. } => ("Choose existing", true),
        Stage::Selection { .. } => ("Find a note", true),
        _ => return fields,
    };
    if matches!(open.stage, Stage::Types(_)) {
        let name = TextField::new(child(id, "name"), view.read(cx).subject.clone());
        let names = picker.on(|ed, words: &str| {
            if let Some(open) = &mut ed.s.picker.open {
                open.error = None;
                open.view.update(ed.cx, |view, cx| {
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
        let clear = clear.on_click(picker.on(|ed, _| {
            if let Some(open) = &mut ed.picker.open {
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
            if let Stage::Create(new) = &stage {
                let place = place.as_ref().and_then(|place| place.get());
                let links = view.read(cx).links.clone();
                links.set_entry_name(new.definition.kind(), &new.task, words, place);
            }
            editor.renamed(cx);
        };
        fields.push(list.hosted_field(prompt, open.focus_field, search, changed, cx));
    }
    let entry = match &open.stage {
        Stage::Create(new) => Some((new.definition.kind(), new.task.clone())),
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
fn hints(open: &Open, id: &ElementId, cx: &mut App) -> Vec<AnyElement> {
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
    if !rows {
        let words = match (&open.stage, table, view.links.names()) {
            (_, Some(Command::Table(Err(hint))), _) => hint.to_owned(),
            (Stage::Create(_), ..) => return Vec::new(),
            (.., IndexRead::Reading) => "Reading the campaign’s notes…".to_owned(),
            (.., IndexRead::Failed(why)) => {
                let links = view.links.clone();
                let again = Button::secondary(child(id, "read-again"), "Try again");
                // After `[[` the keys are in the note, and Enter does it.
                let again = again.key_when("Enter", matches!(open.stage, Stage::Link));
                let again = again.on_click(move |_, _, cx| links.read_again(cx));
                let message = Message::new(Tone::Error, unread(why)).small();
                // The keys stay in the note.
                let keeps = div().capture_any_mouse_down(|_, window, _| window.prevent_default());
                return vec![keeps.child(message.action(again)).into_any_element()];
            }
            _ if empty => "Type a name, a heading or words from a note.".to_owned(),
            (Stage::Types(_), ..) => crate::design::no_matches("types"),
            _ => crate::design::no_matches("notes"),
        };
        return vec![kit::secondary_text(words).into_any_element()];
    }
    let mut hints = Vec::new();
    if let Some(Command::Table(Ok(size))) = table
        && !empty
        && previews(size)
    {
        hints.push(grid(size).into_any_element());
    }
    if view.more.get() {
        let words = format!("The best {BEST} show. Type more words to narrow them.");
        hints.push(kit::secondary_text(words).into_any_element());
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
        .child(kit::secondary_text(words))
}

fn npc_fields(
    open: &mut Open,
    card: &super::NpcCard,
    id: &ElementId,
    shortcut: npc_card::SaveKey,
    cx: &App,
) -> [AnyElement; 2] {
    let (picker, draft) = (&open.picker, card.draft.borrow());
    let roll = draft.current();
    let npc = &roll.npc;
    let named = open
        .error
        .take_if(|why| crate::world::entry_name_error(why));
    let destination =
        named.map_or_else(|| open.view.read(cx).links.npc_destination(&npc.name), Err);
    let reroll = |action: Reroll| {
        picker.on(move |ed, _: &ClickEvent| {
            let tables = ed.picker.source.as_ref().map(|links| links.npc_tables());
            if let Some(tables) = tables {
                ed.change_npc(|draft, error| {
                    *error = tables.and_then(|tables| draft.reroll(action, tables)).err();
                });
            }
        })
    };
    let save = picker.on(|ed, (): &()| ed.save_npc());
    let parts = npc_card::npc_parts(
        (child(id, "npc-name"), child(id, "npc-reroll"), false),
        npc,
        &destination,
        picker.on(|ed, words: &str| {
            ed.change_npc(|draft, error| {
                draft.edit().npc.rename(words);
                Open::renamed(error);
            });
        }),
        Box::new(move |window, cx| save(&(), window, cx)),
        |at| {
            Box::new(picker.on(move |ed, words: &str| {
                ed.change_npc(|draft, _| {
                    draft.edit().npc.edit_attribute(at, words);
                });
            }))
        },
        |part| Box::new(reroll(Reroll::Part(part))),
    );
    let actions = npc_card::actions(
        ["npc-save", "npc-again", "npc-discard", "npc-undo-reroll"].map(|part| child(id, part)),
        &destination,
        shortcut,
        picker.on(|ed, _| ed.save_npc()),
        reroll(Reroll::All),
        picker.on(|ed, _| ed.discard_npc()),
        draft.can_undo().then(|| {
            picker.on(|ed, _: &ClickEvent| {
                ed.change_npc(|draft, error| {
                    draft.undo();
                    *error = None;
                });
                ed.keyboard_to_note();
            })
        }),
    );
    let sources = npc_card::source_rows(
        ("note-npc-source", "note-npc-problem"),
        &roll.sources,
        &roll.problems,
        |path| {
            let path = path.to_owned();
            picker.on(move |ed, _: &ClickEvent| {
                if let Some(host) = kit::markdown::host(ed.cx) {
                    ed.links_close();
                    crate::markdown_view::send_note_link(&host, path.clone(), None);
                }
            })
        },
    );
    let fields = kit::v_flex()
        .gap(theme::M)
        .children(sources)
        .children(parts);
    let fields = kit::scroll_column(child(id, "npc-fields"), fields).fit();
    let controls = npc_card::controls(&destination, actions, None);
    [fields.into_any_element(), controls.into_any_element()]
}
