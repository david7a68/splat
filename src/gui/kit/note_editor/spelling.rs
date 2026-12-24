//! The menu of a right click or Shift+F10 in a note: its link, style, spelling and table cell.
use super::field;
use super::links::{self, LINK_SELECTION};
use super::state::{Ed, NoteState, Target, edit, target};
use crate::gui::kit::markdown::{LinkTarget, dots, table};
use crate::gui::kit::markdown_source::{PastePlain, ToggleEmphasis, ToggleStrong};
use crate::gui::kit::menu::{self, LayerMenu, MenuItem};
use crate::gui::kit::spelling::{self, Mark};
use crate::gui::kit::{self, Message, Tone};
use crate::gui::theme::{Density, XS, colors};
use gpui::{Action, AnyElement, App, Bounds, ElementId, Entity, Pixels, Point, Window, prelude::*};
use gpui_component::input as library;
use splat_note_editor::markdown_keys::{Declared, MarkdownKey};
use splat_note_editor::table::Cell;
use splat_note_editor::{BlockKind, NO_STYLE, Selection};
use std::ops::Range;

/// An open menu. Its items act only while the note still holds `target`.
pub(super) struct Popup {
    target: Target,
    line: Bounds<Pixels>,
    format: Option<Format>,
    link: Option<Link>,
    mark: Option<Mark>,
    /// The level of the heading, where the line can be another one (`NoteModel::level`).
    level: Option<Option<u8>>,
    cell: Option<CellMenu>,
}

enum CellMenu {
    Structure(Cell, bool, usize),
    Paste(Cell, String),
}

struct Link {
    at: usize,
    /// `None`: a bare web address, which has no label and no marks to change.
    label: Option<Range<usize>>,
    target: Option<LinkTarget>,
}

/// The styles of the selected words. `None`: the style cannot apply.
struct Format {
    bold: Option<bool>,
    italic: Option<bool>,
    link: bool,
}

pub(super) fn menu_id(state: &Entity<NoteState>) -> ElementId {
    ("note-menu", state.entity_id()).into()
}

impl NoteState {
    fn format(&self) -> Format {
        let style = |key| match self.model.markdown_proposal(key).ok()?.declared {
            Declared::Style { on, .. } => Some(!on),
            _ => None,
        };
        Format {
            bold: style(MarkdownKey::Strong),
            italic: style(MarkdownKey::Emphasis),
            link: links::can_link(&self.model),
        }
    }

    pub(super) fn paint_spelling(&self, window: &mut Window, cx: &mut App) {
        use BlockKind::{Code, Html, Managed};
        let model = &self.model;
        let (Some(view), Some(seat)) = (model.display(), model.seat()) else {
            return;
        };
        if matches!(model.seat_kind(), Some(Managed | Code | Html)) {
            return;
        }
        let area = window.content_mask().bounds;
        let input = self.input.read(cx);
        let Some(lines) = field::AreaLines::visible(input, area, view.text.len()) else {
            return;
        };
        let missing = colors().result.warning;
        for range in &self.missing {
            let shown = range.start.max(lines.shown.start)..range.end.min(lines.shown.end);
            if !shown.is_empty() {
                lines.each(input, &shown, |part| dots(part, missing, window));
            }
        }
        // The word at the caret is not finished while the DM types it.
        let caret = model.typing().then(|| view.selection.head.get());
        let skip = |word: &Range<usize>| spelling::skipped(&self.skip_spelling, word);
        let bad = spelling::check(view.text, lines.shown.clone(), skip, window, cx);
        for range in bad {
            let map = model.projection();
            let local = map.map_or(range.clone(), |map| {
                map.source(range.start, false)..map.source(range.end, true)
            });
            let start = seat.start().get();
            let source = start + local.start..start + local.end;
            if model.source().get(source.clone()) != view.text.get(range.clone()) {
                continue;
            }
            let typing = caret.is_some_and(|at| range.start <= at && at <= range.end);
            let marks = self.marks.hidden(typing);
            lines.each(self.input.read(cx), &range, |part| {
                let cell = model.active_cell();
                marks.draw(part, Some(source.clone()), cell, window);
            });
        }
    }
}

