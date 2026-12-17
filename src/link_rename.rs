//! The one rename of `[[links]]` across a campaign's notes, for every page that renames a note:
//! the Library (an entry's name) and World (a note's name or its file's).
//!
//! - **The caller gives the files.** Each with the bytes it read: the Library its loaded notes,
//!   World the notes its link index says link to the renamed one. Nothing here lists a folder.
//! - **Each file is its own write.** A file is replaced only while it holds the bytes that were
//!   read (`file_act::replace`), whole (a temporary file, then a rename). A file that
//!   changed, or that the system refused, is kept as it is and named (`LinkEdits::report`); the
//!   others are written. The whole rename is not one unit after a kill (AGENTS.md, Not
//!   guaranteed).
//! - **Undo puts back the exact bytes** of each file it changed that still holds what it wrote,
//!   and names each file that changed since, which keeps its words (`LinkEdits::undo`).
use crate::design::results::FileEvent;
use std::path::{Path, PathBuf};

/// A file that a rename looks at: its root, its path in the root, and the bytes read.
pub struct Linking {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

struct Written {
    root: PathBuf,
    path: String,
    undo: crate::file_act::WriteUndo,
}

struct Planned {
    root: PathBuf,
    path: String,
    before: String,
    after: String,
}

/// A file the rename or its Undo left as it is: its path and why, in the DM's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub reason: String,
}

/// What a rename of links wrote, for its result and its Undo.
pub struct LinkEdits {
    written: Vec<Written>,
    /// Kept with the file count so the footer never scans the affected files.
    canvases: usize,
    pub report: LinkReport,
    /// Files it changed that left its Undo (`check`), with why.
    left: Vec<Kept>,
}

/// A file we skipped and a completed write with a folder warning need different words.
#[derive(Default, Debug)]
pub struct LinkReport {
    pub kept: Vec<Kept>,
    warnings: Vec<String>,
}

impl LinkReport {
    pub(crate) fn warn(&mut self, path: &str, warning: Option<&str>) {
        if let Some(words) = warning {
            self.warnings.push(format!("{path}: {words}"));
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.kept.len() + self.warnings.len()
    }

    pub(crate) fn details(&self) -> impl Iterator<Item = String> + '_ {
        self.warnings.iter().cloned().chain(
            self.kept
                .iter()
                .map(|file| format!("Kept {}: {}", file.path, file.reason)),
        )
    }

    pub fn words(&self) -> String {
        self.details().collect::<Vec<_>>().join(" ")
    }
}

/// What a rename changes in the notes that link to it. Each rule is the caller's, by the
/// reader's own rules where it has an index: the Library's by name, World's by where a link
/// leads (`ContentIndex::resolve_link`, `ContentIndex::relative_link`).
#[derive(Clone, Copy)]
pub struct Renames<'a> {
    /// The new name part of a `[[link]]` or `![[embed]]` (`name` in `[[name#heading|words]]`)
    /// in the file at a path, when it changes. Asked for its words and its properties.
    pub link: &'a dyn Fn(&str, &str) -> Option<String>,
    /// The new file name (no `.md`) of a relative Markdown link (`[words](Old.md)`) in the file
    /// at a path, when its destination leads to the moved file. Its folder part, extension and
    /// heading stay.
    pub markdown: Option<(LeadsTo<'a>, &'a str)>,
}

/// Whether a relative Markdown link's destination in the file at a path leads to the moved file.
pub type LeadsTo<'a> = &'a dyn Fn(&str, &str) -> bool;

