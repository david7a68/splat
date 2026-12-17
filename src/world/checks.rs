//! What the world's notes still need: the questions the DM left open, and the places where a
//! fact has no home or has two. Every check only reads. See `docs/design/world-data.md`.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use crate::lookup::{ContentIndex, Item};
use imbl::{OrdMap, OrdSet};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A sentence this long, said on two pages, is a copy and not a chance.
const SENTENCE_WORDS: usize = 8;

/// Local Markdown destinations only. Keep the path as written until it can
/// be resolved against its source file. Code, embeds and comments are inert.
pub(super) fn markdown_paths(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    use pulldown_cmark::{Event, LinkType, Tag};
    let comments = crate::note_editor::comments::Commented::of(text);
    text.contains(']')
        .then(|| crate::note_editor::parse(text))
        .into_iter()
        .flatten()
        .filter_map(move |(event, range)| {
            let Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) = event
            else {
                return None;
            };
            if matches!(link_type, LinkType::WikiLink { .. }) || comments.holds(range.start) {
                return None;
            }
            splat::content::links::RelativePath::of(&dest_url)?;
            Some((range.start, dest_url.into_string()))
        })
}

fn markdown_request(
    index: &ContentIndex,
    from: &crate::lookup::NoteFile,
    path: &str,
) -> Option<String> {
    use crate::lookup::RelativeLink;
    match index.relative_link(path, Some(from))? {
        RelativeLink::Note(..) => None,
        RelativeLink::Missing(..) => {
            let written = splat::content::links::RelativePath::of(path)?;
            Some(super::repair_name(&written.path, Some(from)))
        }
        RelativeLink::Name(name, section) => index
            .link_is_missing(&format!("{name}{section}"), from)
            .then_some(name),
    }
}

fn wiki_request(
    index: &ContentIndex,
    from: &crate::lookup::NoteFile,
    target: &str,
) -> Option<String> {
    let name = splat::content::links::LinkText::of(target).name;
    let name = super::repair_name(name, Some(from));
    // A file that is not a note, such as a PDF, is not a page to write.
    let other_file = name.rsplit_once('.').is_some_and(|(_, extension)| {
        (2..=4).contains(&extension.len()) && extension.chars().all(|c| c.is_ascii_alphanumeric())
    });
    (!name.is_empty() && !other_file && index.link_is_missing(target, from)).then_some(name)
}

/// Locate the request in the draft the DM is actually editing. The saved
/// excerpt may have moved, or a sync may have resolved the link already.
pub fn repair_at(
    index: &ContentIndex,
    from: &crate::lookup::NoteFile,
    text: &str,
    name: &str,
) -> Option<usize> {
    let requested = |target: &str| splat::content::links::same_name(target, name);
    let wiki = super::visible_links(text)
        .find(|(_, embed, target)| {
            !embed
                && wiki_request(index, from, target)
                    .as_deref()
                    .is_some_and(requested)
        })
        .map(|(at, ..)| at);
    let markdown = markdown_paths(text)
        .find(|(_, path)| {
            markdown_request(index, from, path)
                .as_deref()
                .is_some_and(requested)
        })
        .map(|(at, _)| at);
    wiki.into_iter().chain(markdown).min()
}

/// What one page still needs and the passage to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub page: usize,
    pub source: super::lines::SourceLine,
    pub words: String,
    /// An open question's box: its line in the page's body and that line as read.
    pub open_box: Option<(usize, String)>,
}

/// Lines in page order. A change replaces one group, keeping the other pages shared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    pages: OrdMap<usize, Arc<Vec<Found>>>,
    count: usize,
}

impl Findings {
    pub fn on(&self, position: usize) -> &[Found] {
        self.pages
            .get(&position)
            .map_or(&[], |rows| rows.as_slice())
    }

    pub fn groups(&self) -> impl ExactSizeIterator<Item = &[Found]> {
        self.pages.values().map(|lines| lines.as_slice())
    }

    /// The first note's position is the page cursor. Jump to it without scanning earlier notes.
    pub fn groups_from(&self, start: usize) -> impl Iterator<Item = &[Found]> {
        self.pages.range(start..).map(|(_, lines)| lines.as_slice())
    }

