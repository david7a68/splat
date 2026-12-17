//! Right-click and Shift+F10 act on the same selection, link or spelling mark.
//! Keep the menu tied to the words and selection the DM saw when it opened.
use super::{
    Input, InputTarget, NoteState, Selection, Stamped, TableCell, TableEditor, field, library,
    links, table,
};
use crate::gui::{
    kit::{
        self,
        markdown::{KeyReader, LinkTarget},
        markdown_source::{ToggleEmphasis, ToggleStrong},
        menu,
        spelling::{self, Mark, Marks},
    },
    theme::{Density, XS},
};
use gpui::{
    Action, AnyElement, App, Bounds, Context, ElementId, Entity, IntoElement, ParentElement,
    Pixels, Point, Styled, Window,
};
use splat_content_ui::note_editor::{
    BlockKind, NoteModel,
    markdown_keys::{Declared, MarkdownKey},
};
use std::ops::Range;

/// Capture the target on the press. The menu takes focus on release, as in a text field.
pub(super) enum Menu {
    Pressed(Popup),
    Open(Popup),
}

/// Resolve the menu's owner before a composition ends or focus changes.
/// Only a press in the selection or the input's own keys can keep that selection.
enum Destination {
    Input(InputTarget),
    Caret(Stamped<Selection>, Bounds<Pixels>),
}

pub(super) struct Popup {
    stamp: InputTarget,
    line: Bounds<Pixels>,
    selection: Option<Format>,
    link: Option<Link>,
    mark: Option<Mark>,
    cell: Option<CellMenu>,
    choices: Vec<String>,
}

enum CellMenu {
    Structure {
        cell: TableCell,
        rectangular: bool,
        columns: usize,
    },
    Paste {
        cell: TableCell,
        words: String,
    },
}

struct Link {
    at: usize,
    label: Range<usize>,
    target: Option<LinkTarget>,
}

/// A missing style is unavailable for this selection. The Reader checks a
/// proposal once, as the menu opens, never on a frame while it stays open.
struct Format {
    blocked: &'static str,
    bold: Option<bool>,
    italic: Option<bool>,
    link: bool,
}

impl Format {
    fn of(editor: &NoteState, cx: &App) -> Self {
        let model = editor.note.read();
        let reader = KeyReader::of(cx);
        let style = |key| {
            let proposal = model.markdown_proposal(key, |words, proposal| {
                reader.accepts(words, proposal, editor.links.from.as_ref(), editor.managed)
            })?;
            match proposal.declared {
                Declared::Style { on, .. } => Some(!on),
                _ => None,
            }
        };
        Self {
            blocked: editor.style_reason(),
            bold: style(MarkdownKey::Strong),
            italic: style(MarkdownKey::Emphasis),
            link: links::can_link(model),
        }
    }
}

fn menu_id(state: &Entity<NoteState>) -> ElementId {
    ("note-menu", state.entity_id()).into()
}

impl NoteState {
    pub(in crate::gui::kit::note_editor) fn spelling_marks(&self) -> Marks {
        self.marks.clone()
    }

    pub(in crate::gui::kit::note_editor) fn paint_spelling(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) {
        let model = self.note.read();
        let (Some(view), Some(seat)) = (model.display(), model.seat()) else {
            return;
        };
        if matches!(
            model.seat_kind(),
            Some(BlockKind::Managed | BlockKind::Code | BlockKind::Html)
        ) {
            return;
        }
        let input = self.note.input().read(cx);
        let Some(lines) =
            kit::field::AreaLines::visible(input, window.content_mask().bounds, view.text.len())
        else {
            return;
        };
        let skip = &self.note.skip_spelling;
        let bad = spelling::check(
            view.text,
            lines.shown.clone(),
            |word| spelling::skipped(skip, word),
            window,
            cx,
        );
        let input = self.note.input().read(cx);
        for range in bad {
            let local = model.projection().map_or_else(
                || range.clone(),
                |map| map.source(range.start, false)..map.source(range.end, true),
            );
            let source = seat.start().get() + local.start..seat.start().get() + local.end;
            if model.source().get(source.clone()) != view.text.get(range.clone()) {
                continue;
            }
            lines.each(input, &range, |part| {
                self.marks
                    .draw(part, Some(source.clone()), model.active_cell(), window);
            });
        }
    }

