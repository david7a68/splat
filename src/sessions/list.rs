//! The list of sessions: its search, its order and the state of each row.
use super::*;
use std::{cell::OnceCell, collections::HashMap, collections::HashSet, rc::Rc};

type Twins = Arc<HashSet<Uuid>>;
pub(super) type Key = (design::memo::Revision, u64, String);

/// The sessions that a search finds, in the order of the notes, with what their rows say.
#[derive(Default)]
pub struct ListModel {
    pub rows: Vec<usize>,
    words: String,
    excerpts: Vec<OnceCell<Option<String>>>,
    twins: Twins,
}

impl Sessions {
    pub fn gv_list(&mut self) -> Rc<ListModel> {
        let key = (
            self.notes.revision(),
            self.folder_read.words_revision(),
            self.list_search.trim().to_lowercase(),
        );
        if let Some((_, model)) = self.list_model.as_ref().filter(|(kept, _)| *kept == key) {
            return model.clone();
        }
        let twins = self.twins();
        let model = Rc::new(self.list_of(&key.2, twins));
        self.list_model = Some((key, model.clone()));
        model
    }

    pub fn list_of(&self, words: &str, twins: Twins) -> ListModel {
        let found = self.folder_read.search(words).map(|ids| {
            let mut rows: Vec<_> = ids.into_iter().filter_map(|id| self.place_of(id)).collect();
            rows.sort_unstable();
            rows
        });
        ListModel {
            excerpts: vec![OnceCell::new(); found.as_ref().map_or(0, Vec::len)],
            rows: found.unwrap_or_else(|| (0..self.notes.len()).collect()),
            words: words.to_owned(),
            twins,
        }
    }

    pub(super) fn next_in_list(&mut self, id: Uuid) -> Option<Uuid> {
        let list = self.gv_list();
        let place = self.place_of(id)?;
        let after = list.rows.iter().find(|&&at| at > place);
        let next = after.or_else(|| list.rows.iter().rfind(|&&at| at < place))?;
        Some(self.notes[*next].id)
    }

    /// The sessions that have the title and the date of another one.
    pub fn twins(&mut self) -> Twins {
        let notes = &self.notes;
        let twins = self.list_twins.get_or(notes.revision(), || {
            let mut first = HashMap::with_capacity(notes.len());
            let mut twins = HashSet::new();
            for note in notes.iter() {
                if let Some(other) = first.insert((note.label(), &note.date), note.id) {
                    twins.extend([other, note.id]);
                }
            }
            Arc::new(twins)
        });
        twins.clone()
    }

    pub fn gv_search_revision(&self) -> u64 {
        self.folder_read.words_revision()
    }

    pub(super) fn note_places(&mut self) -> &Arc<HashMap<Uuid, usize>> {
        let notes = &self.notes;
        self.ids.get_or(notes.revision(), || {
            let places = notes.iter().enumerate().rev();
            Arc::new(places.map(|(at, note)| (note.id, at)).collect())
        })
    }

    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        match self.ids.get(self.notes.revision()) {
            Some(places) => places.get(&id).copied(),
            None => self.notes.iter().position(|note| note.id == id),
        }
    }

    pub fn gv_list_playing(&mut self) -> Option<Uuid> {
        self.note_places();
        self.current()
    }

    pub fn gv_list_id(&self, model: &ListModel, row: usize) -> Option<Uuid> {
        Some(self.notes.get(*model.rows.get(row)?)?.id)
    }

    pub fn gv_list_selected(&self, model: &ListModel) -> Option<usize> {
        model
            .rows
            .binary_search(&self.place_of(self.selected?)?)
            .ok()
    }

    /// The file of a session with a twin, and the line that the search found.
    pub fn list_facts(&self, model: &ListModel, row: usize) -> (Option<String>, Option<String>) {
        let note = &self.notes[model.rows[row]];
        let file = model.twins.contains(&note.id).then(|| {
            let folder = self.folder.as_deref().unwrap_or(Path::new(""));
            let path = note.path.strip_prefix(folder).unwrap_or(&note.path);
            path.to_string_lossy().into_owned()
        });
        let excerpt = model.excerpts.get(row).and_then(|slot| {
            slot.get_or_init(|| self.folder_read.excerpt(note, &model.words))
                .clone()
        });
        (file, excerpt)
    }

    pub fn list_status(&self, session: Uuid) -> Option<Clip> {
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.session == session)
        {
            return self.live_clip();
        }
        if self.job.as_ref().is_some_and(|(_, of)| *of == session) {
            return Some(Clip::Processing);
        }
        let mut notices = self.notices.iter().rev();
        let of_session = |notice: &&Notice| notice.session == session && notice.clip != Clip::Saved;
        Some(notices.find(of_session)?.clip)
    }

    pub fn gv_body_term(&self, id: Uuid, query: &str) -> Option<String> {
        let note = &self.notes[self.place_of(id)?];
        crate::sessions::folder_read::body_term(note, &query.to_lowercase()).map(str::to_owned)
    }

    pub fn gv_show_match(&mut self, id: Uuid, query: &str) {
        if self.selected == Some(id)
            && !self.gv_locked()
            && let Some(needle) = self.gv_body_term(id, query)
            && let Some(draft) = &self.draft
            && let Some((hit, _)) =
                crate::sessions::folder_read::excerpt(&draft.body.shared(), &needle)
        {
            self.gv_show_in_note(hit.start);
        }
    }

    pub fn gv_show_excerpt(&mut self, id: Uuid, excerpt: &crate::lookup::panel_view::Excerpt) {
        if self.selected == Some(id)
            && !self.gv_locked()
            && let (Some(note), Some(draft)) = (self.gv_selected_note(), &self.draft)
        {
            let text = draft.body.as_str();
            // Lookup read the note under the name that the campaign had then: it kept the line with
            // the date and the name, or left it out.
            let named = |line| str::strip_prefix(line, &*note.date)?.strip_prefix(", ");
            let names = [Some(""), text.lines().find_map(named)];
            let found = names.into_iter().flatten().find_map(|name| {
                let body = without_own_heading(text, note, name);
                Some(text.len() - body.len() + excerpt_source(body, excerpt)?)
            });
            if let Some(at) = found {
                self.gv_show_in_note(at);
            }
        }
    }
}
