//! Links between the session notes and the rest of the campaign: the Timeline events that the
//! notes name, the names that changed, and the words that a search reads.
use super::*;
use crate::lookup::{Written, WrittenIn};
use crate::sessions::NoteUndo;
use crate::timeline::page::SessionLink;
use std::cell::RefCell;
use std::collections::HashMap;

/// The notes that link to an event, and how often each label stands for it.
#[derive(Default)]
struct Mentioned {
    notes: Vec<(Uuid, String)>,
    labels: HashMap<String, usize>,
}

pub(super) struct TimelineLinks {
    draft: Option<(Uuid, BodyRevision)>,
    events: HashMap<String, Mentioned>,
}

/// Links that still say an old title of an event.
pub struct LinkOffer {
    pub words: String,
    pub label: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WrittenRead {
    notes: design::memo::Revision,
    events: (design::memo::Revision, usize),
    draft: Option<(Uuid, BodyRevision)>,
}

/// The key of the result of a change of an event's links.
pub fn event_key(event: &str) -> String {
    format!("event:{event}")
}

/// The body with the links to `only` under their events' titles now, and how many changed.
pub(super) fn links_for_event(body: &str, book: &Book, only: &str) -> (String, usize) {
    let (mut out, mut copied, mut count) = (String::new(), 0, 0);
    let renamed = book.renamed_links.get(only);
    let at = book.position(only);
    timeline::each_reference(body, |start, end, id, label| {
        if let (Some(at), Some(label)) = (at.filter(|_| id == only), label)
            && renamed.is_some_and(|old| old.iter().any(|old| old == label))
        {
            let (event, day) = (&book.events()[at], book.shape().days[at]);
            if label != timeline::reference_label(event, day) {
                out.push_str(&body[copied..start]);
                let bar = splat::content::links::Inside::of(&body[start + 2..end - 2]).bar();
                out.push_str(&timeline::reference(event, day).replacen('|', bar, 1));
                copied = end;
                count += 1;
            }
        }
    });
    out.push_str(&body[copied..]);
    (out, count)
}

impl Sessions {
    pub(super) fn link_book(&mut self, book: &mut Book) {
        let revision = Some(self.notes.revision());
        if self.links_of == revision && book.session_links.is_empty() == self.notes.is_empty() {
            return;
        }
        self.links_of = revision;
        let links = self.notes.iter().map(|note| (note.id, note.link()));
        book.session_links = links.collect();
    }

    pub fn current_link(&mut self) -> Option<String> {
        match self.played_session() {
            Played::Session(played) => self.link_to(played),
            _ => None,
        }
    }

    pub(super) fn link_to(&mut self, session: Uuid) -> Option<String> {
        self.gv_note_of(session)
            .map(|note| format!("[[{}]]", note.link()))
    }

    pub fn relink_log_sessions(&mut self, readers: [&mut crate::world::Reader; 2]) {
        let Some(campaign) = self.campaign_id() else {
            return;
        };
        for reader in readers {
            reader.relink_log_sessions(campaign, self.notes_revision, |id| self.link_to(id));
        }
    }

    /// Each session with its file in the folder and its name, for a menu.
    pub fn note_choices(&self) -> Vec<(Uuid, &Path, String)> {
        let folder = self.folder.as_deref().unwrap_or(Path::new(""));
        let file = |path| Path::strip_prefix(path, folder).unwrap_or(path);
        let notes = self.notes.iter();
        notes
            .map(|note| (note.id, file(&note.path), note.label()))
            .collect()
    }

    pub fn links(&self) -> Vec<SessionLink> {
        let link = |note: &Note| SessionLink {
            id: note.id,
            label: note.label(),
            mentions: self.mentions_of(note.id).to_vec(),
        };
        self.notes.iter().map(link).collect()
    }

    fn mentions_of(&self, id: Uuid) -> &[String] {
        match &self.draft {
            Some(draft) if self.selected == Some(id) => draft.body.mentions(),
            _ => self.folder_read.mentions_of(id),
        }
    }