/// The Library's rule: a link whose name is `old`, in any case, names `new`.
pub fn by_name<'a>(old: &'a str, new: &'a str) -> impl Fn(&str, &str) -> Option<String> + 'a {
    move |_, name| name.eq_ignore_ascii_case(old).then(|| new.to_owned())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The notes `renamed_in` parsed for their links on this thread.
    pub static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A rename's link changes, made from the files' bytes and not written yet (`LinkEdits::plan`):
/// each file that changes with its exact bytes before and after, and the files kept as they
/// are. It holds no index, so it can be made on one thread and written on another.
pub struct PlannedEdits {
    changes: Vec<Planned>,
    kept: Vec<Kept>,
}

impl PlannedEdits {
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.changes.iter().map(|file| file.path.as_str())
    }

    /// A note that changes title takes its own link edits in the title write.
    pub(crate) fn take_after(&mut self, root: &Path, path: &str) -> Option<String> {
        let at = self
            .changes
            .iter()
            .position(|file| file.root == root && file.path == path)?;
        Some(self.changes.remove(at).after)
    }

    /// A file with its own format (the Timeline or a canvas) supplies its edit. It shares the
    /// same guarded write, refusal and Undo as a note.
    pub(crate) fn include(
        &mut self,
        root: &Path,
        path: String,
        edit: Result<Option<(String, String)>, String>,
    ) {
        match edit {
            Ok(Some((before, after))) => self.changes.push(Planned {
                root: root.to_owned(),
                path,
                before,
                after,
            }),
            Ok(None) => {}
            Err(reason) => self.kept.push(Kept { path, reason }),
        }
    }

    /// The files that change.
    pub fn files(&self) -> usize {
        self.changes.len()
    }

    /// Write each change, only while its file holds the bytes read. `check` runs once, directly
    /// before the first write; its refusal writes nothing. A file that cannot be written is kept
    /// and named; the others are written. Nothing is parsed here.
    pub fn write(self, check: impl FnOnce() -> Result<(), String>) -> Result<LinkEdits, String> {
        let mut edits = LinkEdits {
            written: Vec::new(),
            canvases: 0,
            report: LinkReport {
                kept: self.kept,
                ..Default::default()
            },
            left: Vec::new(),
        };
        check()?;
        for change in self.changes {
            match write(&change.root, &change.path, &change.before, &change.after) {
                Ok(undo) => {
                    edits.report.warn(&change.path, undo.act().warning());
                    edits.canvases += usize::from(change.path.ends_with(".canvas"));
                    edits.written.push(Written {
                        root: change.root,
                        path: change.path,
                        undo,
                    });
                }
                Err(reason) => edits.report.kept.push(Kept {
                    path: change.path,
                    reason,
                }),
            }
        }
        Ok(edits)
    }
}

/// What a rename makes of one note.
pub struct Renamed {
    pub text: String,
    /// How many links changed.
    pub count: usize,
    /// Its properties have a link that changes, and the changed lines would not read (a quote
    /// in the new name): they stay as they are, and the result names the note.
    pub properties_stay: bool,
}

/// Index the same two regions the writer parses. Code fences in one
/// region cannot hide a link in the other.
fn parts(text: &str) -> (usize, &str, &str) {
    let words = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (front, body) = crate::session_notes::split_note(words).unwrap_or(("", words));
    (text.len() - words.len(), front, body)
}

pub(crate) fn targets(text: &str) -> impl Iterator<Item = String> {
    let (_, front, body) = parts(text);
    [front, body]
        .into_iter()
        .filter(|part| part.contains("[["))
        .flat_map(crate::world::links_in)
}

/// `text` (the note at `path`) with each link that `renames` changes naming the moved note anew:
/// in its words; in its properties, only when they still read after the change. A byte order
/// mark and line ends stay as they are.
pub fn renamed_in(text: &str, path: &str, renames: Renames<'_>) -> Renamed {
    #[cfg(any(test, feature = "test-support"))]
    PARSED.with(|count| count.set(count.get() + 1));
    let (bom, front, body) = parts(text);
    let (mut words, mut count) =
        crate::world::rename_links_with(body, |name| (renames.link)(path, name));
    if let Some((names_moved, new_stem)) = renames.markdown {
        let (after, changed) = moved_links(&words, new_stem, |destination| {
            names_moved(path, destination)
        });
        words = after;
        count += changed;
    }
    let (mut properties, in_properties) =
        crate::world::rename_links_with(front, |name| (renames.link)(path, name));
    // Properties whose lines no longer read after the change keep their bytes.
    use crate::world::properties::Properties;
    let properties_stay = in_properties > 0
        && matches!(
            Properties::read(Some(&properties.replace("\r\n", "\n"))),
            Properties::Unread { .. }
        );
    if properties_stay {
        properties = front.to_owned();
    } else {
        count += in_properties;
    }
    Renamed {
        text: format!("{}{properties}{words}", &text[..bom]),
        count,
        properties_stay,
    }
}

/// The inline destinations we can change in place, by the Markdown reader's parse.
/// Keep the offset of the written destination so a title or a nested image stays untouched.
fn inline_links(words: &str) -> impl Iterator<Item = (usize, &str, bool)> {
    use pulldown_cmark::{Event, LinkType, Tag};
    crate::note_editor::parse(words).filter_map(|(event, _)| {
        let Event::Start(Tag::Link {
            link_type: LinkType::Inline,
            dest_url,
            ..
        }) = event
        else {
            return None;
        };
        let range = splat_content::markdown_events::borrowed_range(&dest_url, words)?;
        let angled = words[..range.start].ends_with('<');
        Some((range.start, &words[range], angled))
    })
}

