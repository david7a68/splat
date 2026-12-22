//! The search that finds or creates the World note of a card, and Insert link.
use super::{Mode, Placement};
use crate::design::memo::{Revised, Revision};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::filters;
use crate::gui::pages::sessions::note::visible_editor;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{ContentIndex, filters::Query};
use crate::world::{self, WorldType};
use gpui::{
    AnyElement, App, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div,
};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct State {
    query: Revised<String>,
    pub(super) place: Option<world::SuggestedPlace>,
    keys: kit::KeyList,
    matches: Option<Rc<Matches>>,
    shown: bool,
}

impl State {
    pub(super) fn set(&mut self, words: String) {
        self.query.set(words);
        self.keys.reset();
    }

    #[cfg(test)]
    pub(super) fn words(&self) -> &str {
        &self.query
    }

    /// The field takes the keyboard in the next frame.
    pub(super) fn refocus(&mut self) {
        self.shown = false;
    }

    /// The name has a card now. A filter can help to find the next one.
    pub(super) fn placed(&mut self) {
        self.place = None;
        if !Query::parse(&self.query).filtered() {
            *self = Self::default();
        }
    }
}

struct Matches {
    index: Arc<ContentIndex>,
    query: Revision,
    rows: crate::lookup::FileRows,
}

impl kit::RowIds for Matches {
    fn id(&self, row: usize) -> Option<gpui::SharedString> {
        self.rows.path(&self.index, row).map(Into::into)
    }

    fn row_of(&self, path: &str) -> Option<usize> {
        let campaign = self.index.campaign.as_ref()?.id;
        let at = self.index.campaign_file(campaign, path)?;
        self.rows.position(&self.index, at)
    }
}