    fn draft_read(&self) -> Option<(Uuid, BodyRevision)> {
        self.selected
            .zip(self.draft.as_ref().map(|draft| draft.body.revision()))
    }

    /// The links to each event, read again after a change of the folder or of the open note.
    fn timeline_links(&mut self, event: &str) -> Option<&Mentioned> {
        let draft = self.draft_read();
        if self
            .timeline_links
            .as_ref()
            .is_none_or(|links| links.draft != draft)
        {
            let mut events = HashMap::<String, Mentioned>::new();
            for note in self.notes.iter() {
                for id in self.mentions_of(note.id) {
                    let mentioned = events.entry(id.clone()).or_default();
                    mentioned.notes.push((note.id, note.label()));
                }
                let open = self
                    .draft
                    .as_ref()
                    .filter(|_| self.selected == Some(note.id));
                let edited =
                    open.map(|open| crate::sessions::folder_read::timeline_labels(&open.body));
                let labels = edited.as_deref();
                for (id, label) in labels.unwrap_or_else(|| self.folder_read.labels_of(note.id)) {
                    let labels = &mut events.entry(id.clone()).or_default().labels;
                    *labels.entry(label.clone()).or_default() += 1;
                }
            }
            self.timeline_links = Some(TimelineLinks { draft, events });
        }
        self.timeline_links.as_ref()?.events.get(event)
    }

    pub fn mentioning(&mut self, event: &str) -> &[(Uuid, String)] {
        self.timeline_links(event)
            .map_or(&[], |links| links.notes.as_slice())
    }

    pub fn event_link_offer(&mut self, book: &Book, event: &str) -> Option<LinkOffer> {
        let renamed = book.renamed_links.get(event)?;
        let at = book.position(event)?;
        let title = timeline::reference_label(&book.events()[at], book.shape().days[at]);
        let labels = &self.timeline_links(event)?.labels;
        let old = renamed.iter().filter(|label| **label != title);
        let old: Vec<_> = old.filter(|label| labels.contains_key(*label)).collect();
        let count = old.iter().map(|label| labels[*label]).sum();
        let named = old.iter().map(|old| old.as_str()).collect::<Vec<_>>();
        (count > 0).then(|| LinkOffer {
            words: format!("Change links from “{}” to “{title}”.", named.join("” or “")),
            label: format!("Update {}", design::count(count, "link", "links")),
        })
    }

    /// The note of `session` for one act: the open draft, or its file.
    pub(super) fn with_note<R>(
        &mut self,
        session: Uuid,
        act: impl FnOnce(&mut Draft) -> Result<R, ActFault>,
    ) -> Result<R, ActFault> {
        let note = self.gv_note_of(session).ok_or(ActFault::Missing)?;
        if !note.also.is_empty() {
            return Err(ActFault::OtherNote);
        }
        let path = note.path.clone();
        if let Some(draft) = self.session_draft(session) {
            return match draft.path == path {
                true => act(draft),
                false => Err(ActFault::Changed),
            };
        }
        let mut draft = Draft::open_for(&path, Some(session))
            .map_err(ActFault::from)?
            .in_campaign(self.campaign_root().as_deref());
        let result = act(&mut draft);
        self.read_note_again(session, &path);
        result
    }

