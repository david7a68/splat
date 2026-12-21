//! The menu of a right click or Shift+F10 in a note: its link, style, spelling and table cell.
use super::field;
use super::links::{self, LINK_SELECTION};
use super::state::{NoteState, Target, target};
use crate::gui::kit::markdown::{KeyReader, LinkTarget, table};
use crate::gui::kit::markdown_source::{PastePlain, ToggleEmphasis, ToggleStrong};
use crate::gui::kit::menu::{self, LayerMenu, MenuItem};
use crate::gui::kit::spelling::{self, Mark};
use crate::gui::kit::{self, Message, Tone};
use crate::gui::theme::{Density, XS};
use gpui::{
    Action, AnyElement, App, Bounds, ClickEvent, Context, ElementId, Entity, IntoElement as _,
    ParentElement as _, Pixels, Point, Styled as _, Window,
};
use gpui_component::input as library;
use splat_content_ui::note_editor::markdown_keys::{Declared, MarkdownKey};
use splat_content_ui::note_editor::table::Cell;
use splat_content_ui::note_editor::{BlockKind, Stamped};
use std::ops::Range;

pub(super) const NO_STYLE: &str = "Select words in one paragraph or cell, outside code and marks.";

/// An open menu. Its items act only while the note still holds `target`.
pub(super) struct Popup {
    target: Target,
    line: Bounds<Pixels>,
    format: Option<Format>,
    link: Option<Link>,
    mark: Option<Mark>,
    cell: Option<CellMenu>,
}

enum CellMenu {
    Structure(Cell, bool, usize),
    Paste(Cell, String),
}

struct Link {
    at: usize,
    label: Stamped<Range<usize>>,
    target: Option<LinkTarget>,
}

/// The styles of the selected words. `None`: the style cannot apply.
struct Format {
    bold: Option<bool>,
    italic: Option<bool>,
    link: bool,
}

fn menu_id(state: &Entity<NoteState>) -> ElementId {
    ("note-menu", state.entity_id()).into()
}

impl NoteState {
    fn format(&self, cx: &App) -> Format {
        let reader = KeyReader::of(cx);
        let style = |key| {
            let proposal = self.model.markdown_proposal(key, |words, proposal| {
                reader.accepts(words, proposal, self.links.from.as_ref(), self.managed)
            });
            match proposal?.declared {
                Declared::Style { on, .. } => Some(!on),
                _ => None,
            }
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
            lines.each(self.input.read(cx), &range, |part| {
                let cell = model.active_cell();
                self.marks.draw(part, Some(source.clone()), cell, window);
            });
        }
    }

    /// Asks what to do with a paste of several lines into a table cell.
    pub(super) fn offer_cell_paste(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cell = self.model.active_cell();
        let Some(cell) = cell.filter(|_| words.contains(['\n', '\r'])) else {
            return false;
        };
        let words = words.replace("\r\n", "\n").replace(['\n', '\r'], " ");
        let line = self.caret_line(cx);
        let popup = Popup {
            target: target(&self.model),
            line: line.unwrap_or_else(|| self.input.read(cx).input_bounds()),
            format: None,
            link: None,
            mark: None,
            cell: Some(CellMenu::Paste(cell, words)),
        };
        self.open_menu(popup, window, cx);
        true
    }

