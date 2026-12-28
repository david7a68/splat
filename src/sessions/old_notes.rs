//! Notes in the session folder that Splat did not make, such as those of an Obsidian vault. The DM
//! can use them as sessions: Splat writes the four properties of a session, as one act.
use super::*;
use crate::design::{HasUndo, ResultOrder};
use crate::sessions::{patch_fields, path_name};
use crate::timeline::RemovingSessions;
use splat_campaign::file_batch::{Change, FileAct, Print, Refusal};
use splat_content_ui::note_template::{Date, note_from};
use splat_content_ui::session_notes::split_note;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

/// More files than this wait for the disk on a thread of their own.
const AT_ONCE: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct OldNote {
    path: PathBuf,
    /// The path in the session folder: two folders can have a file of one name.
    pub file: String,
    seen: Print,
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
    pub(in crate::sessions) fn new(
        folder: &Path,
        notes: impl IntoIterator<Item = (PathBuf, Print)>,
    ) -> Self {
        let notes = notes.into_iter();
        let notes = notes.filter(|(path, _)| !is_conflict_copy(&path_name(path)));
        let mut rows: Vec<_> = notes
            .map(|(path, seen)| {
                let (date, name) = date_in(&path.file_stem().unwrap_or_default().to_string_lossy());
                let name = trimmed(&name);
                let (number, title) = number_in(name).unzip();
                let file = path.strip_prefix(folder).unwrap_or(&path);
                OldNote {
                    number,
                    date,
                    title: title.unwrap_or(name).to_owned(),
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
    own.insert("session_number".into(), row.number.unwrap_or(1).into());
    if !row.title.is_empty() {
        own.insert("session_title".into(), row.title.clone().into());
    }
    if let Some(date) = &row.date {
        own.insert("session_date".into(), date.clone().into());
    }
    let Some((front, _)) = split_note(text) else {
        return note_from(&crate::sessions::normalise_line_endings(text), &own, "");
    };
    let has = |key: &str| {
        front
            .lines()
            .any(|line| line.starts_with(&format!("{key}:")))
    };
    let own = own
        .iter()
        .filter_map(|(key, value)| Some((key.as_str()?, value)));
    let own = own.filter(|(key, _)| !has(key));
    patch_fields(
        text,
        &own.map(|(key, value)| (key, Some(value.clone())))
            .collect::<Vec<_>>(),
    )
}

/// The old and the new words of a file, while it holds what Splat read.
fn words_of(row: &OldNote) -> Result<(String, String), String> {
    let path = &row.path;
    let bytes = std::fs::read(path).map_err(|error| Refusal::Unreadable(error).words(path))?;
    let same = Print::of(&bytes) == row.seen;
    let old = String::from_utf8(bytes).ok().filter(|_| same);
    let old = old.ok_or_else(|| Refusal::Changed.words(path))?;
    let new = as_session(&old, row)
        .map_err(|_| format!("Splat cannot read the properties of {}.", row.file))?;
    Ok((old, new))
}

type Files = Arc<Mutex<FileAct<String, String>>>;

/// The press, its Undo or its Redo. Each one changes all of the files, or none.
#[derive(Clone)]
pub(super) struct Step {
    files: Files,
    id: ResultOrder,
    /// For the press: why some files take no part.
    press: Option<String>,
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

fn swap(files: &Files, campaign: Option<&crate::sessions::CampaignFiles>) -> Result<(), String> {
    let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(campaign) = campaign {
        campaign.check_files(files.files().iter().map(|file| file.path.as_path()))?;
    }
    files
        .swap()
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

    pub fn use_old_notes(&mut self) {
        if self.using_old_notes() || self.identity_undo.is_some() {
            return;
        }
        let (mut files, mut left) = (Vec::new(), Vec::new());
        for row in self.old_notes().usable() {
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
        let why = match &*left {
            [] if files.is_empty() => "No note is left to use as a session.".to_owned(),
            [] => String::new(),
            [why] => why.clone(),
            [why, ..] => format!("{} notes were not changed. The first is: {why}", left.len()),
        };
        if files.is_empty() {
            self.refresh();
            return self.acts.refuse(why);
        }
        let press = Step {
            files: Arc::new(Mutex::new(FileAct::completed(files))),
            id: ResultOrder::step(HasUndo::Later),
            press: Some(why),
        };
        if let Err(why) = self.write_old(press, Rc::default()) {
            self.acts.refuse(why);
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
            let wrote = swap(&step.files, self.file_owner().as_ref());
            return self.wrote_old(step, wrote, true);
        }
        let (sender, receiver) = mpsc::channel();
        let files = Arc::clone(&step.files);
        let campaign = self.file_owner();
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
            sender.send(swap(&files, campaign.as_ref()))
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
            let all = wrote.is_ok() && step.press.as_ref().is_none_or(String::is_empty);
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
        let Some(mut why) = step.press.clone() else {
            return wrote;
        };
        if let Err(fault) = wrote {
            why = fault;
        } else {
            let count = step.files.lock().map_or(0, |files| files.files().len());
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
                .swap_at(id, page, words, "Undo use as sessions", move |sessions| {
                    let step = undo.clone();
                    sessions.with_timeline(id, move |sessions, book, runs| {
                        let ids = sessions.may_swap(&step, book, runs)?;
                        let removing = book.removing_sessions(ids);
                        sessions.write_old(step, removing)
                    })
                });
        }
        if !why.is_empty() {
            self.acts.refuse(why);
            if !self.gv_none_yet() && self.old_notes().count() > 0 {
                self.acts
                    .offer("Use the rest as sessions", Self::use_old_notes);
            }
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
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("{file} has new words since then. No note changed."));
        }
        let mut ids = BTreeSet::new();
        if self.acts.applied(step.id) == Some(true) {
            files
                .verify()
                .map_err(|why| format!("{why} No note changed."))?;
            let removing = self.notes.iter().filter(|note| ours(&note.path));
            for note in removing {
                if !note.also.is_empty() {
                    return Err(format!(
                        "{} has another copy. Check the files first.",
                        note.label()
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

    fn rows(names: &[&str]) -> Arc<[OldNote]> {
        let file = |name: &&str| (PathBuf::from(format!("{name}.md")), Print::of(b""));
        OldNotes::new(Path::new(""), names.iter().map(file)).rows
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
        let one = &rows(&["Session 2 - Mill 2024-03-12"])[0];
        let front = "---\ntags: [a, b]\nsession_date: soon\nmood:   grim # mine\n---\n# Mill\n";
        let text = as_session(front, one).unwrap();
        assert!(text.ends_with("---\n# Mill\n"));
        assert!(text.starts_with("---\ntags: [a, b]\nsession_date: soon\nmood:   grim # mine\n"));
        let note = crate::sessions::parse_note(Path::new("a.md"), &text).unwrap();
        assert_eq!(
            (note.number, &*note.title, &*note.date),
            (2, "Mill", "soon")
        );
        let text = as_session("Words\r\n---\r\nmore", one).unwrap();
        assert!(text.ends_with("---\nWords\n---\nmore"));
        assert!(as_session("---\n- a list\n---\nWords", one).is_err());
    }
}