    /// Put an event's title now in each link to it, in every note. One Undo puts all back.
    pub fn update_event_links(&mut self, book: &Book, event: &str) {
        let Some(at) = book.position(event) else {
            return;
        };
        let title = timeline::reference_label(&book.events()[at], book.shape().days[at]);
        let linked: Vec<_> = self.mentioning(event).iter().map(|(id, _)| *id).collect();
        let mut waits = None;
        let ready = |draft: &mut Draft| match draft.needs_attention() || !draft.file_unchanged() {
            true => Err(ActFault::Changed),
            false => Ok(()),
        };
        for id in &linked {
            if self.with_note(*id, ready).is_err() {
                waits = Some(self.file_name_of(*id));
            }
        }
        if let Some(file) = waits {
            return self.acts.refuse(format!(
                "No links changed. {file} changed or needs a choice first; resolve it and try again."
            ));
        }
        let (mut written, mut failed) = (Vec::<(Uuid, NoteUndo)>::new(), None);
        for id in linked {
            let mut count = 0;
            let result = self.with_note(id, |draft| {
                let mut next = draft.clone();
                let act = next.apply(id, Apply::Now, |body| {
                    let (body, found) = links_for_event(body, book, event);
                    count = found;
                    (found > 0).then_some(body)
                });
                match act {
                    Ok(_) => *draft = next,
                    Err(ActFault::NotSaved(why, _)) => return Err(ActFault::KeptInDraft(why)),
                    Err(_) => {}
                }
                act
            });
            match result {
                Ok(undo) => written.push((id, undo)),
                Err(ActFault::LineChanged) if count == 0 => {}
                Err(fault) => {
                    let why = match &fault {
                        ActFault::KeptInDraft(why) => why.as_str(),
                        fault => fault.words(),
                    };
                    failed = Some(format!("{} was not written. {why}", self.file_name_of(id)));
                    break;
                }
            }
        }
        self.last_time = None;
        if written.is_empty() {
            if let Some(failed) = failed {
                self.acts.refuse(format!("No links changed. {failed}"));
            }
            return;
        }
        let mut words = format!("Links now say “{title}”.");
        if let Some(failed) = failed {
            let names: Vec<_> = written
                .iter()
                .map(|(id, _)| self.file_name_of(*id))
                .collect();
            words = format!("Links changed only in {}. {failed}", names.join(", "));
        }
        let left = RefCell::new(written);
        self.acts.done(
            event_key(event),
            words,
            "Undo link update",
            move |sessions| {
                let mut refused = None;
                left.borrow_mut().retain(|(id, act)| {
                    let undone = sessions.with_note(*id, |draft| match act.undo(draft) {
                        Err(ActFault::NotSaved(..)) => Ok(()),
                        undone => undone,
                    });
                    let Err(fault) = undone else {
                        return false;
                    };
                    let file = sessions.file_name_of(*id);
                    refused.get_or_insert(format!("Its links stay in {file}. {}", fault.words()));
                    true
                });
                sessions.last_time = None;
                refused.map_or(Ok(()), Err)
            },
        );
    }

    fn file_name_of(&mut self, id: Uuid) -> String {
        let note = self.gv_note_of(id);
        note.map_or_else(String::new, |note| crate::sessions::path_name(&note.path))
    }

    pub fn draft_links_to(
        &self,
        root: &Path,
        book: &Book,
        target: &crate::world::creation::Target,
    ) -> bool {
        let path = book
            .path()
            .map(|path| crate::world::indexed_path(root, path));
        let path = path.as_deref().unwrap_or(timeline::FILE);
        let in_event = |event: &timeline::Event| {
            book.event_unsaved(&event.id)
                && (target.at_place(&event.place)
                    || [&event.place, &event.title, &event.notes]
                        .iter()
                        .any(|words| target.linked(path, words)))
        };
        let in_draft = |draft: &Draft| {
            let path = crate::world::indexed_path(root, &draft.path);
            draft.unsaved() && target.linked(&path, draft.body.as_str())
        };
        book.unsaved() && book.events().iter().any(in_event)
            || self.draft.iter().chain(&self.template_draft).any(in_draft)
    }

