//! The search that finds or creates the World note of a card, and Insert link.
use super::{Mode, Placement};
use crate::design::memo::{Revised, Revision};
use crate::gui::pages::filters;
use crate::gui::pages::sessions::note::visible_editor;
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::lookup::{
    ContentIndex, EntryRows, IndexRead,
    filters::{Op, Query},
};
use crate::world::{self, WorldType};
use gpui::{
    AnyElement, App, ClickEvent, Context, IntoElement, ParentElement, Pixels, Styled, Window, div,
};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct State {
    query: Revised<String>,
    pub(super) place: Option<world::SuggestedPlace>,
    pub(super) refusal: Option<world::CreateError>,
    keys: kit::KeyList,
    matches: Option<Rc<Matches>>,
    shown: bool,
}

impl State {
    pub(super) fn set(&mut self, words: String) {
        self.query.set(words);
        self.refusal = None;
        self.keys.reset();
    }

    #[cfg(test)]
    pub(super) fn words(&self) -> &str {
        &self.query
    }

    pub(super) fn refocus(&mut self) {
        self.shown = false;
    }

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
    rows: EntryRows,
    /// The entry of the starting card stays visible but cannot be a destination.
    origin: Option<usize>,
    unique_first: bool,
}

impl Matches {
    fn destination(&self, row: usize) -> Option<usize> {
        self.rows.get(row).filter(|at| Some(*at) != self.origin)
    }
}

impl kit::RowIds for Matches {
    fn id(&self, row: usize) -> Option<gpui::SharedString> {
        let at = self.destination(row)?;
        Some(self.index.items[at].entry.path.clone().into())
    }

    fn row_of(&self, path: &str) -> Option<usize> {
        let campaign = self.index.campaign.as_ref()?.id;
        let at = self.index.campaign_file(campaign, path)?;
        self.rows
            .row_of(at)
            .filter(|&row| self.destination(row).is_some())
    }
}

/// Put the note of a row on the canvas, if it still is that note.
fn pick(root: &mut SplatRoot, matches: &Matches, row: usize, window: &Window) {
    let state = &mut root.pages.canvas;
    let Mode::Search(placement) = &state.mode else {
        return;
    };
    let placement = placement.clone();
    if matches!(root.app.lookup.index_read(), IndexRead::Reading)
        || state.search().query.revision() != matches.query
    {
        return;
    }
    if let Some(from) = placement.pull()
        && let Err(why) = from.check(root)
    {
        return super::error(root, why);
    }
    // The rows are of this read, so their notes are still the same.
    let index = &matches.index;
    let same = super::super::world::world(root).is_some_and(|(_, now)| {
        now.campaign == index.campaign && now.generation() == index.generation()
    });
    let Some(at) = matches.destination(row) else {
        return;
    };
    let item = &index.items[at];
    if !same {
        super::error(root, "The note changed. Choose it again.".into());
    } else if index.duplicate_copies(item).is_some() {
        super::error(root, super::shared_id(&item.entry.path));
    } else {
        super::place_note(root, item, Some(placement), window);
    }
}

/// Open a text card at the end of the arrow, with the words of the search. A filter stays there.
fn write_card(root: &mut SplatRoot, window: &Window) {
    let state = &mut root.pages.canvas;
    let Mode::Search(Placement::Add {
        site,
        from: Some(from),
    }) = &state.mode
    else {
        return;
    };
    let (site, from) = (site.clone(), from.clone());
    // Another program can have put a card at this place.
    if let Err(why) = from.check(root) {
        return super::error(root, why);
    }
    let state = &mut root.pages.canvas;
    let words = Query::parse(&state.search().query).text.trim().to_owned();
    state.search().placed();
    state.link_text(site, from.start(), words, window);
}

