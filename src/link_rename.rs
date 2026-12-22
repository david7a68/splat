//! The one rename of `[[links]]` across a campaign's notes. Each file is its own guarded write;
//! a file that changed or cannot be written is kept and named.
use crate::design::results::FileEvent;
use crate::file_act::{self, WriteUndo};
use std::path::{Path, PathBuf};

pub struct Linking {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub reason: String,
}

#[derive(Default, Debug)]
pub struct LinkReport {
    pub kept: Vec<Kept>,
}

impl LinkReport {
    pub(crate) fn len(&self) -> usize {
        self.kept.len()
    }

    pub(crate) fn details(&self) -> impl Iterator<Item = String> + '_ {
        self.kept
            .iter()
            .map(|file| format!("Kept {}: {}", file.path, file.reason))
    }

    pub fn words(&self) -> String {
        self.details().collect::<Vec<_>>().join(" ")
    }
}

/// Whether a Markdown link in a note leads to the renamed file.
type LeadsTo<'a> = &'a dyn Fn(&str, &str) -> bool;

#[derive(Clone, Copy)]
pub struct Renames<'a> {
    pub link: &'a dyn Fn(&str, &str) -> Option<String>,
    pub markdown: Option<(LeadsTo<'a>, &'a str)>,
}

pub fn by_name<'a>(old: &'a str, new: &'a str) -> impl Fn(&str, &str) -> Option<String> + 'a {
    move |_, name| name.eq_ignore_ascii_case(old).then(|| new.to_owned())
}

pub struct PlannedEdits {
    changes: Vec<(Linking, String)>,
    kept: Vec<Kept>,
}

impl PlannedEdits {
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.changes.iter().map(|(file, _)| file.path.as_str())
    }

    pub(crate) fn take_after(&mut self, root: &Path, path: &str) -> Option<String> {
        let own = |(file, _): &(Linking, String)| file.root == root && file.path == path;
        let at = self.changes.iter().position(own)?;
        Some(self.changes.remove(at).1)
    }

    pub(crate) fn include(
        &mut self,
        root: &Path,
        path: String,
        edit: Result<Option<(String, String)>, String>,
    ) {
        match edit {
            Ok(Some((text, after))) => {
                let root = root.to_owned();
                self.changes.push((Linking { root, path, text }, after));
            }
            Ok(None) => {}
            Err(reason) => self.kept.push(Kept { path, reason }),
        }
    }

    pub fn files(&self) -> usize {
        self.changes.len()
    }

    pub fn write(self, check: impl FnOnce() -> Result<(), String>) -> Result<LinkEdits, String> {
        check()?;
        let mut edits = LinkEdits {
            written: Vec::new(),
            report: LinkReport { kept: self.kept },
            left: Vec::new(),
        };
        for (Linking { root, path, text }, after) in self.changes {
            match write(&root, &path, &text, &after) {
                Ok(undo) => edits.written.push(Written { root, path, undo }),
                Err(reason) => edits.report.kept.push(Kept { path, reason }),
            }
        }
        Ok(edits)
    }
}

struct Renamed {
    text: String,
    count: usize,
    /// The changed properties would not read (a quote in the new name), so they stay.
    properties_stay: bool,
}

/// The byte order mark's length, the properties and the body. A code fence in one region cannot
/// hide a link in the other.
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

fn renamed_in(text: &str, path: &str, renames: Renames<'_>) -> Renamed {
    use crate::world::{properties::Properties, rename_links_with};
    let text = &*splat_content::normalise_line_endings(text);
    let (bom, front, body) = parts(text);
    let link = |name: &str| (renames.link)(path, name);
    let (mut words, mut count) = rename_links_with(body, link);
    if let Some((leads, new_stem)) = renames.markdown {
        let (after, changed) = moved_links(&words, new_stem, |to| leads(path, to));
        words = after;
        count += changed;
    }
    let (mut properties, in_properties) = rename_links_with(front, link);
    let properties_stay = in_properties > 0
        && matches!(
            Properties::read(Some(&properties)),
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

fn moved_links(words: &str, new_stem: &str, leads: impl Fn(&str) -> bool) -> (String, usize) {
    let in_angles = new_stem.replace('%', "%25");
    let mut bare = in_angles.clone();
    for c in [' ', '(', ')', '<', '>'] {
        bare = bare.replace(c, &format!("%{:02X}", c as u8));
    }
    let mut out = String::with_capacity(words.len());
    let (mut copied, mut count) = (0, 0);
    for (start, destination, angled) in inline_links(words) {
        if let Some(stem) = splat::content::links::RelativePath::stem_range(destination)
            && leads(destination)
        {
            out.push_str(&words[copied..start + stem.start]);
            out.push_str(if angled { &in_angles } else { &bare });
            copied = start + stem.end;
            count += 1;
        }
    }
    out.push_str(&words[copied..]);
    (out, count)
}

const PROPERTIES_STAY: &str = "Its properties name the old name, and Splat could not change them so that they still read. Change them in Obsidian.";

const LEFT_UNDO: &str = "It changed on disk after the rename, so Undo leaves it as it is.";

#[allow(
    clippy::disallowed_methods,
    reason = "update links at a checked path against the text read for the rename"
)]
pub(crate) fn write(
    root: &Path,
    path: &str,
    before: &str,
    after: &str,
) -> Result<WriteUndo, String> {
    let file = crate::library::note_path(root, path)?;
    file_act::replace(Some(root), &file, before, after)
        .map_err(|refusal| refusal.words(Path::new(path)))
}