/// Add the decoded paths too, so a search for the old file name reaches an escaped link.
pub(crate) fn escaped_paths(words: &str, add: &mut dyn FnMut(&str)) {
    if words.contains('%') && words.contains("](") {
        for (_, destination, _) in inline_links(words) {
            if destination.contains('%')
                && let Some(link) = splat::content::links::RelativePath::of(destination)
            {
                add(&link.path.to_lowercase());
            }
        }
    }
}

/// The relative Markdown links in `words` whose destination `names_moved` says leads to the
/// moved file, each with its file name now `new_stem`: its folder part, extension, heading and
/// words stay. Escape `%` in the new name, and spaces and brackets outside `<…>`.
fn moved_links(
    words: &str,
    new_stem: &str,
    mut names_moved: impl FnMut(&str) -> bool,
) -> (String, usize) {
    let mut out = String::with_capacity(words.len());
    let mut copied = 0;
    let mut count = 0;
    for (start, destination, angled) in inline_links(words) {
        if !names_moved(destination) {
            continue;
        }
        let Some(stem) = splat::content::links::RelativePath::stem_range(destination) else {
            continue;
        };
        let shown: String = if angled {
            new_stem.replace('%', "%25")
        } else {
            new_stem
                .chars()
                .map(|c| match c {
                    ' ' => "%20".to_owned(),
                    '(' => "%28".to_owned(),
                    ')' => "%29".to_owned(),
                    '%' => "%25".to_owned(),
                    '<' => "%3C".to_owned(),
                    '>' => "%3E".to_owned(),
                    other => other.to_string(),
                })
                .collect()
        };
        out.push_str(&words[copied..start + stem.start]);
        out.push_str(&shown);
        copied = start + stem.end;
        count += 1;
    }
    out.push_str(&words[copied..]);
    (out, count)
}

/// The words for a note whose properties keep their links (`Renamed::properties_stay`).
pub const PROPERTIES_STAY: &str = "Its properties name the old name, and Splat could not change them so that they still read. Change them in Obsidian.";

/// The words for a file that changed on disk after the rename: Undo leaves it as it is.
pub const LEFT_UNDO: &str = "It changed on disk after the rename, so Undo leaves it as it is.";

/// Write `after` over `before` at `path` in `root`, only while the file holds `before`.
#[allow(
    clippy::disallowed_methods,
    reason = "update links at a checked path against the text read for the rename"
)]
pub(crate) fn write(
    root: &Path,
    path: &str,
    before: &str,
    after: &str,
) -> Result<crate::file_act::WriteUndo, String> {
    let file = crate::library::note_path(root, path)?;
    crate::file_act::replace(Some(root), &file, before, after)
        .map_err(|refusal| refusal.link_words(path))
}

