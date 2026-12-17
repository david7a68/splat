//! The notebook's two title pickers and its read-only left page. Navigating
//! the reference does not change the session. Open switches to that note for editing.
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
    search: Option<(Owner, kit::FindHandle)>,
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
    query: String,
    excerpts: Vec<std::cell::OnceCell<Option<String>>>,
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
            query: words.to_owned(),
            excerpts: vec![std::cell::OnceCell::new(); rows.as_ref().map_or(0, Vec::len)],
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
                let excerpt = found.excerpts.get(row).and_then(|slot| {
                    slot.get_or_init(|| sessions.gv_excerpt(note, &found.query))
                        .as_ref()
                });
                let path = self.titles.twin_path(sessions, note);
                use kit::picker::Detail;
                let detail = match (excerpt, path) {
                    (Some(hit), Some(path)) => {
                        Some(Detail::Words(format!("{hit} · {path}").into()))
                    }
                    (Some(hit), None) => Some(Detail::Words(hit.clone().into())),
                    (None, Some(path)) => Some(Detail::Path(path.into())),
                    (None, None) => {
                        (!note.date.is_empty()).then(|| Detail::Words(note.date.clone().into()))
                    }
                };
                Some(kit::PickerRow {
                    key: note.id,
                    words: super::header::label(note).into(),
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

pub(super) fn showing(root: &mut SplatRoot, id: Uuid) -> bool {
    page(root).is_some_and(|page| root.app.sessions.gv_notes()[page.place].id == id)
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
        .choices_width(crate::gui::theme::READER_MEASURE)
        .search_name("Find a session to compare")
        .shortcut("Ctrl+Shift+P")
        .one_line()
        .on_search_pick(move |root, pick, query, window, cx| {
            if let kit::Pick::Row(id) = pick {
                let state = &mut root.pages.sessions.comparison;
                state.chosen.insert(owner, id);
                if let Some(term) = root.app.sessions.gv_body_term(id, query) {
                    let find = kit::FindHandle::default();
                    find.excerpt(&term, 0, window, cx);
                    state.search = Some(((owner.0, id), find));
                }
            }
            kit::Answer::Took
        });
    let id = note.id;
    let compared = sessions.gv_compare(note, &mut root.pages.sessions.comparison.body);
    let shown = compared.clone();
    let navigation = kit::h_flex()
        .flex_none()
        .child(
            kit::IconButton::new("comparison-older", icons::PREVIOUS, "Older session")
                .hint("Older session (Alt+Page Up)")
                .blocked(older.is_none().then_some("This is the oldest session."))
                .on_click(kit::clicked(cx, |root| step(root, true))),
        )
        .child(
            kit::IconButton::new("comparison-newer", icons::NEXT, "Newer session")
                .hint("Newer session (Alt+Page Down)")
                .blocked(newer.is_none().then_some("This is the newest session."))
                .on_click(kit::clicked(cx, |root| step(root, false))),
        );
    let header = kit::v_flex()
        .child(
            kit::h_flex()
                .gap(crate::gui::theme::XS)
                .child(div().flex_1().min_w_0().child(title))
                .child(navigation),
        )
        .child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Read only").flex_none())
                .child(
                    kit::Button::quiet("comparison-open", "Open")
                        .density(crate::gui::theme::Density::Read)
                        .name("Open compared session")
                        .hint(format!("Open {} to edit", note.label()))
                        .blocked(sessions.gv_locked().then_some(super::SWITCH_BLOCKED))
                        .on_click(kit::clicked(cx, move |root| {
                            if root.app.campaigns.active_id() == owner.0
                                && root.app.sessions.gv_selected() == Some(owner.1)
                                && showing(root, id)
                            {
                                let at = root
                                    .pages
                                    .sessions
                                    .comparison
                                    .search
                                    .as_ref()
                                    .filter(|(target, _)| *target == (owner.0, id))
                                    .and_then(|(_, find)| find.current_source());
                                super::choose_draft(root, id);
                                let sessions = &mut root.app.sessions;
                                if let Some(at) = at
                                    && sessions.gv_selected() == Some(id)
                                    && let Some(now) = sessions.gv_note_snapshot()
                                    && shown.as_deref() == Some(now.words.as_ref())
                                {
                                    sessions.gv_show_in_note(at);
                                }
                            }
                        })),
                ),
        );
    let state = &mut root.pages.sessions.comparison;
    let target = (owner.0, note.id);
    let scroll = state.scrolls.entry(target).or_default().clone();
    let (_, find) = match &mut state.search {
        Some(entry) if entry.0 == target => entry,
        search => search.insert((target, kit::FindHandle::default())),
    };
    let body = match compared {
        Some(text) if text.is_empty() => {
            kit::secondary_text("Nothing written yet.").into_any_element()
        }
        Some(text) => {
            let file = super::note::document(&root.app.campaigns, &note.path);
            kit::markdown::Markdown::new(
                ElementId::Name(format!("comparison-{}", note.id).into()),
                text,
            )
            .read_note()
            .full_width()
            .document(file)
            .jump_in(&scroll)
            .find(find)
            .on_note(kit::on_edit(cx, |root, to| {
                root.app.sessions.gv_open_destination(to)
            }))
            .into_any_element()
        }
        None => kit::Message::new(
            kit::Tone::Error,
            format!(
                "Splat could not read {}. The file changed or is unavailable.",
                note.label()
            ),
        )
        .action(
            kit::Button::secondary("retry-comparison", "Try again").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.sessions.refresh();
                    root.pages.sessions.comparison.body = Comparison::default();
                },
            )),
        )
        .into_any_element(),
    };
    // Pane owns the scroll keys when the text overflows. The shared Find
    // region also follows a press on a short page with no focusable links.
    let reader = kit::Pane::new("last-time-reader")
        .flush()
        .scroll(&scroll)
        .child(body);
    let column = kit::v_flex()
        .size_full()
        .gap(S)
        .relative()
        .key_context("ComparedSession")
        .on_action(find.on_find())
        .child(find.region())
        .child(header)
        .child(div().flex_1().min_h_0().child(reader))
        .children(find.is_open().then(|| {
            kit::FindBar::new("compare-find", find)
                .stacked(true)
                .placeholder("Find in compared session")
        }));
    kit::layer::scroll_room(column, gpui::px(0.)).into_any_element()
}
