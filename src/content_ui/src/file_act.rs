//! Guarded writes of one note, and their Undo.
use crate::file_batch::{self, FileAct, Written};
use crate::library::{ReadOnly, note_path};
use crate::note_draft::not_saved_because;
use crate::note_editor::BlockKind;
use indexmap::IndexMap;
use splat_content::content::{Entry, below_key, line_key};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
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

    /// For an act that leaves this file as it is. Its Undo needs the same words there and writes none.
    pub fn unchanged(path: PathBuf, words: String) -> Self {
        let (before, after) = (words.clone(), words);
        let file = file_batch::Change {
            path,
            before,
            after,
        };
        Self(Arc::new(FileAct::completed(vec![file])))
    }

    /// This write and the next one of the same file as one, when nothing came between them.
    pub fn join(&self, next: &Self) -> Option<Self> {
        let follows = self.path() == next.path() && self.written() == next.replaced();
        let file = file_batch::Change {
            path: self.path().to_owned(),
            before: self.replaced().to_owned(),
            after: next.written().to_owned(),
        };
        follows.then(|| Self(Arc::new(FileAct::completed(vec![file]))))
    }

    /// The Undo of this file in an act over many: only the words there decide.
    pub fn by_words(&self) -> Self {
        Self(Arc::new(FileAct::completed(self.0.files().to_vec())))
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

/// Prepare one complete change on the current note. Only its owner may commit it.
pub fn put_back(before: &str, after: &str, now: &str) -> Result<String, String> {
    let parts = [before, after, now].map(|s| splat_content::split_note(s).unwrap_or(("", s)));
    let (head, body) = put_back_parts(parts)?;
    Ok(head + &body)
}

pub(crate) fn put_back_parts(parts: [(&str, &str); 3]) -> Result<(String, String), String> {
    if parts[1] == parts[2] {
        return Ok((parts[0].0.into(), parts[0].1.into()));
    }
    let heads = parts.map(|(head, _)| splat_content::normalise_line_endings(head));
    let bodies = parts.map(|(_, body)| splat_content::normalise_line_endings(body));
    let mut head = properties(heads.each_ref().map(|s| s.as_ref()))?;
    let body = sections(bodies.each_ref().map(|s| s.as_ref()))?;
    if !head.is_empty() && !head.ends_with('\n') && !body.is_empty() {
        head.push('\n');
    }
    Ok((head, body))
}

/// Keep the exact lines of each key, including unindented list rows.
fn properties([before, after, now]: [&str; 3]) -> Result<String, String> {
    if before == after {
        return Ok(now.into());
    }
    fn read(head: &str) -> Result<IndexMap<String, Vec<&str>>, String> {
        let mut keys = IndexMap::new();
        let mut lines = head.lines();
        let error = "The note’s properties changed.";
        let start = lines.next().ok_or(error)?;
        if start.trim_start_matches('\u{feff}') != "---" || lines.next_back() != Some("---") {
            return Err(error.into());
        }
        keys.insert(String::new(), vec![start]);
        for line in lines {
            if let Some(key) = line_key(line) {
                if keys.insert(key.clone(), vec![line]).is_some() {
                    return Err(format!("The property “{key}” occurs twice."));
                }
            } else if below_key(line) {
                keys.last_mut().unwrap().1.push(line);
            } else {
                return Err(error.into());
            }
        }
        Ok(keys)
    }
    let old = read(before)?;
    let left = read(after)?;
    let mut current = read(now)?;
    // The opening fence is the predecessor of the first property.
    let mut previous = 0;
    for (key, lines) in old
        .iter()
        .chain(left.iter().filter(|(k, _)| !old.contains_key(*k)))
    {
        if old.get(key) != left.get(key) {
            if current.get(key) != left.get(key) {
                let kind = left.get("splat_type").map_or("", |lines| lines[0]);
                let kind = kind.split_once(':').map_or("", |(_, kind)| kind.trim());
                let name = splat_content::content::formats::property_label(key, kind);
                return Err(format!("The property “{name}” changed."));
            }
            if !old.contains_key(key) {
                current.shift_remove(key);
            } else if let Some(value) = current.get_mut(key) {
                value.clone_from(lines);
            } else {
                current.shift_insert(previous + 1, key.clone(), lines.clone());
            }
        }
        if let Some(at) = current.get_index_of(key) {
            previous = at;
        }
    }
    let mut lines: Vec<_> = current.into_values().flatten().collect();
    lines.push("---");
    if now.ends_with('\n') {
        lines.push("");
    }
    Ok(lines.join("\n"))
}

type Chain<'a> = Vec<(u8, &'a str)>;

