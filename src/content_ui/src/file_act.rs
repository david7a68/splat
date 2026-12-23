//! Guarded writes of one note, and their Undo.
use crate::file_batch::{self, FileAct, Written};
use crate::library::{ReadOnly, note_path};
use crate::note_draft::headings::{heading_of, item_end};
use crate::note_draft::not_saved_because;
use splat_content::content::Entry;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote(Arc<FileAct<Option<String>, String>>);

impl Wrote {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        &self.0
    }

    pub fn replaced(&self) -> Option<&str> {
        self.0.files()[0].before.as_deref()
    }

    pub fn written(&self) -> &str {
        &self.0.files()[0].after
    }

    pub fn into_act(self) -> FileAct<Option<String>, String> {
        Arc::unwrap_or_clone(self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUndo(Arc<FileAct<String, String>>);

impl WriteUndo {
    pub fn of(wrote: &Wrote) -> Option<Self> {
        Some(Self(Arc::new(wrote.0.replacement()?)))
    }

    pub fn act(&self) -> &FileAct<String, String> {
        &self.0
    }

    pub fn replaced(&self) -> &str {
        &self.0.files()[0].before
    }

    pub fn written(&self) -> &str {
        &self.0.files()[0].after
    }

    pub fn path(&self) -> &Path {
        &self.0.files()[0].path
    }

    pub fn restore_session(&self) -> Result<(), String> {
        restore(self, None, self.path()).map_err(|error| error.words(self.path()))
    }
}

/// Prepare one Markdown file without writing it. The caller checks the note's
/// identity and its drafts, then writes against `now` with the rest of the act.
pub fn put_back(before: &str, after: &str, now: &str) -> Option<String> {
    if now == after {
        return Some(before.to_owned());
    }
    let parts =
        [before, after, now].map(|text| splat_content::split_note(text).unwrap_or(("", text)));
    let (head, body) = put_back_parts(parts)?;
    Some(head + &body)
}

/// The note before the act, as the act left it, and now. A property line goes together.
/// In the body two changes can share a line if they touch different words.
pub(crate) fn put_back_parts(parts: [(&str, &str); 3]) -> Option<(String, String)> {
    let head = restore_part(parts.map(|(head, _)| head), false)?;
    let body = restore_part(parts.map(|(_, body)| body), true)?;
    Some((head, body))
}

fn restore_part(texts: [&str; 3], body: bool) -> Option<String> {
    let texts = texts.map(splat_content::normalise_line_endings);
    let [before, after, now] = texts.each_ref().map(|text| text.as_ref());
    if after == now {
        return Some(before.to_owned());
    }
    if before == after {
        return Some(now.to_owned());
    }
    merge([before, after, now].map(items), body)
}

/// A list item or a property owns its indented lines.
fn items(text: &str) -> Vec<&str> {
    let lines: Vec<_> = text.split_inclusive('\n').collect();
    let (mut start, mut at) = (0, 0);
    let mut items = Vec::new();
    while at < lines.len() {
        let end = if lines[at].trim().is_empty() {
            at + 1
        } else {
            item_end(&lines, at)
        };
        let bytes = lines[at..end].iter().map(|line| line.len()).sum::<usize>();
        items.push(&text[start..start + bytes]);
        start += bytes;
        at = end;
    }
    items
}

fn edits<'a>(after: &[&str], to: &'a [&'a str]) -> Vec<(Range<usize>, &'a [&'a str])> {
    crate::note_editor::history::diff(after, to)
        .into_iter()
        .filter(|op| op.tag() != similar::DiffTag::Equal)
        .map(|op| (op.old_range(), &to[op.new_range()]))
        .collect()
}

/// Walk both sets of edits in their common coordinates. Spaces and line breaks
/// are tokens too, so a join never invents or drops spacing.
fn merge([before, after, now]: [Vec<&str>; 3], refine: bool) -> Option<String> {
    let back = edits(&after, &before);
    let later = edits(&after, &now);
    // A repeated line can make a diff put a removal at the wrong copy, or restore a
    // line the DM has already put back elsewhere.
    let mut touched = HashSet::new();
    for (range, new) in &later {
        touched.extend(after[range.clone()].iter().chain(*new).copied());
        if range.is_empty()
            && let (Some(left), Some(right)) =
                (after[..range.start].last(), after[range.start..].first())
            && left == right
        {
            touched.insert(*left);
        }
    }
    let mut later = later.into_iter().peekable();
    let mut out = String::new();
    let mut at = 0;
    for (range, old) in back {
        while let Some((other, new)) =
            later.next_if(|(other, _)| other.end <= range.start && *other != range)
        {
            out.extend(after[at..other.start].iter().copied());
            out.extend(new.iter().copied());
            at = other.end;
        }
        out.extend(after[at..range.start].iter().copied());
        // Removing a heading must not reassign later entries to a different section.
        if refine && let Some((next, _)) = later.peek() {
            for i in range.clone() {
                if let Some((level, _)) = heading_of(after[i])
                    && old
                        .get(i - range.start)
                        .and_then(|line| heading_of(line))
                        .is_none_or(|(depth, _)| depth != level)
                    && !after[i + 1..next.start.max(i + 1)]
                        .iter()
                        .any(|line| heading_of(line).is_some_and(|(depth, _)| depth <= level))
                {
                    return None;
                }
            }
        }
        if let Some((other, new)) = later.peek()
            && (other.start < range.end || *other == range)
        {
            if !refine || *other != range || range.is_empty() || old.is_empty() || new.is_empty() {
                return None;
            }
            let lines = [old, &after[range.clone()], *new].map(|lines| lines.concat());
            let words = lines
                .each_ref()
                .map(|text| similar::DiffableStr::tokenize_words(text.as_str()));
            out.push_str(&merge(words, false)?);
            later.next();
        } else {
            let mut changed = after[range.clone()].iter().chain(old);
            if changed.any(|part| !part.trim().is_empty() && touched.contains(part)) {
                return None;
            }
            out.extend(old.iter().copied());
        }
        at = range.end;
    }
    for (other, new) in later {
        out.extend(after[at..other.start].iter().copied());
        out.extend(new.iter().copied());
        at = other.end;
    }
    out.extend(after[at..].iter().copied());
    Some(out)
}

#[test]
fn a_patch_keeps_other_words_and_refuses_an_unclear_place() {
    let before = "Meet Bram\n";
    let after = "Meet [[Bram]]\n";
    let now = "Seek  [[Bram]]\there\nToday.\n";
    let back = put_back(before, after, now).unwrap();
    assert_eq!(back, "Seek  Bram\there\nToday.\n");
    let later = format!("{back}At dawn.\n");
    assert_eq!(
        put_back(now, &back, &later).unwrap(),
        format!("{now}At dawn.\n")
    );
    for (before, after, now) in [
        (before, after, "Meet [[Rook]]\n"),
        ("one\n", "one\none\n", "one\ntwo\none\n"),
        ("one\ntwo\n", "one\n", "one\nthree\n"),
        ("one\ntwo\n", "one\n", "two\none\n"),
    ] {
        assert_eq!(put_back(before, after, now), None, "{now}");
    }
}

#[derive(Debug)]
pub enum Refusal {
    Disk(file_batch::Refusal),
    Reason(String),
}

impl Refusal {
    pub fn save_words(self) -> Option<String> {
        match self {
            Self::Reason(words) => Some(words),
            Self::Disk(error) => error.fault("").map(|fault| not_saved_because(&fault)),
        }
    }

    pub(crate) fn words(self, path: &Path) -> String {
        match self {
            Self::Reason(words) => words,
            Self::Disk(error) => error.words(path),
        }
    }

    pub fn note_words(self, relative: &str) -> String {
        self.words(Path::new(relative))
    }
}

pub(crate) fn writable(root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(error) = crate::note_draft::failing_write(path) {
        let failed = file_batch::Failed::new(file_batch::Act::Save)(error);
        return Err(Refusal::Disk(file_batch::Refusal::Io(failed)));
    }
    match ReadOnly::of(root.unwrap_or(path), path) {
        Some(read_only) => Err(Refusal::Reason(read_only.reason())),
        None => Ok(()),
    }
}

fn completed<T>(outcome: Written<T>) -> Result<T, Refusal> {
    outcome.map_err(Refusal::Disk)
}

/// Write `after` while the file holds `expected` (`None`: while there is no file).
pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    after: &str,
) -> Result<Wrote, Refusal> {
    writable(root, path)?;
    let act = FileAct::save(path, expected.map(str::to_owned), after);
    Ok(Wrote(Arc::new(completed(act)?)))
}

pub(crate) fn replace(
    root: Option<&Path>,
    path: &Path,
    before: &str,
    after: &str,
) -> Result<WriteUndo, Refusal> {
    writable(root, path)?;
    let act = completed(FileAct::save(path, before.to_owned(), after))?;
    Ok(WriteUndo(Arc::new(act)))
}

pub fn restore(undo: &WriteUndo, root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    writable(root, path)?;
    let back = undo.0.restore_at(path).expect("one replacement");
    completed(back)
}

pub fn restore_entry(undo: &WriteUndo, root: &Path, relative: &str) -> Result<(), String> {
    restore(undo, Some(root), &note_path(root, relative)?)
        .map_err(|error| error.note_words(relative))
}

#[expect(
    clippy::disallowed_methods,
    reason = "a Session note’s save owns its draft"
)]
pub fn replace_session(path: &Path, before: &str, after: &str) -> Result<WriteUndo, String> {
    replace(None, path, before, after).map_err(|error| error.words(path))
}

pub fn save_entry(
    root: &Path,
    relative: &str,
    baseline: Option<&str>,
    text: &str,
) -> Result<(Entry, Wrote), String> {
    let entry = Entry::parse(relative, text)?;
    let path = note_path(root, relative)?;
    #[allow(
        clippy::disallowed_methods,
        reason = "the note is parsed and its path is resolved"
    )]
    let wrote = write_guarded(Some(root), &path, baseline, text)
        .map_err(|error| error.note_words(relative))?;
    Ok((entry, wrote))
}