struct Written {
    root: PathBuf,
    path: String,
    undo: WriteUndo,
}

pub struct LinkEdits {
    written: Vec<Written>,
    pub report: LinkReport,
    left: Vec<Kept>,
}

impl LinkEdits {
    pub fn count<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
        renames: Renames<'_>,
    ) -> usize {
        files
            .into_iter()
            .map(|(path, text)| renamed_in(text, path, renames).count)
            .sum()
    }

    pub fn plan(files: Vec<Linking>, mut kept: Vec<Kept>, renames: Renames<'_>) -> PlannedEdits {
        let mut changes = Vec::new();
        for file in files {
            let renamed = renamed_in(&file.text, &file.path, renames);
            if renamed.properties_stay {
                let (path, reason) = (file.path.clone(), PROPERTIES_STAY.to_owned());
                kept.push(Kept { path, reason });
            }
            if renamed.count > 0 {
                changes.push((file, renamed.text));
            }
        }
        PlannedEdits { changes, kept }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn write(
        files: Vec<Linking>,
        kept: Vec<Kept>,
        renames: Renames<'_>,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Self, String> {
        Self::plan(files, kept, renames).write(check)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(files: Vec<(PathBuf, String, String, String)>) -> Self {
        let changes = files
            .into_iter()
            .map(|(root, path, text, after)| (Linking { root, path, text }, after))
            .collect();
        let kept = Vec::new();
        PlannedEdits { changes, kept }.write(|| Ok(())).unwrap()
    }

    pub fn files(&self) -> usize {
        self.written.len()
    }

    pub(crate) fn canvases(&self) -> usize {
        let canvas = |path: &&str| path.ends_with(".canvas");
        self.paths().filter(canvas).count()
    }

    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.written.iter().map(|file| file.path.as_str())
    }

    pub fn wrote(&self, root: &Path, path: &str) -> Option<&str> {
        self.written
            .iter()
            .find(|file| file.root == root && file.path == path)
            .map(|file| file.undo.written())
    }

    pub fn written_paths(&self) -> impl Iterator<Item = &Path> {
        self.written.iter().map(|file| file.undo.path())
    }

    /// A file written again, or that holds other bytes on reload, leaves the Undo for good.
    /// True while the Undo still owns a file.
    pub fn check(&mut self, event: &FileEvent<'_>) -> bool {
        self.written.retain(|file| {
            let moved = matches!(event, FileEvent::Reload)
                && crate::library::note_path_changed(&file.root, &file.path);
            let holds = !moved && !event.ends(file.undo.act());
            if !holds {
                let (path, reason) = (file.path.clone(), LEFT_UNDO.to_owned());
                self.left.push(Kept { path, reason });
            }
            holds
        });
        !self.written.is_empty()
    }

    pub fn undo(&self) -> Result<(Vec<PathBuf>, LinkReport), LinkReport> {
        let mut kept = self.left.clone();
        let mut restored = Vec::new();
        for file in &self.written {
            match file_act::restore_entry(&file.undo, &file.root, &file.path) {
                Ok(()) => restored.push(file.undo.path().to_owned()),
                Err(reason) => kept.push(Kept {
                    path: file.path.clone(),
                    reason,
                }),
            }
        }
        if restored.is_empty() && !self.written.is_empty() {
            return Err(LinkReport { kept });
        }
        Ok((restored, LinkReport { kept }))
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "outside edits and fixtures")]
mod tests {
    use super::*;
    use std::fs;

