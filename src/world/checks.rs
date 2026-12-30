//! What the notes still need: open questions, and facts with no home or two. A check only reads.
use super::{edit::editable, lines::Task};
use crate::lookup::{ContentIndex, Item};
use crate::matching::{Columns, shelf::RoaringBitmap};
use imbl::{OrdMap, OrdSet};
use splat::content::{links::RelativePath, written::Written as Read};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const SENTENCE_WORDS: usize = 8;

#[cfg(test)]
thread_local! {
    pub(crate) static CHECK_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn markdown_paths(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    let read = text.contains(']').then(|| Read::of_body(text));
    read.into_iter().flat_map(|read| {
        let links = read.paths().filter(|path| !path.picture);
        let links = links.filter(|path| RelativePath::of(&path.to).is_some());
        links
            .map(|path| (path.at, path.to.clone()))
            .collect::<Vec<_>>()
    })
}

fn markdown_request(
    index: &ContentIndex,
    from: &crate::lookup::NoteFile,
    path: &str,
) -> Option<String> {
    use crate::lookup::RelativeLink;
    match index.relative_link(path, Some(from))? {
        RelativeLink::Note(..) | RelativeLink::Canvas(_) => None,
        RelativeLink::Missing(..) => {
            let written = splat::content::links::RelativePath::of(path)?;
            Some(super::repair_name(&written.path, Some(from)))
        }
        RelativeLink::Name(name, section) => index
            .note_is_missing(&format!("{name}{section}"), from)
            .then_some(name),
    }
}

fn wiki_request(
    index: &ContentIndex,
    from: &crate::lookup::NoteFile,
    target: &str,
) -> Option<String> {
    use splat::content::links::{LinkFile, LinkText};
    let link = LinkText::of(target);
    if link.file() != LinkFile::Note {
        return None;
    }
    let name = super::repair_name(link.name, Some(from));
    (!name.is_empty() && index.note_is_missing(target, from)).then_some(name)
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub page: usize,
    pub source: super::lines::SourceLine,
    pub words: String,
    pub open_box: Option<Box<(usize, Task)>>,
    label: Option<String>,
    /// It takes an answer: its words ask, or it stands under `Open questions`. Another line is a
    /// task.
    pub asks: bool,
}

impl Found {
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.words)
    }

    fn name_twins(lines: &mut [Self]) {
        if lines.len() < 2 {
            return;
        }
        let tasks = lines.iter().map(|line| {
            (
                line.words.as_str(),
                line.open_box.as_deref().map(|(_, task)| task),
            )
        });
        let labels = question_labels(tasks, false);
        for (line, label) in lines.iter_mut().zip(labels) {
            line.label = label;
        }
    }

    /// A broken properties block leaves the task readable but stops its edit.
    pub fn task_fault(&self, index: &ContentIndex) -> Option<String> {
        self.open_box.as_ref()?;
        index.items[self.page].property_fault()
    }
}

/// Number equal visible words in source order, even with different Markdown bullets.
/// The Move menu always gives the heading. A list needs it only to tell sections apart.
pub(super) fn question_labels<'a>(
    tasks: impl ExactSizeIterator<Item = (&'a str, Option<&'a Task>)>,
    moving: bool,
) -> Vec<Option<String>> {
    let mut labels = vec![None; tasks.len()];
    let mut groups = BTreeMap::<_, BTreeMap<_, Vec<usize>>>::new();
    for (at, (words, task)) in tasks.enumerate() {
        let under = task.map(|task| task.under.as_slice());
        groups
            .entry(words)
            .or_default()
            .entry(under)
            .or_default()
            .push(at);
    }
    for (words, sections) in groups {
        let several = sections.len() > 1;
        for (under, rows) in sections {
            let heading = under.filter(|name| several || moving && !name.is_empty());
            if rows.len() == 1 && heading.is_none() {
                continue;
            }
            for (nth, &at) in rows.iter().enumerate() {
                let place = question_place((nth, rows.len()), heading);
                labels[at] = Some(format!("{words}{place}"));
            }
        }
    }
    labels
}

pub(super) fn question_place((at, count): (usize, usize), under: Option<&[String]>) -> String {
    let mut place = String::new();
    if count > 1 {
        place = format!(" ({} of {count})", at + 1);
    }
    if let Some(under) = under {
        if under.is_empty() {
            place.push_str(" before the first heading");
        } else {
            place.push_str(&format!(" under “{}”", under.join(" / ")));
        }
    }
    place
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    pages: OrdMap<usize, Arc<Vec<Found>>>,
    positions: Arc<RoaringBitmap>,
    count: usize,
}

