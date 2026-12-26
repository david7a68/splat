//! The notebook's two title pickers and its read-only left page. Navigating
//! the reference does not change the session. Open switches to that note for editing.
//! The form of a new session has the same page beside it, from the newest session on.
use crate::design::memo::Revision;
use crate::gui::{
    SplatRoot, icons, kit,
    theme::{self, S},
};
use crate::sessions::Note;
use crate::sessions::page::ListModel;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    Styled, div,
};
use splat_content_ui::note_template::Date;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};
use uuid::Uuid;

type Owner = (Option<Uuid>, Uuid);

/// The form of a new session has no note yet.
const NEW: Uuid = Uuid::nil();

/// The session picker names the months from this count of sessions on.
const MONTHS_FROM: usize = 12;

#[derive(Default)]
pub(super) struct State {
    chosen: HashMap<Owner, Uuid>,
    scrolls: HashMap<Owner, ScrollHandle>,
    search: HashMap<Owner, kit::FindHandle>,
}

pub(super) struct Choices {
    twins: Arc<HashSet<Uuid>>,
    skip: Option<Uuid>,
    of: Revision,
}

pub(super) fn choices(root: &mut SplatRoot, skip: Option<Uuid>) -> Choices {
    Choices {
        twins: root.app.sessions.twins(),
        skip,
        of: root.app.sessions.gv_notes_revision(),
    }
}

impl kit::PickerSource<SplatRoot> for Choices {
    type Key = Uuid;
    type Matches = ListModel;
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

    fn find(&self, root: &SplatRoot, words: &str) -> ListModel {
        if self.revision(root).is_none() {
            return ListModel::default();
        }
        let sessions = &root.app.sessions;
        let found = sessions.list_of(words, self.twins.clone());
        match self.skip.and_then(|id| sessions.place_of(id)) {
            Some(skip) => found.without(skip),
            None => found,
        }
    }

    fn count(&self, found: &ListModel) -> usize {
        found.rows.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &ListModel,
        range: Range<usize>,
    ) -> Vec<kit::PickerRow<Uuid>> {
        let sessions = &root.app.sessions;
        range
            .filter_map(|row| {
                let note = sessions.gv_notes().get(*found.rows.get(row)?)?;
                let (path, excerpt) = sessions.list_facts(found, row);
                use kit::picker::Detail;
                let detail = match (excerpt, path) {
                    (Some(hit), Some(path)) => {
                        Some(Detail::Words(format!("{hit} · {path}").into()))
                    }
                    (Some(hit), None) => Some(Detail::Words(hit.into())),
                    (None, path) => path.map(|path| Detail::Path(path.into())),
                };
                Some(kit::PickerRow {
                    key: note.id,
                    words: note.label().into(),
                    detail,
                })
            })
            .collect()
    }

    fn sides(&self, root: &SplatRoot, found: &ListModel, row: usize) -> kit::picker::Sides {
        let sessions = &root.app.sessions;
        let note = |row: usize| sessions.gv_notes().get(*found.rows.get(row)?);
        let Some(own) = note(row) else {
            return kit::picker::Sides::default();
        };
        let month = |note: &Note| Date::parse(&note.date).map(Date::month);
        // The count of all sessions decides, so that a search moves no row to the side.
        let months = self.skip.is_none()
            && !matches!(super::content(sessions), super::Content::New)
            && sessions.gv_notes().len() >= MONTHS_FROM;
        let group = months.then(|| {
            let above = row.checked_sub(1).and_then(note).map(month);
            let own = month(own);
            let starts = above.as_ref() != Some(&own);
            let label = starts.then(|| own.unwrap_or_else(|| "No date".to_owned()));
            label.unwrap_or_default().into()
        });
        let stage = sessions.row_stage(own.id, &root.app.timeline);
        let stage = stage.map(|stage| stage.word().into());
        let date = (!own.date.is_empty()).then(|| own.date.clone().into());
        kit::picker::Sides {
            group,
            facts: stage.into_iter().chain(date).collect(),
        }
    }

    fn position(&self, root: &SplatRoot, found: &ListModel, key: &Uuid) -> Option<usize> {
        let place = root.app.sessions.place_of(*key)?;
        found.row_of(place)
    }
}

pub(super) fn available(root: &SplatRoot) -> bool {
    let sessions = &root.app.sessions;
    match super::content(sessions) {
        super::Content::New => !sessions.gv_notes().is_empty(),
        _ => sessions.gv_notes().len() > 1 && sessions.gv_selected().is_some(),
    }
}