impl Ed<'_, '_> {
    /// Asks what to do with a paste of several lines into a table cell.
    pub(super) fn offer_cell_paste(&mut self, words: &str) -> bool {
        let cell = self.model.active_cell();
        let Some(cell) = cell.filter(|_| words.contains(['\n', '\r'])) else {
            return false;
        };
        let words = words.replace("\r\n", "\n").replace(['\n', '\r'], " ");
        let line = self.caret_line(self.cx);
        let popup = Popup {
            target: target(&self.model),
            line: line.unwrap_or_else(|| self.input.read(self.cx).input_bounds()),
            format: None,
            link: None,
            mark: None,
            level: None,
            cell: Some(CellMenu::Paste(cell, words)),
        };
        self.open_menu(popup);
        true
    }

    /// Opens the menu at a point, or at the caret or the focused link. `false`: none fits there.
    pub(super) fn context_menu(&mut self, point: Option<Point<Pixels>>) -> bool {
        use BlockKind::{Code, Html, Managed, Rule, Table};
        // A link that the Reader draws at the point, or that has the keyboard.
        let drawn = self.probe.context_link(point, self.window);
        let drawn = drawn.and_then(|(at, line)| Some((self.now(at)?.get(), line)));
        let under = point.and_then(|point| self.drop_target(point, self.cx));
        let selected = self.model.selection().map(Selection::range);
        let selected = selected.filter(|range| !range.is_empty());
        let on_selection = selected.as_ref().is_some_and(|range| match point {
            Some(_) => under.is_some_and(|(at, _)| (range.start..=range.end).contains(&at.get())),
            None => drawn.is_none(),
        });
        let drawn = drawn.filter(|_| !on_selection);
        let open = point.filter(|at| drawn.is_none() && self.in_open_area(*at, self.cx));
        let hit =
            open.and_then(|at| field::character_at_point(&self.s.input, at, self.window, self.cx));
        let model = &self.model;
        let caret = model.selection().map(|now| now.head.get());
        let mark = self.marks.find(|mark| match (point, caret) {
            (Some(point), _) => mark.bounds.contains(&point),
            (None, Some(at)) if drawn.is_none() => self
                .now_range(&mark.range)
                .is_some_and(|range| range.start <= at && at <= range.end),
            _ => false,
        });
        let mark = mark.and_then(|mark| {
            let range = self.now_range(&mark.range)?;
            let cell = mark.cell.and_then(|cell| self.now_cell(cell));
            Some(Mark {
                range,
                cell,
                ..mark
            })
        });
        let input = self.input.read(self.cx);
        let format = on_selection.then(|| self.format());
        let at = match (drawn, point) {
            (Some((at, _)), _) => Some(at),
            (None, Some(_)) => hit.and_then(|hit| self.source_byte(hit)).or_else(|| {
                // The empty space after a line is not its last letter.
                let (at, line) = under?;
                let away = (point?.x - line.left()).abs();
                (away < line.size.height / 2.).then_some(at.get())
            }),
            (None, None) => caret,
        };
        let link = at.and_then(|at| {
            let label = model.link_around(at..at).map(|(_, label)| label);
            let target = self.source_link(at, self.cx).filter(LinkTarget::editable);
            (label.is_some() || target.is_some()).then_some(Link { at, label, target })
        });
        // Where the caret goes, and the line that the menu opens at.
        let place = match (point, drawn) {
            (None, Some(place)) => Some(place),
            (Some(point), _) if format.is_none() => {
                let Some((at, line)) = under else {
                    return false;
                };
                let in_cell = open.is_some() || self.probe.cell(point).is_some();
                let table = model.table_at(at.get()).is_some() && !in_cell;
                if table && link.is_none() && mark.is_none() {
                    return false;
                }
                Some((at.get(), line))
            }
            _ => None,
        };
        let line = drawn
            .map(|(_, line)| line)
            .or(mark.as_ref().map(|mark| mark.bounds))
            .or(place.map(|(_, line)| line))
            .or_else(|| input.range_to_bounds(&(hit?..hit?)))
            .or(under.map(|(_, line)| line))
            .or_else(|| self.caret_line(self.cx));
        let Some(mut line) = line else { return false };
        if let Some(point) = point {
            line.origin.x = point.x;
        }
        if let Some((at, _)) = place {
            self.dm(|model| {
                model.select_in_cell(model.caret(at));
            });
        }
        let model = &self.model;
        let cell = match &mark {
            Some(mark) => mark.cell,
            None => model.active_cell().filter(|_| drawn.is_none()),
        };
        let cell = cell.and_then(|cell| {
            let table = model.table_at(cell.table)?;
            let (even, columns) = (table.rectangular(), table.columns());
            Some(CellMenu::Structure(cell, even, columns))
        });
        let other = matches!(
            model.seat_kind(),
            Some(Managed | Code | Html | Table | Rule)
        );
        let popup = Popup {
            target: target(model),
            line,
            format,
            link,
            mark,
            level: (cell.is_none() && !other).then(|| model.level()),
            cell,
        };
        self.open_menu(popup);
        true
    }

