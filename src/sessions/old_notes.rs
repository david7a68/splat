//! Notes in the session folder that Splat did not make, such as those of an Obsidian vault. The DM
//! can use them as sessions: Splat writes the four properties of a session, as one act.
use super::*;
use crate::design::{HasUndo, ResultOrder, acts::Redo};
use crate::sessions::path_name;
use crate::timeline::RemovingSessions;
use splat_campaign::file_batch::{Change, FileAct, Print, Refusal};
use splat_content_ui::note_template::{Date, note_from};
use splat_content_ui::session_notes::SessionFields;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

/// More files than this wait for the disk on a thread of their own.
const AT_ONCE: usize = 100;
const UNDO: &str = "Undo use as sessions";

#[derive(Clone, Debug, PartialEq)]
pub struct OldNote {
    path: PathBuf,
    /// The path in the session folder: two folders can have a file of one name.
    pub file: String,
    seen: Print,
    existing: SessionFields,
    /// None keeps the file a World note.
    pub number: Option<u32>,
    pub date: Option<String>,
    pub title: String,
    /// How many files give this number. Zero for an unnumbered note.
    pub uses: usize,
}

/// The first date with the year first, and the words without it. In another order the day and the
/// month are not clear.
fn date_in(stem: &str) -> (Option<String>, String) {
    let digit = |at: usize| stem.as_bytes().get(at).is_some_and(u8::is_ascii_digit);
    for at in (0..stem.len()).filter(|at| digit(*at) && (*at == 0 || !digit(at - 1))) {
        for end in [at + 10, at + 8] {
            let part = stem
                .get(at..end)
                .filter(|part| part.is_ascii() && !digit(end));
            let date = part.map(|part| match part.len() {
                8 => format!("{}-{}-{}", &part[..4], &part[4..6], &part[6..]),
                _ => part.replace(['.', '_', ' '], "-"),
            });
            if let Some(date) = date.filter(|date| Date::parse(date).is_some()) {
                return (Some(date), format!("{} {}", &stem[..at], &stem[end..]));
            }
        }
    }
    (None, stem.to_owned())
}

fn trimmed(words: &str) -> &str {
    words.trim_matches(|c: char| c.is_whitespace() || "-–—_:.,#()[]".contains(c))
}

/// The number and the title. In doubt there is no number: the name is one, starts with `Session`
/// and one, or starts with one and a separator.
fn number_in(name: &str) -> Option<(u32, &str)> {
    let letters = |words: &str| {
        words
            .find(|c: char| !c.is_alphabetic())
            .unwrap_or(words.len())
    };
    let (word, rest) = name.split_at(letters(name));
    let led = ["session", "sitzung", "s"].contains(&&*word.to_lowercase());
    let from = match led {
        true => rest.trim_start_matches([' ', '_', '-', '#', '.', ':']),
        false => name,
    };
    let end = from
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(from.len());
    let (number, after) = from.split_at(end);
    let title = trimmed(after);
    let separated = after
        .trim_start()
        .starts_with(['-', '–', '—', '_', ':', '.', ')']);
    let clear = after.is_empty() || separated || led && !after.starts_with(char::is_alphabetic);
    // `12_03_2024`, `Session 4-5`, `12. March` and `2024 - Mill` have another number.
    let part = separated && title.starts_with(|c: char| c.is_ascii_digit());
    let month = title[..letters(title)].to_lowercase();
    let mut months =
        "january february march april may june july august september october november \
                      december"
            .split(' ');
    let month = month.len() >= 3 && months.any(|name| name.starts_with(&month));
    let year = number.len() == 4 && (number.starts_with("19") || number.starts_with("20"));
    if !clear || part || month || year || number.len() > 4 {
        return None;
    }
    // `Session 1 (2)` is a copy, and `2` is no title.
    let title = if title.contains(char::is_alphabetic) {
        title
    } else {
        ""
    };
    Some((number.parse().ok()?, title))
}

/// A sync tool keeps the other version of a note under such a name.
fn is_conflict_copy(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains(".sync-conflict-") || name.contains("conflicted copy")
}