/// Empty lines travel with the block above. Only its words identify it.
#[derive(Clone, Copy)]
struct Block<'a> {
    words: &'a str,
    gap: &'a str,
    kind: BlockKind,
}

impl PartialEq for Block<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words && self.kind == other.kind
    }
}

#[derive(Clone, Default, PartialEq)]
struct Section<'a> {
    chain: Chain<'a>,
    leading: &'a str,
    blocks: Vec<Block<'a>>,
}

impl<'a> Section<'a> {
    fn name(&self) -> &'a str {
        let heading = self.chain.last();
        heading.map_or("the start of the note", |(_, words)| *words)
    }

    fn read(body: &'a str) -> Vec<Self> {
        let body = body.strip_suffix('\n').unwrap_or(body);
        let headings = crate::note_draft::headings::headings(body);
        let mut sections = vec![Self::default()];
        let mut chain = Chain::new();
        let segments = crate::note_editor::segments(body);
        for group in segments.chunk_by(|a, b| a.style_start == b.style_start) {
            let at = group[0].text.start;
            let last = group.last().unwrap();
            let end = last.text.end;
            if group[0].kind == BlockKind::Blank && body[at..end].trim().is_empty() {
                let section = sections.last_mut().unwrap();
                if let Some(block) = section.blocks.last_mut() {
                    block.gap = &body[at - 1 - block.gap.len()..end];
                } else {
                    section.leading = &body[..(end + 1).min(body.len())];
                }
                continue;
            }
            let cut = if last.kind == BlockKind::Blank
                && group.len() > 1
                && body[last.text.clone()].trim().is_empty()
            {
                last.text.start - 1
            } else {
                end
            };
            let words = &body[at..cut];
            if let Some(i) = headings.starting_at(at) {
                let level = headings.as_slice()[i].level;
                chain.retain(|(parent, _)| *parent < level);
                chain.push((level, words));
                sections.push(Self {
                    chain: chain.clone(),
                    ..Self::default()
                });
            }
            sections.last_mut().unwrap().blocks.push(Block {
                words,
                gap: &body[cut..end],
                kind: group[0].kind,
            });
        }
        sections
    }

    /// Identify a whole block by its words, its occurrence and its neighbour above.
    fn apply(&mut self, old: &[Block<'a>], left: &[Block]) -> Result<(), &'static str> {
        let now = &mut self.blocks;
        let first = old.iter().zip(left).take_while(|(a, b)| a == b).count();
        let tail = old[first..]
            .iter()
            .rev()
            .zip(left[first..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let removed = &left[first..left.len() - tail];
        let restored = &old[first..old.len() - tail];
        fn positions<'a>(blocks: &[Block<'a>]) -> HashMap<&'a str, Vec<usize>> {
            let mut places = HashMap::new();
            for (i, text) in blocks.iter().enumerate() {
                places.entry(text.words).or_insert_with(Vec::new).push(i);
            }
            places
        }
        let [then, here] = [left, now.as_slice()].map(positions);
        let changed = "The text changed.";
        let above = "The line above it changed.";
        let count = |b: &Block| then.get(b.words).map(Vec::len) == here.get(b.words).map(Vec::len);
        // A replacement finds the words it left. A returning block also checks
        // that the DM did not put it back already.
        let check = if removed.is_empty() {
            restored
        } else {
            removed
        };
        if !check.iter().all(count) {
            return Err(changed);
        }
        let locate = |i: usize| {
            let words = left[i].words;
            let nth = then[words].binary_search(&i).ok()?;
            here.get(words)?.get(nth).copied()
        };
        let at = if !removed.is_empty() {
            locate(first).ok_or(changed)?
        } else if first == 0 {
            0
        } else if count(&left[first - 1]) {
            locate(first - 1).ok_or(above)? + 1
        } else {
            return Err(above);
        };
        if now.get(at..at + removed.len()) != Some(removed) {
            return Err(changed);
        }
        if now[..at].last() != left[..first].last() {
            return Err(above);
        }
        now.splice(at..at + removed.len(), restored.iter().copied());
        if at > 0 && first > 0 && now[at - 1].gap == left[first - 1].gap {
            now[at - 1].gap = old[first - 1].gap;
        }
        // A paragraph may now follow a row or another paragraph with no line between.
        for edge in [at, at + restored.len()] {
            let (above, below) = now.split_at_mut(edge);
            if let (Some(last), Some(next)) = (above.last_mut(), below.first())
                && last.gap.is_empty()
                && matches!(last.kind, BlockKind::Item | BlockKind::Paragraph)
                && next.kind == BlockKind::Paragraph
            {
                last.gap = "\n";
            }
        }
        Ok(())
    }
}

