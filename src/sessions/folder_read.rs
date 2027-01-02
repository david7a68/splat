//! The session folder as Splat last read it: the one owner of that read (`SessionFolder`).

use super::page::{old_notes::OldNotes, plain_words};
use crate::design::memo::{Changed, Revised, Revision};
use crate::matching::{cut_from, find_ignoring_case};
use crate::persistence::Campaign;
use splat_campaign::file_batch::{Print, owned::Owned};
use splat_content::file_fault::FileFault;
use splat_content_ui::content_workspace::repair_problem;
use splat_content_ui::session_notes::{
    CampaignFolders, NOTE_PATHS, Note, SessionFields, each_note_path, known_notes, order_notes,
};
use splat_session_records::encounters::{PlanForm, PlannedIn};
use splat_session_records::stamp::Stamp;
use std::ops::Range;
use std::sync::Arc;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

pub(super) use splat_content_ui::session_notes::relative_note_path as relative_to;

fn changed(any: bool) -> Changed {
    if any { Changed::Yes } else { Changed::No }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn files_parsed() -> usize {
    PARSED.with(std::cell::Cell::get)
}

/// A session file whose properties Splat cannot read, and the line of the fault.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unreadable {
    pub path: PathBuf,
    /// Its path in the session folder.
    pub name: String,
    pub line: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    note: Option<Note>,
    broken: bool,
    broken_line: Option<usize>,
    text: bool,
    mentions: Vec<String>,
    labels: Vec<(String, String)>,
    listed: super::ListedLoot,
    awards: Vec<(String, bool)>,
    plans: Option<Arc<[PlanForm]>>,
    /// The DM wrote words under What happened.
    happened: bool,
    /// Splat did not make this note: it is no session and has no property of Splat.
    plain: Option<SessionFields>,
}

impl Found {
    fn whole(&self) -> Option<&Note> {
        self.note.as_ref().filter(|_| self.text && !self.broken)
    }
}

struct Kept {
    stamp: Stamp,
    settled: bool,
    found: Found,
    body: Option<Arc<str>>,
    print: Option<Print>,
    seen: u64,
}

#[derive(Default)]
struct Known {
    stamp: Option<Stamp>,
    settled: bool,
    paths: BTreeMap<Uuid, PathBuf>,
}

impl Known {
    fn new(stamp: Option<Stamp>, now: SystemTime, paths: BTreeMap<Uuid, PathBuf>) -> Self {
        Self {
            stamp,
            settled: stamp.is_some_and(|stamp| stamp.settled(now)),
            paths,
        }
    }
}

/// Refusal of the destination itself blocks new sessions. A failed listing
/// below it affects only the notes in that directory.
#[derive(Default, PartialEq)]
enum Unlisted {
    #[default]
    None,
    Root(String),
    Children(Vec<String>),
}

#[derive(Default)]
pub struct SessionFolder {
    campaign: Option<Campaign>,
    folder: Option<PathBuf>,
    files: HashMap<PathBuf, Kept>,
    changed_notes: HashSet<PathBuf>,
    lookup_edits: HashSet<Uuid>,
    scans: u64,
    known: Known,
    now: Option<SystemTime>,
    notes: Vec<Note>,
    unreadable: Vec<Unreadable>,
    /// Why Splat could not list a folder in the session folder.
    unlisted: Unlisted,
    /// Splat could not read a note, here or in a folder below.
    any_unread: bool,
    old_notes: OldNotes,
    planned: Revised<PlannedIn>,
    remember_due: bool,
    words: super::search::Search,
    /// It goes up at each read of a note and each removal.
    words_revision: u64,
    /// The sessions with a folder of recordings. It stays when the DM deletes the audio: the
    /// session was played.
    recorded: Revised<HashSet<Uuid>>,
    recordings_without_notes: splat_content::content::FoldersWithoutNotes,
}

pub(super) fn body_term<'a>(note: &Note, query: &'a str) -> Option<&'a str> {
    let label = format!("{} {}", note.label(), note.date).to_lowercase();
    splat_content::matching::words(query).find(|word| !label.contains(word))
}

/// The first line of `body` that holds `needle`, as its reader sees it and cut at words, with the
/// bytes of `body` that show the match. When only the target of a link holds the match, the line
/// names the target too: `Reeds (ferryman)`. A match in a comment gives the words of the comment.
pub fn excerpt(body: &str, needle: &str) -> Option<(Range<usize>, String)> {
    // The narrowest row still has room for the match after so few letters.
    excerpt_with(body, needle, |words, hit| {
        cut_from(words, hit.start, 8, 120)
    })
}

