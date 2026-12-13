//! The notebook's two title pickers and its read-only left page. Navigating
//! this page never selects, opens or starts a session in the campaign.
use crate::design::memo::Revision;
use crate::gui::{SplatRoot, icons, kit, theme::S};
use crate::sessions::page::gpui_facade::{Comparison, Titles};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    Styled, div,
};
use std::{collections::HashMap, ops::Range};
use uuid::Uuid;

type Owner = (Option<Uuid>, Uuid);

#[derive(Default)]
pub(super) struct State {
    /// A deliberate choice belongs to the draft. Otherwise follow its predecessor.
    chosen: HashMap<Owner, Uuid>,
    /// Each reference keeps its own place, also across drafts.
    scrolls: HashMap<Owner, ScrollHandle>,
    body: Comparison,
}

pub(super) struct Choices {
    titles: Titles,
    skip: Option<Uuid>,
    of: Revision,
}

pub(super) fn choices(root: &mut SplatRoot, skip: Option<Uuid>) -> Choices {
    Choices {
        titles: root.app.sessions.gv_titles(),
        skip,
        of: root.app.sessions.gv_notes_revision(),
    }
}

/// Empty search maps rows directly into the session list. A search with
/// words maps only matches. Either can leave out the draft.
#[derive(Default)]
pub(super) struct Matches {
    rows: Option<Vec<usize>>,
    skip: Option<usize>,
    count: usize,
}

impl Matches {
    fn place(&self, row: usize) -> Option<usize> {
        let row = row + usize::from(self.skip.is_some_and(|skip| row >= skip));
        self.rows
            .as_ref()
            .map_or(Some(row), |rows| rows.get(row).copied())
    }

    fn position(&self, place: usize) -> Option<usize> {
        let row = self
            .rows
            .as_ref()
            .map_or(Some(place), |rows| rows.binary_search(&place).ok())?;
        let at = row - usize::from(self.skip.is_some_and(|skip| row > skip));
        (self.skip != Some(row) && at < self.count).then_some(at)
    }
}

impl kit::PickerSource<SplatRoot> for Choices {
    type Key = Uuid;
    type Matches = Matches;
    type Revision = Option<(Revision, u64, Option<Uuid>)>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        let sessions = &root.app.sessions;
        let notes = sessions.gv_notes_revision();
        let current = self.of == notes
            && self
                .skip
                .is_none_or(|id| sessions.gv_selected() == Some(id));
        current.then(|| (notes, sessions.gv_search_revision(), self.skip))
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Matches {
        // A folder change can arrive between drawing a row and pressing it.
        // Wait for the new title index before resolving any more positions.
        if self.revision(root).is_none() {
            return Matches::default();
        }
        let sessions = &root.app.sessions;
        let rows = self.titles.matching(sessions, words);
        let mut found = Matches {
            count: rows.as_ref().map_or(sessions.gv_notes().len(), Vec::len),
            rows,
            skip: None,
        };
        found.skip = self
            .skip
            .and_then(|id| found.position(self.titles.place(id)?));
        found.count -= usize::from(found.skip.is_some());
        found
    }

    fn count(&self, found: &Matches) -> usize {
        found.count
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Matches,
        range: Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let sessions = &root.app.sessions;
        range
            .filter_map(|row| {
                let note = sessions.gv_notes().get(found.place(row)?)?;
                let detail = self
                    .titles
                    .twin_path(sessions, note)
                    .map(|path| kit::picker::Detail::Path(path.into()))
                    .or_else(|| {
                        (!note.date.is_empty())
                            .then(|| kit::picker::Detail::Words(note.date.clone().into()))
                    });
                Some(kit::PickerRow {
                    key: note.id,
                    words: note.label().into(),
                    detail,
                })
            })
            .collect()
    }

    fn position(&self, _: &SplatRoot, found: &Matches, key: &Uuid) -> Option<usize> {
        found.position(self.titles.place(*key)?)
    }
}

pub(super) fn available(root: &SplatRoot) -> bool {
    root.app.sessions.gv_notes().len() > 1 && root.app.sessions.gv_selected().is_some()
}

struct Page {
    owner: Owner,
    place: usize,
    older: Option<Uuid>,
    newer: Option<Uuid>,
}

