//! Links between the session notes and the rest of the campaign: the Timeline events that the
//! notes name, the names that changed, and the words that a search reads.
use super::*;
use crate::lookup::{ContentIndex, NoteFile, Written, WrittenIn};
use crate::sessions::{CampaignFolders, NewName, NoteUndo};
use crate::timeline::page::SessionLink;
use crate::world::{
    Go,
    files::note_by_path,
    texts::{DraftPart, DraftUse},
};
use splat::content::links::{Inside, fold, with_edits};
use splat::content::written::keep_leads;
use splat_content_ui::library::{LISTED_NAMES, name_list};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
struct Mentioned {
    notes: Vec<(Uuid, String)>,
    labels: BTreeMap<String, usize>,
    offer: design::memo::Memo<design::memo::Revision, Option<LinkOffer>>,
}

pub(super) struct TimelineLinks {
    draft: Option<(Uuid, BodyRevision)>,
    events: HashMap<String, Mentioned>,
}

#[derive(Clone, PartialEq)]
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

pub fn event_key(event: &str) -> String {
    format!("event:{event}")
}

/// A day link carries its own previous number. Recreate its exact label with the
/// current title so that a different title or an alias stays the DM’s own.
fn outdated(book: &Book, at: usize, title: &str, label: &str) -> bool {
    if label == title {
        return false;
    }
    let event = &book.events()[at];
    if book
        .renamed_links
        .get(&event.id)
        .is_some_and(|old| old.iter().any(|s| s == label))
    {
        return true;
    }
    event.kind == timeline::Kind::Day
        && label
            .strip_prefix("Day ")
            .and_then(|s| s.split(':').next()?.parse::<u64>().ok())
            .is_some_and(|day| day > 0 && timeline::reference_label(event, day) == label)
}

fn links_for_event(body: &str, book: &Book, at: usize, title: &str) -> (String, usize) {
    let mut edits = Vec::new();
    let (event, day) = (&book.events()[at], book.shape().days[at]);
    timeline::each_reference(body, |start, end, id, label| {
        if id == event.id && label.is_some_and(|label| outdated(book, at, title, label)) {
            let bar = Inside::of(&body[start + 2..end - 2]).bar();
            let link = timeline::reference(event, day).replacen('|', bar, 1);
            edits.push((start..end, link));
        }
    });
    let count = edits.len();
    (with_edits(body, &keep_leads(body, edits).0), count)
}

/// What the last session depends on: the campaign, the notes and the Timeline, the read of the
/// folder, how many plays ended, and the play that waits.
pub(super) type LastKey = (
    Option<Uuid>,
    (design::memo::Revision, design::memo::Revision),
    (u64, u64),
    usize,
    Option<Uuid>,
);

impl Sessions {
    pub(super) fn link_book(&mut self, book: &mut Book) {
        let revision = Some(self.notes.revision());
        if self.links_of == revision && book.session_links.is_empty() == self.notes.is_empty() {
            return;
        }
        self.links_of = revision;
        book.link_sessions(self.notes.iter().map(|note| {
            let file = self.relative_file(&note.path);
            (note.id, note.link(), format!("{} ({file})", note.label()))
        }));
    }

    pub fn current_link(&mut self) -> Option<String> {
        match self.played_session() {
            Played::Session(played) => self.link_to(played),
            _ => None,
        }
    }