    /// An encounter or a group has a new name: its links in every note follow.
    pub fn rename_links(&mut self, old: &str, new: &str) {
        if let Some(campaign) = &self.campaign {
            let entries = splat::content::read_directory(&campaign.path);
            let folder = self.folder.as_deref().unwrap_or(&campaign.path);
            let notes = crate::world::scan(&campaign.path, folder).notes;
            if entries.is_ok_and(|(all, _)| all.iter().any(|entry| same_name(&entry.name, old)))
                || notes.iter().any(|note| same_name(&note.name, old))
            {
                self.rename_problem = Some(format!(
                    "More than one note can answer to {old}. Links were kept. Choose the group in each note before renaming its link."
                ));
                return;
            }
        }
        if let Some(draft) = &mut self.draft {
            let rename = |body: &mut String| crate::sessions::rename_links(body, old, new);
            if draft.body.own(|body| body.edit(rename)) {
                draft.edited();
            }
        }
        self.played_plan = None;
        let others = self
            .notes
            .iter()
            .filter(|note| Some(note.id) != self.selected);
        let rename = |note: &&Note| crate::sessions::rename_links_in_file(&note.path, old, new);
        let kept: Vec<_> = others
            .filter(|note| rename(note).is_err())
            .map(Note::label)
            .collect();
        self.rename_problem = (!kept.is_empty()).then(|| {
            let kept = kept.join(", ");
            format!("{kept} could not be changed, and still links {old}. Change the link to {new}.")
        });
    }

    fn written_session(&self, note: &Note) -> Option<Written> {
        let open = self
            .draft
            .as_ref()
            .filter(|_| self.selected == Some(note.id));
        let body = open.map(|draft| draft.body.as_str());
        let body = body.or_else(|| self.folder_read.lookup_body(&note.path))?;
        let body = without_own_heading(body, note, self.campaign_name());
        Some(Written {
            title: note.label(),
            detail: format!("Session note · {}", note.date),
            text: words_to_read(body).into(),
            place: WrittenIn::Session(note.id),
        })
    }

    fn written_event(book: &Book, at: usize) -> Written {
        let event = &book.events()[at];
        let summary = event.facts(event.result.trim());
        Written {
            title: event.label(book.shape().days[at]),
            detail: match summary.is_empty() {
                true => "Timeline".to_owned(),
                false => format!("Timeline · {summary}"),
            },
            text: timeline::page::written_text(event).into(),
            place: WrittenIn::Event(event.id.clone()),
        }
    }

    pub fn written(&self, book: &Book) -> Vec<Written> {
        let notes = self
            .notes
            .iter()
            .filter_map(|note| self.written_session(note));
        let events = 0..book.events().len();
        notes
            .chain(events.map(|at| Self::written_event(book, at)))
            .collect()
    }

    /// Give Lookup the words of the notes and the events that changed since `seen`.
    pub fn follow_written(
        &mut self,
        book: &Book,
        lookup: &mut crate::lookup::Lookup,
        seen: &mut Option<WrittenRead>,
    ) {
        let now = WrittenRead {
            notes: self.notes.revision(),
            events: (book.shape_revision(), book.words_edited().len()),
            draft: self.draft_read(),
        };
        let mut changed = self.folder_read.take_lookup_edits();
        let previous = seen.replace(now);
        if previous == Some(now) && changed.is_empty() {
            return;
        }
        if let Some(previous) = previous
            && (previous.notes, previous.events.0) == (now.notes, now.events.0)
        {
            if now.draft != previous.draft {
                let drafts = [previous.draft, now.draft].into_iter().flatten();
                changed.extend(drafts.map(|(id, _)| id));
            }
            let mut edits = book.words_edited()[previous.events.1..].to_vec();
            edits.sort_unstable();
            edits.dedup();
            let places: Vec<_> = changed.iter().filter_map(|id| self.place_of(*id)).collect();
            let notes = places
                .iter()
                .map(|at| self.written_session(&self.notes[*at]));
            let events = edits
                .into_iter()
                .map(|at| Some(Self::written_event(book, at)));
            let updates: Option<Vec<_>> = events.chain(notes).collect();
            if updates.is_some_and(|updates| lookup.replace_written(updates)) {
                return;
            }
        }
        lookup.set_written(self.written(book));
    }
}