    /// Opens the menu at a point, or at the caret or the focused link. `false`: none fits there.
    pub(super) fn context_menu(
        &mut self,
        point: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.end_hold(window, cx);
        self.dm(window, cx, |_, _, _| ());
        let model = &self.model;
        let caret = model.selection().map(|now| now.head.get());
        let drawn = self.probe.context_link(point, window);
        let mark = self.marks.find(|mark| match (point, caret) {
            (Some(point), _) => mark.bounds.contains(&point),
            (None, Some(at)) => drawn.is_none() && mark.range.start <= at && at <= mark.range.end,
            _ => false,
        });
        let selected = model.display().map(|view| view.selection.range());
        let selected = selected.filter(|range| !range.is_empty() && drawn.is_none());
        let input = self.input.read(cx);
        let on_selection = selected.is_some_and(|range| {
            point.is_none_or(|point| {
                let (at, _) = input.index_for_mouse_position(point);
                input.input_bounds().contains(&point) && (range.start..=range.end).contains(&at)
            })
        });
        let format = on_selection.then(|| self.format(cx));
        let open = point.filter(|point| drawn.is_none() && self.in_open_area(*point, cx));
        let hit = open.and_then(|at| field::character_at_point(&self.input, at, window, cx));
        let at = drawn.map(|(at, _)| at);
        let at = at.or_else(|| match point {
            Some(_) => self.source_byte(hit?),
            None => caret,
        });
        let link = at.and_then(|at| {
            let (_, label) = model.link_around(at..at)?;
            let target = self.source_link(at, cx).filter(LinkTarget::editable);
            let label = model.stamp(label);
            Some(Link { at, label, target })
        });
        // Where the caret goes, and the line that the menu opens at.
        let place = match (point, drawn) {
            (None, Some(place)) => Some(place),
            (Some(point), _) if format.is_none() => {
                let Some((at, line)) = self.drop_target(point, cx) else {
                    return false;
                };
                let table = model.table_at(at.get()).is_some() && open.is_none();
                if table && link.is_none() && mark.is_none() {
                    return false;
                }
                Some((at.get(), line))
            }
            _ => None,
        };
        let input = self.input.read(cx);
        let line = drawn
            .map(|(_, line)| line)
            .or(mark.as_ref().map(|mark| mark.bounds))
            .or(place.map(|(_, line)| line))
            .or_else(|| {
                let at = hit.or(Some(input.index_for_mouse_position(point?).0))?;
                input.range_to_bounds(&(at..at))
            })
            .or_else(|| self.caret_line(cx));
        let Some(mut line) = line else { return false };
        if let Some(point) = point {
            line.origin.x = point.x;
        }
        if let Some((at, _)) = place {
            self.dm(window, cx, |model, _, _| {
                model.set_selection(model.caret(at));
                model.resume_cell();
            });
        }
        let model = &self.model;
        let cell = match &mark {
            Some(mark) => mark.cell,
            None => model.active_cell().filter(|_| drawn.is_none()),
        };
        let cell = cell.and_then(|cell| {
            let table = model.table_at(cell.table)?;
            let (rectangular, columns) = (table.rectangular(), table.columns());
            Some(CellMenu::Structure(cell, rectangular, columns))
        });
        let popup = Popup {
            target: target(model),
            line,
            format,
            link,
            mark,
            cell,
        };
        self.open_menu(popup, window, cx);
        true
    }

    fn open_menu(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        let focus = menu::open_layer(menu_id(&cx.entity()), window, cx);
        if popup.format.is_some() || matches!(popup.cell, Some(CellMenu::Paste(..))) {
            self.input.update(cx, |input, cx| {
                input.set_selection_focus(Some(focus), cx);
            });
        }
        self.menu = Some(popup);
        cx.notify();
    }

    fn correct(
        &mut self,
        range: &Range<usize>,
        word: &str,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ranges = std::slice::from_ref(range);
        let replaced = self.dm(window, cx, |model, _, _| {
            model.replace_matches(ranges, with, |text, range| {
                text.get(range.clone()) == Some(word)
            })
        });
        self.edited(replaced.made.map(|(edit, _)| edit));
        self.keyboard_to_note(window, cx);
        cx.notify();
    }
}