    pub(super) fn offer_cell_paste(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let model = self.note.read();
        let Some(
            stamp @ InputTarget {
                cell: Some(cell), ..
            },
        ) = InputTarget::capture(model)
        else {
            return false;
        };
        let line = self
            .caret_line(cx)
            .unwrap_or_else(|| self.note.input().read(cx).input_bounds());
        let popup = Popup {
            stamp,
            line,
            selection: None,
            link: None,
            mark: None,
            cell: Some(CellMenu::Paste {
                cell,
                words: words.replace("\r\n", "\n").replace(['\n', '\r'], " "),
            }),
            choices: Vec::new(),
        };
        self.open_menu(popup, window, cx);
        true
    }

    pub(in crate::gui::kit::note_editor) fn context_menu(
        &mut self,
        point: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let model = self.note.read();
        // During a drag the text area still owns the right press that ends
        // the hold. Only a settled selection can be formatted.
        if model.holding() || self.shown != Some(self.showing()) {
            return false;
        }
        let drawn = self.probe.context_link(point, window);
        let mark = self.marks.find(|mark| match point {
            Some(point) => mark.bounds.contains(&point),
            None if drawn.is_some() => false,
            None => model
                .selection()
                .is_some_and(|s| (mark.range.start..=mark.range.end).contains(&s.head.get())),
        });
        let selection = model.display().and_then(|view| {
            let range = view.selection.range();
            if range.is_empty() || drawn.is_some() {
                return None;
            }
            if let Some(p) = point {
                let input = self.note.input().read(cx);
                let (offset, _) = input.index_for_mouse_position(p);
                if !input.input_bounds().contains(&p)
                    || !(range.start..=range.end).contains(&offset)
                {
                    return None;
                }
            }
            Some(Format::of(self, cx))
        });
        let hit = point
            .filter(|p| drawn.is_none() && self.in_open_area(*p, cx))
            .and_then(|p| field::character_at_point(self.note.input(), p, window, cx));
        let byte = drawn.map(|(at, _)| at).or_else(|| match point {
            Some(_) => self.source_byte(hit?),
            None => Some(model.selection()?.head.get()),
        });
        let link = byte.and_then(|at| {
            let (_, label) = model.link_around(at..at)?;
            Some(Link {
                at,
                label,
                target: self.source_link(at, cx).filter(LinkTarget::editable),
            })
        });
        // Shift+F10 on a drawn link has no pointer. Move to the link's start,
        // never paste over a selection left in a different paragraph.
        let destination = match (point, drawn) {
            (None, Some((at, line))) => Destination::Caret(model.stamp(model.caret(at)), line),
            (Some(point), _) if selection.is_none() => {
                let Some((at, line)) = self.drop_target(point, cx) else {
                    return false;
                };
                // A drawn table cell owns its own structural menu.
                if link.is_none()
                    && mark.is_none()
                    && model.table_at(at.get()).is_some()
                    && !self.in_open_area(point, cx)
                {
                    return false;
                }
                Destination::Caret(model.stamp(model.caret(at.get())), line)
            }
            _ => {
                let Some(target) = InputTarget::capture(model) else {
                    return false;
                };
                Destination::Input(target)
            }
        };
        let Some(mut line) = drawn
            .map(|(_, bounds)| bounds)
            .or_else(|| mark.as_ref().map(|mark| mark.bounds))
            .or_else(|| match (&destination, point) {
                (Destination::Caret(_, line), _) => Some(*line),
                (Destination::Input(_), Some(p)) => {
                    let input = self.note.input().read(cx);
                    let at = hit.unwrap_or_else(|| input.index_for_mouse_position(p).0);
                    input.range_to_bounds(&(at..at))
                }
                (Destination::Input(_), None) => self.caret_line(cx),
            })
        else {
            return false;
        };
        if let Some(p) = point {
            line.origin.x = p.x;
        }
        let choices = mark.as_ref().map_or_else(Vec::new, |mark| {
            splat_content_ui::spelling::suggestions(&model.source()[mark.range.clone()])
        });
        // Ending a composition can change the draft. Never stamp an old hit
        // or link label as if it belonged to the new words.
        let stamp = match destination {
            Destination::Input(target) => Some(target),
            Destination::Caret(caret, _) => self.dm(window, cx, |model, _, _| {
                let caret = *model.read(&caret)?;
                model.set_selection(caret);
                model.resume_cell();
                InputTarget::capture(model)
            }),
        };
        let Some(stamp) = stamp else { return false };
        let model = self.note.read();
        let cell = match &mark {
            Some(mark) => mark.cell,
            None if drawn.is_none() => model.active_cell(),
            None => None,
        }
        .and_then(|cell| {
            let table = model.table_at(cell.table)?;
            Some(CellMenu::Structure {
                cell,
                rectangular: table.rectangular(),
                columns: table.columns(),
            })
        });
        let popup = Popup {
            stamp,
            line,
            selection,
            link,
            mark,
            cell,
            choices,
        };
        if point.is_some() {
            self.menu = Some(Menu::Pressed(popup));
        } else {
            self.open_menu(popup, window, cx);
        }
        true
    }

