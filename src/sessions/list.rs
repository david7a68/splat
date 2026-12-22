//! The list of sessions: its search, its order and the state of each row.
use super::recordings::status;
use super::*;
use std::{cell::OnceCell, collections::HashMap, collections::HashSet, rc::Rc};

/// The rows that match the search, as places in the notes.
pub struct ListModel {
    key: (design::memo::Revision, u64, String),
    pub rows: Vec<usize>,
    excerpts: Vec<OnceCell<Option<String>>>,
    twins: Arc<HashSet<Uuid>>,
    pub made: u64,
}

/// The place of each session, and the sessions whose title and date are not their own.
pub struct Titles {
    places: Arc<HashMap<Uuid, usize>>,
    twins: Arc<HashSet<Uuid>>,
}

impl Titles {
    pub fn place(&self, id: Uuid) -> Option<usize> {
        self.places.get(&id).copied()
    }

    pub fn matching(&self, sessions: &Sessions, words: &str) -> Option<Vec<usize>> {
        let ids = sessions.folder_read.search(words)?;
        let mut rows: Vec<_> = ids.into_iter().filter_map(|id| self.place(id)).collect();
        rows.sort_unstable();
        Some(rows)
    }

    pub fn twin_path(&self, sessions: &Sessions, note: &Note) -> Option<String> {
        let folder = sessions.folder.as_deref().unwrap_or(Path::new(""));
        let path = note.path.strip_prefix(folder).unwrap_or(&note.path);
        self.twins
            .contains(&note.id)
            .then(|| path.to_string_lossy().into_owned())
    }
}

impl Sessions {
    pub fn gv_list(&mut self) -> Rc<ListModel> {
        let key = (
            self.notes.revision(),
            self.folder_read.words_revision(),
            self.list_search.trim().to_lowercase(),
        );
        if let Some(model) = self.list_model.as_ref().filter(|model| model.key == key) {
            return model.clone();
        }
        let titles = self.gv_titles();
        let found = titles.matching(self, &key.2);
        let excerpts = found.as_ref().map_or(0, Vec::len);
        self.list_builds += 1;
        let model = Rc::new(ListModel {
            key,
            rows: found.unwrap_or_else(|| (0..self.notes.len()).collect()),
            excerpts: vec![OnceCell::new(); excerpts],
            twins: titles.twins,
            made: self.list_builds,
        });
        self.list_model = Some(model.clone());
        model
    }

    /// The session to open when the open one goes: the row under it, else the row above it.
    pub(super) fn next_in_list(&mut self, id: Uuid) -> Option<Uuid> {
        let list = self.gv_list();
        let place = self.place_of(id)?;
        let after = list.rows.iter().find(|&&at| at > place);
        let next = after.or_else(|| list.rows.iter().rfind(|&&at| at < place))?;
        Some(self.notes[*next].id)
    }

    pub fn gv_titles(&mut self) -> Titles {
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
        let twins = twins.clone();
        Titles {
            places: self.note_places().clone(),
            twins,
        }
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

    /// The place of a session in the notes. The index is made at the first question after a
    /// change that can keep it.
    pub(super) fn place_of(&self, id: Uuid) -> Option<usize> {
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

    /// The file name of a row whose title another session also has, and the line that the search
    /// found.
    pub fn list_facts(&self, model: &ListModel, row: usize) -> (Option<String>, Option<String>) {
        let note = &self.notes[model.rows[row]];
        let file = model.twins.contains(&note.id);
        let excerpt = model.excerpts.get(row).and_then(|slot| {
            slot.get_or_init(|| self.folder_read.excerpt(note, &model.key.2))
                .clone()
        });
        (file.then(|| super::super::path_name(&note.path)), excerpt)
    }

    /// The recorder's or the processing's state in the row of `session`, and its spoken words.
    pub fn list_status(&self, session: Uuid) -> Option<(RecordingStatus, String)> {
        let live = self.live.as_ref().map(|live| live.session);
        let job = self.job.as_ref().map(|(_, session)| *session);
        if live == Some(session) || job == Some(session) {
            let status = self.rail_recording_status()?;
            return Some((status, status.word.to_owned()));
        }
        let c = colors().result;
        let alert = self.alerts.iter().rfind(|alert| alert.session == session);
        let status = match alert.map(|alert| alert.kind) {
            Some(AlertKind::Cancelled) => status(icons::WARN, "Cancelled", c.warning),
            Some(AlertKind::Failed) => status(icons::ERROR, "Failed", c.error),
            Some(_) => status(icons::ERROR, "Stopped", c.error),
            None => match self
                .processed
                .as_ref()
                .filter(|done| done.session == session)?
            {
                done if done.warned => {
                    let status = status(icons::WARN, "Processed", c.warning);
                    return Some((status, "Processed, with a warning".to_owned()));
                }
                _ => status(icons::OK, "Processed", c.success),
            },
        };
        Some((status, status.word.to_owned()))
    }

    pub fn gv_excerpt(&self, note: &Note, query: &str) -> Option<String> {
        self.folder_read.excerpt(note, query)
    }

    pub fn gv_body_term(&self, id: Uuid, query: &str) -> Option<String> {
        let note = &self.notes[self.place_of(id)?];
        crate::sessions::folder_read::body_term(note, &query.to_lowercase()).map(str::to_owned)
    }

    /// Put the caret at the first line of the note that holds the words of a search.
    pub fn gv_show_match(&mut self, id: Uuid, query: &str) {
        if self.selected == Some(id)
            && !self.gv_locked()
            && let Some(needle) = self.gv_body_term(id, query)
            && let Some(draft) = &self.draft
            && let Some((at, _)) =
                crate::sessions::folder_read::matching_line(&draft.body.shared(), &needle)
        {
            self.gv_show_in_note(at);
        }
    }

    pub fn gv_show_excerpt(&mut self, id: Uuid, excerpt: &crate::lookup::panel_view::Excerpt) {
        if self.selected == Some(id)
            && !self.gv_locked()
            && let (Some(note), Some(draft)) = (self.gv_selected_note(), &self.draft)
        {
            let text = draft.body.as_str();
            let body = without_own_heading(text, note, self.campaign_name());
            if let Some(at) = excerpt_source(body, excerpt) {
                self.gv_show_in_note(text.len() - body.len() + at);
            }
        }
    }

    pub fn gv_choose(&mut self, id: Uuid) {
        self.leave_form();
        self.select(Some(id));
    }
}