pub(super) fn context_layer(
    state: &Entity<NoteState>,
    tables: &table::Editor,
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
    let mut layer = LayerMenu::new(id).on_line(popup.line.size.height);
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
            let paste = menu.item(
                MenuItem::new("Paste as one line"),
                move |state, window, cx| {
                    state.keyboard_to_note(window, cx);
                    state.paste_words(&words, window, cx);
                },
            );
            let source = MenuItem::new("Edit table as source");
            let source =
                source.on_click(move |_, window, cx| act(cell, table::Action::Source, window, cx));
            let layer = layer.top(kit::secondary_text("A cell holds one line."));
            layer.item(paste).item(source)
        }
        Some(CellMenu::Structure(cell, rectangular, columns)) => {
            let layer = menu.clipboard(layer);
            table::cell_menu(layer, *cell, tables, *rectangular, *columns, true)
        }
        None => menu.clipboard(layer),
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
    /// An item that acts only while the note is as the menu found it.
    fn item(
        &self,
        item: MenuItem,
        act: impl Fn(&mut NoteState, &mut Window, &mut Context<NoteState>) + 'static,
    ) -> MenuItem {
        let kept = self.popup.target;
        item.on_click(super::on(
            self.state,
            move |state, _: &ClickEvent, window, cx| {
                if target(&state.model) == kept {
                    act(state, window, cx);
                }
            },
        ))
    }

    fn command(&self, item: MenuItem, action: impl Action) -> MenuItem {
        self.item(item, move |state, window, cx| {
            state.keyboard_to_note(window, cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })
    }

    fn link(&self, mut layer: LayerMenu, link: &Link, cx: &App) -> LayerMenu {
        let (at, label) = (link.at, link.label.clone());
        let edit = MenuItem::new("Edit label");
        layer = layer.item(self.item(edit, move |state, window, cx| {
            state.edit_range(&label, false, window, cx);
        }));
        let links = &self.editor.links;
        let target = link.target.clone();
        if let Some(to) = target.filter(|to| !field::missing_link(to, links, cx)) {
            if let LinkTarget::Note(note) = &to {
                let index = kit::markdown::link_index_of(cx);
                let from = links.from.as_ref();
                let note =
                    crate::lookup::card::Destination::from_note(index.as_deref(), note, from);
                if note.object().is_some() {
                    let beside = MenuItem::new("Open beside");
                    layer = layer.item(self.item(beside, move |_, window, cx| {
                        kit::link::open_beside(&note, window, cx);
                    }));
                }
            }
            let follow = MenuItem::new("Follow link").key("Ctrl+Enter");
            layer = layer.item(self.item(follow, move |state, window, cx| {
                field::follow_link(to.clone(), &state.links.clone(), window, cx);
            }));
        }
        let change = MenuItem::new("Change link").key("Ctrl+K");
        let change = self.item(change, move |state, window, cx| {
            state.change_link(at, window, cx);
        });
        let remove = MenuItem::new("Remove link");
        let remove = self.item(remove, move |state, window, cx| {
            state.remove_link(at, window, cx);
        });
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
        layer
            .item(self.command(bold, ToggleStrong))
            .item(self.command(italic, ToggleEmphasis))
            .item(self.command(link, crate::gui::ToggleLookup))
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
            layer = layer.item(self.item(item, move |state, window, cx| {
                state.correct(&range, &word, &with, window, cx);
            }));
            below = true;
        }
        let add = ruled(MenuItem::new("Add to campaign words"), below);
        let add = add.blocked(spelling::can_add(window, cx).err());
        layer.item(self.item(add, move |_, window, cx| {
            spelling::change(cx.entity_id(), Some(&word), window, cx);
        }))
    }

    fn clipboard(&self, layer: LayerMenu) -> LayerMenu {
        let empty = self.popup.format.is_none();
        let below = !empty || self.popup.link.is_some() || self.popup.mark.is_some();
        let cut = ruled(MenuItem::new("Cut").key("Ctrl+X").held(empty), below);
        let cut = if empty {
            cut.heading_before("Select words to cut or copy")
        } else {
            cut
        };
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

fn ruled(item: MenuItem, rule: bool) -> MenuItem {
    if rule { item.rule_before() } else { item }
}

/// The word that this editor added to the campaign's words, with Undo.
pub(super) fn spell_result(
    state: &Entity<NoteState>,
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let owner = state.entity_id();
    let (word, problem) = spelling::result(owner, window, cx);
    if word.is_none() && problem.is_none() {
        return None;
    }
    let problem = problem.map(|why| Message::new(Tone::Warning, why.to_owned()).small());
    let added = word.map(|word| {
        let label = format!("Undo add “{word}”");
        let button = kit::Button::quiet(("undo-word", owner), label).density(Density::Read);
        let scope = kit::UndoScope::new(id.clone());
        let undo = kit::Undo::new(&scope, None, button, move |window, cx| {
            spelling::change(owner, None, window, cx);
        });
        let words = format!("Added “{word}” to campaign words.");
        Message::new(Tone::Success, words).small().action(undo)
    });
    let column = kit::v_flex().gap(XS).pt(XS);
    Some(column.children(problem).children(added).into_any_element())
}