/// The caller decides how much of the matching line to show. Keep the original
/// Markdown range for opening it, even when a link has different words.
pub(crate) fn excerpt_with<T>(
    body: &str,
    needle: &str,
    show: impl Fn(&str, Range<usize>) -> T,
) -> Option<(Range<usize>, T)> {
    // The list finds a part of a number too.
    let first = |words: &str| {
        let mut places = find_ignoring_case(words, 0..words.len(), needle).into_iter();
        places.next()
    };
    let hit = first(body)?;
    let start = body[..hit.start].rfind('\n').map_or(0, |end| end + 1);
    let end = body[hit.end..].find('\n');
    let end = end.map_or(body.len(), |end| hit.end + end);
    let read = |targets| {
        let line = plain_words(body, start..end, targets);
        let found = first(&line.shown)?;
        Some((line.source(&found), show(&line.shown, found)))
    };
    read(false).or_else(|| read(true)).or_else(|| {
        let from = body[start..hit.start].rfind("<!--");
        let from = from.map_or(start, |at| start + at + "<!--".len());
        let to = body[hit.end..end].find("-->");
        let words = body[from..to.map_or(end, |at| hit.end + at)].trim();
        let found = first(words)?;
        Some((hit, show(words, found)))
    })
}

impl SessionFolder {
    pub(super) fn scans(&self) -> u64 {
        self.scans
    }

    pub fn scan(&mut self, folder: &Path, now: SystemTime) -> bool {
        self.scan_preferring(folder, now, None, None)
    }

    pub(super) fn belongs_to(&self, folder: &Path, campaign: Option<&Campaign>) -> bool {
        self.folder.as_deref() == Some(folder)
            && self.campaign.as_ref().map(Campaign::place) == campaign.map(Campaign::place)
    }