/// The next form starts at the newest session again.
pub(super) fn form_closed(root: &mut SplatRoot) {
    let owner = (root.app.campaigns.active_id(), NEW);
    root.pages.sessions.comparison.chosen.remove(&owner);
}

struct Page {
    owner: Owner,
    place: usize,
    older: Option<Uuid>,
    newer: Option<Uuid>,
}

fn page(root: &mut SplatRoot) -> Option<Page> {
    let sessions = &root.app.sessions;
    let (of, draft) = match super::content(sessions) {
        super::Content::New => (NEW, None),
        _ => {
            let id = sessions.gv_selected()?;
            (id, Some(sessions.place_of(id)?))
        }
    };
    let owner = (root.app.campaigns.active_id(), of);
    let notes = sessions.gv_notes();
    let next = draft.map_or(0, |draft| draft + 1);
    let place = root
        .pages
        .sessions
        .comparison
        .chosen
        .get(&owner)
        .and_then(|id| sessions.place_of(*id))
        .filter(|at| Some(*at) != draft)
        .or_else(|| (next < notes.len()).then_some(next))
        .or_else(|| draft?.checked_sub(1))?;
    let older = place + 1 + usize::from(Some(place + 1) == draft);
    let newer = place.checked_sub(1 + usize::from(draft.is_some() && place == next));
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

/// Where the words start after a first heading that repeats the name in the picker.
fn after_name(note: &Note, text: &str) -> usize {
    let start = text.len() - text.trim_start().len();
    let line = text[start..].lines().next().unwrap_or_default();
    let heading = line.strip_prefix("# ").map(str::trim);
    let named = heading.is_some_and(|name| name == note.title.trim() || name == note.label());
    if named { start + line.len() } else { 0 }
}

pub(super) fn step(root: &mut SplatRoot, older: bool) {
    if let Some(page) = page(root)
        && let Some(id) = if older { page.older } else { page.newer }
    {
        root.pages.sessions.comparison.chosen.insert(page.owner, id);
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    room: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(Page {
        owner,
        place,
        older,
        newer,
    }) = page(root)
    else {
        return div().into_any_element();
    };
    let source = choices(root, Some(owner.1).filter(|id| *id != NEW));
    let sessions = &root.app.sessions;
    let note = &sessions.gv_notes()[place];
    let picker = kit::Picker::new("comparison-session", "Comparison session", source, cx)
        .chosen(note.label(), Some(note.id));
    let picker = if room < theme::PANEL_MIN_WIDTH + theme::L * 2. {
        picker.stacked_rows(theme::READER_MEASURE)
    } else {
        picker.wide_rows(theme::READER_MEASURE)
    };
    let title = picker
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
                    state.search.insert((owner.0, id), find);
                }
            }
            kit::Answer::Took
        });
    let id = note.id;
    let compared = sessions.gv_compare(note);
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
                        .blocked(super::locked(root))
                        .on_click(kit::clicked(cx, move |root| {
                            if page(root).is_some_and(|page| page.owner == owner)
                                && showing(root, id)
                            {
                                let search = &root.pages.sessions.comparison.search;
                                let find = search.get(&(owner.0, id));
                                let at = find.and_then(kit::FindHandle::current_source);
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
    let find = state.search.entry(target).or_default();
    let start = compared.as_ref().map_or(0, |text| after_name(note, text));
    let body = match compared {
        Some(text) if text[start..].trim().is_empty() => {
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
            .start(start)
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
            kit::Button::secondary("retry-comparison", "Try again")
                .on_click(kit::clicked(cx, |root| root.app.sessions.refresh())),
        )
        .into_any_element(),
    };
    let reader = kit::Pane::new("last-time-reader")
        .scroll(&scroll)
        .child(body);
    let column = kit::v_flex()
        .size_full()
        .gap(S)
        .relative()
        .on_action(find.on_find())
        .child(find.region())
        .child(header)
        .child(div().flex_1().min_h_0().child(reader))
        .children(find.is_open().then(|| {
            let bar =
                kit::FindBar::new("compare-find", find).placeholder("Find in compared session");
            div()
                .relative()
                .child(kit::results::keep_clear())
                .child(bar)
        }));
    kit::layer::scroll_room(column, gpui::px(0.)).into_any_element()
}