const SEARCH: &str = "canvas-find";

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
    let from = match &root.pages.canvas.mode {
        Mode::Search(at) => at.pull().map(|pull| pull.start().0.to_owned()),
        _ => None,
    };
    let origin = from.as_ref().and_then(|id| {
        let at = super::resolved(root, id)?;
        let entry = &index.items[at].entry;
        let card = super::board(root)?.placement(&entry.path, entry.id)?;
        (card.id == *id).then_some(at)
    });
    let linked = from.map(|id| {
        super::controls::index_cards(root);
        super::controls::card_name(root, &id)
    });
    let state = root.pages.canvas.search();
    let focus = !std::mem::replace(&mut state.shown, true);
    let words = state.query.as_str().to_owned();
    let name = Query::parse(&words).text.to_lowercase();
    let query = state.query.revision();
    let old = state.matches.take();
    if old.as_ref().is_some_and(|old| old.origin != origin) {
        state.keys.reset();
    }
    let old = old.filter(|old| {
        old.query == query && old.index.generation() == index.generation() && old.origin == origin
    });
    let changed = old.is_none();
    if changed && !root.app.lookup.updating_index() {
        world::CreateError::follow(&mut state.refusal, &index);
    }
    let matches = old.unwrap_or_else(|| {
        let rows = index.world_files(&words);
        Rc::new(Matches {
            index: index.clone(),
            query,
            origin,
            unique_first: rows.get(0) != origin
                && index.unique_first(rows.positions(), name.trim()),
            rows,
        })
    });
    state.matches = Some(matches.clone());
    let (picked, paths) = (matches.clone(), matches.clone());
    let keys = kit::Keys::new(
        matches.rows.len(),
        5,
        |root: &mut SplatRoot| &mut root.pages.canvas.search().keys,
        move |_| paths.clone(),
        move |root, row, window, cx| {
            pick(root, &picked, row, window);
            cx.notify();
            true
        },
    );
    if changed {
        keys.suggest(root, matches.unique_first.then_some(0), true);
    }
    let prompt = if adding {
        "Find or create a note"
    } else {
        "Find a World note"
    };
    let mut field = kit::TextField::search_for(
        SEARCH,
        words.clone(),
        linked.as_ref().map_or_else(
            || prompt.to_owned(),
            |from| format!("{prompt} to link from {from}"),
        ),
        format!("{prompt}…"),
        cx,
        |root: &mut SplatRoot, words| root.pages.canvas.search().set(words.to_owned()),
    )
    .focus(focus);
    let empty = matches.rows.is_empty();
    let create = if let Some(title) = creation_title(root) {
        let path = world::new_entry_path(Some(&index), &title, &WorldType::NONE);
        let problem = world::entry_path_problem(&index, &path);
        // Only a current index can tell us that Enter has no match to place.
        if empty && problem.is_none() && matches!(root.app.lookup.index_read(), IndexRead::Current)
        {
            let generation = index.generation();
            field = field.on_enter(kit::on_window_act(cx, move |root, window, cx| {
                if matches!(root.app.lookup.index_read(), IndexRead::Current) {
                    make(root, query, generation, &WorldType::NONE, window, cx);
                }
                cx.notify();
            }));
        }
        let actions = creation_actions(root, &index, &title, problem.clone(), window, cx);
        Some((actions, problem))
    } else {
        None
    };
    let host = filters::Host::Canvas;
    let only_origin = matches.rows.len() == 1 && matches.rows.get(0) == origin;
    let keyed = (!empty && !only_origin).then_some(&keys);
    let field = filters::search(host, &Op::ALL, field, keyed, width, window, cx);
    let hint = if matches!(root.app.lookup.index_read(), IndexRead::Reading) {
        Some("Reading notes…".to_owned())
    } else if only_origin {
        Some("Choose another note or add a text card.".to_owned())
    } else if !empty {
        (!name.is_empty() && !matches.unique_first)
            .then(|| "Press Down to choose, then Enter.".to_owned())
    } else if let IndexRead::Failed(why) = root.app.lookup.index_read() {
        Some(format!("Splat could not read the newest files. {why}"))
    } else if !words.trim().is_empty() {
        match &create {
            Some((_, Some(why))) => Some(why.clone()),
            Some((_, None)) => Some(format!("Press Enter to create “{}”.", words.trim())),
            None => filters::next_step(&words, Some(&index)).map(str::to_owned),
        }
    } else if adding {
        Some("Type a name to create your first note.".to_owned())
    } else {
        Some("No World notes to reconnect. Restore the note or create one first.".to_owned())
    };
    let text = linked.map(|from| {
        let text = kit::Button::quiet("canvas-text-card", "Text card").density(Density::Read);
        let action =
            kit::button::flush_line([text.on_click(cx.listener(|root, _, window, cx| {
                write_card(root, window);
                cx.notify();
            }))]);
        let source =
            kit::text::one_line(Type::Small, colors().muted, format!("From {from}")).min_w_0();
        kit::h_flex().gap(S).child(action.flex_none()).child(source)
    });
    let content = kit::pane_step::form(Default::default(), kit::on_act(cx, super::cancel))
        .size_full()
        .gap(S)
        .child(field)
        .children(text)
        .children(create.map(|(actions, _)| actions))
        .children(hint.clone().map(kit::secondary_text));
    if matches.rows.is_empty() {
        let none = hint.is_none();
        let none = none.then(|| kit::NoMatches::new(SEARCH, "notes", &words));
        return content.children(none).into_any_element();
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
                let Some(at) = matches.rows.get(row) else {
                    continue;
                };
                let item = &index.items[at];
                let start = matches.origin == Some(at);
                let found = found_row(root, item, &name, active == Some(row), start);
                drawn.push(if start {
                    kit::list::Item::heading(found.listed(rows.listed()))
                } else {
                    found.bind(&rows, row, cx.weak_entity()).into()
                });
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
    name: &str,
    selected: bool,
    start: bool,
) -> kit::Row {
    let entry = &item.entry;
    let placed = super::board(root).filter(|_| root.pages.canvas.adding());
    let status = if start {
        Some("Starting card")
    } else {
        placed
            .and_then(|board| board.placement(&entry.path, entry.id))
            .map(|_| "On canvas")
    };
    let kind = super::note::type_name(item);
    let label = match item.matched_alias(name) {
        Some(alias) => format!("{} · {alias}", entry.name),
        None => entry.name.clone(),
    };
    let words = [Some(label.clone()), kind.clone(), Some(entry.path.clone())];
    let words = words.into_iter().flatten().chain(status.map(str::to_owned));
    let words = words.collect::<Vec<_>>().join(" · ");
    let kind = kind.map(|kind| {
        let kind = kit::secondary_text(format!("{kind} ·"));
        kind.max_w(gpui::relative(0.5)).truncate().flex_none()
    });
    let path = kit::text::path_line(Type::Small, colors().muted, entry.path.clone()).min_w_0();
    let title = kit::h_flex()
        .min_w_0()
        .gap(XS)
        .child(kit::list::title(label, selected, &[]).flex_1().min_w_0())
        .children(status.map(|words| kit::secondary_text(words).flex_none()));
    let detail = kit::h_flex().gap(XS).min_w_0().children(kind).child(path);
    let id = format!("canvas-found-{}", entry.path);
    kit::Row::new(gpui::ElementId::Name(id.into()), words)
        .height(Density::Glance.row() + S)
        .selected(selected)
        .child(kit::list::two_lines(title, detail))
}