    fn names<'a>(rule: &'a dyn Fn(&str, &str) -> Option<String>) -> Renames<'a> {
        Renames {
            link: rule,
            markdown: None,
        }
    }

    #[test]
    fn a_rename_and_its_undo_keep_words_that_changed_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let on_disk = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        let put = |path: &str, text: &str| fs::write(root.join(path), text).unwrap();
        let read = |paths: &[&str]| {
            let file = |path: &&str| Linking {
                root: root.to_path_buf(),
                path: (*path).to_owned(),
                text: on_disk(path),
            };
            paths.iter().map(file).collect::<Vec<_>>()
        };
        let rename = |files, old: &str, new: &str| {
            LinkEdits::write(files, Vec::new(), names(&by_name(old, new)), || Ok(())).unwrap()
        };
        let kept = |report: &LinkReport| {
            report
                .kept
                .iter()
                .map(|k| k.path.clone())
                .collect::<Vec<_>>()
        };
        let a = "---\nrelated: '[[Old]]'\n---\nSee [[Old|the inn]], [[old#Door]], ![[Old]] and `[[Old]]`.\n";
        put("A.md", a);
        put("B.md", "B meets [[Old#^gate]].\n");
        put("C.md", "C meets [[Old]].\n");
        put("D.md", "D names no link.\n");
        let files = read(&["A.md", "B.md", "C.md", "D.md"]);
        put("C.md", "C meets [[Old]] again.\n");
        let mut edits = rename(files, "Old", "New");
        assert_eq!(
            on_disk("A.md"),
            "---\nrelated: '[[New]]'\n---\nSee [[New|the inn]], [[New#Door]], ![[New]] and `[[Old]]`.\n"
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]].\n");
        assert_eq!(on_disk("C.md"), "C meets [[Old]] again.\n");
        assert_eq!(
            (edits.files(), kept(&edits.report)),
            (2, vec!["C.md".into()])
        );
        // A file that a reload sees with other bytes leaves the Undo for good.
        put("B.md", "B meets [[New#^gate]] by boat.\n");
        assert!(edits.check(&FileEvent::Reload));
        put("B.md", "B meets [[New#^gate]].\n");
        assert!(edits.check(&FileEvent::Reload));
        let left = edits.undo().unwrap().1;
        assert_eq!(
            (on_disk("A.md"), kept(&left)),
            (a.into(), vec!["B.md".into()])
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]].\n");
        assert!(!edits.check(&FileEvent::Reload), "it owns no file now");
        // A later rename in one of the files: the Undo of the first leaves that file.
        put("X.md", "X: [[Old]] by [[Cave]].\n");
        put("Y.md", "Y: [[Old]].\n");
        let mut first = rename(read(&["X.md", "Y.md"]), "Old", "New");
        rename(read(&["X.md"]), "Cave", "Den");
        assert_eq!(kept(&first.undo().unwrap().1), ["X.md"]);
        assert_eq!(on_disk("X.md"), "X: [[New]] by [[Den]].\n");
        assert_eq!(on_disk("Y.md"), "Y: [[Old]].\n");
        // A refused check writes nothing.
        let rule = by_name("Old", "New");
        let refused = LinkEdits::write(read(&["A.md"]), Vec::new(), names(&rule), || {
            Err("No.".into())
        });
        assert!(refused.is_err() && on_disk("A.md") == a);
    }

    #[test]
    fn properties_that_would_not_read_stay_and_markdown_links_follow_the_file() {
        let rule = by_name("Old", "Rook's");
        let note = "---\nrelated: '[[Old]]'\n---\nSee [[Old]].\n";
        let renamed = renamed_in(note, "A.md", names(&rule));
        assert!(renamed.properties_stay && renamed.count == 1);
        assert_eq!(renamed.text, note.replace("See [[Old]]", "See [[Rook's]]"));
        let leads = |_: &str, to: &str| to.split('#').next() == Some("Places/Old.md");
        let renames = Renames {
            link: &|_, _| None,
            markdown: Some((&leads, "Gull (old)")),
        };
        for (old, new) in [
            (
                "[a](Places/Old.md#Door)",
                "[a](Places/Gull%20%28old%29.md#Door)",
            ),
            ("[b](<Places/Old.md>)", "[b](<Places/Gull (old).md>)"),
            ("[c](Places/Older.md)", "[c](Places/Older.md)"),
            ("`[d](Places/Old.md)`", "`[d](Places/Old.md)`"),
            (
                "[e](Places/Old.md \"see [e](Places/Old.md)\")",
                "[e](Places/Gull%20%28old%29.md \"see [e](Places/Old.md)\")",
            ),
        ] {
            assert_eq!(renamed_in(old, "A.md", renames).text, new);
        }
    }
}