    pub(in crate::gui::kit::note_editor) fn release_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Menu::Pressed(popup)) = self.menu.take_if(|m| matches!(m, Menu::Pressed(_)))
        else {
            return false;
        };
        let model = self.note.read();
        if popup.stamp.current(model) {
            self.open_menu(popup, window, cx);
        }
        true
    }

    fn open_menu(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        let focus = menu::open_layer(menu_id(&cx.entity()), window, cx);
        if popup.selection.is_some() || matches!(popup.cell, Some(CellMenu::Paste { .. })) {
            self.note.input().update(cx, |input, cx| {
                input.set_selection_focus(Some(focus), cx);
            });
        }
        self.menu = Some(Menu::Open(popup));
    }

    fn correct(
        &mut self,
        stamp: InputTarget,
        mark: &Mark,
        word: &str,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.dm(window, cx, |model, _, _| {
            stamp.current(model).then_some(())?;
            model
                .replace_matches(std::slice::from_ref(&mark.range), with, |text, range| {
                    text.get(range.clone()) == Some(word)
                })
                .made
        });
        if let Some((edit, _)) = edit {
            self.note.edited(edit);
            self.flush(window, cx);
        }
        self.keyboard_to_note(window, cx);
        cx.notify();
    }
}

/// Dispatch the same action as the key, including the input’s native handling
/// when the note does not take a plain Cut, Copy or Paste.
fn command(
    state: &Entity<NoteState>,
    stamp: InputTarget,
    item: menu::MenuItem,
    action: impl Action,
) -> menu::MenuItem {
    let state = state.clone();
    item.on_click(move |_, window, cx| {
        let model = state.read(cx).note.read();
        if stamp.current(model) {
            state.update(cx, |s, cx| s.keyboard_to_note(window, cx));
            window.dispatch_action(action.boxed_clone(), cx);
        }
    })
}