    /// Undo of a separation restores which of the copies the DM was editing.
    pub(super) fn scan_preferring(
        &mut self,
        folder: &Path,
        now: SystemTime,
        preferred: Option<(Uuid, &Path)>,
        campaign: Option<&Campaign>,
    ) -> bool {
        let fresh = !self.belongs_to(folder, campaign);
        if fresh {
            *self = Self {
                campaign: campaign.cloned(),
                folder: Some(folder.to_owned()),
                ..Self::default()
            };
        }
        self.now = Some(now);
        self.scans += 1;
        let scan = self.scans;
        let mut changed = fresh;
        let (mut paths, mut unlisted) = (Vec::new(), Vec::new());
        let owner = campaign.map(|c| c.files_in(folder));
        let at_root = owner.as_ref().is_some_and(|files| files.root == folder);
        let mut folders = CampaignFolders::new(owner);
        let refused = each_note_path(folder, &mut folders, &mut |found| match found {
            Ok(path) => paths.push(path),
            Err((folder, error)) => unlisted.push(FileFault::read(&folder, &error).message()),
        });
        // At the root the refusal names only the manifest.
        let unlisted = match refused {
            Some(why) if at_root => Unlisted::Root(format!(
                "{}: {why}",
                splat_content::file_fault::shown(folder)
            )),
            Some(why) => Unlisted::Root(why),
            None if unlisted.is_empty() => Unlisted::None,
            None => Unlisted::Children(unlisted),
        };
        changed |= self.unlisted != unlisted;
        self.unlisted = unlisted;
        for path in paths {
            let Some(stamp) = Stamp::at(&path) else {
                continue;
            };
            if let Some(kept) = self.files.get_mut(&path) {
                kept.seen = scan;
                if kept.stamp == stamp && kept.settled {
                    continue;
                }
            }
            changed |= self.take(path, stamp, now);
        }
        let (words, revision) = (&mut self.words, &mut self.words_revision);
        self.files.retain(|path, kept| {
            if kept.seen != scan {
                if let Some(note) = &kept.found.note {
                    words.forget(path, note.id);
                }
                *revision += 1;
                changed = true;
            }
            kept.seen == scan
        });
        let recordings = folder.join(super::RECORDINGS);
        let recorded = folders
            .owned_children(&recordings, &mut self.recordings_without_notes, now)
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok());
        self.recorded.set(recorded.collect());
        changed |= self.follow_known(folder, now);
        changed |= preferred.is_some();
        if changed {
            self.list(folder, preferred);
        }
        changed
    }

    fn take(&mut self, path: PathBuf, stamp: Stamp, now: SystemTime) -> bool {
        let bytes = fs::read(&path).ok();
        let opened = bytes.is_some();
        let print = bytes.as_deref().map(Print::of);
        if let Some(kept) = self.files.get_mut(&path)
            && opened
            && kept.print == print
        {
            kept.stamp = stamp;
            kept.settled = stamp.settled(now);
            kept.seen = self.scans;
            return false;
        }
        let before = self.files.remove(&path).map(|kept| kept.found);
        let last = before.as_ref().and_then(|before| before.note.clone());
        let last = last.filter(|note| self.row_path(note.id) == Some(&path));
        let (found, body) = found_in(&path, bytes, last);
        for note in [before.as_ref(), Some(&found)].into_iter().flatten() {
            self.lookup_edits.extend(note.whole().map(|note| note.id));
        }
        if before.is_some() && found.whole().is_some() {
            self.changed_notes.insert(path.clone());
        }
        if let Some(note) = before.as_ref().and_then(|file| file.note.as_ref())
            && found.note.as_ref().is_none_or(|after| after.id != note.id)
        {
            self.words.forget(&path, note.id);
        }
        if let Some(note) = &found.note {
            self.words
                .put(&path, note, body.as_deref().unwrap_or_default());
        }
        self.words_revision += 1;
        // The list of old notes holds the print, so a plain note with other words is a change.
        let changed = before.as_ref() != Some(&found) || found.plain.is_some();
        let kept = Kept {
            stamp,
            settled: stamp.settled(now) && opened,
            found,
            body,
            print,
            seen: self.scans,
        };
        self.files.insert(path, kept);
        changed
    }

    /// The words of a session note as Splat read them last.
    pub(super) fn body(&self, path: &Path) -> Option<&Arc<str>> {
        self.files.get(path)?.body.as_ref()
    }

    pub(super) fn take_lookup_edits(&mut self) -> HashSet<Uuid> {
        std::mem::take(&mut self.lookup_edits)
    }

    pub fn take_changed_notes(&mut self) -> HashSet<PathBuf> {
        std::mem::take(&mut self.changed_notes)
    }

    pub fn note_print(&self, path: &Path) -> Option<Print> {
        let kept = self.files.get(path)?;
        kept.found.whole().and(kept.print)
    }

    /// A single file after its editor, link update or reward has checked the campaign.
    pub(super) fn read_checked(&mut self, path: &Path, now: SystemTime) -> bool {
        let (Some(stamp), Some(kept)) = (Stamp::at(path), self.files.get(path)) else {
            return false;
        };
        let changed =
            (kept.stamp != stamp || !kept.settled) && self.take(path.to_owned(), stamp, now);
        if changed && let Some(folder) = self.folder.clone() {
            self.list(&folder, None);
        }
        changed
    }

    fn follow_known(&mut self, folder: &Path, now: SystemTime) -> bool {
        let stamp = Stamp::at(&folder.join(NOTE_PATHS));
        if stamp == self.known.stamp && (stamp.is_none() || self.known.settled) {
            return false;
        }
        let known = Known::new(stamp, now, known_notes(folder));
        let changed = known.paths != self.known.paths;
        self.known = known;
        changed
    }

    fn list(&mut self, folder: &Path, preferred: Option<(Uuid, &Path)>) {
        let (mut notes, mut kept) = (Vec::with_capacity(self.files.len()), Vec::new());
        self.unreadable.clear();
        for (path, file) in &self.files {
            match file.found.whole() {
                Some(note) => notes.push(note.clone()),
                None => kept.extend(file.found.note.clone()),
            }
            if file.found.broken {
                let name = self.relative_file(path);
                self.unreadable.push(Unreadable {
                    path: path.clone(),
                    name,
                    line: file.found.broken_line,
                });
            }
        }
        self.unreadable.sort();
        let unread = |file: &Kept| file.found.broken || !file.found.text;
        self.any_unread = !self.unlisted().is_empty() || self.files.values().any(unread);
        let plain = self
            .files
            .iter()
            .filter_map(|(at, file)| Some((at.clone(), file.print?, file.found.plain.as_ref()?)));
        self.old_notes = OldNotes::new(folder, plain);
        let ids: HashSet<Uuid> = notes.iter().map(|note: &Note| note.id).collect();
        notes.extend(kept.into_iter().filter(|note| !ids.contains(&note.id)));
        let mut known = std::borrow::Cow::Borrowed(&self.known.paths);
        if let Some((id, path)) = preferred
            && let Ok(relative) = path.strip_prefix(folder)
        {
            known.to_mut().insert(id, relative.to_owned());
        }
        let notes = order_notes(folder, notes, &known);
        self.words.sort(&self.notes, &notes);
        self.notes = notes;
        self.remember_due = true;
        self.follow_plans(folder);
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    fn row_path(&self, id: Uuid) -> Option<&PathBuf> {
        Some(&self.notes[*self.words.rows().get(&id)?].path)
    }

    fn found(&self, id: Uuid) -> Option<&Found> {
        Some(&self.files.get(self.row_path(id)?)?.found)
    }

    pub(super) fn unique(&self, id: Uuid) -> Option<&Note> {
        let note = self.notes.get(*self.words.rows().get(&id)?)?;
        self.found(id)?.whole()?;
        note.also.is_empty().then_some(note)
    }

    pub(super) fn prior_xp(&self, id: Uuid, book: &crate::timeline::Book) -> Option<bool> {
        if self.any_unread {
            return None;
        }
        let earlier = self.notes[*self.words.rows().get(&id)? + 1..].iter();
        let mut awards = earlier.map(|note| &self.files[&note.path].found.awards);
        awards.find_map(|awards| {
            let (_, xp) = awards
                .iter()
                .rfind(|(event, _)| book.is_played_fight(event))?;
            Some(*xp)
        })
    }

    pub(super) fn matches(&self, words: &str) -> super::search::Matches {
        self.words.find(words)
    }

    pub(super) fn rows(&self) -> &HashMap<Uuid, usize> {
        self.words.rows()
    }

    pub(super) fn shared_number(&self, number: u32) -> bool {
        self.words.shared_number(number)
    }

    #[cfg(test)]
    pub(super) fn search(&self, search: &str) -> Option<HashSet<Uuid>> {
        splat_content::matching::words(search).next()?;
        let rows = self.matches(&search.to_lowercase());
        Some((0..rows.len()).map(|row| rows.id(row).unwrap()).collect())
    }

    pub(super) fn relative_file(&self, path: &Path) -> String {
        relative_to(path, self.folder.as_deref())
    }

    /// A label for a missing owner, never a destination for a write.
    pub(super) fn last_file(&self, session: Uuid) -> Option<String> {
        self.known
            .paths
            .get(&session)
            .map(|path| path.display().to_string())
    }

    pub(super) fn excerpt(&self, note: &Note, query: &str) -> Option<String> {
        let needle = body_term(note, query)?;
        std::iter::once(&note.path)
            .chain(&note.also)
            .find_map(|path| {
                let body = self.body(path)?;
                let (_, line) = excerpt(body, needle)?;
                Some(match path == &note.path {
                    true => line,
                    false => format!("{} · {line}", self.relative_file(path)),
                })
            })
    }

    pub fn words_revision(&self) -> u64 {
        self.words_revision
    }

    pub fn unreadable(&self) -> &[Unreadable] {
        &self.unreadable
    }

    pub fn unlisted(&self) -> &[String] {
        match &self.unlisted {
            Unlisted::None => &[],
            Unlisted::Root(why) => std::slice::from_ref(why),
            Unlisted::Children(folders) => folders,
        }
    }

    pub(super) fn root_refusal(&self) -> Option<&str> {
        match &self.unlisted {
            Unlisted::Root(why) => Some(why),
            _ => None,
        }
    }

    pub fn any_unread(&self) -> bool {
        self.any_unread
    }

    pub fn old_notes(&self) -> &OldNotes {
        &self.old_notes
    }

    pub fn planned(&self) -> &Revised<PlannedIn> {
        &self.planned
    }

    fn follow_plans(&mut self, folder: &Path) {
        let (notes, rows, files) = (&self.notes, self.words.rows(), &self.files);
        let plans = |note: &Note| files.get(&note.path)?.found.plans.clone();
        self.planned.revise(|planned| {
            let mut any = false;
            for note in notes {
                if let Some(plans) = plans(note) {
                    let file = note.path.strip_prefix(folder).unwrap_or(&note.path);
                    any |= planned.put(note.id, note.number, file, plans);
                }
            }
            any |=
                planned.keep_only(|id| rows.get(id).is_some_and(|at| plans(&notes[*at]).is_some()));
            changed(any)
        });
    }

    pub fn mentions_of(&self, id: Uuid) -> &[String] {
        self.found(id).map_or(&[], |found| &found.mentions)
    }

    /// Whether the folder holds a record of its play: words under What happened, or a recording.
    /// `None`: Splat cannot read the note.
    pub(super) fn was_played(&self, id: Uuid) -> Option<bool> {
        let found = self.found(id).filter(|found| found.whole().is_some())?;
        Some(found.happened || self.recorded.contains(&id))
    }

    /// They change when `was_played` can have another answer.
    pub(super) fn play_facts(&self) -> (u64, Revision) {
        (self.words_revision, self.recorded.revision())
    }

    pub fn labels_of(&self, id: Uuid) -> &[(String, String)] {
        self.found(id).map_or(&[], |found| &found.labels)
    }

    pub(super) fn body_of(&self, note: Uuid) -> Option<&str> {
        self.body(self.row_path(note)?).map(|body| &**body)
    }

    pub(super) fn event_loot(&self, id: Uuid) -> Option<&super::ListedLoot> {
        let found = self.found(id)?;
        found.whole().map(|_| &found.listed)
    }

    pub fn remember(&mut self) -> Result<(), String> {
        let (Some(folder), Some(now)) = (self.folder.clone(), self.now) else {
            return Ok(());
        };
        if !std::mem::take(&mut self.remember_due) {
            return Ok(());
        }
        let mut paths = self.known.paths.clone();
        for note in &self.notes {
            let relative = note.path.strip_prefix(&folder).unwrap_or(&note.path);
            paths.insert(note.id, relative.into());
        }
        if paths == self.known.paths {
            return Ok(());
        }
        let path = folder.join(NOTE_PATHS);
        if let Some(campaign) = &self.campaign {
            campaign.files_in(&folder).check_note(&path)?;
        }
        let text = serde_json::to_string_pretty(&paths).map_err(|error| error.to_string())?;
        let written = super::replace_owned_io(Owned::NotePaths { sessions: &folder }, &text);
        if let Err(error) = written {
            self.remember_due = true;
            return Err(super::not_saved(&error));
        }
        if let Some(campaign) = &self.campaign {
            campaign.files_in(&folder).note_written(&path);
        }
        self.known = Known::new(Stamp::at(&path), now, paths);
        Ok(())
    }
}