/// The sections that `long` has more than `short`, when the others stand in the same order.
fn extra(long: &[Section], short: &[Section]) -> Option<Range<usize>> {
    let count = long.len().saturating_sub(short.len());
    if count == 0 {
        return Some(0..0);
    }
    let same = |(a, b): (&Section, &Section)| a.chain == b.chain;
    let pairs = long.iter().zip(short);
    let first = pairs.take_while(|pair| same(*pair)).count();
    let mut rest = long[first + count..].iter().zip(&short[first..]);
    rest.all(same).then_some(first..first + count)
}

/// The empty lines at the end of the section above a section that comes or goes.
fn settle_gap<'a>(above: &mut Section<'a>, left: &Section<'a>, old: &Section<'a>) {
    let ends = [left, old].map(|section| section.blocks.last().map(|block| block.gap));
    if let (Some(block), [Some(left), Some(old)]) = (above.blocks.last_mut(), ends)
        && (block.gap == left || block.gap.is_empty())
    {
        block.gap = old;
    }
}

/// Take the sections `made` of `left` away from `current` while they hold the same words.
fn take_sections<'a>(
    current: &mut Vec<Section<'a>>,
    old: &[Section<'a>],
    left: &[Section<'a>],
    made: Range<usize>,
) -> Result<(), String> {
    let above = made.start - 1;
    for section in &left[made] {
        let mut places = (0..current.len()).filter(|i| current[*i].chain == section.chain);
        let (Some(i), None) = (places.next(), places.next()) else {
            return Err(format!(
                "Cannot find a single section for “{}”.",
                section.name()
            ));
        };
        if current[i].blocks != section.blocks {
            return Err(format!("The section “{}” changed.", section.name()));
        }
        // The section below keeps its distance.
        if i + 1 == current.len() && current[i - 1].chain == left[above].chain {
            settle_gap(&mut current[i - 1], &left[above], &old[above]);
        }
        current.remove(i);
    }
    Ok(())
}

/// Put the sections `gone` of `old` back below the section that they followed.
fn give_sections<'a>(
    current: &mut Vec<Section<'a>>,
    old: &[Section<'a>],
    left: &[Section<'a>],
    gone: Range<usize>,
) -> Result<(), String> {
    let above = gone.start - 1;
    let new = &old[gone];
    for section in new {
        if current.iter().any(|now| now.chain == section.chain) {
            return Err(format!(
                "The note has a section “{}” again.",
                section.name()
            ));
        }
    }
    let mut places = (0..current.len()).filter(|i| current[*i].chain == left[above].chain);
    let (Some(i), None) = (places.next(), places.next()) else {
        return Err(format!(
            "Cannot find a single section for “{}”.",
            left[above].name()
        ));
    };
    settle_gap(&mut current[i], &left[above], &old[above]);
    let mut new = new.to_vec();
    if i + 1 < current.len()
        && let Some(last) = new.last_mut().and_then(|section| section.blocks.last_mut())
        && last.gap.is_empty()
    {
        last.gap = "\n";
    }
    current.splice(i + 1..i + 1, new);
    Ok(())
}

fn sections([before, after, now]: [&str; 3]) -> Result<String, String> {
    if before == after {
        return Ok(now.into());
    }
    let [old, left, mut current] = [before, after, now].map(Section::read);
    let mut places = HashMap::new();
    for (i, section) in current.iter().enumerate() {
        places
            .entry(section.chain.clone())
            .and_modify(|at| *at = None)
            .or_insert(Some(i));
    }
    let mut seen = std::collections::HashSet::new();
    for section in &left {
        if !seen.insert(&section.chain) {
            places.remove(&section.chain);
        }
    }
    let (Some(made), Some(gone)) = (extra(&left, &old), extra(&old, &left)) else {
        return Err("The note’s sections changed.".into());
    };
    let last_changed = left.last() != old.last() && left.last() == current.last();
    let both = |i: &usize, own: &Range<usize>| !own.contains(i);
    let kept_old = (0..old.len()).filter(|i| both(i, &gone)).map(|i| &old[i]);
    let kept_left = (0..left.len()).filter(|i| both(i, &made)).map(|i| &left[i]);
    for (old, left) in kept_old.zip(kept_left) {
        if old.blocks == left.blocks {
            continue;
        }
        let name = left.name();
        let i = places
            .get(&left.chain)
            .copied()
            .flatten()
            .ok_or_else(|| format!("Cannot find a single section for “{name}”."))?;
        current[i]
            .apply(&old.blocks, &left.blocks)
            .map_err(|why| format!("Cannot put the text back in “{name}”. {why}"))?;
    }
    let moved = !made.is_empty() || !gone.is_empty();
    if !made.is_empty() {
        take_sections(&mut current, &old, &left, made)?;
    } else if !gone.is_empty() {
        give_sections(&mut current, &old, &left, gone)?;
    }
    let ends = |s: &str| s.ends_with('\n');
    let change_end = ends(before) != ends(after) && (after == now || last_changed);
    let text = assemble(&current, ends(if change_end { before } else { now }))
        .ok_or("The text would change another paragraph or row.")?;
    // A section that comes or goes must not take or lose the ones below it.
    fn chains<'a>(sections: &[Section<'a>]) -> Vec<Chain<'a>> {
        sections
            .iter()
            .map(|section| section.chain.clone())
            .collect()
    }
    if moved && chains(&Section::read(&text)) != chains(&current) {
        return Err("The sections below it changed.".into());
    }
    Ok(text)
}