/// Notes are newest first. Both arrows skip the draft, including when the
/// reference is newer than the draft. A removed choice falls back to its neighbour.
fn page(root: &mut SplatRoot) -> Option<Page> {
    let sessions = &mut root.app.sessions;
    let owner = (root.app.campaigns.active_id(), sessions.gv_selected()?);
    let titles = sessions.gv_titles();
    let draft = titles.place(owner.1)?;
    let notes = sessions.gv_notes();
    let place = root
        .pages
        .sessions
        .comparison
        .chosen
        .get(&owner)
        .and_then(|id| titles.place(*id))
        .filter(|at| *at != draft)
        .or_else(|| (draft + 1 < notes.len()).then_some(draft + 1))
        .or_else(|| draft.checked_sub(1))?;
    let older = place + 1 + usize::from(place + 1 == draft);
    let newer = place.checked_sub(1 + usize::from(place == draft + 1));
    Some(Page {
        owner,
        place,
        older: notes.get(older).map(|n| n.id),
        newer: newer.map(|at| notes[at].id),
    })
}

pub(super) fn step(root: &mut SplatRoot, older: bool) {
    if let Some(page) = page(root)
        && let Some(id) = if older { page.older } else { page.newer }
    {
        root.pages.sessions.comparison.chosen.insert(page.owner, id);
    }
}

pub(super) fn render(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let Some(Page {
        owner,
        place,
        older,
        newer,
    }) = page(root)
    else {
        return div().into_any_element();
    };
    let source = choices(root, Some(owner.1));
    let sessions = &root.app.sessions;
    let note = &sessions.gv_notes()[place];
    let title = kit::Picker::new("comparison-session", "Comparison session", source, cx)
        .chosen(note.label(), Some(note.id))
        .search_name("Find a session to compare")
        .on_pick(move |root, pick, _, _| {
            if let kit::Pick::Row(id) = pick {
                root.pages.sessions.comparison.chosen.insert(owner, id);
            }
            kit::Answer::Took
        });
    let header = kit::h_flex()
        .gap(S)
        .child(div().flex_1().min_w_0().child(title))
        .child(kit::secondary_text("Read only").flex_none())
        .child(
            kit::IconButton::new("comparison-older", icons::PREVIOUS, "Older session")
                .disabled(older.is_none())
                .on_click(kit::clicked(cx, |root| step(root, true))),
        )
        .child(
            kit::IconButton::new("comparison-newer", icons::NEXT, "Newer session")
                .disabled(newer.is_none())
                .on_click(kit::clicked(cx, |root| step(root, false))),
        )
        .child(
            kit::IconButton::new("last-close", icons::CLOSE, "Close previous session")
                .on_click(kit::clicked(cx, super::session::close_previous)),
        );
    let state = &mut root.pages.sessions.comparison;
    let scroll = state.scrolls.entry((owner.0, note.id)).or_default().clone();
    let body = match sessions.gv_compare(note, &mut state.body) {
        Some(text) if text.is_empty() => {
            kit::secondary_text("Nothing written yet.").into_any_element()
        }
        Some(text) => {
            // Lookup indexes a plain note by its path, independent of session_id.
            let file = root.app.campaigns.active_campaign().map(|campaign| {
                let path = crate::world::indexed_path(&campaign.path, &note.path);
                crate::lookup::NoteFile::new(crate::world::note_id(&path), &path)
            });
            kit::markdown::Markdown::new(
                ElementId::Name(format!("comparison-{}", note.id).into()),
                text,
            )
            .read_note()
            .document(file)
            .jump_in(&scroll)
            .on_note(kit::on_edit(cx, |root, to| {
                root.app.sessions.gv_open_destination(to)
            }))
            .into_any_element()
        }
        None => kit::Message::new(
            kit::Tone::Error,
            format!("Cannot read {}.", note.path.display()),
        )
        .into_any_element(),
    };
    let reader = kit::scroll::scroll_column_with("last-time-reader", &scroll, body);
    kit::v_flex()
        .size_full()
        .gap(S)
        .child(header)
        .child(div().flex_1().min_h_0().child(reader))
        .on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if !key.modifiers.modified() && kit::scroll::key_step(&scroll, &key.key, window) {
                cx.stop_propagation();
            }
        })
        .into_any_element()
}