pub(in crate::gui::kit::note_editor) fn context_layer(
    state: &Entity<NoteState>,
    tables: &TableEditor,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let id = menu_id(state);
    if !menu::is_open(&id, window, cx) {
        return None;
    }
    let editor = state.read(cx);
    let Menu::Open(popup) = editor.menu.as_ref()? else {
        return None;
    };
    let stamp = popup.stamp;
    let model = editor.note.read();
    if !stamp.current(model) {
        return None;
    }
    let mut layer = menu::LayerMenu::new(id).on_line(popup.line.size.height);
    if let Some(link) = &popup.link {
        let label = stamp.selection.map(|_| link.label.clone());
        let edit = state.clone();
        layer = layer.item(
            menu::MenuItem::new("Edit label").on_click(move |_, window, cx| {
                edit.update(cx, |s, cx| {
                    if stamp.current(s.note.read()) {
                        s.input(Input::EditLabel(label.clone()), window, cx);
                    }
                });
            }),
        );
        if let Some(target) = link.target.clone()
            && !field::missing_link(&target, &editor.links, cx)
        {
            if let LinkTarget::Note(note) = &target {
                let index = kit::markdown::link_index_of(cx);
                let to = crate::lookup::card::Destination::from_note(
                    index.as_deref(),
                    note,
                    editor.links.from.as_ref(),
                );
                if to.object().is_some() {
                    let beside = state.clone();
                    layer = layer.item(menu::MenuItem::new("Open beside").on_click(
                        move |_, window, cx| {
                            if stamp.current(beside.read(cx).note.read()) {
                                kit::link::open_beside(&to, window, cx);
                            }
                        },
                    ));
                }
            }
            let follow = state.clone();
            layer = layer.item(
                menu::MenuItem::new("Follow link")
                    .key("Ctrl+Enter")
                    .on_click(move |_, window, cx| {
                        let editor = follow.read(cx);
                        if stamp.current(editor.note.read()) {
                            let links = editor.links.clone();
                            field::follow_link(target.clone(), &links, window, cx);
                        }
                    }),
            );
        }
        let at = link.at;
        let change = state.clone();
        let remove = state.clone();
        layer = layer
            .item(menu::MenuItem::new("Change link").key("Ctrl+K").on_click(
                move |_, window, cx| {
                    change.update(cx, |s, cx| {
                        if stamp.current(s.note.read()) {
                            s.change_link(at, window, cx);
                        }
                    });
                },
            ))
            .item(
                menu::MenuItem::new("Remove link").on_click(move |_, window, cx| {
                    remove.update(cx, |s, cx| {
                        if stamp.current(s.note.read()) {
                            s.remove_link(at, window, cx);
                        }
                    });
                }),
            );
    }
    if let Some(format) = &popup.selection {
        let style = |label, key, on: Option<bool>| {
            menu::MenuItem::new(label)
                .key(key)
                .checked(on.unwrap_or_default())
                .blocked(on.is_none().then_some(format.blocked))
        };
        let bold = style("Bold", "Ctrl+B", format.bold);
        let bold = if popup.link.is_some() {
            bold.rule_before()
        } else {
            bold
        };
        layer = layer
            .item(command(state, stamp, bold, ToggleStrong))
            .item(command(
                state,
                stamp,
                style("Italic", "Ctrl+I", format.italic),
                ToggleEmphasis,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Link")
                    .key("Ctrl+K")
                    .checked(popup.link.is_some())
                    .blocked((!format.link).then_some(links::LINK_SELECTION)),
                crate::gui::ToggleLookup,
            ));
    }
    if let Some(mark) = &popup.mark {
        layer = spelling_actions(layer, state, popup, mark, window, cx);
    }
    // With a spelling group first, put clipboard actions above table operations.
    // Otherwise keep the first table action on Enter.
    let clipboard = |layer: menu::LayerMenu| {
        let empty = popup.selection.is_none();
        let cut = menu::MenuItem::new("Cut").key("Ctrl+X").held(empty);
        let cut = if !empty || popup.link.is_some() || popup.mark.is_some() || popup.cell.is_some()
        {
            cut.rule_before()
        } else {
            cut
        };
        let cut = if empty {
            cut.heading_before("Select words to cut or copy")
        } else {
            cut
        };
        layer
            .item(command(state, stamp, cut, library::Cut))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Copy").key("Ctrl+C").held(empty),
                library::Copy,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Paste").key("Ctrl+V"),
                library::Paste,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Paste as plain text").key("Ctrl+Shift+V"),
                super::PastePlain,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Select all").key("Ctrl+A"),
                library::SelectAll,
            ))
    };
    match &popup.cell {
        Some(CellMenu::Paste { cell, words }) => {
            let cell = *cell;
            let editor = state.clone();
            let words = words.clone();
            let act = tables.act.clone();
            layer =
                layer
                    .top(kit::secondary_text("A cell holds one line."))
                    .item(menu::MenuItem::new("Paste as one line").on_click(
                        move |_, window, cx| {
                            editor.update(cx, |state, cx| {
                                let model = state.note.read();
                                if !stamp.current(model) {
                                    return;
                                }
                                state.keyboard_to_note(window, cx);
                                state.note.paste(&words, window, cx);
                                state.flush(window, cx);
                            });
                        },
                    ))
                    .item(menu::MenuItem::new("Edit table as source").on_click(
                        move |_, window, cx| act(cell, table::Action::Source, window, cx),
                    ));
        }
        Some(CellMenu::Structure {
            cell,
            rectangular,
            columns,
        }) => {
            let separate =
                popup.mark.is_some() || popup.link.is_some() || popup.selection.is_some();
            let structure =
                |layer| table::cell_menu(layer, *cell, tables, *rectangular, *columns, separate);
            layer = if popup.mark.is_some() {
                structure(clipboard(layer))
            } else {
                clipboard(structure(layer))
            };
        }
        None => layer = clipboard(layer),
    }
    let at = popup.line.origin - editor.place.origin;
    Some(layer.at(at).into_any_element())
}