    fn open_menu(&mut self, popup: Popup) {
        let focus = menu::open_layer(menu_id(&self.cx.entity()), self.window, self.cx);
        if popup.format.is_some() || matches!(popup.cell, Some(CellMenu::Paste(..))) {
            self.area(|input, _, cx| input.set_selection_focus(Some(focus), cx));
        }
        self.menu = Some(popup);
        self.cx.notify();
    }

    fn correct(&mut self, range: &Range<usize>, word: &str, with: &str) {
        let ranges = std::slice::from_ref(range);
        let replaced = self.dm(|model| {
            model.replace_matches(ranges, with, |text, at| text.get(at.clone()) == Some(word))
        });
        self.edited(replaced.made.map(|(edit, _)| edit));
        self.keyboard_to_note();
        self.cx.notify();
    }
}

pub(super) fn context_layer(
    state: &Entity<NoteState>,
    tables: &table::Editor,
    in_tile: bool,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let id = menu_id(state);
    let editor = state.read(cx);
    let popup = editor.menu.as_ref()?;
    if !menu::is_open(&id, window, cx) || popup.target != target(&editor.model) {
        return None;
    }
    let menu = Menu {
        state,
        editor,
        popup,
    };
    let line = gpui::div().w_full().h(popup.line.size.height);
    let mut layer = LayerMenu::new(id).opens_at_first().on_trigger(line);
    if let Some(link) = &popup.link {
        layer = menu.link(layer, link, cx);
    }
    if let Some(format) = &popup.format {
        layer = menu.format(layer, format);
    }
    if let Some(mark) = &popup.mark {
        layer = menu.spelling(layer, mark, window, cx);
    }
    layer = match &popup.cell {
        Some(CellMenu::Paste(cell, words)) => {
            let (words, cell, act) = (words.clone(), *cell, tables.act.clone());
            let paste = menu.item(MenuItem::new("Paste as one line"), move |ed| {
                ed.keyboard_to_note();
                ed.paste_words(&words);
            });
            let source = MenuItem::new("Edit table as Markdown");
            let source =
                source.on_click(move |_, window, cx| act(cell, table::Action::Source, window, cx));
            let layer = layer.top(kit::secondary_text("A cell holds one line."));
            layer.item(paste).item(source)
        }
        Some(CellMenu::Structure(cell, rectangular, columns)) => {
            let layer = menu.clipboard(layer);
            table::cell_menu(layer, *cell, tables, *rectangular, *columns)
        }
        None => menu.turn_into(menu.clipboard(layer), in_tile),
    };
    let at = popup.line.origin - editor.origin;
    Some(layer.at(at).into_any_element())
}

