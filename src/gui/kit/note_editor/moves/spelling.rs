//! Right-click and Shift+F10 act on the same selection, link or spelling mark.
//! Keep the menu tied to the words and selection the DM saw when it opened.
use super::{
    Input, NoteState, Selection, Stamped, TableCell, TableEditor, field, library, links, table,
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
    Pixels, Point, Styled, Window, div, px,
};
use splat_content_ui::note_editor::{
    BlockKind,
    markdown_keys::{Declared, MarkdownKey},
};
use std::ops::Range;

pub(super) struct Popup {
    stamp: Stamped<Option<Selection>>,
    line: Bounds<Pixels>,
    selection: Option<Format>,
    link: Option<Link>,
    mark: Option<Mark>,
    cell: Option<(TableCell, bool)>,
    choices: Vec<String>,
}

struct Link {
    label: Range<usize>,
    target: Option<LinkTarget>,
}

/// A missing style is unavailable for this selection. The Reader checks a
/// proposal once, as the menu opens, never on a frame while it stays open.
struct Format {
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
                label,
                target: self.source_link(at, cx).filter(LinkTarget::editable),
            })
        });
        if selection.is_none() && link.is_none() && mark.is_none() {
            return false;
        }
        let Some(mut line) = drawn
            .map(|(_, bounds)| bounds)
            .or_else(|| mark.as_ref().map(|mark| mark.bounds))
            .or_else(|| match point {
                Some(p) => {
                    let input = self.note.input().read(cx);
                    let at = hit.unwrap_or_else(|| input.index_for_mouse_position(p).0);
                    input.range_to_bounds(&(at..at))
                }
                None => self.caret_line(cx),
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
        let cell = match &mark {
            Some(mark) => mark.cell,
            None if drawn.is_none() => model.active_cell(),
            None => None,
        }
        .and_then(|cell| Some((cell, model.table_at(cell.table)?.rectangular())));
        let focus = menu::open_layer(menu_id(&cx.entity()), window, cx);
        if selection.is_some() {
            self.note.input().update(cx, |input, cx| {
                input.set_selection_focus(Some(focus), cx);
            });
        }
        self.menu = Some(Popup {
            stamp: model.stamp(model.selection()),
            line,
            selection,
            link,
            mark,
            cell,
            choices,
        });
        true
    }

    fn correct(
        &mut self,
        stamp: Stamped<()>,
        mark: &Mark,
        word: &str,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.dm(window, cx, |model, _, _| {
            model.read(&stamp)?;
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
    stamp: Stamped<Option<Selection>>,
    item: menu::MenuItem,
    action: impl Action,
) -> menu::MenuItem {
    let state = state.clone();
    item.on_click(move |_, window, cx| {
        let model = state.read(cx).note.read();
        if model.read(&stamp) == Some(&model.selection()) {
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
    let popup = editor.menu.as_ref()?;
    let stamp = popup.stamp;
    let model = editor.note.read();
    if model.read(&stamp) != Some(&model.selection()) {
        return None;
    }
    let mut layer = menu::LayerMenu::new(id).on_line(popup.line.size.height);
    if let Some(link) = &popup.link {
        let label = stamp.map(|_| link.label.clone());
        let edit = state.clone();
        layer = layer.item(
            menu::MenuItem::new("Edit label").on_click(move |_, window, cx| {
                edit.update(cx, |s, cx| {
                    s.input(Input::EditLabel(label.clone()), window, cx);
                });
            }),
        );
        if let Some(target) = link.target.clone() {
            let follow = state.clone();
            layer = layer.item(
                menu::MenuItem::new("Follow link")
                    .key("Ctrl+Enter")
                    .on_click(move |_, window, cx| {
                        let editor = follow.read(cx);
                        if editor.note.read().read(&stamp).is_some() {
                            let links = editor.links.clone();
                            field::follow_link(target.clone(), &links, window, cx);
                        }
                    }),
            );
        }
    }
    if let Some(format) = &popup.selection {
        let style = |label, key, on: Option<bool>| {
            menu::MenuItem::new(label)
                .key(key)
                .checked(on.unwrap_or_default())
                .blocked(
                    on.is_none()
                        .then_some("Select words that can take this style."),
                )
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
                    .blocked(
                        (!format.link).then_some("Select words on one line that can take a link."),
                    ),
                crate::gui::ToggleLookup,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Cut").key("Ctrl+X").rule_before(),
                library::Cut,
            ))
            .item(command(
                state,
                stamp,
                menu::MenuItem::new("Copy").key("Ctrl+C"),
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
                menu::MenuItem::new("Select All").key("Ctrl+A"),
                library::SelectAll,
            ));
    }
    if let Some(mark) = &popup.mark {
        layer = spelling_actions(layer, state, popup, mark, window, cx);
    }
    if let Some((cell, rectangular)) = popup.cell {
        layer = table::cell_menu(layer, cell, tables, rectangular);
    }
    let at = popup.line.origin - editor.place.origin;
    Some(
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(1.))
            .child(layer)
            .into_any_element(),
    )
}

fn spelling_actions(
    mut layer: menu::LayerMenu,
    state: &Entity<NoteState>,
    popup: &Popup,
    mark: &Mark,
    window: &Window,
    cx: &App,
) -> menu::LayerMenu {
    let stamp = popup.stamp.map(|_| ());
    let word = &state.read(cx).note.read().source()[mark.range.clone()];
    for suggestion in &popup.choices {
        let (state, mark, word, with) = (
            state.clone(),
            mark.clone(),
            word.to_owned(),
            suggestion.clone(),
        );
        layer = layer.item(
            menu::MenuItem::keyed(format!("spell-{suggestion}"), suggestion.clone()).on_click(
                move |_, window, cx| {
                    state.update(cx, |s, cx| {
                        s.correct(stamp, &mark, &word, &with, window, cx)
                    });
                },
            ),
        );
    }
    let word = word.to_owned();
    let add = state.clone();
    layer = layer.item(
        menu::MenuItem::new("Add to campaign words")
            .blocked(spelling::can_add(window, cx).err())
            .on_click(move |_, window, cx| {
                if add.read(cx).note.read().read(&stamp).is_some() {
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
            kit::Button::quiet(("undo-word", owner), label)
                .density(Density::Read)
                .line_start(),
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