impl LinkEdits {
    /// How many links `renames` would change in `files` (each its path and text).
    pub fn count<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
        renames: Renames<'_>,
    ) -> usize {
        files
            .into_iter()
            .map(|(path, text)| renamed_in(text, path, renames).count)
            .sum()
    }

    /// The link changes in `files`, not written yet: each file's bytes after the rename, by
    /// `renames`. A file whose properties keep their links is kept and named. `kept` are files
    /// the caller could not read, named in the result too.
    pub fn plan(files: Vec<Linking>, kept: Vec<Kept>, renames: Renames<'_>) -> PlannedEdits {
        let mut planned = PlannedEdits {
            changes: Vec::new(),
            kept,
        };
        for file in files {
            let renamed = renamed_in(&file.text, &file.path, renames);
            if renamed.properties_stay {
                planned.kept.push(Kept {
                    path: file.path.clone(),
                    reason: PROPERTIES_STAY.to_owned(),
                });
            }
            if renamed.count > 0 {
                planned.changes.push(Planned {
                    root: file.root,
                    path: file.path,
                    before: file.text,
                    after: renamed.text,
                });
            }
        }
        planned
    }

    /// Change the links in `files`: `plan`, then its guarded writes (`PlannedEdits::write`).
    pub fn write(
        files: Vec<Linking>,
        kept: Vec<Kept>,
        renames: Renames<'_>,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Self, String> {
        Self::plan(files, kept, renames).write(check)
    }

    /// Tests only: edits that wrote `after` over `before` in each file.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(files: Vec<(PathBuf, String, String, String)>) -> Self {
        PlannedEdits {
            changes: files
                .into_iter()
                .map(|(root, path, before, after)| Planned {
                    root,
                    path,
                    before,
                    after,
                })
                .collect(),
            kept: Vec::new(),
        }
        .write(|| Ok(()))
        .unwrap()
    }

    /// How many files the rename changed and its Undo still owns.
    pub fn files(&self) -> usize {
        self.written.len()
    }

    pub(crate) fn canvases(&self) -> usize {
        self.canvases
    }

    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.written.iter().map(|file| file.path.as_str())
    }

    /// What the rename wrote in the file at `path`, while its Undo owns that file.
    pub fn wrote(&self, root: &Path, path: &str) -> Option<&str> {
        self.written
            .iter()
            .find(|file| file.root == root && file.path == path)
            .map(|file| file.undo.written())
    }

    pub fn written_paths(&self) -> impl Iterator<Item = &Path> {
        self.written.iter().map(|file| file.undo.path())
    }

    /// Each file written again or found to hold other bytes on reload
    /// leaves its Undo for good, even if it later holds what the rename wrote again (another
    /// rename's Undo, a sync), and is named with why. True while its Undo still owns a file.
    pub fn check(&mut self, event: &FileEvent<'_>) -> bool {
        self.written.retain(|file| {
            let invalid = matches!(event, FileEvent::Reload)
                && crate::library::note_path_changed(&file.root, &file.path);
            let holds = !invalid && !event.ends(file.undo.act());
            if !holds {
                self.canvases -= usize::from(file.path.ends_with(".canvas"));
                self.left.push(Kept {
                    path: file.path.clone(),
                    reason: LEFT_UNDO.to_owned(),
                });
            }
            holds
        });
        !self.written.is_empty()
    }

    /// Put back the bytes of each file its Undo still owns. A file that changed since keeps its
    /// words and is named, with why, and so is each file that left the Undo (`check`). Err: no
    /// file could be put back.
    pub fn undo(&self) -> Result<(Vec<PathBuf>, LinkReport), LinkReport> {
        let mut report = LinkReport {
            kept: self.left.clone(),
            ..Default::default()
        };
        let mut restored = Vec::new();
        for file in &self.written {
            use crate::file_act::Restore;
            match Restore::Entry(&file.undo, &file.root, &file.path)
                .put_back(|error| error.link_words(&file.path))
            {
                Ok(warning) => {
                    restored.push(file.undo.path().to_owned());
                    report.warn(&file.path, warning.as_deref());
                }
                Err(reason) => {
                    report.kept.push(Kept {
                        path: file.path.clone(),
                        reason,
                    });
                }
            }
        }
        if restored.is_empty() && !self.written.is_empty() {
            return Err(report);
        }
        Ok((restored, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linking(root: &Path, path: &str) -> Linking {
        Linking {
            root: root.to_path_buf(),
            path: path.to_owned(),
            text: std::fs::read_to_string(root.join(path)).unwrap(),
        }
    }

    fn names<'a>(rule: &'a dyn Fn(&str, &str) -> Option<String>) -> Renames<'a> {
        Renames {
            link: rule,
            markdown: None,
        }
    }

    #[test]
    fn a_changed_file_is_kept_and_named_and_undo_puts_back_each_file_it_still_owns() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files = [
            (
                "A.md",
                "---\nrelated: '[[Old]]'\n---\nSee [[Old|the inn]], [[old#Door]], ![[Old]] and `[[Old]]`.\n",
            ),
            ("B.md", "B meets [[Old#^gate]].\n"),
            ("C.md", "C meets [[Old]].\n"),
            ("D.md", "D names no link.\n"),
        ];
        for (path, text) in files {
            #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
            std::fs::write(root.join(path), text).unwrap();
        }
        let read: Vec<Linking> = files.iter().map(|(path, _)| linking(root, path)).collect();
        // C changes after it was read, so its bytes are not the ones the rename read.
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        std::fs::write(root.join("C.md"), "C meets [[Old]] again.\n").unwrap();
        let rule = by_name("Old", "New");
        assert_eq!(
            LinkEdits::count(
                read.iter()
                    .map(|file| (file.path.as_str(), file.text.as_str())),
                names(&rule)
            ),
            6
        );
        let mut edits = LinkEdits::write(read, Vec::new(), names(&rule), || Ok(())).unwrap();
        let on_disk = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(
            on_disk("A.md"),
            "---\nrelated: '[[New]]'\n---\nSee [[New|the inn]], [[New#Door]], ![[New]] and `[[Old]]`.\n"
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]].\n");
        assert_eq!(
            on_disk("C.md"),
            "C meets [[Old]] again.\n",
            "C keeps its words"
        );
        assert_eq!(edits.files(), 2);
        assert_eq!(
            edits
                .report
                .kept
                .iter()
                .map(|kept| kept.path.as_str())
                .collect::<Vec<_>>(),
            ["C.md"]
        );
        // A sync changes B after the rename, and a reload sees it: B leaves the Undo for good,
        // even when it later holds the rename's bytes again (the sync is undone).
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        std::fs::write(root.join("B.md"), "B meets [[New#^gate]] by boat.\n").unwrap();
        assert!(edits.check(&FileEvent::Reload), "A is still the rename's");
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        std::fs::write(root.join("B.md"), "B meets [[New#^gate]].\n").unwrap();
        assert!(edits.check(&FileEvent::Reload));
        assert_eq!(edits.files(), 1, "B left the Undo");
        let kept = edits.undo().unwrap().1.kept;
        assert_eq!(on_disk("A.md"), files[0].1);
        assert_eq!(
            on_disk("B.md"),
            "B meets [[New#^gate]].\n",
            "B keeps its words"
        );
        assert_eq!(
            kept,
            [Kept {
                path: "B.md".into(),
                reason: LEFT_UNDO.into()
            }]
        );
        assert!(
            !edits.check(&FileEvent::Reload),
            "the Undo owns no file now"
        );
        // Rename A changes X and Y; an unrelated rename B then changes X too. Undo of A puts
        // back Y, and X keeps B's change (and A's, which B's bytes hold): A names X.
        #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
        std::fs::write(root.join("X.md"), "X: [[Old]] by [[Cave]].\n").unwrap();
        #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
        std::fs::write(root.join("Y.md"), "Y: [[Old]].\n").unwrap();
        let mut a = LinkEdits::write(
            vec![linking(root, "X.md"), linking(root, "Y.md")],
            Vec::new(),
            names(&rule),
            || Ok(()),
        )
        .unwrap();
        let cave = by_name("Cave", "Den");
        let b = LinkEdits::write(
            vec![linking(root, "X.md")],
            Vec::new(),
            names(&cave),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(on_disk("X.md"), "X: [[New]] by [[Den]].\n");
        assert!(a.check(&FileEvent::Reload));
        let kept = a.undo().unwrap().1.kept;
        assert_eq!(on_disk("Y.md"), "Y: [[Old]].\n", "A's Undo puts back Y");
        assert_eq!(
            on_disk("X.md"),
            "X: [[New]] by [[Den]].\n",
            "B's change stays"
        );
        assert_eq!(kept[0].path, "X.md");
        assert_eq!(b.files(), 1);
        // A refused check writes nothing.
        let read = vec![linking(root, "A.md")];
        assert!(LinkEdits::write(read, Vec::new(), names(&rule), || Err("No.".into())).is_err());
        assert_eq!(on_disk("A.md"), files[0].1);
    }

    /// Properties whose changed lines would not read keep their bytes, and the note is named;
    /// its words still change. A relative Markdown link that the caller's rule says leads to
    /// the moved file takes the new file name, escaped, and its other parts stay.
    #[test]
    fn properties_that_would_not_read_stay_and_markdown_links_follow_the_file() {
        let rule = by_name("Old", "Rook's");
        let renamed = renamed_in(
            "---\nrelated: '[[Old]]'\n---\nSee [[Old]].\n",
            "A.md",
            names(&rule),
        );
        assert!(renamed.properties_stay);
        assert_eq!(renamed.count, 1);
        assert_eq!(
            renamed.text,
            "---\nrelated: '[[Old]]'\n---\nSee [[Rook's]].\n"
        );
        let leads =
            |_: &str, destination: &str| destination.split('#').next() == Some("Places/Old.md");
        let none = |_: &str, _: &str| None;
        let renames = Renames {
            link: &none,
            markdown: Some((&leads, "Gull Tower (old)")),
        };
        let renamed = renamed_in(
            "[a](Places/Old.md#Door), [b](<Places/Old.md>), [c](Places/Older.md), `[d](Places/Old.md)`.\n",
            "A.md",
            renames,
        );
        assert_eq!(
            renamed.text,
            "[a](Places/Gull%20Tower%20%28old%29.md#Door), [b](<Places/Gull Tower (old).md>), [c](Places/Older.md), `[d](Places/Old.md)`.\n"
        );
        let renamed = renamed_in(
            "[gate](Places/Old.md \"see [gate](Places/Old.md)\")",
            "A.md",
            renames,
        );
        assert_eq!(
            renamed.text,
            "[gate](Places/Gull%20Tower%20%28old%29.md \"see [gate](Places/Old.md)\")",
            "only the destination changes, even when the title repeats it"
        );
    }
}