/// Joining Markdown can attach a line to a different item or turn words into a heading.
fn assemble(sections: &[Section], newline: bool) -> Option<String> {
    let mut text = sections[0].leading.to_owned();
    for (i, block) in sections.iter().flat_map(|s| &s.blocks).enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.push_str(block.words);
        text.push_str(block.gap);
    }
    if newline && !text.is_empty() {
        text.push('\n');
    }
    Section::read(&text)
        .iter()
        .map(|s| &s.blocks)
        .eq(sections.iter().map(|s| &s.blocks))
        .then_some(text)
}

/// Replace whole blocks at the given line numbers within one section, in order.
pub fn reorder_blocks<'a>(
    body: &'a str,
    rows: impl Iterator<Item = (usize, &'a str, &'a str)>,
) -> Option<String> {
    let mut sections = Section::read(body);
    let mut rows = rows.peekable();
    let mut line = sections[0].leading.matches('\n').count();
    for section in &mut sections {
        let mut moved = false;
        for block in &mut section.blocks {
            let at = line;
            line += 1 + block.words.matches('\n').count() + block.gap.matches('\n').count();
            if let Some((_, old, new)) = rows.next_if(|(start, ..)| *start == at) {
                if block.words != old {
                    return None;
                }
                block.words = new;
                moved = true;
            }
        }
        if moved {
            break;
        }
    }
    if rows.next().is_some() {
        return None;
    }
    assemble(&sections, body.ends_with('\n'))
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
    if undo.replaced() == undo.written() {
        return completed(file_batch::holds(path, Some(undo.written().as_bytes())));
    }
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