/// Put the note of a row on the canvas, if it still is that note.
fn pick(root: &mut SplatRoot, matches: &Matches, row: usize) {
    let state = &mut root.pages.canvas;
    let Mode::Search(placement, _) = &state.mode else {
        return;
    };
    let placement = placement.clone();
    if state.search().query.revision() != matches.query {
        return;
    }
    let entry = &matches.index.items[matches.rows.at(row)].entry;
    let now = super::super::world::world(root).filter(|(_, now)| {
        now.campaign == matches.index.campaign && now.generation() == matches.index.generation()
    });
    let item = now.as_ref().and_then(|(campaign, now)| {
        let item = &now.items[now.campaign_file(campaign.id, &entry.path)?];
        (item.entry.id == entry.id && world::is_world(item)).then_some(item)
    });
    match (item, &now) {
        (Some(item), Some((_, now))) if now.duplicate_copies(item).is_some() => super::error(
            root,
            format!(
                "{} shares an ID with another file. Repair the copies in World first.",
                entry.path
            ),
        ),
        (Some(item), _) => super::place_note(root, item, placement),
        _ => super::error(root, "The note changed. Choose it again.".into()),
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaign = root.app.campaigns.active_id();
    let index = root.app.lookup.index();
    let Some(index) = index.filter(|index| index.campaign.as_ref().map(|c| c.id) == campaign)
    else {
        return kit::secondary_text("Loading notes…").into_any_element();
    };
    let adding = root.pages.canvas.adding();
    let state = root.pages.canvas.search();
    let focus = !std::mem::replace(&mut state.shown, true);
    let words = state.query.as_str().to_owned();
    let name = Query::parse(&words).text.to_lowercase();
    let query = state.query.revision();
    let old = state
        .matches
        .take()
        .filter(|old| old.query == query && old.index.generation() == index.generation());
    let changed = old.is_none();
    let matches = old.unwrap_or_else(|| {
        let rows = index.world_files(&words);
        Rc::new(Matches {
            index: index.clone(),
            query,
            rows,
        })
    });
    state.matches = Some(matches.clone());
    let (picked, paths) = (matches.clone(), matches.clone());
    let keys = kit::Keys::new(
        matches.rows.len(),
        5,
        |root: &mut SplatRoot| &mut root.pages.canvas.search().keys,
        move |root, row, _, cx| {
            pick(root, &picked, row);
            cx.notify();
        },
    )
    .indexed(move |_| paths.clone());
    // Only one good match is chosen before the DM presses Down.
    let clear = matches.rows.unique(&index);
    if changed {
        keys.suggest(root, clear.then_some(0), true);
    }
    let prompt = if adding {
        "Find or create a note"
    } else {
        "Find a World note"
    };
    let field = kit::TextField::search_for(
        "canvas-find",
        words.clone(),
        prompt,
        format!("{prompt}…"),
        cx,
        |root: &mut SplatRoot, words| root.pages.canvas.search().set(words.to_owned()),
    )
    .focus(focus)
    .on_escape(kit::on_act(cx, super::cancel));
    let host = filters::Host::Canvas;
    let field = filters::search(host, field, Some(&keys), width, window, cx);
    let create = creation_actions(root, &index, window, cx);
    let hint = if !matches.rows.is_empty() {
        (!name.is_empty() && !clear).then(|| "Press Down to choose, then Enter.".to_owned())
    } else if !words.trim().is_empty() {
        Some(match create {
            Some(_) => "No matches. Create a note above.".to_owned(),
            None => filters::empty(&words, Some(&index), "notes"),
        })
    } else if adding {
        Some("Type a name to create your first note.".to_owned())
    } else {
        Some("No World notes to reconnect. Restore the note or create one first.".to_owned())
    };
    let content = kit::v_flex()
        .size_full()
        .gap(S)
        .child(field)
        .children(create)
        .children(hint.map(kit::secondary_text));
    if matches.rows.is_empty() {
        return content.into_any_element();
    }
    let rows = keys.clone();
    let list = keys.fill(
        "canvas-find-results",
        "World notes",
        root,
        cx.processor(move |root, range: std::ops::Range<usize>, _, cx| {
            let active = rows.active(root);
            let mut drawn = Vec::new();
            for row in range {
                let item = &index.items[matches.rows.at(row)];
                let found = found_row(root, item, row, &name, active == Some(row));
                drawn.push(found.bind(&rows, row, cx.weak_entity()));
            }
            drawn
        }),
        cx,
    );
    content
        .child(div().flex_1().min_h_0().child(list))
        .into_any_element()
}

fn found_row(
    root: &SplatRoot,
    item: &crate::lookup::Item,
    row: usize,
    name: &str,
    selected: bool,
) -> kit::Row {
    let entry = &item.entry;
    let placed = super::board(root).filter(|_| root.pages.canvas.adding());
    let placed = placed.is_some_and(|board| board.placement(&entry.path, entry.id).is_some());
    let kind = super::note::type_name(item);
    let label = match item.matched_alias(name) {
        Some(alias) => format!("{} · {alias}", entry.name),
        None => entry.name.clone(),
    };
    let words = [Some(label.clone()), kind.clone(), Some(entry.path.clone())];
    let words = words
        .into_iter()
        .flatten()
        .chain(placed.then(|| "On canvas".to_owned()));
    let words = words.collect::<Vec<_>>().join(" · ");
    let kind = kind.map(|kind| {
        let kind = kit::secondary_text(format!("{kind} ·"));
        kind.max_w(gpui::relative(0.5)).truncate().flex_none()
    });
    let path = kit::text::path_line(Type::Small, colors().muted, entry.path.clone())
        .min_w_0()
        .id(("canvas-found-path", row))
        .with_tooltip(entry.path.clone());
    let title = kit::h_flex()
        .min_w_0()
        .gap(XS)
        .child(kit::list::title(label, selected, &[]).flex_1().min_w_0())
        .children(placed.then(|| kit::secondary_text("On canvas").flex_none()));
    let detail = kit::h_flex().gap(XS).min_w_0().children(kind).child(path);
    kit::Row::new(("canvas-found", row), words)
        .height(Density::Glance.row() + S)
        .selected(selected)
        .child(kit::list::two_lines(title, detail))
}

/// Create the note that the search names. A filter is never a name.
fn creation_actions(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let title = creation_title(root)?;
    let state = root.pages.canvas.search();
    let query = state.query.revision();
    let path = world::new_entry_path(Some(index), &title, &WorldType::NONE);
    let make = move |root: &mut SplatRoot,
                     kind: WorldType,
                     window: &mut Window,
                     cx: &mut Context<SplatRoot>| {
        if root.pages.canvas.search().query.revision() != query {
            return kit::Answer::Took;
        }
        match create(root, &kind, window, cx) {
            Ok(()) => kit::Answer::Took,
            Err(why) => {
                super::error(root, why.clone());
                kit::Answer::Refused(why.into())
            }
        }
    };
    let place = super::super::world::reader::creation_place(
        "canvas-new-place",
        state.place.as_ref(),
        index,
        cx,
        move |root, place| {
            let state = root.pages.canvas.search();
            if state.query.revision() == query {
                state.place = place;
            }
        },
    );
    let plain = kit::Button::quiet("canvas-create-note", "Create note")
        .density(Density::Read)
        .blocked(world::entry_path_problem(index, &path))
        .on_click(cx.listener(move |root, _, window, cx| {
            make(root, WorldType::NONE, window, cx);
            cx.notify();
        }));
    let action = kit::world_type::Action::Create {
        index,
        name: &title,
        plain: false,
    };
    let types = kit::world_type::menu_for("canvas-types", action, window, cx, make);
    let row = kit::wrapping_row()
        .gap_x(S)
        .gap_y(XS)
        .child(kit::button::flush_line([plain]))
        .child(types);
    Some(
        kit::v_flex()
            .gap(XS)
            .child(row)
            .children(place)
            .into_any_element(),
    )
}

fn creation_title(root: &mut SplatRoot) -> Option<String> {
    let state = &mut root.pages.canvas;
    let title = state
        .adding()
        .then(|| state.search().query.trim().to_owned())?;
    (!title.is_empty() && !Query::parse(&title).filtered()).then_some(title)
}

fn create(
    root: &mut SplatRoot,
    kind: &WorldType,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Result<(), String> {
    let Some((campaign, index)) = super::super::world::world(root) else {
        return Ok(());
    };
    let Some(name) = creation_title(root) else {
        return Ok(());
    };
    let Mode::Search(placement @ Placement::Add(_), _) = &root.pages.canvas.mode else {
        return Ok(());
    };
    let placement = placement.clone();
    let place = root.pages.canvas.search().place.as_ref();
    let made = world::create_placed(&campaign, Some(&index), place, &name, kind, "")?;
    let changed = crate::lookup::Changed::note(campaign.id, &made.relative);
    root.app.lookup.files_written(changed);
    root.app.lookup.files_changed = true;
    window.focus(&root.focus, cx);
    let typed = (!kind.is_none()).then_some(made.id);
    let card = match super::put(root, &made.relative, typed, placement) {
        Ok((id, card)) => {
            root.pages.canvas.search().placed();
            super::choose_card(root, &id);
            root.pages.canvas.mode = Mode::Editing(super::note::State::New);
            card
        }
        Err(why) => {
            let file = &made.relative;
            super::error(
                root,
                format!("Created {file}. Could not add its card. {why}"),
            );
            None
        }
    };
    let card = card.map(world::creation::SavedCard::Canvas);
    root.app.world_page.creations.record(&campaign, made, card);
    Ok(())
}

/// The result of the selected note's creation, as World and Lookup show it.
pub(super) fn creation(
    root: &mut SplatRoot,
    id: &str,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let (Some(index), Some(at)) = (root.app.lookup.index(), super::resolved(root, id)) else {
        return Vec::new();
    };
    let (frame, mut messages) = (PaneFrame::new(), Messages::new());
    let reader = &root.app.lookup.reader;
    let creations = &mut root.app.world_page.creations;
    creations.messages(&frame, &mut messages, &index.items[at], &index, reader);
    let press = kit::messages::handler(cx, |root, press, _, cx| {
        if let world::FooterAct::UndoCreation(id) = press.id {
            root.undo_creation(id, press.ticket, cx);
        }
    });
    kit::messages::lines("canvas-creation", scope, messages.into_plain(), press)
}

/// Put a link to the note in the session draft, if both still are what the DM saw.
pub(super) fn insert_link(
    root: &SplatRoot,
    id: &str,
    cx: &Context<SplatRoot>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let key = |root: &SplatRoot, id: &str| {
        let index = root.app.lookup.index()?;
        let entry = &index.items[super::resolved(root, id)?].entry;
        Some(kit::NoteKey::File {
            id: entry.id,
            path: entry.path.clone().into(),
        })
    };
    let host = cx.weak_entity();
    let (card, target) = (id.to_owned(), key(root, id));
    let session = root.app.sessions.gv_selected();
    let revision = root
        .app
        .sessions
        .gv_note_snapshot()
        .map(|note| note.revision);
    move |_, window, cx| {
        // The editor's own callback borrows the root: end this borrow before the insert.
        let Some(host) = host.upgrade() else { return };
        let root = host.read(cx);
        let sessions = &root.app.sessions;
        let editor = visible_editor(root).filter(|editor| {
            super::beside_draft(root)
                && sessions.gv_selected() == session
                && revision.is_some()
                && editor.read(cx).revision == revision
                && sessions.gv_note_snapshot().map(|note| note.revision) == revision
                && key(root, &card) == target
        });
        let result = match (editor, &target) {
            (Some(editor), Some(target)) => editor
                .insert_link(target, window, cx)
                .map(|()| editor.focus(window, cx)),
            _ => Err("The note or session changed. Choose the link again.".into()),
        };
        host.update(cx, |root, cx| {
            root.pages.canvas.error = result.err();
            cx.notify();
        });
    }
}