fn spelling_actions(
    mut layer: menu::LayerMenu,
    state: &Entity<NoteState>,
    popup: &Popup,
    mark: &Mark,
    window: &Window,
    cx: &App,
) -> menu::LayerMenu {
    let stamp = popup.stamp;
    let word = &state.read(cx).note.read().source()[mark.range.clone()];
    // Leave room for clipboard actions alongside the table commands.
    let limit = if popup.cell.is_some() {
        1
    } else {
        popup.choices.len()
    };
    for (index, suggestion) in popup.choices.iter().take(limit).enumerate() {
        let (state, mark, word, with) = (
            state.clone(),
            mark.clone(),
            word.to_owned(),
            suggestion.clone(),
        );
        let item = menu::MenuItem::keyed(format!("spell-{suggestion}"), suggestion.clone());
        let item = if index == 0 && (popup.link.is_some() || popup.selection.is_some()) {
            item.rule_before()
        } else {
            item
        };
        layer = layer.item(item.on_click(move |_, window, cx| {
            state.update(cx, |s, cx| {
                s.correct(stamp, &mark, &word, &with, window, cx)
            });
        }));
    }
    let word = word.to_owned();
    let add = state.clone();
    let campaign = menu::MenuItem::new("Add to campaign words");
    let campaign = if popup.choices.is_empty() && popup.link.is_none() && popup.selection.is_none()
    {
        campaign
    } else {
        campaign.rule_before()
    };
    layer = layer.item(
        campaign
            .blocked(spelling::can_add(window, cx).err())
            .on_click(move |_, window, cx| {
                if stamp.current(add.read(cx).note.read()) {
                    spelling::change(add.entity_id(), Some(&word), window, cx);
                }
            }),
    );
    layer
}

pub(in crate::gui::kit::note_editor) fn spell_result(
    state: &Entity<NoteState>,
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    use crate::design::outcome::{UndoStep, Verb};
    let owner = state.entity_id();
    let (word, problem) = spelling::result(owner, window, cx);
    if word.is_none() && problem.is_none() {
        return None;
    }
    let mut column = kit::v_flex().gap(XS).pt(XS);
    if let Some(problem) = problem {
        column = column.child(kit::Message::new(kit::Tone::Warning, problem.to_owned()).small());
    }
    if let Some(word) = word {
        let scope = kit::UndoScope::new(id.clone());
        let label = UndoStep::of(Verb::Add, format!("“{word}”")).label();
        let button = kit::undo_key::look(
            kit::Button::quiet(("undo-word", owner), label).density(Density::Read),
        );
        column = column.child(
            kit::Message::new(
                kit::Tone::Success,
                format!("Added “{word}” to campaign words."),
            )
            .small()
            .action(kit::Undo::new(&scope, None, button, move |window, cx| {
                spelling::change(owner, None, window, cx)
            })),
        );
    }
    Some(column.into_any_element())
}