    /// The last session with a record of its play, while none is in play. A date that is past
    /// is no record: the DM can skip a session.
    pub fn last_link(&mut self, book: &Book) -> Option<(Uuid, String)> {
        if self.played_session() != Played::No {
            return None;
        }
        let read = (self.folder_read.scans(), self.folder_read.words_revision());
        let waits = self.in_play();
        let revisions = (self.notes.revision(), book.shape_revision());
        let ended = self.ended_here().map_or(0, BTreeSet::len);
        let now = (self.campaign_id(), revisions, read, ended, waits);
        if let Some((_, last)) = self.last_played.as_ref().filter(|(seen, _)| *seen == now) {
            return last.clone();
        }
        let mut notes = self.notes.iter().map(|note| note.id);
        let last = notes.find(|&id| self.has_play(id, book));
        let last = last.and_then(|id| Some((id, self.link_to(id)?)));
        self.last_played = Some((now, last.clone()));
        last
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
            reader.relink_log_sessions(campaign, self.notes_revision, |id, old| {
                let now = self.link_to(id);
                now.or_else(|| {
                    let mut notes = self.notes.iter();
                    let taken = notes.any(|note| format!("[[{}]]", note.link()) == old);
                    (!taken).then(|| old.to_owned())
                })
            });
        }
    }

    pub fn note_choices(&self) -> Vec<(Uuid, &Path, String)> {
        let folder = self.folder.as_deref().unwrap_or(Path::new(""));
        let file = |path| Path::strip_prefix(path, folder).unwrap_or(path);
        let notes = self.notes.iter();
        notes
            .map(|note| (note.id, file(&note.path), self.distinct_label(note)))
            .collect()
    }

    pub fn links(&self) -> Vec<SessionLink> {
        let link = |note: &Note| SessionLink {
            id: note.id,
            label: self.distinct_label(note),
        };
        self.notes.iter().map(link).collect()
    }

    fn mentions_of(&self, id: Uuid) -> &[String] {
        match self.open_draft(id) {
            Some(draft) => draft.body.mentions(),
            None => self.folder_read.mentions_of(id),
        }
    }

    fn open_draft(&self, id: Uuid) -> Option<&Draft> {
        self.draft.as_ref().filter(|_| self.selected == Some(id))
    }

    fn draft_read(&self) -> Option<(Uuid, BodyRevision)> {
        self.selected
            .zip(self.draft.as_ref().map(|draft| draft.body.revision()))
    }

    fn timeline_links(&mut self, event: &str) -> Option<&mut Mentioned> {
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
                    mentioned.notes.push((note.id, self.distinct_label(note)));
                }
                let open = self.open_draft(note.id);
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
        self.timeline_links.as_mut()?.events.get_mut(event)
    }

    pub fn mentioning(&mut self, event: &str) -> &[(Uuid, String)] {
        self.timeline_links(event)
            .map_or(&[], |links| links.notes.as_slice())
    }

    pub fn event_link_offer(&mut self, book: &Book, event: &str) -> Option<LinkOffer> {
        let at = book.position(event)?;
        let Mentioned { labels, offer, .. } = self.timeline_links(event)?;
        offer
            .get_or(book.revision(), || {
                let title = timeline::reference_label(&book.events()[at], book.shape().days[at]);
                let old = labels
                    .keys()
                    .map(String::as_str)
                    .filter(|label| outdated(book, at, &title, label));
                let named: Vec<_> = old.collect();
                let count = named.iter().map(|label| labels[*label]).sum();
                (count > 0).then(|| LinkOffer {
                    words: format!("Change links from “{}” to “{title}”.", named.join("” or “")),
                    label: format!("Update {}", design::count(count, "link", "links")),
                })
            })
            .clone()
    }

    pub(super) fn single_note(&mut self, session: Uuid) -> Result<&Note, ActFault> {
        let note = self.gv_note_of(session).ok_or(ActFault::Missing)?;
        if !note.also.is_empty() {
            return Err(ActFault::Why(format!(
                "Two files claim {}. Keep one copy first.",
                note.path.display()
            )));
        }
        Ok(note)
    }

    pub(super) fn with_note<R>(
        &mut self,
        session: Uuid,
        act: impl FnOnce(&mut Draft) -> Result<R, ActFault>,
    ) -> Result<R, ActFault> {
        self.with_note_in(session, &mut CampaignFolders::new(self.file_owner()), act)
    }

    fn with_note_in<R>(
        &mut self,
        session: Uuid,
        folders: &mut CampaignFolders,
        act: impl FnOnce(&mut Draft) -> Result<R, ActFault>,
    ) -> Result<R, ActFault> {
        let path = self.single_note(session)?.path.clone();
        folders.check_note(&path).map_err(ActFault::Why)?;
        if let Some(draft) = self.session_draft(session) {
            return match draft.path == path {
                true => act(draft),
                false => Err(ActFault::Changed),
            };
        }
        let draft = Draft::open_for(&path, Some(session)).map_err(ActFault::from)?;
        let mut draft = self.owned_draft(draft);
        let result = act(&mut draft);
        self.read_note_again(session, &path);
        match draft.unsaved() {
            true => result.and(Err(ActFault::Why(draft.problem().unwrap_or_default()))),
            false => result,
        }
    }

    pub fn update_event_links(&mut self, book: &Book, event: &str) {
        let Some(at) = book.position(event) else {
            return;
        };
        let title = timeline::reference_label(&book.events()[at], book.shape().days[at]);
        let linked: Vec<_> = self.mentioning(event).iter().map(|(id, _)| *id).collect();
        let offered = self.event_link_offer(book, event);
        let mut waits = None;
        let ready = |draft: &mut Draft| match draft.needs_attention() || !draft.file_unchanged() {
            true => Err(ActFault::Changed),
            false => Ok(()),
        };
        let mut folders = CampaignFolders::new(self.file_owner());
        for id in &linked {
            if self.with_note_in(*id, &mut folders, ready).is_err() {
                waits = Some(self.file_name_of(*id));
            }
        }
        if let Some(file) = waits {
            self.acts.refuse(format!(
                "No links changed. {file} changed or needs a choice first; resolve it and try again."
            ));
            return self.acts.owned_by(event_key(event));
        }
        // The check above read each note again.
        let now = self.event_link_offer(book, event);
        if now != offered {
            let read = now.map_or("", |_| " Read the new offer first.");
            self.acts
                .refuse(format!("No links changed. A note changed on disk.{read}"));
            return self.acts.owned_by(event_key(event));
        }
        let (mut written, mut failed) = (Vec::<(Uuid, String, NoteUndo)>::new(), None);
        for id in linked {
            let (file, mut count) = (self.file_name_of(id), 0);
            let result = self.with_note_in(id, &mut folders, |draft| {
                draft.apply(id, |body| {
                    let (body, found) = links_for_event(body, book, at, &title);
                    count = found;
                    (found > 0).then_some(body).ok_or(ActFault::LineChanged)
                })
            });
            match result {
                Ok(undo) => written.push((id, file, undo)),
                Err(ActFault::LineChanged) if count == 0 => {}
                Err(fault) => {
                    failed = Some(format!("{file} was not written. {}", fault.words()));
                    break;
                }
            }
        }
        self.last_time = None;
        if written.is_empty() {
            if let Some(failed) = failed {
                self.acts.refuse(format!("No links changed. {failed}"));
                self.acts.owned_by(event_key(event));
            }
            return;
        }
        let mut words = format!("Links now say “{title}”.");
        if let Some(failed) = failed {
            let names: Vec<_> = written.iter().map(|(_, file, _)| file.as_str()).collect();
            words = format!("Links changed only in {}. {failed}", names.join(", "));
        }
        let left = RefCell::new(written);
        self.acts.done(
            event_key(event),
            words,
            "Undo link update",
            move |sessions| {
                sessions.check_owners(left.borrow().iter().map(|(_, _, act)| act.path.as_ref()))?;
                let mut folders = CampaignFolders::new(sessions.file_owner());
                let mut refused = None;
                left.borrow_mut().retain(|(id, file, act)| {
                    let Err(fault) =
                        sessions.with_note_in(*id, &mut folders, |draft| act.undo(draft))
                    else {
                        return false;
                    };
                    refused.get_or_insert(format!("Its links stay in {file}. {}", fault.words()));
                    true
                });
                sessions.last_time = None;
                refused.map_or(Ok(()), Err)
            },
        );
    }

    fn file_name_of(&self, id: Uuid) -> String {
        self.place_of(id)
            .map(|at| self.relative_file(&self.notes[at].path))
            .unwrap_or_default()
    }

    /// Unsent notes, forms, scenes and Timeline events that a file action must leave alone.
    pub fn draft_uses(&mut self, root: &Path, book: &Book) -> Vec<DraftUse> {
        let of = |path: &Path, words: String| {
            DraftUse::in_file(crate::world::indexed_path(root, path), words)
        };
        let drafts = self.edited_files().filter(|(_, draft)| draft.unsaved());
        let mut uses: Vec<_> = drafts
            .map(|(_, draft)| of(&draft.path, draft.body.as_str().to_owned()))
            .collect();
        // A parked form can outlive a move. Resolve each owner in the current folder.
        let session = |id: Option<Uuid>, words: String| {
            let at = id.and_then(|id| self.place_of(id));
            let path = at.map_or(Path::new(""), |at| &self.notes[at].path);
            of(path, words)
        };
        let scenes = self.scene_drafts.texts();
        uses.extend(scenes.map(|(id, words)| {
            let owner = self
                .scene_owner_name(id)
                .unwrap_or_else(|| format!("Session {id}"));
            let scene = crate::design::short_name(words, "New scene");
            let label = format!("“{scene}” in {owner}");
            DraftUse {
                part: DraftPart::Scene { id, label },
                ..session(Some(id), words.to_owned())
            }
        }));
        uses.extend(self.unsent_forms().map(|form| {
            let words = format!("{}\n{}\n{}", form.title, form.date, form.number);
            session(form.owner(), words)
        }));
        let path = book.path().unwrap_or(Path::new(timeline::FILE));
        for event in book.events() {
            if book.event_unsaved(&event.id) {
                uses.push(of(path, event.place.clone()));
                uses.push(of(path, format!("{}\n{}", event.title, event.notes)));
            }
        }
        uses
    }

    pub fn rename_links(&mut self, old: &str, new: &str) {
        if let Err(why) = self.move_links(old, NewName::Name(new)) {
            self.acts.refuse(why);
        }
    }

    /// Only this campaign's sessions follow a group or encounter rename.
    pub fn move_links(&mut self, old: &str, new: NewName<'_>) -> Result<(), String> {
        let Some(campaign) = &self.campaign else {
            return Ok(());
        };
        let files = campaign.read_folder()?;
        let others = &files.other_campaigns;
        others.check_destination("")?;
        if matches!(new, NewName::Name(_)) {
            let folder = self.folder.as_deref().unwrap_or(&campaign.path);
            let notes = crate::world::scan_after(campaign, folder, others, None).notes;
            if files
                .entries
                .iter()
                .any(|entry| same_name(&entry.name, old))
                || notes.iter().any(|note| same_name(&note.name, old))
            {
                return Err(format!(
                    "More than one note can answer to {old}. Links were kept. Choose the group in each note before renaming its link."
                ));
            }
        }
        let mut folders = CampaignFolders::new(self.file_owner());
        let mut ours = |path: &Path| folders.check_note(path).is_ok();
        if let Some(draft) = self.draft.as_mut().filter(|draft| ours(&draft.path)) {
            // An edit made outside Splat a moment ago can hold the link.
            draft.follow_disk();
            let typed = draft.unsaved();
            let rename = |body: &mut String| crate::sessions::rename_links(body, old, new);
            if draft.body.own(|body| body.edit(rename)) {
                draft.edited();
                if !typed {
                    draft.save();
                }
            }
        }
        self.reads.forget();
        self.last_scan = None;
        let others = self
            .notes
            .iter()
            .filter(|note| Some(note.id) != self.selected && ours(&note.path));
        let rename = |note: &&Note| crate::sessions::rename_links_in_file(&note.path, old, new);
        let kept: Vec<_> = others
            .filter(|note| rename(note).is_err())
            .map(|note| self.distinct_label(note))
            .collect();
        if !kept.is_empty() {
            let kept = kept.join(", ");
            let (NewName::Name(new) | NewName::File(new)) = new;
            return Err(format!(
                "{kept} could not be changed, and still links {old}. Change the link to {new}."
            ));
        }
        Ok(())
    }

    /// The session notes with a link to this file that shows `old`: the words are the DM's, so a new
    /// name leaves them. With more notes than the words name, also a line for each note.
    pub fn links_that_show(
        &self,
        index: &ContentIndex,
        file: &str,
        old: &str,
    ) -> (String, Option<String>) {
        use splat::content::{links::LinkText, written};
        let root = self.campaign.as_ref().map(|campaign| &*campaign.path);
        let root = root.unwrap_or("".as_ref());
        let old_folded = fold(old);
        let leads = |at: Option<usize>| {
            at.is_some_and(|at| index.items[at].entry.path.trim_end_matches(".md") == file)
        };
        let says = |words: &str| same_name(words.trim(), old);
        let mut folders = CampaignFolders::new(self.file_owner());
        let shown = self.notes.iter().filter_map(|note| {
            folders.check_note(&note.path).ok()?;
            let open = self.open_draft(note.id).map(|draft| draft.body.to_string());
            let text = open.or_else(|| std::fs::read_to_string(&note.path).ok())?;
            // Most notes do not hold the name, and the parser is slow for all of them.
            if !fold(&text).contains(&old_folded) {
                return None;
            }
            let from = NoteFile::session(root, &note.path);
            let by_name = |target: &str| match index.resolve_link(target, Some(&from)) {
                Go::Item(at, _) => Some(at),
                _ => None,
            };
            let written = written::Written::of_note(&text);
            let shows = written.shown().any(|link| {
                let target = link.inside.target;
                let name = LinkText::of(target).name.trim_end_matches(".md");
                says(link.inside.label.unwrap_or(name)) && leads(by_name(target))
            }) || written
                .shown_markdown()
                .any(|(label, to)| says(label) && leads(note_by_path(index, from.path(), to)));
            shows.then(|| from.path().to_owned())
        });
        let shown: Vec<_> = shown.collect();
        let words = match &*shown {
            [] => String::new(),
            [one] => format!("A link in {one} still shows “{old}”."),
            all => format!("Links in {} still show “{old}”.", name_list(all)),
        };
        (
            words,
            (shown.len() > LISTED_NAMES).then(|| shown.join("\n")),
        )
    }

    fn written_session(&self, note: &Note) -> Option<Written> {
        let body = self.open_draft(note.id).map(|draft| draft.body.as_str());
        let body = body.or_else(|| self.folder_read.body_of(note.id))?;
        let body = without_own_heading(body, note, self.campaign_names());
        // Keep the title for heading matches. Recent shows the detail beside equal titles.
        let file = self
            .shares_label(note.id)
            .then(|| self.relative_file(&note.path));
        Some(Written {
            title: note.label(),
            detail: design::joined([
                file.as_deref().unwrap_or_default(),
                "Session note",
                &note.date,
            ]),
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