/// The notes in the folder that are not sessions: those with a number, in its order, then the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OldNotes {
    pub rows: Arc<[OldNote]>,
    count: usize,
}

impl OldNotes {
    pub(in crate::sessions) fn new<'a>(
        folder: &Path,
        notes: impl IntoIterator<Item = (PathBuf, Print, &'a SessionFields)>,
    ) -> Self {
        let notes = notes.into_iter();
        let notes = notes.filter(|(path, ..)| !is_conflict_copy(&path_name(path)));
        let mut rows: Vec<_> = notes
            .map(|(path, seen, existing)| {
                let (date, name) = date_in(&path.file_stem().unwrap_or_default().to_string_lossy());
                let name = trimmed(&name);
                let (number, title) = number_in(name).unzip();
                // A number in the name makes a file eligible. Its properties
                // take precedence over what the name suggests.
                let number = number.map(|n| existing.number.unwrap_or(n));
                let date = existing
                    .date
                    .clone()
                    .or(date)
                    .filter(|date| !date.is_empty());
                let title = existing.title.as_deref().or(title).unwrap_or(name);
                let file = path.strip_prefix(folder).unwrap_or(&path);
                OldNote {
                    number,
                    date,
                    title: title.to_owned(),
                    existing: existing.clone(),
                    uses: 0,
                    file: file.to_string_lossy().into_owned(),
                    path,
                    seen,
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            let key = |row: &OldNote| (row.number.is_none(), row.number);
            key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
        });
        let count = rows.partition_point(|row| row.number.is_some());
        for same in rows[..count].chunk_by_mut(|a, b| a.number == b.number) {
            let count = same.len();
            same.iter_mut().for_each(|row| row.uses = count);
        }
        let rows = rows.into();
        Self { rows, count }
    }

    /// The notes that can be sessions.
    pub fn count(&self) -> usize {
        self.count
    }

    fn usable(&self) -> &[OldNote] {
        &self.rows[..self.count]
    }

    pub(super) fn last_number(&self) -> u32 {
        self.usable().last().and_then(|row| row.number).unwrap_or(0)
    }
}

/// The words of the note with the properties of a session. A property that the note has stays.
fn as_session(text: &str, row: &OldNote) -> Result<String, String> {
    let mut own = serde_yaml_ng::Mapping::new();
    let id = crate::hermetic::new_uuid().to_string();
    own.insert("session_id".into(), id.into());
    if row.existing.number.is_none()
        && let Some(number) = row.number
    {
        own.insert("session_number".into(), number.into());
    }
    if row.existing.title.is_none() && !row.title.is_empty() {
        own.insert("session_title".into(), row.title.clone().into());
    }
    if row.existing.date.is_none()
        && let Some(date) = &row.date
    {
        own.insert("session_date".into(), date.clone().into());
    }
    note_from(&crate::sessions::normalise_line_endings(text), &own, "")
}

/// The old and the new words of a file, while it holds what Splat read.
fn words_of(row: &OldNote) -> Result<(String, String), String> {
    let file = Path::new(&row.file);
    let bytes = std::fs::read(&row.path).map_err(|error| Refusal::Unreadable(error).words(file))?;
    let same = Print::of(&bytes) == row.seen;
    let old = String::from_utf8(bytes).ok().filter(|_| same);
    let old = old.ok_or_else(|| Refusal::Changed.words(file))?;
    let new = as_session(&old, row)
        .map_err(|_| format!("Splat cannot read the properties of {}.", row.file))?;
    Ok((old, new))
}

type Files = Arc<Mutex<FileAct<String, String>>>;

/// Only the files from this review can take part in a retry.
#[derive(Clone, Default)]
struct Press {
    reviewed: Vec<OldNote>,
    why: String,
}

/// The press, its Undo or its Redo. Each one changes all of the files, or none.
#[derive(Clone)]
pub(super) struct Step {
    files: Files,
    id: ResultOrder,
    /// For the press: why some files take no part.
    press: Option<Press>,
}

/// The write on a thread of its own.
#[derive(Default)]
pub(super) enum OldWrite {
    #[default]
    Idle,
    Writing {
        step: Step,
        /// Only Undo removes IDs. The writer holds the files' lock until it is done.
        removing: Rc<RemovingSessions>,
        receiver: mpsc::Receiver<Result<(), String>>,
    },
    /// For the frame in which it ended: whether it changed all the files.
    Ended(bool),
}

fn swap(
    files: &Files,
    campaign: Option<&crate::sessions::CampaignFiles>,
    folder: Option<&Path>,
) -> Result<(), String> {
    let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(campaign) = campaign {
        campaign.check_files(files.files().iter().map(|file| file.path.as_path()))?;
    }
    files
        .swap_relative_to(folder)
        .map_err(|why| format!("{why} No note changed."))
}

impl Sessions {
    pub fn old_notes(&self) -> &OldNotes {
        self.folder_read.old_notes()
    }