fn make(
    root: &mut SplatRoot,
    query: Revision,
    generation: u64,
    kind: &WorldType,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Answer {
    if matches!(root.app.lookup.index_read(), IndexRead::Reading)
        || root
            .app
            .lookup
            .index()
            .is_none_or(|now| now.generation() != generation)
        || root.pages.canvas.search().query.revision() != query
    {
        return kit::Answer::Took;
    }
    root.pages.canvas.search().refusal = None;
    match create(root, kind, window, cx) {
        Ok(()) => kit::Answer::Took,
        Err(error @ world::CreateError::Template(..)) => {
            // The type menu closed. Keep its reason with this search.
            root.pages.canvas.search().refusal = Some(error);
            kit::Answer::Deferred
        }
        Err(world::CreateError::Other(why)) => {
            super::error(root, why.clone());
            kit::Answer::Refused(why.into())
        }
    }
}

fn creation_actions(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    title: &str,
    problem: Option<String>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = root.pages.canvas.search();
    let query = state.query.revision();
    let generation = index.generation();
    let place = super::super::world::reader::creation_place(
        "canvas-new-place",
        state.place.as_ref(),
        index,
        cx,
        move |root, place| {
            let state = root.pages.canvas.search();
            if state.query.revision() == query {
                state.place = place;
                state.refusal = None;
            }
        },
    );
    let plain = kit::Button::quiet("canvas-create-note", "Create note")
        .density(Density::Read)
        .blocked(problem)
        .on_click(cx.listener(move |root, _, window, cx| {
            make(root, query, generation, &WorldType::NONE, window, cx);
            cx.notify();
        }));
    let action = kit::world_type::Action::Create {
        index,
        name: title,
        plain: false,
    };
    let types = kit::world_type::menu_for(
        "canvas-types",
        action,
        window,
        cx,
        move |root, kind, window, cx| make(root, query, generation, &kind, window, cx),
    );
    let row = kit::wrapping_row()
        .gap_x(S)
        .gap_y(XS)
        .child(kit::button::flush_line([plain]))
        .child(types);
    kit::v_flex()
        .gap(XS)
        .child(row)
        .children(place)
        .into_any_element()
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
) -> Result<(), world::CreateError> {
    let Some((campaign, index)) = super::super::world::world(root) else {
        return Ok(());
    };
    let Some(name) = creation_title(root) else {
        return Ok(());
    };
    let Mode::Search(placement @ Placement::Add { .. }) = &root.pages.canvas.mode else {
        return Ok(());
    };
    let placement = placement.clone();
    if let Some(from) = placement.pull() {
        from.check(root)?;
    }
    let failed = matches!(root.app.lookup.index_read(), IndexRead::Failed(_));
    super::board(root)
        .ok_or("Open a canvas first.")?
        .checked_path(failed)?;
    let place = root.pages.canvas.search().place.as_ref();
    let made = world::create_placed(&campaign, Some(&index), place, &name, kind, "");
    let made = crate::gui::links::note_created(root, campaign.id, made)?;
    if let Some(board) = super::board_focus(root) {
        window.focus(&board, cx);
    }
    let typed = (!kind.is_none()).then_some(made.id);
    let source = if failed {
        crate::canvas::FileCard::CreatedAfterFailedRead(&made)
    } else {
        crate::canvas::FileCard::Path(&made.relative)
    };
    let card = match super::put(
        root,
        source,
        typed,
        placement,
        (&made.name, super::viewport::CARD_HEIGHT),
    ) {
        Ok((id, card)) => {
            root.pages.canvas.search().placed();
            super::choose_card(root, &id);
            root.pages.canvas.viewport().added(&id);
            let created = failed.then(|| made.clone());
            root.pages
                .canvas
                .set_editor(Some(super::note::State::New(created)));
            card.map(|placement| (id, placement))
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
    let (placed, card) = card.unzip();
    let files = &mut root.app.world_page.files;
    files.record(&campaign, made, card.map(world::files::SavedCard::Canvas));
    if let Some(id) = placed
        && let Some(act) = files.acts.newest_first().next()
    {
        root.pages
            .canvas
            .compact(super::Compact::Created(id, act.id));
    }
    Ok(())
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
            (Some(editor), Some(target)) => editor.insert_link(
                target,
                |body, link| {
                    crate::sessions::insert_in_plan(body, &format!("- {link}"))
                        .map_err(|why| crate::sessions::ActFault::from(why).words().to_owned())
                },
                window,
                cx,
            ),
            _ => Err("The note or session changed. Choose the link again.".into()),
        };
        host.update(cx, |root, cx| {
            root.pages.canvas.error = result.err();
            cx.notify();
        });
    }
}