struct Menu<'a> {
    state: &'a Entity<NoteState>,
    editor: &'a NoteState,
    popup: &'a Popup,
}

impl Menu<'_> {
    fn item(&self, item: MenuItem, act: impl Fn(&mut Ed) + 'static) -> MenuItem {
        let (state, kept) = (self.state.clone(), self.popup.target);
        item.on_click(move |_, window, cx| {
            edit(&state, window, cx, |ed| {
                if target(&ed.model) == kept {
                    act(ed);
                }
            });
        })
    }

    fn command(&self, item: MenuItem, action: impl Action) -> MenuItem {
        self.item(item, move |ed| {
            ed.keyboard_to_note();
            ed.window.dispatch_action(action.boxed_clone(), ed.cx);
        })
    }

    fn link(&self, mut layer: LayerMenu, link: &Link, cx: &App) -> LayerMenu {
        let (at, label) = (link.at, link.label.clone());
        let bare = label.is_none();
        if let Some(label) = label {
            let edit = MenuItem::new("Edit label");
            layer = layer.item(self.item(edit, move |ed| ed.edit_range(label.clone(), false)));
        }
        let links = &self.editor.host.links;
        let target = link.target.clone();
        if let Some(to) = target.filter(|to| !field::missing_link(to, links, cx)) {
            if let Some(note) = field::note_of(&to, links, cx) {
                let beside = MenuItem::new("Open beside").key("Ctrl+click");
                layer = layer.item(self.item(beside, move |ed| {
                    kit::link::open_beside(&note, ed.window, ed.cx);
                }));
            }
            let follow = MenuItem::new("Follow link").key("Ctrl+Enter");
            layer = layer.item(self.item(follow, move |ed| {
                field::follow_link(to.clone(), &ed.s.host.links, ed.window, ed.cx);
            }));
        }
        if bare {
            return layer;
        }
        let change = MenuItem::new("Change link").key("Ctrl+K");
        let change = self.item(change, move |ed| {
            ed.change_link(at);
        });
        let remove = self.item(MenuItem::new("Remove link"), move |ed| ed.remove_link(at));
        layer.item(change).item(remove)
    }

    fn format(&self, layer: LayerMenu, format: &Format) -> LayerMenu {
        let style = |label, key, on: Option<bool>| {
            let item = MenuItem::new(label).key(key);
            let item = item.checked(on.unwrap_or_default());
            item.blocked(on.is_none().then_some(NO_STYLE))
        };
        let linked = self.popup.link.is_some();
        let bold = ruled(style("Bold", "Ctrl+B", format.bold), linked);
        let italic = style("Italic", "Ctrl+I", format.italic);
        let link = MenuItem::new("Link").key("Ctrl+K").checked(linked);
        let link = link.blocked((!format.link).then_some(LINK_SELECTION));
        let layer = layer
            .item(self.command(bold, ToggleStrong))
            .item(self.command(italic, ToggleEmphasis))
            .item(self.command(link, crate::gui::ToggleLookup));
        let Some(words) = super::keys::search_words(&self.editor.model) else {
            return layer;
        };
        let words = crate::matching::cut_around(&words, 0, LOOK_UP_WIDTH);
        let look = MenuItem::keyed("look-up", format!("Look up “{words}”")).key("Ctrl+Shift+K");
        layer.item(self.command(look, crate::gui::LookUpSelection))
    }

    fn spelling(&self, mut layer: LayerMenu, mark: &Mark, window: &Window, cx: &App) -> LayerMenu {
        let word = self.editor.model.source()[mark.range.clone()].to_owned();
        let mut choices = splat_content_ui::spelling::suggestions(&word);
        if self.popup.cell.is_some() {
            choices.truncate(1);
        }
        let mut below = self.popup.link.is_some() || self.popup.format.is_some();
        for (at, with) in choices.into_iter().enumerate() {
            let item = MenuItem::keyed(format!("spell-{with}"), with.clone());
            let (range, word) = (mark.range.clone(), word.clone());
            let item = ruled(item, at == 0 && below);
            layer = layer.item(self.item(item, move |ed| ed.correct(&range, &word, &with)));
            below = true;
        }
        let add = ruled(MenuItem::new("Add to campaign words"), below);
        let add = add.blocked(spelling::can_add(window, cx).err());
        layer.item(self.item(add, move |ed| {
            spelling::change(ed.cx.entity_id(), Some(&word), ed.window, ed.cx);
        }))
    }

    /// `in_tile`: the keys show the grids of the DM screen there.
    fn turn_into(&self, mut layer: LayerMenu, in_tile: bool) -> LayerMenu {
        let Some(now) = self.popup.level else {
            return layer;
        };
        let words = [
            "Plain text",
            "Heading 1",
            "Heading 2",
            "Heading 3",
            "Heading 4",
        ];
        for (level, words) in (0..).zip(words) {
            let mut item = MenuItem::new(words).checked(now == Some(level));
            if !in_tile {
                item = item.key(format!("Ctrl+{level}"));
            }
            if level == 0 {
                item = item.heading_before("Turn into");
            }
            layer = layer.item(self.item(item, move |ed| {
                ed.keyboard_to_note();
                ed.markdown_key(MarkdownKey::Level(level));
            }));
        }
        layer
    }

    fn clipboard(&self, layer: LayerMenu) -> LayerMenu {
        let empty = self.popup.format.is_none();
        let below = !empty || self.popup.link.is_some() || self.popup.mark.is_some();
        let cut = ruled(MenuItem::new("Cut").key("Ctrl+X").held(empty), below);
        let copy = MenuItem::new("Copy").key("Ctrl+C").held(empty);
        let paste = MenuItem::new("Paste").key("Ctrl+V");
        let plain = MenuItem::new("Paste as plain text").key("Ctrl+Shift+V");
        let all = MenuItem::new("Select all").key("Ctrl+A");
        layer
            .item(self.command(cut, library::Cut))
            .item(self.command(copy, library::Copy))
            .item(self.command(paste, library::Paste))
            .item(self.command(plain, PastePlain))
            .item(self.command(all, library::SelectAll))
    }
}