    /// Splat writes the files now.
    pub fn using_old_notes(&self) -> bool {
        matches!(self.old_write, OldWrite::Writing { .. })
    }

    /// Why work that needs this session's ID must wait, even while its note is still there.
    pub fn session_use_blocked(&self, session: Uuid) -> Option<&'static str> {
        let OldWrite::Writing { removing, .. } = &self.old_write else {
            return None;
        };
        removing.blocked(session)
    }

    /// Whether the write that ended in this frame changed all the files.
    pub fn used_old_notes(&self) -> Option<bool> {
        match self.old_write {
            OldWrite::Ended(all) => Some(all),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn use_old_notes(&mut self) {
        self.use_reviewed(self.old_notes().clone());
    }

    pub fn use_reviewed(&mut self, old: OldNotes) {
        let reviewed = old.usable().to_vec();
        self.convert(Press {
            reviewed,
            why: String::new(),
        });
    }

    fn convert(&mut self, mut press: Press) {
        if self.using_old_notes() || self.identity_undo.is_some() {
            return;
        }
        let (mut files, mut left) = (Vec::new(), Vec::new());
        for row in &press.reviewed {
            match words_of(row) {
                // The act starts as one that was undone.
                Ok((after, before)) => files.push(Change {
                    path: row.path.clone(),
                    before,
                    after,
                }),
                Err(why) => left.push(why),
            }
        }
        press.why = match &*left {
            [] if files.is_empty() => "No note is left to use as a session.".to_owned(),
            [] => String::new(),
            [why] => why.clone(),
            [why, ..] => format!("{} notes were not changed. The first is: {why}", left.len()),
        };
        if files.is_empty() {
            self.refresh();
            return self.offer_rest(press);
        }
        let press = Step {
            files: Arc::new(Mutex::new(FileAct::completed(files))),
            id: ResultOrder::step(HasUndo::Later),
            press: Some(press),
        };
        if let Err(why) = self.write_old(press, Rc::default()) {
            self.acts.refuse(why);
        }
    }

    fn offer_rest(&mut self, mut press: Press) {
        self.acts.refuse(std::mem::take(&mut press.why));
        if !self.gv_none_yet() && !press.reviewed.is_empty() {
            self.acts
                .offer("Use the rest as sessions", move |sessions| {
                    sessions.retry(&press);
                });
        }
    }

    /// The DM can repair a file before trying again. Show any new session
    /// details before accepting them, and never add a new path to the press.
    fn retry(&mut self, press: &Press) {
        self.refresh();
        let current: HashMap<_, _> = self
            .old_notes()
            .usable()
            .iter()
            .map(|row| (&row.path, row))
            .collect();
        let mut next = Press::default();
        for old in &press.reviewed {
            let Some(&row) = current.get(&old.path) else {
                continue;
            };
            if (old.number, &old.title, &old.date) != (row.number, &row.title, &row.date) {
                // Show one change at a time. Others still need their own review.
                if !next.why.is_empty() {
                    next.reviewed.push(old.clone());
                    continue;
                }
                let number = row.number.unwrap();
                let date = row.date.as_deref().unwrap_or("No date");
                next.why = format!(
                    "Check {} before trying again. Session {number} · {date} · {}",
                    row.file, row.title
                );
            }
            next.reviewed.push(row.clone());
        }
        if next.reviewed.is_empty() && !current.is_empty() {
            self.finish_review();
        } else if next.why.is_empty() {
            self.convert(next);
        } else {
            self.offer_rest(next);
        }
    }

    /// A retry can exhaust the reviewed paths either before or after a write.
    /// The latest scan still lists numbered files that the DM has not reviewed.
    fn finish_review(&mut self) {
        if !self.folder_missing()
            && let Some(left) = self.old_notes().usable().first()
        {
            self.acts.refuse(format!(
                "No reviewed note remains to import. Splat skipped {}. To review new or renamed notes, \
                 undo each import before editing the sessions. Start with “{UNDO}”. \
                 Ctrl+Z also takes back changes made between imports.",
                left.file
            ));
        }
    }

    /// Hold the next background write after its checks and before it touches a file.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_old_write(&mut self) -> impl FnOnce() + use<> {
        let (release, wait) = mpsc::channel();
        assert!(self.hold_old_write.replace(wait).is_none());
        move || release.send(()).unwrap()
    }

    fn write_old(&mut self, step: Step, removing: Rc<RemovingSessions>) -> Result<(), String> {
        let count = step.files.lock().map_or(0, |files| files.files().len());
        if count <= AT_ONCE {
            let wrote = swap(
                &step.files,
                self.file_owner().as_ref(),
                self.folder.as_deref(),
            );
            return self.wrote_old(step, wrote, true);
        }
        let (sender, receiver) = mpsc::channel();
        let files = Arc::clone(&step.files);
        let campaign = self.file_owner();
        let folder = self.folder.clone();
        self.old_write = OldWrite::Writing {
            step,
            removing,
            receiver,
        };
        #[cfg(any(test, feature = "test-support"))]
        let wait = self.hold_old_write.take();
        std::thread::spawn(move || {
            #[cfg(any(test, feature = "test-support"))]
            if let Some(wait) = wait
                && wait.recv().is_err()
            {
                return Ok(());
            }
            sender.send(swap(&files, campaign.as_ref(), folder.as_deref()))
        });
        Ok(())
    }

    pub(super) fn poll_old_notes(&mut self, ctx: &StateContext) {
        let OldWrite::Writing { receiver, .. } = &self.old_write else {
            self.old_write = OldWrite::Idle;
            return;
        };
        let wrote = match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                return ctx.request_repaint_after(Duration::from_millis(50));
            }
            wrote => wrote.unwrap_or_else(|_| Err("The write stopped.".to_owned())),
        };
        if let OldWrite::Writing { step, .. } = std::mem::take(&mut self.old_write) {
            let (id, press) = (step.id, step.press.is_some());
            let all = wrote.is_ok() && step.press.as_ref().is_none_or(|press| press.why.is_empty());
            self.old_write = OldWrite::Ended(all);
            // The DM can be in another place by now, and types there.
            let answer = self.wrote_old(step, wrote, !id.input_since());
            if !press {
                self.record_identity_answer(id, answer);
            }
        }
    }

    /// `waits`: the DM did nothing since the press.
    fn wrote_old(
        &mut self,
        step: Step,
        wrote: Result<(), String>,
        waits: bool,
    ) -> Result<(), String> {
        // It keeps a draft with unsaved words, also when its session is gone.
        self.read_folder();
        let gone = match self.selected {
            Some(id) => self.gv_note_of(id).is_none(),
            None => true,
        };
        let opens = gone && self.draft.is_none() && self.form.is_none();
        if opens {
            self.select(self.opens_with());
        }
        // The button of the press goes away, so the note that opens takes the keyboard.
        if let Some(draft) = self
            .draft
            .as_ref()
            .filter(|_| opens && waits && step.press.is_some())
        {
            self.focus_notes = Some(super::note::NoteLine::Created(draft.body.revision()));
        }
        let Some(mut press) = step.press else {
            return wrote;
        };
        if let Err(fault) = wrote {
            press.why = fault;
        } else {
            let count = {
                let files = step.files.lock().unwrap_or_else(PoisonError::into_inner);
                if !press.why.is_empty() {
                    let written: HashSet<_> = files.files().iter().map(|file| &file.path).collect();
                    press.reviewed.retain(|row| !written.contains(&row.path));
                }
                files.files().len()
            };
            let words = design::count(count, "note is now a session.", "notes are now sessions.");
            let (id, undo) = (
                step.id,
                Step {
                    press: None,
                    ..step
                },
            );
            let page = super::files::EACH_PAGE;
            self.acts
                .swap_at(id, page, words, UNDO, Redo::NoWords, move |sessions| {
                    let step = undo.clone();
                    sessions.with_timeline(id, move |sessions, book, runs| {
                        let ids = sessions.may_swap(&step, book, runs)?;
                        let removing = book.removing_sessions(ids);
                        sessions.write_old(step, removing)
                    })
                });
        }
        if press.why.is_empty() {
            self.finish_review();
        } else {
            self.offer_rest(press);
        }
        Ok(())
    }

    /// Check the files and keep the IDs that this write will remove.
    fn may_swap(
        &mut self,
        step: &Step,
        book: &Book,
        runs: &SavedRuns,
    ) -> Result<BTreeSet<Uuid>, String> {
        let files = step.files.lock().unwrap_or_else(PoisonError::into_inner);
        let paths: BTreeSet<_> = files
            .files()
            .iter()
            .map(|file| file.path.as_path())
            .collect();
        let ours = |path: &Path| paths.contains(path);
        let mut folders = crate::sessions::CampaignFolders::new(self.file_owner());
        for path in &paths {
            folders.check_note(path)?;
        }
        self.check_drafts(
            |path, _| ours(path),
            || "Save or discard this draft to undo.".to_owned(),
        )?;
        if let Some(path) = files.saved_since() {
            let file = self.relative_file(path);
            return Err(format!("{file} has new words since then. No note changed."));
        }
        let mut ids = BTreeSet::new();
        if self.acts.applied(step.id) == Some(true) {
            files
                .verify_relative_to(self.folder.as_deref())
                .map_err(|why| format!("{why} No note changed."))?;
            let removing = self.notes.iter().filter(|note| ours(&note.path));
            for note in removing {
                if !note.also.is_empty() {
                    return Err(format!(
                        "{} has another copy. Check the files first.",
                        self.distinct_label(note)
                    ));
                }
                ids.insert(note.id);
            }
            if ids.len() != paths.len() {
                return Err("The session files changed. Check the files and try again.".into());
            }
            self.may_remove_sessions(book, runs, &ids, None)?;
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(
        clippy::disallowed_methods,
        reason = "write the old notes in a temporary folder"
    )]
    fn preview(names: &[&str], text: &str) -> Arc<[OldNote]> {
        let folder = tempfile::tempdir().unwrap();
        for name in names {
            let file = folder.path().join(format!("{name}.md"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let mut scan = crate::sessions::folder_read::SessionFolder::default();
        scan.scan(folder.path(), std::time::UNIX_EPOCH);
        scan.old_notes().rows.clone()
    }

    fn rows(names: &[&str]) -> Arc<[OldNote]> {
        preview(names, "")
    }

    #[test]
    fn a_file_name_gives_the_number_the_date_and_the_title() {
        for (stem, number, date, title) in [
            ("12", Some(12), "", ""),
            ("Session 12 - The Bell", Some(12), "", "The Bell"),
            ("Sitzung 3", Some(3), "", ""),
            ("012_Mill", Some(12), "", "Mill"),
            ("03. Ash & Salt", Some(3), "", "Ash & Salt"),
            ("2024-03-12 Session 4", Some(4), "2024-03-12", ""),
            ("S07 (2024.03.12) Mill", Some(7), "2024-03-12", "Mill"),
            ("Session_2_20240312", Some(2), "2024-03-12", ""),
            ("Session 1 (2)", Some(1), "", ""),
            ("Session 3 12-03-2024", Some(3), "", ""),
            // In doubt there is no number.
            ("2024-03-12 Mill", None, "2024-03-12", "Mill"),
            ("12 March 2024", None, "", "12 March 2024"),
            ("12. March", None, "", "12. March"),
            ("Session 1 March 2024", None, "", "Session 1 March 2024"),
            ("12_03_2024", None, "", "12_03_2024"),
            ("240312 Mill", None, "", "240312 Mill"),
            ("240312 - Mill", None, "", "240312 - Mill"),
            ("2024 Mill", None, "", "2024 Mill"),
            ("2024 - Mill", None, "", "2024 - Mill"),
            ("2024-13-40", None, "", "2024-13-40"),
            ("100 NPC names", None, "", "100 NPC names"),
            ("Mira's 3 wishes", None, "", "Mira's 3 wishes"),
            ("Prep for session 3", None, "", "Prep for session 3"),
            ("Session 4-5", None, "", "Session 4-5"),
            ("5e rules", None, "", "5e rules"),
            ("Séance à Kaun", None, "", "Séance à Kaun"),
        ] {
            let row = &rows(&[stem])[0];
            let found = (row.number, row.date.as_deref().unwrap_or(""), &*row.title);
            assert_eq!(found, (number, date, title), "{stem}");
        }
    }

    #[test]
    fn a_number_that_two_files_give_has_a_mark() {
        let rows = rows(&[
            "Rules",
            "10 - Bell",
            "S2",
            "Session 2 - Mill",
            "S1",
            "S1.sync-conflict-20240312-101010-ABCDEF",
            "S1 (Mira's conflicted copy 2024-03-12)",
            "S1 (Conflicted copy laptop 202403121530)",
        ]);
        let found: Vec<_> = rows.iter().map(|row| (row.number, row.uses > 1)).collect();
        let (one, two) = ((Some(1), false), (Some(2), true));
        assert_eq!(found, [one, two, two, (Some(10), false), (None, false)]);
        let arcs = self::rows(&["Arc 1/S1", "Arc 2/S1"]);
        assert_eq!(
            [&*arcs[0].file, &*arcs[1].file],
            ["Arc 1/S1.md", "Arc 2/S1.md"]
        );
    }

    #[test]
    fn a_note_keeps_its_words_and_the_properties_that_it_has() {
        let convert = |text: &str| {
            let rows = preview(&["Session 2 - Mill 2024-03-12"], text);
            as_session(text, &rows[0])
        };
        let front = "---\ntags: [a, b]\nsession_date: soon\nmood:   grim # mine\n---\n# Mill\n";
        let text = convert(front).unwrap();
        assert!(text.ends_with("---\n# Mill\n"));
        assert!(text.starts_with("---\ntags: [a, b]\nsession_date: soon\nmood:   grim # mine\n"));
        let note = crate::sessions::parse_note(Path::new("a.md"), &text).unwrap();
        assert_eq!(
            (note.number, &*note.title, &*note.date),
            (2, "Mill", "soon")
        );
        for key in [
            "session_title",
            "'session_title'",
            "session_title ",
            "\"session_title\"",
        ] {
            let front = format!(
                "---\n{key}: My own words # keep\n'session_date': soon\nsession_number : 17\n"
            );
            let text = convert(&format!("{front}---\nWords")).unwrap();
            assert!(text.starts_with(&front), "{text}");
            let note = crate::sessions::parse_note(Path::new("a.md"), &text).unwrap();
            assert_eq!(
                (note.number, &*note.title, &*note.date),
                (17, "My own words", "soon")
            );
        }
        let text = convert("Words\r\n---\r\nmore").unwrap();
        assert!(text.ends_with("---\nWords\n---\nmore"));
        assert!(convert("---\n- a list\n---\nWords").is_err());
    }
}