    /// Restrict the indexed note matches to their questions, keeping source groups.
    pub fn matching(&self, index: &ContentIndex, words: &str) -> Self {
        let mut matches = Self::default();
        let words = words.trim().to_lowercase();
        for at in index.search(&words) {
            let lines = self.on(at);
            if lines.is_empty() {
                continue;
            }
            let source = index.shown_name(at).to_lowercase().contains(&words);
            matches.replace(
                at,
                lines
                    .iter()
                    .filter(|line| source || line.words.to_lowercase().contains(&words))
                    .cloned()
                    .collect(),
            );
        }
        matches
    }

    /// First note positions for Previous, the page itself and Next. After its last question
    /// is answered an empty final page falls back to the preceding one.
    pub fn page_starts(&self, start: usize, limit: usize) -> (Option<usize>, usize, Option<usize>) {
        let previous = |at| {
            self.pages
                .range(..at)
                .rev()
                .take(limit)
                .last()
                .map(|(&at, _)| at)
        };
        let current = if self.pages.get_next(&start).is_some() {
            start
        } else {
            previous(start).unwrap_or(0)
        };
        let next = self.pages.range(current..).nth(limit).map(|(&at, _)| at);
        (previous(current), current, next)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Found> {
        self.groups().flatten()
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn replace(&mut self, at: usize, lines: Vec<Found>) {
        if let Some(old) = self.pages.remove(&at) {
            self.count -= old.len();
        }
        if !lines.is_empty() {
            self.count += lines.len();
            self.pages.insert(at, Arc::new(lines));
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub questions: Findings,
    pub resolved: Findings,
    pub loose_dates: Findings,
    pub no_summary: OrdSet<usize>,
    pub alone: OrdSet<usize>,
    pub shared_names: OrdMap<String, Vec<usize>>,
    pub repeated: OrdMap<String, Vec<usize>>,
    // The page that most lines want comes first, then the first spelling in page order.
    wanted: OrdMap<(Reverse<usize>, String), Vec<usize>>,
    sources: OrdMap<usize, Arc<Words>>,
    requests: OrdMap<String, OrdMap<usize, (String, usize)>>,
    sentences: OrdMap<String, OrdSet<usize>>,
    related: OrdSet<usize>,
    mentions_entry: OrdSet<usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Words {
    requests: BTreeMap<String, (String, usize)>,
    /// The first sentence on this page for each requested name.
    examples: BTreeMap<String, usize>,
    sentences: BTreeSet<String>,
}

/// A cursor is a row's sort key. Navigation never walks the preceding pages.
pub type Requested = (Reverse<usize>, String);

#[derive(Default)]
pub struct ProblemPages {
    pub dates: usize,
    pub requests: Option<(Requested, usize)>,
    pub notes: [usize; 2],
    pub phrases: [String; 2],
}

impl Checks {
    pub fn wanted(&self) -> impl ExactSizeIterator<Item = (&str, usize, &[usize])> {
        self.wanted
            .iter()
            .map(|((Reverse(count), name), pages)| (name.as_str(), *count, pages.as_slice()))
    }

    pub fn requests(&self) -> &OrdMap<Requested, Vec<usize>> {
        &self.wanted
    }

    /// A new file satisfies requests by path, even when the original link
    /// was relative to a Session or used percent escapes.
    pub(crate) fn requesters(&self, key: &str) -> impl Iterator<Item = usize> + '_ {
        let path = key.strip_suffix(".md").unwrap_or(key);
        let root = (!path.contains('/')).then(|| format!("./{path}"));
        self.requests
            .get(path)
            .into_iter()
            .chain(root.as_ref().and_then(|name| self.requests.get(name)))
            .flat_map(|requests| requests.keys().copied())
    }

    pub fn example(&self, page: usize, name: &str) -> Option<usize> {
        self.sources
            .get(&page)?
            .examples
            .get(&name.to_lowercase())
            .copied()
    }

    pub fn problems(&self) -> usize {
        self.wanted.len()
            + self.no_summary.len()
            + self.alone.len()
            + self.shared_names.len()
            + self.repeated.len()
            + self.loose_dates.len()
    }
}

/// What a page is to the checks of the DM's own entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    /// Not one of the DM's entries: a plain note, a package's copy, or a second file with one
    /// identity (it has its own repair).
    Other,
    /// The DM's entry with nothing written in it yet: its body is still what New wrote
    /// (`world::is_unwritten`). Waiting to be written is no fault, so no check of an entry's
    /// text or ties reads it.
    Unwritten,
    /// The DM's entry with words of its own: every check reads it.
    Written,
}

fn page(index: &ContentIndex, item: &Item) -> Page {
    if item.entry.kind != "world"
        || !item.is_private()
        || index.duplicate_world.contains_key(&item.entry.path)
    {
        Page::Other
    } else if super::is_unwritten(&item.entry) {
        Page::Unwritten
    } else {
        Page::Written
    }
}

fn entry(index: &ContentIndex, item: &Item) -> bool {
    page(index, item) != Page::Other
}

// The World pages that the checks read on this thread (`run`), for a check that a page's frame
// does none of this work.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static PAGES_CHECKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    #[cfg(test)]
    pub(crate) static REQUESTS_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The checks of every World page. The content index makes them with itself, on its own thread
/// (`ContentIndex::world_checks`).
pub fn run(index: &ContentIndex) -> Checks {
    let mut checks = Checks::default();
    let mut names: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for &at in index.world_pages() {
        let item = &index.items[at];
        let words = checks.read(index, at);
        checks.add_words(at, words);
        if !entry(index, item) {
            continue;
        }
        for name in std::iter::once(item.entry.name.as_str()).chain(super::aliases(&item.entry)) {
            names.entry(name.to_lowercase()).or_default().insert(at);
        }
        // A load changes names, places and groups. Other connections follow each edit.
        for target in index
            .place_of(item.entry.id)
            .into_iter()
            .chain(index.world_target(&item.entry, "home"))
            .chain(
                index
                    .groups_of(&item.entry)
                    .iter()
                    .filter_map(|(_, target)| *target),
            )
        {
            checks.related.insert(at);
            checks.related.insert(target);
        }
        checks
            .mentions_entry
            .extend(index.mentions_of(item.entry.id));
    }
    for &at in index.world_pages() {
        checks.check_alone(index, at);
    }
    for (at, item) in index.items.iter().enumerate() {
        if item.note_role() == Some(super::Role::Session) {
            let words = checks.read(index, at);
            checks.add_words(at, words);
        }
    }
    checks.shared_names = names
        .into_iter()
        .filter(|(_, pages)| pages.len() > 1)
        .map(|(name, pages)| (name, pages.into_iter().collect::<Vec<_>>()))
        .collect();
    for requests in checks.requests.values() {
        let (key, pages) = wanted_row(requests);
        checks.wanted.insert(key, pages);
    }
    for (sentence, pages) in &checks.sentences {
        if pages.len() > 1 {
            checks
                .repeated
                .insert(sentence.clone(), pages.iter().copied().collect());
        }
    }
    checks
}

fn wanted_row(requests: &OrdMap<usize, (String, usize)>) -> ((Reverse<usize>, String), Vec<usize>) {
    #[cfg(test)]
    REQUESTS_COUNTED.set(REQUESTS_COUNTED.get() + requests.len());
    let name = requests
        .values()
        .next()
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    let count = requests.values().map(|(_, n)| n).sum();
    ((Reverse(count), name), requests.keys().copied().collect())
}

impl Checks {
    fn read(&mut self, index: &ContentIndex, page: usize) -> Arc<Words> {
        #[cfg(any(test, feature = "test-support"))]
        PAGES_CHECKED.set(PAGES_CHECKED.get() + 1);
        let item = &index.items[page];
        if item.entry.kind == "world" && !entry(index, item) {
            return Arc::default();
        }
        let mut questions = Vec::new();
        let mut resolved = Vec::new();
        let mut dates = Vec::new();
        let mut words = Words::default();
        let dated = super::when(&item.entry).is_some();
        let from = crate::lookup::NoteFile::of(&item.entry);
        let session = item.note_role() == Some(super::Role::Session);
        for (row, line) in item.lines.iter().enumerate() {
            let wiki = line
                .link_targets()
                .iter()
                .filter_map(|target| wiki_request(index, &from, target));
            let markdown = line
                .markdown_paths
                .iter()
                .filter_map(|target| markdown_request(index, &from, target));
            for name in wiki.chain(markdown) {
                let key = name.to_lowercase();
                words.examples.entry(key.clone()).or_insert(row);
                let want = words.requests.entry(key).or_insert((name, 0));
                want.1 += 1;
            }
            // Session tasks and questions stay in Sessions.
            if session {
                continue;
            }
            let found = |words: String| Found {
                page,
                source: line.source,
                words,
                open_box: None,
            };
            if line.task == Some(true) {
                resolved.push(Found {
                    open_box: line.open_box.clone(),
                    ..found(line.words())
                });
            } else if line.task == Some(false) {
                questions.push(Found {
                    open_box: line.open_box.clone(),
                    ..found(line.words())
                });
            }
            if line.kind == super::lines::Kind::Heading || line.in_log() {
                continue;
            }
            if !dated && line.has_date() {
                dates.push(found(line.words()));
            }
            if !line.bare && line.kind != super::lines::Kind::Row {
                for sentence in line.sentences(SENTENCE_WORDS) {
                    words.sentences.insert(sentence);
                }
            }
        }
        self.questions.replace(page, questions);
        self.resolved.replace(page, resolved);
        self.loose_dates.replace(page, dates);
        if self::page(index, item) == Page::Written && item.summary().is_empty() {
            self.no_summary.insert(page);
        } else {
            self.no_summary.remove(&page);
        }
        Arc::new(words)
    }

    fn add_words(&mut self, page: usize, words: Arc<Words>) {
        for (key, request) in &words.requests {
            self.requests
                .entry(key.clone())
                .or_default()
                .insert(page, request.clone());
        }
        for sentence in &words.sentences {
            self.sentences
                .entry(sentence.clone())
                .or_default()
                .insert(page);
        }
        if !words.requests.is_empty() || !words.sentences.is_empty() {
            self.sources.insert(page, words);
        }
    }

    fn check_alone(&mut self, index: &ContentIndex, at: usize) {
        let item = &index.items[at];
        if page(index, item) == Page::Written
            && !self.related.contains(&at)
            && !index.relationships.connected(at)
            && !self.mentions_entry.contains(&at)
            && index.lines_about(item.entry.id).is_empty()
        {
            self.alone.insert(at);
        } else {
            self.alone.remove(&at);
        }
    }

    pub(crate) fn connection_changed(&mut self, index: &ContentIndex, at: usize, linked: bool) {
        if linked {
            self.related.insert(at);
        } else {
            self.related.remove(&at);
        }
        self.check_alone(index, at);
    }

    pub(crate) fn name_changed(
        &mut self,
        index: &ContentIndex,
        name: String,
        candidates: impl Iterator<Item = usize>,
    ) {
        let pages: Vec<_> = candidates
            .filter(|&at| {
                let item = &index.items[at];
                entry(index, item)
                    && std::iter::once(item.entry.name.as_str())
                        .chain(super::aliases(&item.entry))
                        .any(|words| words.to_lowercase() == name)
            })
            .collect();
        if pages.len() > 1 {
            self.shared_names.insert(name, pages);
        } else {
            self.shared_names.remove(&name);
        }
    }

    /// The source and the targets it used to mention or mentions now are the only pages
    /// whose connections can change. A load handles changes to names, groups and places.
    pub(crate) fn changed(
        &mut self,
        index: &ContentIndex,
        at: usize,
        targets: &[usize],
        outgoing: &[usize],
    ) {
        self.words_changed(index, at);
        if outgoing
            .iter()
            .any(|&target| entry(index, &index.items[target]))
        {
            self.mentions_entry.insert(at);
        } else {
            self.mentions_entry.remove(&at);
        }
        self.check_alone(index, at);
        for &target in targets {
            self.check_alone(index, target);
        }
    }

    fn words_changed(&mut self, index: &ContentIndex, at: usize) {
        let old = self.sources.remove(&at).unwrap_or_default();
        let new = self.read(index, at);
        let keys: BTreeSet<_> = old.requests.keys().chain(new.requests.keys()).collect();
        // Remove each affected group's old row before changing its count or first spelling.
        for &key in &keys {
            if let Some(requests) = self.requests.get_mut(key) {
                self.wanted.remove(&wanted_row(requests).0);
                requests.remove(&at);
                if requests.is_empty() {
                    self.requests.remove(key);
                }
            }
        }
        for sentence in &old.sentences {
            if let Some(pages) = self.sentences.get_mut(sentence) {
                pages.remove(&at);
                if pages.is_empty() {
                    self.sentences.remove(sentence);
                }
            }
        }
        self.add_words(at, Arc::clone(&new));
        for key in keys {
            if let Some(requests) = self.requests.get(key) {
                let (key, pages) = wanted_row(requests);
                self.wanted.insert(key, pages);
            }
        }
        for sentence in old.sentences.union(&new.sentences) {
            if let Some(pages) = self.sentences.get(sentence).filter(|pages| pages.len() > 1) {
                self.repeated
                    .insert(sentence.clone(), pages.iter().copied().collect());
            } else {
                self.repeated.remove(sentence);
            }
        }
    }
}

/// The note's text with the box of an open question set: `question` is the question as read
/// (unticked), its first line and continuation lines joined by `\n`, and `at` its first line in
/// the note's body. `None` unless that place holds the whole question, its box in the other
/// state: the act never looks for another line that reads the same.
pub fn tick_file(text: &str, at: usize, question: &str, done: bool) -> Option<String> {
    decide_file(text, at, question, "", done)
}

/// A resolved box may use either letter case. Preserve that choice for Undo.
pub fn reopening(line: &str) -> bool {
    line.split_once('[')
        .is_some_and(|(_, rest)| rest.starts_with("x]") || rest.starts_with("X]"))
}

/// Return the current position only if the exact open task occurs once.
pub fn unique_task(file: &str, question: &str) -> Option<usize> {
    let body = crate::session_notes::split_note(file).map_or(file, |(_, body)| body);
    let mut tasks = super::lines::lines(body, "", &Default::default())
        .into_iter()
        .filter_map(|line| line.open_box)
        .filter(|(_, line)| line == question);
    let (at, _) = tasks.next()?;
    tasks.next().is_none().then_some(at)
}

/// The decision stays on the original task. Undo verifies the decision as well as the box.
pub fn decide_file(
    text: &str,
    at: usize,
    question: &str,
    answer: &str,
    done: bool,
) -> Option<String> {
    if answer.contains(['\r', '\n']) {
        return None;
    }
    let reopen = reopening(question);
    if reopen && !answer.is_empty() {
        return None;
    }
    let mut decided = crate::session_notes::ticked(question, !reopen);
    if !answer.is_empty() {
        let visible = super::lines::visible(&decided);
        let end = visible.trim_end();
        let end = crate::note_draft::headings::block_id_start(end)
            .map_or(end.len(), |at| end[..at].trim_end().len());
        decided.insert_str(end, &format!(" {answer}"));
    }
    let (from, to) = if done {
        (question, decided.as_str())
    } else {
        (decided.as_str(), question)
    };
    // Check the whole task in place, preserving each line's original ending.
    let (front, body) = crate::session_notes::split_note(text).unwrap_or(("", text));
    let mut lines = body.split_inclusive('\n');
    let mut out = String::with_capacity(text.len() + answer.len() + 1);
    out.push_str(front);
    out.extend(lines.by_ref().take(at));
    for (expected, replacement) in from.split('\n').zip(to.split('\n')) {
        let line = lines.next()?;
        if line.trim_end_matches(['\r', '\n']) != expected {
            return None;
        }
        out.push_str(replacement);
        out.push_str(&line[expected.len()..]);
    }
    out.extend(lines);
    // The saved lines can still be the prefix of a longer task after an outside edit.
    // Check the original side for Tick, Answer, Reopen and all their Undos.
    let original = if done { body } else { &out[front.len()..] };
    super::lines::lines(original, "", &Default::default())
        .into_iter()
        .filter(|line| line.task == Some(reopen))
        .filter_map(|line| line.open_box)
        .any(|(number, words)| number == at && words == question)
        .then_some(out)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::persistence::Campaign;
    use uuid::Uuid;

    fn entry_note(name: &str, fields: &str, body: &str) -> String {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}",
            Uuid::new_v4()
        )
    }

    #[test]
    fn the_checks_find_open_questions_and_facts_with_no_home_or_two() {
        let dir = tempfile::tempdir().unwrap();
        let said = "Verori settled Kabrigar for its coal and iron.";
        let notes = [
            (
                "Places/Kabrigar.md",
                entry_note(
                    "Kabrigar",
                    "splat_type: location",
                    &format!(
                        "The capital of [[Kaun]].\n\n- {said}\n- About 90 years ago, Kaun won its revolt.\n- [ ] Who rules it now?\n- [x] Is it cold?\n\n## Log\n\n- Session 1: Burned 2 days ago.\n"
                    ),
                ),
            ),
            (
                "History/The Revolt.md",
                entry_note(
                    "The Revolt",
                    "splat_type: event\nsplat_when: 90 years ago",
                    "Kaun won its revolt about 90 years ago, at [[Kabrigar]] and [[Kaun]].\n",
                ),
            ),
            (
                "NPCs/Rook.md",
                entry_note(
                    "Rook",
                    "splat_type: npc\naliases: [Ash]",
                    "- **Look:** A hat.\n",
                ),
            ),
            (
                "NPCs/Ash.md",
                entry_note(
                    "Ash",
                    "splat_type: npc\nsplat_in: '[[Kabrigar]]'",
                    "A goblin.\n",
                ),
            ),
            (
                "Setting.md",
                format!("{said} See [[Kabrigar]].\n\n- [ ] One treaty or several?\n"),
            ),
            // A note the DM wrote that nothing leads to, and one just made with no words: only
            // the written one is alone; the new one waits to be written and raises nothing.
            (
                "Places/Hidden Shrine.md",
                entry_note("Hidden Shrine", "splat_type: location", "A shrine.\n"),
            ),
            (
                "Places/Empty Keep.md",
                entry_note("Empty Keep", "splat_type: location", ""),
            ),
            // A picture alone and a heading the DM added are words of the DM's: written.
            (
                "Places/Painted Hall.md",
                entry_note("Painted Hall", "splat_type: location", "![[hall.png]]\n"),
            ),
            (
                "Places/Watch Post.md",
                entry_note("Watch Post", "splat_type: location", "## Guards\n"),
            ),
        ];
        for (path, text) in &notes {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let checks = run(&index);
        let name = |page: &usize| index.items[*page].entry.name.as_str();
        let names = |pages: &[usize]| pages.iter().map(name).collect::<Vec<_>>();

        let questions: Vec<_> = checks
            .questions
            .iter()
            .map(|found| (name(&found.page), found.words.as_str()))
            .collect();
        assert_eq!(
            questions,
            [
                ("Kabrigar", "Who rules it now?"),
                ("Setting", "One treaty or several?")
            ]
        );
        // With one note per page, answering Setting's last question returns to Kabrigar.
        let mut open = checks.questions.clone();
        let first = open.iter().next().unwrap().page;
        let second = open.iter().last().unwrap().page;
        assert_eq!(open.page_starts(0, 1), (None, 0, Some(second)));
        assert_eq!(open.page_starts(second, 1), (Some(first), second, None));
        assert_eq!(open.groups_from(second).next().unwrap()[0].page, second);
        open.replace(second, Vec::new());
        assert_eq!(open.page_starts(second, 1), (None, first, None));
        // X45 of app round 2: a question knows the line of its note that holds its box, and a
        // tick sets that box only while the line is as read.
        let (at, line) = checks
            .questions
            .iter()
            .next()
            .unwrap()
            .open_box
            .clone()
            .unwrap();
        let file = std::fs::read_to_string(dir.path().join("Places/Kabrigar.md")).unwrap();
        let ticked = tick_file(&file, at, &line, true).unwrap();
        assert_eq!(
            ticked,
            file.replacen("- [ ] Who rules it now?", "- [x] Who rules it now?", 1)
        );
        let checked = line.replacen("[ ]", "[X]", 1);
        let capital = file.replacen(&line, &checked, 1);
        let reopened = decide_file(&capital, at, &checked, "", true).expect("reopen");
        assert_eq!(reopened, file);
        assert_eq!(
            decide_file(&reopened, at, &checked, "", false).as_ref(),
            Some(&capital)
        );
        // An unrelated edit of the note after the tick stays when Undo opens the box again.
        let edited = format!("{ticked}- More words.\n");
        assert_eq!(
            tick_file(&edited, at, &line, false).unwrap(),
            format!("{file}- More words.\n")
        );
        assert_eq!(tick_file(&file, at, &line, false), None);
        let reworded = file.replace("Who rules it now?", "Who rules it?");
        assert_eq!(tick_file(&reworded, at, &line, true), None);
        // The question as read is the whole question: a changed continuation line is not it
        // (review round 1 of PR 287).
        let body = "- [ ] Who pays Rook\n  to open the gate?\n";
        let (at, question) = super::super::lines::lines(body, "Rook", &Default::default())
            .into_iter()
            .find_map(|line| line.open_box)
            .unwrap();
        assert_eq!(question, "- [ ] Who pays Rook\n  to open the gate?");
        assert_eq!(
            tick_file(body, at, &question, true).as_deref(),
            Some("- [x] Who pays Rook\n  to open the gate?\n")
        );
        let changed = body.replace("open the gate", "kill the king");
        assert_eq!(tick_file(&changed, at, &question, true), None);
        let short = "- [ ] Who pays Rook";
        assert_eq!(decide_file(body, at, short, "The guild.", true), None);
        let extended = "- [x] Who pays Rook The guild.\n  to open the gate?\n";
        assert_eq!(decide_file(extended, at, short, "The guild.", false), None);
        let private = "- [ ] Who pays Rook? ^rook %% private\nMore details\n%%\n";
        let first = private.lines().next().unwrap();
        let saved = decide_file(private, 0, first, "The guild.", true).unwrap();
        assert_eq!(
            saved,
            "- [x] Who pays Rook? The guild. ^rook %% private\nMore details\n%%\n"
        );
        assert_eq!(
            decide_file(&saved, 0, first, "The guild.", false).as_deref(),
            Some(private)
        );
        let body = body.replace("gate?", "gate? ^gate");
        let question = question.replace("gate?", "gate? ^gate");
        let answered = decide_file(&body, at, &question, "The guild.", true).unwrap();
        assert_eq!(
            answered,
            "- [x] Who pays Rook\n  to open the gate? The guild. ^gate\n"
        );
        assert_eq!(
            decide_file(&answered, at, &question, "The guild.", false),
            Some(body.clone())
        );
        assert_eq!(
            decide_file(&answered, at, &question, "Somebody else.", false),
            None
        );
        let mixed = format!("---\rname: Gate\r\n---\n{}", body.replacen('\n', "\r\n", 1));
        let saved = decide_file(&mixed, at, &question, "The guild.", true).unwrap();
        assert_eq!(
            saved,
            "---\rname: Gate\r\n---\n- [x] Who pays Rook\r\n  to open the gate? The guild. ^gate\n"
        );
        assert_eq!(
            decide_file(&saved, at, &question, "The guild.", false),
            Some(mixed)
        );
        // Kaun has no page, and two lines want it.
        assert_eq!(checks.wanted().len(), 1);
        assert_eq!(
            checks
                .wanted()
                .next()
                .map(|(name, n, _)| (name, n))
                .unwrap(),
            ("Kaun", 2)
        );
        assert_eq!(
            names(checks.wanted().next().unwrap().2),
            ["Kabrigar", "The Revolt"]
        );
        assert_eq!(
            checks.no_summary.iter().map(name).collect::<Vec<_>>(),
            ["Painted Hall", "Rook", "Watch Post"],
            "a new note with no words has no summary to want; a written one does"
        );
        // Ash and Rook share a name, so each names the other. The revolt names Kabrigar, so
        // it shows in that page's History. The new note is not alone: it is not written yet.
        assert_eq!(
            checks.alone.iter().map(name).collect::<Vec<_>>(),
            ["Hidden Shrine", "Painted Hall", "Watch Post"],
            "only a written note that nothing leads to is alone"
        );
        assert_eq!(checks.shared_names.len(), 1);
        assert_eq!(checks.shared_names.keys().next().unwrap(), "ash");
        assert_eq!(
            names(checks.shared_names.values().next().unwrap()),
            ["Ash", "Rook"]
        );
        assert_eq!(checks.repeated.len(), 1);
        assert_eq!(
            names(checks.repeated.values().next().unwrap()),
            ["Kabrigar", "Setting"]
        );
        // A date on an event's page has its home. A Log line records play, not history.
        let dates: Vec<_> = checks.loose_dates.iter().map(|f| name(&f.page)).collect();
        assert_eq!(dates, ["Kabrigar"]);
        assert_eq!(checks.problems(), 10);

        // Session links join the requests, but their checkboxes stay in Sessions.
        let file = "Sessions/Session 1.md";
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let session = format!(
            "---\nsession_id: {}\nsession_title: Crossing\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n## What happened\n\n- [ ] Ask [[../Places/Old Ford#^ford|the keeper]].\n",
            Uuid::new_v4()
        );
        std::fs::write(&path, &session).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let checks = index.world_checks();
        let (name, count, pages) = checks
            .wanted()
            .find(|(name, _, _)| *name == "Places/Old Ford")
            .unwrap();
        assert_eq!((count, pages.len()), (1, 1));
        let page = pages[0];
        assert_eq!(index.items[page].entry.path, file);
        let example = checks.example(page, name).unwrap();
        assert!(
            index.items[page].lines[example]
                .words()
                .contains("Ask the keeper.")
        );
        assert!(checks.questions.iter().all(|task| task.page != page));
        let from = crate::lookup::NoteFile::of(&index.items[page].entry);
        assert_eq!(repair_at(&index, &from, &session, name), session.find("[["));
        let markdown = session.replace(
            "[[../Places/Old Ford#^ford|the keeper]]",
            "[the keeper](../Places/Old%20Ford.md#^ford)",
        );
        std::fs::write(&path, &markdown).unwrap();
        let updated = index.followed(&[file.to_owned()].into()).unwrap();
        assert_eq!(
            updated
                .world_checks()
                .requesters("places/old ford")
                .collect::<Vec<_>>(),
            [page]
        );
        assert_eq!(
            repair_at(&updated, &from, &markdown, name),
            markdown.find("[the keeper]")
        );
        let target = "Places/Old Ford.md";
        std::fs::write(dir.path().join(target), "# Old Ford\n").unwrap();
        let updated = updated.followed(&[target.to_owned()].into()).unwrap();
        assert_eq!(repair_at(&updated, &from, &markdown, name), None);
        assert!(
            !updated
                .world_checks()
                .wanted()
                .any(|(name, _, _)| name == "Places/Old Ford")
        );
        let loaded = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let requests = |index: &ContentIndex| {
            index
                .world_checks()
                .wanted()
                .map(|(name, count, sources)| {
                    let mut paths = sources
                        .iter()
                        .map(|&at| index.items[at].entry.path.clone())
                        .collect::<Vec<_>>();
                    paths.sort();
                    (name.to_owned(), count, paths)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(requests(&updated), requests(&loaded));

        // A definition in another paragraph belongs to its use. An explicit
        // path stays missing even though Ash names a note and an alias.
        let reference = session.replace(
            "[[../Places/Old Ford#^ford|the keeper]]",
            "[the keeper][route] or [the watch][guard]",
        ) + "\n[route]: ../Places/Old%20Ford.md#^ford\n[guard]: ../Places/Ash.md\n";
        std::fs::write(&path, &reference).unwrap();
        let updated = updated.followed(&[file.to_owned()].into()).unwrap();
        let checks = updated.world_checks();
        assert!(
            checks
                .example(page, "Places/Ash")
                .is_some_and(|row| updated.items[page].lines[row].words().contains("Ask "))
        );
        assert_eq!(
            repair_at(&updated, &from, &reference, "Places/Ash"),
            reference.find("[the watch]")
        );
        assert!(
            updated
                .lines_about(crate::world::note_id(target))
                .iter()
                .any(|mention| mention.source == page
                    && mention
                        .line
                        .is_some_and(|row| updated.items[page].lines[row]
                            .words()
                            .contains("Ask ")))
        );
    }
}