pub fn timeline_labels(body: &str) -> Vec<(String, String)> {
    let mut labels = Vec::new();
    crate::timeline::each_reference(body, |_, _, id, label| {
        if let Some(label) = label {
            labels.push((id.to_owned(), label.to_owned()));
        }
    });
    labels
}

fn found_in(path: &Path, bytes: Option<Vec<u8>>, last: Option<Note>) -> (Found, Option<Arc<str>>) {
    let kept = Found {
        note: last,
        ..Found::default()
    };
    let Some(Ok(text)) = bytes.map(String::from_utf8) else {
        return (kept, None);
    };
    #[cfg(any(test, feature = "test-support"))]
    PARSED.with(|parsed| parsed.set(parsed.get() + 1));
    let fields = SessionFields::read(&text);
    let Some(note) = fields.note(path) else {
        let broken = fields.claims_session(&text);
        let found = match broken {
            true => Found {
                broken,
                broken_line: repair_problem(&path.to_string_lossy(), &text).1,
                text: true,
                mentions: crate::timeline::ids_in_file(&text),
                ..kept
            },
            false => Found {
                text: true,
                plain: (!splat_content_ui::session_notes::properties_yaml(&text)
                    .is_some_and(crate::world::is_own_file))
                .then_some(fields),
                ..Found::default()
            },
        };
        return (found, None);
    };
    let body: Arc<str> = super::normalise_line_endings(super::body_of(&text)).into();
    let blocks = super::outline(&body);
    let awards = blocks.iter().filter(|block| !block.review);
    let headings = super::headings(&body);
    let plans = super::plan_entries_in(&headings);
    let plans = plans.iter().map(super::PlanEntry::form);
    let found = Found {
        note: Some(note),
        broken: false,
        broken_line: None,
        text: true,
        mentions: crate::timeline::ids_in_file(&text),
        labels: timeline_labels(&body),
        awards: awards
            .map(|block| (block.id.to_owned(), block.xp.is_some()))
            .collect(),
        listed: super::listed_blocks(blocks),
        plans: Some(plans.filter(PlanForm::may_plan).collect()),
        happened: super::page::written_prose(&headings).is_some(),
        plain: None,
    };
    (found, Some(body))
}