impl Findings {
    pub fn on(&self, position: usize) -> &[Found] {
        self.pages
            .get(&position)
            .map_or(&[], |rows| rows.as_slice())
    }

    pub fn groups(&self) -> impl Iterator<Item = &Arc<Vec<Found>>> {
        self.pages.values()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Found> {
        self.groups().flat_map(|lines| lines.iter())
    }

    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn replace_indexed(&mut self, page: usize, lines: &Arc<Vec<Found>>, columns: &mut Columns) {
        // No match may run from one task into the next.
        let key = |lines: &[Found]| {
            lines
                .iter()
                .map(|f| f.words.to_lowercase())
                .collect::<Vec<_>>()
                .join("\0")
        };
        let old = self.on(page);
        if old != lines.as_slice() {
            columns.replace(page, &key(old), &key(lines));
            self.replace(page, lines);
        }
    }

    fn replace(&mut self, at: usize, lines: &Arc<Vec<Found>>) {
        if let Some(old) = self.pages.remove(&at) {
            self.count -= old.len();
            if lines.is_empty() {
                Arc::make_mut(&mut self.positions).remove(at as u32);
            }
        } else if !lines.is_empty() {
            Arc::make_mut(&mut self.positions).insert(at as u32);
        }
        if !lines.is_empty() {
            self.count += lines.len();
            self.pages.insert(at, lines.clone());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub questions: Findings,
    pub resolved: Findings,
    titles: Columns,
    open_lines: Columns,
    resolved_lines: Columns,
    pub loose_dates: Findings,
    pub no_summary: Notes,
    pub alone: Notes,
    pub shared_names: Shared,
    pub repeated: Shared,
    wanted: OrdMap<Requested, Arc<Pages>>,
    sources: OrdMap<usize, Arc<Words>>,
    /// Find the displayed request by its lower-case name when one count changes.
    requests: OrdMap<String, Requested>,
    sentences: OrdMap<String, Pages>,
    related: OrdSet<usize>,
    mentions_entry: OrdSet<usize>,
}

/// All that the lines of one note say. Another note's change reuses it whole.
#[derive(Debug, Default, PartialEq, Eq)]
struct Words {
    questions: Arc<Vec<Found>>,
    resolved: Arc<Vec<Found>>,
    loose_dates: Arc<Vec<Found>>,
    no_summary: bool,
    requests: BTreeMap<String, (String, usize)>,
    examples: BTreeMap<String, usize>,
    sentences: BTreeSet<String>,
}

pub type Requested = (Reverse<usize>, String);
pub type Notes = OrdSet<usize>;
/// Source positions in order, shared with the previous index.
pub type Pages = imbl::Vector<usize>;
pub type Shared = OrdMap<String, Arc<Pages>>;
pub type SharedKeys = imbl::Vector<String>;

/// Sorted keys for the checks window. The sets and maps share unchanged
/// branches, so a later generation supplies only the edits to these orders.
#[derive(Clone, Default)]
pub struct ProblemRows {
    previous: Arc<Checks>,
    pub no_summary: Pages,
    pub alone: Pages,
    pub shared_names: SharedKeys,
    pub repeated: SharedKeys,
    requests: imbl::Vector<Arc<Requested>>,
}

impl ProblemRows {
    pub fn follow(&mut self, checks: &Arc<Checks>, links: usize, whole: impl Fn(&str) -> bool) {
        use imbl::ordmap::DiffItem::{Add, Remove, Update};
        use imbl::ordset::DiffItem;
        let old = std::mem::replace(&mut self.previous, checks.clone());
        for (before, after, rows) in [
            (&old.no_summary, &checks.no_summary, &mut self.no_summary),
            (&old.alone, &checks.alone, &mut self.alone),
        ] {
            for change in before.diff(after) {
                match change {
                    DiffItem::Add(&at) => change_page(rows, at, true),
                    DiffItem::Remove(&at) => change_page(rows, at, false),
                }
            }
        }
        for (before, after, rows) in [
            (
                &old.shared_names,
                &checks.shared_names,
                &mut self.shared_names,
            ),
            (&old.repeated, &checks.repeated, &mut self.repeated),
        ] {
            for change in before.diff(after) {
                match change {
                    Add(key, _) => rows.insert_ord(key.clone()),
                    Remove(key, _) => {
                        rows.remove(rows.binary_search(key).expect("the previous group"));
                    }
                    Update { .. } => {}
                }
            }
        }
        for change in old.wanted.diff(&checks.wanted) {
            let (key, pages) = match change {
                Remove(key, _) => (key, 0),
                Add(key, pages)
                | Update {
                    new: (key, pages), ..
                } => (key, pages.len()),
            };
            let count = if whole(&key.1) {
                pages.div_ceil(links)
            } else {
                pages.min(1)
            };
            self.set(key, count);
        }
    }

    /// A request and any rows of additional repairs occupy one run in this order.
    fn bound(&self, key: &Requested, side: std::cmp::Ordering) -> usize {
        self.requests
            .binary_search_by(|row| row.as_ref().cmp(key).then(side))
            .expect_err("a boundary is between two rows")
    }

    fn set(&mut self, key: &Requested, count: usize) {
        use std::cmp::Ordering::{Greater, Less};
        let start = self.bound(key, Greater);
        let end = self.bound(key, Less);
        if end - start == count {
            return;
        }
        // The common case is a single collapsed request.
        if count == 1 && start == end {
            self.requests.insert(start, Arc::new(key.clone()));
            return;
        }
        let tail = self.requests.split_off(end);
        self.requests.truncate(start);
        // Share complete blocks even when thousands of notes link to one name.
        let mut block = imbl::vector![Arc::new(key.clone())];
        let mut left = count;
        while left > 0 {
            if left % 2 == 1 {
                self.requests.append(block.clone());
            }
            left /= 2;
            if left != 0 {
                block.append(block.clone());
            }
        }
        self.requests.append(tail);
    }

    pub fn expand(&mut self, key: &Requested, links: usize) {
        if let Some(pages) = self.previous.wanted.get(key) {
            self.set(key, pages.len().div_ceil(links));
        }
    }

    pub fn request_count(&self) -> usize {
        self.requests.len()
    }

    pub fn request(&self, at: usize) -> Option<(&Requested, usize)> {
        let key = self.requests.get(at)?.as_ref();
        Some((key, at - self.bound(key, std::cmp::Ordering::Greater)))
    }

    pub fn request_row(&self, name: &str, part: usize) -> Option<usize> {
        let key = self.previous.requests.get(&name.to_lowercase())?;
        let at = self.bound(key, std::cmp::Ordering::Greater) + part;
        (key.1 == name && self.requests.get(at)?.as_ref() == key).then_some(at)
    }
}

/// A selection of pages in their original file order. The lines of a page
/// are read only when the list asks to draw it or move the keyboard to it.
pub struct FoundRows {
    all: Findings,
    pages: Arc<RoaringBitmap>,
    named: RoaringBitmap,
    words: String,
}

impl FoundRows {
    pub fn len(&self) -> usize {
        self.pages.len() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn page(&self, row: usize) -> Option<usize> {
        Some(self.pages.select(row.try_into().ok()?)? as usize)
    }

    pub fn row_of(&self, page: usize) -> Option<usize> {
        let at = u32::try_from(page).ok()?;
        self.pages
            .contains(at)
            .then(|| self.pages.rank(at) as usize - 1)
    }

    pub fn lines(&self, page: usize) -> impl DoubleEndedIterator<Item = &Found> {
        let all = self.words.is_empty() || self.named.contains(page as u32);
        self.all
            .on(page)
            .iter()
            .filter(move |line| all || line.words.to_lowercase().contains(&self.words))
    }
}

impl Findings {
    pub fn rows(&self) -> FoundRows {
        FoundRows {
            all: self.clone(),
            pages: self.positions.clone(),
            named: RoaringBitmap::new(),
            words: String::new(),
        }
    }
}

impl Checks {
    pub fn matching(&self, index: &ContentIndex, resolved: bool, words: &str) -> FoundRows {
        let (all, lines) = if resolved {
            (&self.resolved, &self.resolved_lines)
        } else {
            (&self.questions, &self.open_lines)
        };
        let words = words.trim().to_lowercase();
        if words.is_empty() {
            return all.rows();
        }
        let named = self.titles.holding(&words);
        let mut pages = &named | lines.holding(&words);
        pages &= all.positions.as_ref();
        if !pages.is_empty() {
            pages &= index.search_set(&words);
        }
        FoundRows {
            all: all.clone(),
            pages: Arc::new(pages),
            named,
            words,
        }
    }

    pub fn requests(&self) -> &OrdMap<Requested, Arc<Pages>> {
        &self.wanted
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

fn written(index: &ContentIndex, item: &Item) -> bool {
    editable(item, index) && !super::is_unwritten(&item.entry)
}

pub fn run(index: &ContentIndex, kept: Option<(&Checks, &BTreeSet<usize>)>) -> Checks {
    let mut checks = Checks::default();
    let mut title = index.shown_names();
    let mut names: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (at, item) in index.items.iter().enumerate() {
        if !item.has_mentions() {
            continue;
        }
        let same = kept.filter(|(_, pages)| !pages.contains(&at));
        let same = same.and_then(|(before, _)| before.sources.get(&at).cloned());
        checks.replace_words(at, same.unwrap_or_else(|| Words::read(index, at)), || {
            title(at)
        });
        if !editable(item, index) {
            continue;
        }
        for name in std::iter::once(item.entry.name.as_str()).chain(super::aliases(&item.entry)) {
            names.entry(name.to_lowercase()).or_default().insert(at);
        }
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
    checks.shared_names = names
        .into_iter()
        .filter(|(_, pages)| pages.len() > 1)
        .map(|(name, pages)| (name, Arc::new(pages.into_iter().collect::<Pages>())))
        .collect();
    checks
}

fn change_page(pages: &mut Pages, page: usize, add: bool) {
    // A load visits the pages in order.
    if add && pages.back().is_none_or(|&last| page > last) {
        pages.push_back(page);
        return;
    }
    let position = pages.binary_search_by(|at| {
        #[cfg(test)]
        CHECK_VISITS.set(CHECK_VISITS.get() + 1);
        at.cmp(&page)
    });
    match (position, add) {
        (Err(at), true) => pages.insert(at, page),
        (Ok(at), false) => {
            pages.remove(at);
        }
        _ => {}
    }
}

pub(super) fn under_questions(heading: Option<&str>) -> bool {
    let heading = heading.unwrap_or_default().trim();
    let own = ["Open questions", "Questions"];
    own.iter().any(|title| heading.eq_ignore_ascii_case(title))
}

/// Whether the line is a question of the DM with no check box: it stands under `Open questions`.
pub(super) fn asks(line: &super::lines::Line) -> bool {
    use super::lines::Kind;
    under_questions(line.heading.as_deref())
        && (line.kind == Kind::Item || line.kind == Kind::Paragraph && line.text.ends_with('?'))
}

impl Words {
    fn read(index: &ContentIndex, page: usize) -> Arc<Self> {
        let item = &index.items[page];
        if item.entry.kind == "world" && !editable(item, index) {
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
                .targets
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
            if session {
                continue;
            }
            let found = |words: String| Found {
                page,
                source: line.source,
                asks: under_questions(line.heading.as_deref()) || words.trim_end().ends_with('?'),
                words,
                open_box: None,
                label: None,
            };
            if let Some(done) = line.task {
                let list = if done { &mut resolved } else { &mut questions };
                list.push(Found {
                    open_box: line.open_box.clone(),
                    ..found(line.words_in(index, &from))
                });
            }
            if line.kind == super::lines::Kind::Heading || line.log {
                continue;
            }
            if line.task.is_none() && asks(line) {
                questions.push(Found {
                    open_box: line.open_box.clone(),
                    ..found(line.words_in(index, &from))
                });
            }
            if !dated && line.has_date() {
                dates.push(found(line.words_in(index, &from)));
            }
            if !line.bare && line.kind != super::lines::Kind::Row {
                for sentence in line.sentences(SENTENCE_WORDS) {
                    words.sentences.insert(sentence);
                }
            }
        }
        Found::name_twins(&mut questions);
        Found::name_twins(&mut resolved);
        Arc::new(Self {
            questions: questions.into(),
            resolved: resolved.into(),
            loose_dates: dates.into(),
            no_summary: written(index, item) && item.summary().is_empty(),
            ..words
        })
    }
}

impl Checks {
    fn replace_words(&mut self, page: usize, words: Arc<Words>, title: impl FnOnce() -> String) {
        #[cfg(test)]
        CHECK_VISITS.set(CHECK_VISITS.get() + 1);
        let was = self.sources.get(&page).map(Arc::as_ref);
        if was == Some(words.as_ref()) {
            return;
        }
        let had_questions = |w: &Words| !w.questions.is_empty() || !w.resolved.is_empty();
        let now = had_questions(&words);
        if was.is_some_and(had_questions) != now {
            // A title or a shared name change goes through run. An in-place edit
            // can add the first task or remove the last without changing the title.
            let name = title().to_lowercase();
            let (old, new) = if now {
                ("", name.as_str())
            } else {
                (name.as_str(), "")
            };
            self.titles.replace(page, old, new);
        }
        self.questions
            .replace_indexed(page, &words.questions, &mut self.open_lines);
        self.resolved
            .replace_indexed(page, &words.resolved, &mut self.resolved_lines);
        self.loose_dates.replace(page, &words.loose_dates);
        self.no_summary.remove(&page);
        self.no_summary.extend(words.no_summary.then_some(page));
        let old = self.sources.insert(page, words.clone());
        let old_keys = old.iter().flat_map(|source| source.requests.keys());
        let keys: BTreeSet<_> = old_keys.chain(words.requests.keys()).collect();
        for key in keys {
            let before = old.as_ref().and_then(|source| source.requests.get(key));
            let after = words.requests.get(key);
            if before != after {
                self.change_request(key, page, before.map(|r| r.1), after.map(|r| r.1));
            }
        }
        let empty = BTreeSet::new();
        let previous = old.as_ref().map_or(&empty, |source| &source.sentences);
        for sentence in previous.symmetric_difference(&words.sentences) {
            let pages = self.sentences.entry(sentence.clone()).or_default();
            change_page(pages, page, words.sentences.contains(sentence));
            match pages.len() {
                0 => {
                    self.sentences.remove(sentence);
                }
                1 => {
                    self.repeated.remove(sentence);
                }
                _ => {
                    self.repeated
                        .insert(sentence.clone(), Arc::new(pages.clone()));
                }
            }
        }
    }

    /// Count occurrences separately from the pages that need a repair.
    fn change_request(
        &mut self,
        key: &str,
        page: usize,
        before: Option<usize>,
        after: Option<usize>,
    ) {
        let (total, mut pages) = match self.requests.remove(key) {
            Some(previous) => {
                let (Reverse(total), _) = previous;
                (
                    total,
                    self.wanted
                        .remove(&previous)
                        .map(Arc::unwrap_or_clone)
                        .unwrap_or_default(),
                )
            }
            None => (0, Pages::new()),
        };
        if before.is_some() != after.is_some() {
            change_page(&mut pages, page, after.is_some());
        }
        if let Some(first) = pages.front() {
            #[cfg(test)]
            CHECK_VISITS.set(CHECK_VISITS.get() + 1);
            let count = total - before.unwrap_or(0) + after.unwrap_or(0);
            let spelling = &self.sources[first].requests[key].0;
            let wanted = (Reverse(count), spelling.clone());
            self.requests.insert(key.to_owned(), wanted.clone());
            self.wanted.insert(wanted, Arc::new(pages));
        }
    }

    fn check_alone(&mut self, index: &ContentIndex, at: usize) {
        let item = &index.items[at];
        if written(index, item)
            && !self.related.contains(&at)
            && !index.relationships.connected(at)
            && !self.mentions_entry.contains(&at)
            && !index.is_mentioned(item.entry.id)
        {
            self.alone.insert(at);
        } else {
            self.alone.remove(&at);
        }
    }

    pub(crate) fn changed(
        &mut self,
        index: &ContentIndex,
        at: usize,
        targets: &[usize],
        outgoing: &[usize],
    ) {
        self.replace_words(at, Words::read(index, at), || index.shown_name(at));
        if outgoing
            .iter()
            .any(|&target| editable(&index.items[target], index))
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
}

/// A duplicate gets a temporary ID from its path. It can match the former
/// ID of a plain note there, but cannot take that note’s answers.
pub fn task_page(index: &ContentIndex, note: uuid::Uuid) -> Option<usize> {
    let &[at] = index.files_with_id(note) else {
        return None;
    };
    let item = &index.items[at];
    (super::edit::editable_text(item, index) && item.property_fault().is_none()).then_some(at)
}

pub fn reopening(line: &str) -> bool {
    line.split_once('[')
        .is_some_and(|(_, rest)| rest.starts_with("x]") || rest.starts_with("X]"))
}

/// The words of a question with its answer and a tick, or open again.
pub fn answered(question: &str, answer: &str) -> Option<String> {
    let reopen = reopening(question);
    if answer.contains(['\r', '\n']) || reopen && !answer.is_empty() {
        return None;
    }
    let mut decided = crate::session_notes::ticked(question, !reopen);
    if decided == question {
        // A list item without a box gets one.
        decided.insert_str(super::lines::item_words(question)?, "[x] ");
    }
    if !answer.is_empty() {
        let visible = super::lines::visible(&decided);
        let end = visible.trim_end();
        let end = crate::note_draft::headings::block_id_start(end)
            .map_or(end.len(), |at| end[..at].trim_end().len());
        decided.insert_str(end, &format!(" {answer}"));
    }
    Some(decided)
}

/// Gives the task of this name other words, and says its name after that. A file without the
/// name has no such task: its line number tells nothing.
pub fn put_task(text: &str, title: &str, task: &Task, to: &str) -> Option<(String, Task)> {
    let mut text = splat_content::normalise_line_endings(text).into_owned();
    let front = crate::session_notes::split_note(&text).map_or(0, |(front, _)| front.len());
    let tasks = |text: &str| {
        let lines = super::lines::lines(&text[front..], title, &Default::default());
        lines.into_iter().filter_map(|line| line.open_box)
    };
    let (line, _) = *tasks(&text).find(|found| found.1 == *task)?;
    let above = text[front..].split_inclusive('\n').take(line);
    let start = front + above.map(str::len).sum::<usize>();
    text.replace_range(start..start + task.words.len(), to);
    let now = tasks(&text).find(|now| now.0 == line && now.1.words == to)?;
    Some((text, now.1))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::persistence::Campaign;
    use splat_campaign::file_batch::outside;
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
                        "The capital of [[Kaun]]. See [[St.Elia]], [[map.PNG]] and [[Bestiary.html]].\n\n- {said}\n- About 90 years ago, Kaun won its revolt.\n- [ ] Who rules it now?\n- [x] Is it cold?\n\n## Open questions\n\nNobody knows this yet.\n\n- Who pays the ringers\n- [ ] Who has the key?\n\n## Log\n\n- Session 1: Burned 2 days ago.\n"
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
            (
                "Places/Hidden Shrine.md",
                entry_note("Hidden Shrine", "splat_type: location", "A shrine.\n"),
            ),
            (
                "Places/Empty Keep.md",
                entry_note("Empty Keep", "splat_type: location", ""),
            ),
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
            outside::create(path, text).unwrap();
        }
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let checks = run(&index, None);
        let name = |page: &usize| index.items[*page].entry.name.as_str();
        let names = |pages: &Pages| pages.iter().map(name).collect::<Vec<_>>();

        let questions: Vec<_> = checks
            .questions
            .iter()
            .map(|found| (name(&found.page), found.words.as_str()))
            .collect();
        assert_eq!(
            questions,
            [
                ("Kabrigar", "Who rules it now?"),
                ("Kabrigar", "Who pays the ringers"),
                ("Kabrigar", "Who has the key?"),
                ("Setting", "One treaty or several?")
            ]
        );
        let mut boxes = checks
            .questions
            .iter()
            .map(|found| found.open_box.is_some());
        assert!(boxes.all(|open| open), "each item takes an answer");
        let mut open = checks.questions.clone();
        let first = open.iter().next().unwrap().page;
        let second = open.iter().last().unwrap().page;
        open.replace(second, &Default::default());
        assert_eq!((open.len(), open.groups().count()), (3, 1));
        assert_eq!(open.iter().next().unwrap().page, first);
        let first = checks.questions.iter().next().unwrap();
        let (_, task) = *first.open_box.clone().unwrap();
        let line = &task.words;
        // Gives a task its answer, and gives back what Undo needs.
        let decide = |text: &str, task: &Task, answer: &str| {
            put_task(text, "Kabrigar", task, &answered(&task.words, answer)?)
        };
        let undo = |text: &str, now: &Task, task: &Task| {
            put_task(text, "Kabrigar", now, &task.words).map(|(text, _)| text)
        };
        let file = std::fs::read_to_string(dir.path().join("Places/Kabrigar.md")).unwrap();
        let (ticked, now) = decide(&file, &task, "").unwrap();
        assert_eq!(
            ticked,
            file.replacen("- [ ] Who rules it now?", "- [x] Who rules it now?", 1)
        );
        let capital = file.replacen(line, &line.replacen("[ ]", "[X]", 1), 1);
        let checked = Task {
            words: line.replacen("[ ]", "[X]", 1),
            ..task.clone()
        };
        let (reopened, open) = decide(&capital, &checked, "").expect("reopen");
        assert_eq!(reopened, file);
        assert_eq!(undo(&reopened, &open, &checked), Some(capital));
        // An item without a box gets one with its answer, and Undo takes both away.
        let plain = checks.questions.iter().nth(1).unwrap();
        let (_, asked) = *plain.open_box.clone().unwrap();
        let (saved, boxed) = decide(&file, &asked, "The guild").unwrap();
        let answer = "- [x] Who pays the ringers The guild";
        assert_eq!(saved, file.replacen("- Who pays the ringers", answer, 1));
        assert_eq!(undo(&saved, &boxed, &asked).as_deref(), Some(&*file));
        let edited = format!("{ticked}- More words.\n");
        assert_eq!(
            undo(&edited, &now, &task).unwrap(),
            format!("{file}- More words.\n")
        );
        assert_eq!(undo(&file, &now, &task), None);
        let reworded = file.replace("Who rules it now?", "Who rules it?");
        assert_eq!(decide(&reworded, &task, ""), None);
        // Words above it move a task. Another heading makes it another task.
        let moved = file.replace(
            "- [ ] Who rules it now?",
            "\nNew.\n\n- [ ] Who rules it now?",
        );
        assert!(decide(&moved, &task, "").is_some());
        let headed = file.replace("- [ ] Who rules", "## Rule\n- [ ] Who rules");
        assert_eq!(decide(&headed, &task, ""), None);
        let task_of = |body: &str| {
            let lines = super::super::lines::lines(body, "Rook", &Default::default());
            lines.into_iter().find_map(|line| line.open_box).unwrap().1
        };
        let body = "- [ ] Who pays Rook\n  to open the gate?\n";
        let question = task_of(body);
        assert_eq!(question.words, "- [ ] Who pays Rook\n  to open the gate?");
        assert_eq!(
            decide(body, &question, "").unwrap().0,
            "- [x] Who pays Rook\n  to open the gate?\n"
        );
        let changed = body.replace("open the gate", "kill the king");
        assert_eq!(decide(&changed, &question, ""), None);
        let short = task_of("- [ ] Who pays Rook");
        assert_eq!(decide(body, &short, "The guild."), None);
        let done = task_of("- [x] Who pays Rook The guild.");
        let extended = "- [x] Who pays Rook The guild.\n  to open the gate?\n";
        assert_eq!(undo(extended, &done, &short), None);
        let private = "- [ ] Who pays Rook? ^rook %% private\nMore details\n%%\n";
        let first = task_of(private);
        let (saved, now) = decide(private, &first, "The guild.").unwrap();
        assert_eq!(
            saved,
            "- [x] Who pays Rook? The guild. ^rook %% private\nMore details\n%%\n"
        );
        assert_eq!(undo(&saved, &now, &first).as_deref(), Some(private));
        let body = body.replace("gate?", "gate? ^gate");
        let question = task_of(&body);
        let (saved, now) = decide(&body, &question, "The guild.").unwrap();
        assert_eq!(
            saved,
            "- [x] Who pays Rook\n  to open the gate? The guild. ^gate\n"
        );
        assert_eq!(undo(&saved, &now, &question), Some(body.clone()));
        let other = saved.replace("The guild", "Somebody else");
        assert_eq!(undo(&other, &now, &question), None);
        let mixed = format!("---\rname: Gate\r\n---\n{}", body.replacen('\n', "\r\n", 1));
        let (saved, now) = decide(&mixed, &question, "The guild.").unwrap();
        assert_eq!(
            saved,
            "---\nname: Gate\n---\n- [x] Who pays Rook\n  to open the gate? The guild. ^gate\n"
        );
        assert_eq!(
            undo(&saved, &now, &question),
            Some(format!("---\nname: Gate\n---\n{body}"))
        );
        let wanted: Vec<_> = checks.requests().iter().collect();
        let [((Reverse(2), words), pages), ((Reverse(1), saint), also)] = wanted.as_slice() else {
            panic!("{wanted:?}")
        };
        assert_eq!(words, "Kaun");
        assert_eq!(names(pages), ["Kabrigar", "The Revolt"]);
        assert_eq!(saint, "St.Elia");
        assert_eq!(names(also), ["Kabrigar"]);
        assert_eq!(
            checks.no_summary.iter().map(name).collect::<Vec<_>>(),
            ["Painted Hall", "Rook", "Watch Post"],
            "a new note with no words has no summary to want; a written one does"
        );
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
        let dates: Vec<_> = checks.loose_dates.iter().map(|f| name(&f.page)).collect();
        assert_eq!(dates, ["Kabrigar"]);
        assert_eq!(checks.problems(), 11);

        // The first requesting page supplies the spelling. Each occurrence counts, but a
        // page has only one repair link. Keep the old list as the first page changes.
        let (file, body) = &notes[0];
        let here = index.at_path(file).unwrap();
        let other = index.at_path("History/The Revolt.md").unwrap();
        let changed = [(*file).to_owned()].into();
        let write = |before: &ContentIndex, text: &str| {
            std::fs::write(dir.path().join(file), text).unwrap();
            let after = before.followed(&changed).unwrap();
            let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
            assert_eq!(after.world_checks, fresh.world_checks);
            after
        };
        let twice = body
            .replace("[[Kaun]].", "the hills.\n\nAsk [[KAUN]].\n\nTry [[kaun]].")
            .replace(said, "The mines closed.");
        let edited = write(&index, &twice);
        let removed = write(&edited, &body.replace("[[Kaun]]", "the hills"));
        let restored = write(&removed, body);
        for (snapshot, count, spelling, sources, repeated) in [
            (&index, 2, "Kaun", &[here, other][..], 1),
            (&edited, 3, "KAUN", &[here, other], 0),
            (&removed, 1, "Kaun", &[other], 1),
            (&restored, 2, "Kaun", &[here, other], 1),
        ] {
            let checks = &snapshot.world_checks;
            let pages = &checks.requests()[&(Reverse(count), spelling.to_owned())];
            assert_eq!(pages.iter().copied().collect::<Vec<_>>(), sources);
            assert_eq!(checks.repeated.len(), repeated);
            let example = checks.example(here, spelling);
            assert_eq!(example.is_some(), sources.contains(&here));
            if let Some(line) = example {
                assert!(snapshot.items[here].lines[line].words().contains(spelling));
            }
        }

        let file = "Sessions/Session 1.md";
        let path = dir.path().join(file);
        let session = format!(
            "---\nsession_id: {}\nsession_title: Crossing\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n## What happened\n\n- [ ] Ask [[../Places/Old Ford#^ford|the keeper]].\n",
            Uuid::new_v4()
        );
        outside::create(&path, &session).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let checks = &index.world_checks;
        let name = "Places/Old Ford";
        let pages = &checks.requests()[&(Reverse(1), name.to_owned())];
        assert_eq!(pages.len(), 1);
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
        let files = "[[Bestiary.html]] or [[Bestiary.html.md#Birds|our notes]]";
        assert_eq!(index.broken_link_count("[[Bestiary.html]]", &from), 0);
        assert_eq!(index.broken_link_count("[[Bestiary.html.md]]", &from), 1);
        let canvas = "[[Old tide.canvas|the tide]]";
        assert_eq!(index.broken_link_count(canvas, &from), 1, "missing canvas");
        assert_eq!(repair_at(&index, &from, canvas, "Old tide.canvas"), None);
        assert_eq!(repair_at(&index, &from, files, "Bestiary.html"), Some(21));
        let link = "[our notes](Bestiary.html.md#Birds)";
        assert_eq!(repair_at(&index, &from, link, "Bestiary.html"), Some(0));
        let markdown = session.replace(
            "[[../Places/Old Ford#^ford|the keeper]]",
            "[the keeper](../Places/Old%20Ford.md#^ford)",
        );
        std::fs::write(&path, &markdown).unwrap();
        let updated = index.followed(&[file.to_owned()].into()).unwrap();
        let wanted = &updated.world_checks.requests["places/old ford"];
        assert_eq!(
            updated.world_checks.requests()[wanted]
                .iter()
                .copied()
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
                .world_checks
                .requests()
                .keys()
                .any(|(_, name)| name == "Places/Old Ford")
        );
        let loaded = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let requests = |index: &ContentIndex| {
            index
                .world_checks
                .requests()
                .iter()
                .map(|((Reverse(count), name), sources)| {
                    let mut paths = sources
                        .iter()
                        .map(|&at| index.items[at].entry.path.clone())
                        .collect::<Vec<_>>();
                    paths.sort();
                    (name.clone(), *count, paths)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(requests(&updated), requests(&loaded));

        let reference = session.replace(
            "[[../Places/Old Ford#^ford|the keeper]]",
            "[the keeper][route] or [the watch][guard]",
        ) + "\n[route]: ../Places/Old%20Ford.md#^ford\n[guard]: ../Places/Ash.md\n";
        std::fs::write(&path, &reference).unwrap();
        let updated = updated.followed(&[file.to_owned()].into()).unwrap();
        let checks = &updated.world_checks;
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
                .any(|mention| mention.source == page
                    && mention
                        .line
                        .is_some_and(|row| updated.items[page].lines[row]
                            .words()
                            .contains("Ask ")))
        );
    }
}
