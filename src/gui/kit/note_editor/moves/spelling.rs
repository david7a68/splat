//! A spelling choice always refers to one drawn range of one draft revision.
use super::{NoteState, Stamped, TableEditor, table};
use crate::gui::{
    kit::{
        self, menu,
        spelling::{self, Mark, Marks},
    },
    theme::{Density, XS},
};
use gpui::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, ParentElement, Pixels, Point, Styled,
    Window, div, px,
};
use splat_content_ui::note_editor::BlockKind;

pub(super) struct Popup {
    stamp: Stamped<()>,
    mark: Mark,
    choices: Vec<String>,
}

fn menu_id(state: &Entity<NoteState>) -> ElementId {
    ("spelling", state.entity_id()).into()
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
        let (Some(view), Some(seat)) = (model.view(), model.seat()) else {
            return;
        };
        if matches!(
            model.seat_kind(),
            Some(BlockKind::Managed | BlockKind::Code | BlockKind::Html)
        ) {
            return;
        }
        let input = self.note.input().read(cx);
        let bounds = input.input_bounds();
        let visible = bounds.intersect(&window.content_mask().bounds);
        if visible.is_empty() {
            return;
        }
        let Some(line) = input.line_height() else {
            return;
        };
        let map = input.display_map();
        let start = |y: Pixels| {
            let row = ((y - bounds.top()) / line).max(0.) as usize;
            if row >= map.display_row_count() {
                view.text.len()
            } else {
                map.display_row_column_to_offset(row, 0)
                    .min(view.text.len())
            }
        };
        let shown = start(visible.top())..start(visible.bottom() + line);
        let skip = &self.note.skip_spelling;
        let bad = spelling::check(
            view.text,
            shown,
            |word| {
                let next = skip.partition_point(|part| part.end <= word.start);
                skip.get(next).is_some_and(|part| part.start < word.end)
            },
            window,
            cx,
        );
        let input = self.note.input().read(cx);
        for range in bad {
            let source = seat.start().get() + range.start..seat.start().get() + range.end;
            let Some(mut part) = input.range_to_bounds(&range) else {
                continue;
            };
            // The input places a wrap's byte at the start of the next row. Give
            // each piece the same source range so either opens the whole word.
            let end = part.bottom_right();
            while part.size.height > line + px(0.5) {
                part.size.height = line;
                part.size.width = bounds.right() - part.left();
                self.marks
                    .draw(part, Some(source.clone()), model.active_cell(), window);
                part = gpui::Bounds::from_corners(gpui::point(bounds.left(), part.bottom()), end);
            }
            self.marks
                .draw(part, Some(source), model.active_cell(), window);
        }
    }

    pub(in crate::gui::kit::note_editor) fn spelling_menu(
        &mut self,
        point: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let model = self.note.read();
        if self.shown != Some(self.showing()) {
            return false;
        }
        let Some(mark) = self.marks.find(|mark| match point {
            Some(point) => mark.bounds.contains(&point),
            None => model
                .selection()
                .is_some_and(|s| (mark.range.start..=mark.range.end).contains(&s.head.get())),
        }) else {
            return false;
        };
        let word = &model.source()[mark.range.clone()];
        self.spelling = Some(Popup {
            stamp: model.stamp(()),
            choices: splat_content_ui::spelling::suggestions(word),
            mark,
        });
        menu::open_popup(menu_id(&cx.entity()), window, cx);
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
            model.replace_matches(std::slice::from_ref(&mark.range), with, |text, range| {
                text.get(range.clone()) == Some(word)
            })
        });
        if let Some((edit, _)) = edit {
            self.note.edited(edit);
            self.flush(window, cx);
        }
        self.keyboard_to_note(window, cx);
        cx.notify();
    }
}

pub(in crate::gui::kit::note_editor) fn spell_layer(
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
    let popup = editor.spelling.as_ref()?;
    let stamp = popup.stamp;
    let model = editor.note.read();
    model.read(&stamp)?;
    let word = &model.source()[popup.mark.range.clone()];
    let mut layer = menu::LayerMenu::new(id);
    for suggestion in &popup.choices {
        let (state, mark, word, with) = (
            state.clone(),
            popup.mark.clone(),
            word.to_owned(),
            suggestion.clone(),
        );
        layer = layer.item(menu::MenuItem::new(suggestion.clone()).on_click(
            move |_, window, cx| {
                state.update(cx, |s, cx| {
                    s.correct(stamp, &mark, &word, &with, window, cx)
                });
            },
        ));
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
    if let Some(cell) = popup.mark.cell {
        let rectangular = model.table_at(cell.table)?.rectangular();
        layer = table::cell_menu(layer, cell, tables, rectangular);
    }
    let at = popup.mark.bounds.bottom_left() - editor.place.origin;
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