/// The letters of the selected words in the menu.
const LOOK_UP_WIDTH: usize = 28;

fn ruled(item: MenuItem, rule: bool) -> MenuItem {
    if rule { item.rule_before() } else { item }
}

/// The word that this editor added to the campaign's words, with Undo.
pub(super) fn spell_result(
    state: &Entity<NoteState>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let owner = state.entity_id();
    let (word, problem) = spelling::result(owner, window, cx);
    if word.is_none() && problem.is_none() {
        return None;
    }
    let problem = problem.map(|why| Message::new(Tone::Warning, why.to_owned()).small());
    let added = word.and_then(|(order, word)| {
        let build = || {
            let label = format!("Undo add “{word}”");
            let button = kit::Button::quiet(("undo-word", owner), "Undo")
                .name(label.clone())
                .hint(label)
                .density(Density::Read);
            let undo = kit::undo_button(button, move |window, cx| {
                spelling::change(owner, None, window, cx);
            });
            let words = format!("Added “{word}” to campaign words.");
            Message::new(Tone::Success, words).small().action(undo)
        };
        if problem.is_some() {
            return Some(build());
        }
        kit::results::addition(window, cx, order, build);
        None
    });
    let problem = problem?;
    let column = kit::v_flex().gap(XS).pt(XS);
    Some(column.child(problem).children(added).into_any_element())
}
