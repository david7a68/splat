//! The one rename of `[[links]]` across a campaign's notes. Each file is its own guarded write;
//! a file that changed or cannot be written is kept and named.
use crate::file_act::{self, WriteUndo};
use splat::content::{
    links::{Edit, Inside, LinkText, with_edits},
    uses::link_spans,
};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
};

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

    /// The first file that stays, and how many more.
    pub(crate) fn short(&self) -> Option<String> {
        let first = self.details().next()?;
        Some(match self.len() - 1 {
            0 => first,
            more => format!("{first} {more} more."),
        })
    }

    /// A line for each file, when the short words name only one of them.
    pub(crate) fn list(&self) -> Option<String> {
        (self.len() > 1).then(|| self.details().collect::<Vec<_>>().join("\n"))
    }
}

/// The file of a link, and the property that holds it.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub path: &'a str,
    pub key: Option<&'a str>,
}

/// The new name of a link, or why a link that must change stays.
pub type Follows = Result<Option<String>, String>;

type NewName<'a> = &'a dyn Fn(Place<'_>, &str) -> Follows;

/// Asked with the file, the destination of a Markdown link, and whether it is in `<…>`.
type NewDestination<'a> = &'a dyn Fn(&str, &str, bool) -> Follows;

#[derive(Clone, Copy)]
pub struct Renames<'a> {
    pub link: NewName<'a>,
    pub markdown: Option<NewDestination<'a>>,
}

/// Where a link leads, as it stands in a file.
#[derive(Debug)]
pub(crate) enum To {
    /// `[[name]]`, and the property that holds it.
    Name(Option<String>, String),
    /// The destination of a Markdown link, and whether it is in `<…>`.
    Markdown(String, bool),
    /// The file of a card on a canvas.
    Card(String),
}

impl To {
    /// The file that this link names, with its folder when it has one. The heading, the coding of
    /// a destination and `.md` are not a part of it.
    pub(crate) fn file(&self) -> Option<String> {
        match self {
            Self::Markdown(to, _) => Some(splat::content::links::RelativePath::of(to)?.path),
            Self::Name(_, name) | Self::Card(name) => {
                let name = name.split('#').next().unwrap_or(name).trim();
                Some(crate::world::files::path_and_stem(name).0.to_owned())
            }
        }
    }
}

/// A link that a rename read, and its new words when the rename changed it.
#[derive(Debug)]
pub(crate) struct Seen {
    pub to: To,
    pub new: Option<String>,
}

/// Each link that a rename read in one file, and why some of them stay.
#[derive(Default)]
pub(crate) struct Asked {
    links: Vec<Seen>,
    pub stays: Vec<String>,
}

impl Asked {
    pub(crate) fn link(&mut self, to: To, follows: Follows) -> Option<String> {
        let new = follows.unwrap_or_else(|why| {
            self.stays.push(why);
            None
        });
        self.links.push(Seen {
            to,
            new: new.clone(),
        });
        new
    }
}

impl Renames<'_> {
    /// The words of a note with other links, when it has one that changes.
    pub(crate) fn changed(self, path: &str, words: &str) -> Option<String> {
        let renamed = renamed_in(words, path, self);
        (renamed.count > 0).then_some(renamed.text)
    }

    /// The edits of Markdown words that have no properties.
    pub(crate) fn in_body(self, path: &str, words: &str, asked: &mut Asked) -> Vec<Edit> {
        if !words.contains('[') {
            return Vec::new();
        }
        let marks = Marks::of(words);
        let place = Place { path, key: None };
        let mut edits = link_edits(words, &marks.without_links(), |_, name| {
            asked.link(To::Name(None, name.to_owned()), (self.link)(place, name))
        });
        if let Some(markdown) = self.markdown {
            edits.extend(marks.destinations.into_values().filter_map(|(at, angled)| {
                let to = &words[at.clone()];
                let follows = markdown(path, to, angled);
                let new = asked.link(To::Markdown(to.to_owned(), angled), follows)?;
                Some((at, new))
            }));
            edits.sort_by_key(|(at, _)| at.start);
        }
        edits
    }

    fn in_properties(self, path: &str, front: &str, asked: &mut Asked) -> Vec<Edit> {
        let mut edits = Vec::new();
        let values = apostrophe_values(front);
        let (mut start, mut key) = (0, None);
        for line in front.split_inclusive('\n') {
            key = splat::content::line_key(line).or(key);
            if line.contains("[[") {
                let key = Some(key.as_deref().unwrap_or_default());
                let mut marks = Marks::default();
                marks.read(line, line.len() - line.trim_start().len()..line.len());
                let found = link_edits(line, &marks.without_links(), |at, name| {
                    let quoted = values.iter().any(|value| value.contains(&(start + at)));
                    let name = match quoted {
                        true => name.replace("''", "'"),
                        false => name.to_owned(),
                    };
                    let follows = (self.link)(Place { path, key }, &name);
                    let new = asked.link(To::Name(key.map(str::to_owned), name), follows)?;
                    Some(match quoted {
                        true => new.replace('\'', "''"),
                        false => new,
                    })
                });
                let moved = |(at, new): Edit| (start + at.start..start + at.end, new);
                edits.extend(found.into_iter().map(moved));
            }
            start += line.len();
        }
        edits
    }
}

pub fn by_name<'a>(old: &'a str, new: &'a str) -> impl Fn(Place<'_>, &str) -> Follows + 'a {
    move |_, name| Ok(name.eq_ignore_ascii_case(old).then(|| new.to_owned()))
}

/// The code in some Markdown and the destination of each Markdown link, also in a comment. Links
/// with one definition share its destination.
#[derive(Default)]
struct Marks {
    code: Vec<Range<usize>>,
    destinations: BTreeMap<usize, (Range<usize>, bool)>,
}

impl Marks {
    fn of(words: &str) -> Self {
        let mut marks = Self::default();
        marks.read(words, 0..words.len());
        marks
    }

    /// The parts where `[[…]]` is no link: code, and the destination of a Markdown link.
    fn without_links(&self) -> Vec<Range<usize>> {
        let destinations = self.destinations.values().map(|(at, _)| at.clone());
        let mut parts: Vec<_> = self.code.iter().cloned().chain(destinations).collect();
        parts.sort_by_key(|at| at.start);
        parts
    }

    fn read(&mut self, words: &str, part: Range<usize>) {
        use pulldown_cmark::{Event, LinkType, Tag};
        let within = |at: Range<usize>| part.start + at.start..part.start + at.end;
        let mut wiki_end = 0;
        for (event, at) in crate::note_editor::parse(&words[part.clone()]) {
            let at = within(at);
            match event {
                Event::Start(
                    Tag::Link {
                        link_type: LinkType::WikiLink { .. },
                        ..
                    }
                    | Tag::Image {
                        link_type: LinkType::WikiLink { .. },
                        ..
                    },
                ) => wiki_end = at.end,
                // Code in the label of a link is a part of the link.
                Event::Code(_) if at.start < wiki_end => {}
                Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => self.code.push(at),
                Event::Html(_) | Event::InlineHtml(_) => {
                    if let Some(open) = words[at.clone()].find("<!--") {
                        let start = at.start + open + 4;
                        let rest = &words[start..part.end];
                        self.read(words, start..start + rest.find("-->").unwrap_or(rest.len()));
                    }
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let borrowed = splat_content::markdown_events::borrowed_range;
                    if let Some(at) = borrowed(&dest_url, &words[part.clone()]).map(within) {
                        let angled = words[..at.start].ends_with('<');
                        self.destinations.insert(at.start, (at, angled));
                    }
                }
                _ => {}
            }
        }
    }
}

/// The edits that give each `[[link]]` outside `skip` another name. The rest of a link stays, and
/// so does `\[[text]]`.
fn link_edits(
    words: &str,
    skip: &[Range<usize>],
    mut new_name: impl FnMut(usize, &str) -> Option<String>,
) -> Vec<Edit> {
    let escaped = |at: usize| {
        let before = words[..at].bytes().rev();
        before.take_while(|&byte| byte == b'\\').count() % 2 == 1
    };
    let mut edits = Vec::new();
    let mut from = 0;
    let end = words.len();
    for skipped in skip.iter().chain([&(end..end)]) {
        let mut start = from;
        for line in words[from..skipped.start.max(from)].split_inclusive('\n') {
            for (at, inside) in link_spans(line, "[[") {
                let target = Inside::of(inside).target;
                if escaped(start + at.start)
                    || target.trim().is_empty()
                    || LinkText::of(target).event().is_some()
                {
                    continue;
                }
                let name = target.split('#').next().unwrap_or_default();
                let at = start + at.start + 2 + (name.len() - name.trim_start().len());
                let name = name.trim();
                edits.extend(new_name(at, name).map(|new| (at..at + name.len(), new)));
            }
            start += line.len();
        }
        from = from.max(skipped.end);
    }
    edits
}

/// The `'…'` values of the properties, where YAML writes two apostrophes for one. A quotation mark
/// opens a value only where a value can start. Lines that go on with a text have none.
fn apostrophe_values(front: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    // The open quotation mark, the open `[` and `{`, and the indent of the text that can go on.
    let (mut open, mut depth, mut text) = (None, 0_usize, None);
    let (mut starts, mut from) = (true, 0);
    for line in front.split_inclusive('\n') {
        let at = from;
        from += line.len();
        let indent = line.len() - line.trim_start().len();
        if open.is_none() && depth == 0 {
            if text.is_some_and(|text| indent > text || line.trim().is_empty()) {
                continue;
            }
            starts = true;
        }
        let (mut parent, mut word) = (indent, indent);
        let mut chars = line.char_indices().peekable();
        let mut before = ' ';
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map_or('\n', |&(_, next)| next);
            match (open, c) {
                (Some(('\'', _)), '\'') if next == '\'' => {
                    chars.next();
                }
                (Some(('"', _)), '\\') => {
                    chars.next();
                }
                (Some((quote, start)), _) if c == quote => {
                    if quote == '\'' {
                        found.push(start..at + i);
                    }
                    (open, starts) = (None, false);
                }
                (Some(_), _) => {}
                (None, '#') if before.is_whitespace() => break,
                (None, '\'' | '"') if starts => (open, word) = (Some((c, at + i)), i),
                (None, '[' | '{') if starts => depth += 1,
                (None, ']' | '}') if depth > 0 => (depth, starts) = (depth - 1, false),
                (None, ',') if depth > 0 => starts = true,
                (None, '-') if starts && depth == 0 && next.is_whitespace() => parent = i,
                (None, ':') if next.is_whitespace() => {
                    starts = true;
                    if depth == 0 {
                        parent = word;
                    }
                }
                (None, _) if c.is_whitespace() => {}
                (None, _) => {
                    if starts {
                        word = i;
                    }
                    starts = false;
                }
            }
            before = c;
        }
        text = (open.is_none() && depth == 0 && !starts).then_some(parent);
    }
    found
}

/// The properties with each name as YAML reads it, for a search in their words.
pub(crate) fn names_as_read(front: &str) -> Cow<'_, str> {
    if !front.contains("''") {
        return front.into();
    }
    let values = apostrophe_values(front).into_iter();
    let edits: Vec<_> = values
        .map(|at| {
            (
                at.start + 1..at.end,
                front[at.start + 1..at.end].replace("''", "'"),
            )
        })
        .collect();
    with_edits(front, &edits).into()
}

/// The words with another name in each `[[link]]` that `new_name` changes, and how many it changed.
pub fn rename_links_with(
    words: &str,
    mut new_name: impl FnMut(&str) -> Option<String>,
) -> (String, usize) {
    let skip = Marks::of(words).without_links();
    let edits = link_edits(words, &skip, |_, name| new_name(name));
    (with_edits(words, &edits), edits.len())
}

/// A name or a path as the destination of a Markdown link.
pub(crate) fn encoded(name: &str, angled: bool) -> String {
    let mut words = name.replace('%', "%25");
    for c in [' ', '(', ')', '<', '>'] {
        if !angled {
            words = words.replace(c, &format!("%{:02X}", c as u8));
        }
    }
    words
}

#[derive(Default)]
pub struct PlannedEdits {
    changes: Vec<(Linking, String)>,
    /// The links that the plan read in each file, also in one that gets no edit.
    seen: BTreeMap<String, Vec<Seen>>,
    /// Why each of these files stays, or a part of it. The result names a file one time.
    kept: BTreeMap<String, String>,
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

    /// This file already has the words that it must have.
    pub(crate) fn done(&mut self, path: &str) {
        self.changes.retain(|(file, _)| file.path != path);
        self.kept.remove(path);
    }

    pub(crate) fn include(
        &mut self,
        root: &Path,
        path: String,
        edit: Result<Option<(String, String)>, String>,
        asked: Asked,
    ) {
        let why = edit.as_ref().err().cloned();
        for reason in why.into_iter().chain(asked.stays) {
            self.keep(&path, reason);
        }
        self.seen.insert(path.clone(), asked.links);
        if let Ok(Some((text, after))) = edit {
            let root = root.to_owned();
            self.changes.push((Linking { root, path, text }, after));
        }
    }

    /// Names a file in the result. Its first reason stays.
    pub(crate) fn keep(&mut self, path: &str, reason: String) {
        self.kept.entry(path.to_owned()).or_insert(reason);
    }

    pub(crate) fn plan(&mut self, files: Vec<Linking>, renames: Renames<'_>) {
        for Linking { root, path, text } in files {
            let Renamed {
                text: after,
                count,
                asked,
            } = renamed_in(&text, &path, renames);
            let edit = (count > 0).then_some((text, after));
            self.include(&root, path, Ok(edit), asked);
        }
    }

    pub fn files(&self) -> usize {
        self.changes.len()
    }

    pub fn write(mut self) -> LinkEdits {
        let kept = self.kept.into_iter();
        let kept = kept.map(|(path, reason)| Kept { path, reason });
        let mut edits = LinkEdits {
            written: Vec::new(),
            report: LinkReport {
                kept: kept.collect(),
            },
        };
        for (Linking { root, path, text }, after) in self.changes {
            match write(&root, &path, &text, &after) {
                Ok(undo) => edits.written.push(Written {
                    links: self.seen.remove(&path).unwrap_or_default(),
                    root,
                    path,
                    undo,
                }),
                Err(reason) => edits.report.kept.push(Kept { path, reason }),
            }
        }
        edits
    }
}

struct Renamed {
    text: String,
    count: usize,
    asked: Asked,
}

/// The byte order mark's length, the properties and the body. A code fence in one region cannot
/// hide a link in the other.
pub(crate) fn parts(text: &str) -> (usize, &str, &str) {
    let words = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (front, body) = crate::session_notes::split_note(words).unwrap_or(("", words));
    (text.len() - words.len(), front, body)
}

fn renamed_in(text: &str, path: &str, renames: Renames<'_>) -> Renamed {
    use crate::world::properties::Properties;
    let text = &*splat_content::normalise_line_endings(text);
    let (bom, front, body) = parts(text);
    let mut asked = Asked::default();
    let mut in_front = renames.in_properties(path, front, &mut asked);
    let mut properties = with_edits(front, &in_front);
    let unread = |front: &str| matches!(Properties::read(Some(front)), Properties::Unread { .. });
    if !in_front.is_empty() && unread(&properties) {
        in_front.clear();
        properties = front.to_owned();
        asked.stays.push(PROPERTIES_STAY.to_owned());
    }
    let in_body = renames.in_body(path, body, &mut asked);
    let body = with_edits(body, &in_body);
    Renamed {
        text: format!("{}{properties}{body}", &text[..bom]),
        count: in_front.len() + in_body.len(),
        asked,
    }
}

pub(crate) fn escaped_paths(words: &str, add: &mut dyn FnMut(&str)) {
    if words.contains('%') && (words.contains("](") || words.contains("]:")) {
        for (at, _) in Marks::of(words).destinations.into_values() {
            let destination = &words[at];
            if destination.contains('%')
                && let Some(link) = splat::content::links::RelativePath::of(destination)
            {
                add(&link.path.to_lowercase());
            }
        }
    }
}

pub(crate) const PROPERTIES_STAY: &str = "Its properties name the old name, and Splat could not change them so that they still read. Change them in Obsidian.";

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
    let file = crate::library::note_path(root, under(root, path))?;
    file_act::replace(Some(root), &file, before, after)
        .map_err(|refusal| refusal.words(Path::new(path)))
}

/// The path from `root` of a file. A session note outside the campaign has its whole path as its name.
fn under<'a>(root: &Path, path: &'a str) -> &'a str {
    let inside = Path::new(path).strip_prefix(root).ok();
    inside.and_then(Path::to_str).unwrap_or(path)
}

struct Written {
    root: PathBuf,
    path: String,
    undo: WriteUndo,
    links: Vec<Seen>,
}

/// What the Undo of a rename does with one file that the rename wrote.
enum Back {
    /// The file gets the words from before the rename. It holds these words now.
    Exact(String),
    /// Each link gets the old name, as in a rename to that name. The other words stay.
    Links,
    Kept(String),
    Gone,
}

/// What a link does after the move back.
pub(crate) trait Returns {
    /// This link that the rename changed leads to the note again, with its words from before.
    fn comes_back(&self, path: &str, link: &Seen) -> bool;
    /// This link stood in the file before the rename, and now a rename to the old name changes it.
    fn is_caught(&self, path: &str, link: &Seen) -> bool;
    /// This link names the file of the note as the rename left it, wherever it leads now.
    fn has_new_name(&self, path: &str, to: &To) -> bool;
}

impl Written {
    /// The one decision for a file, by its words now and not by who wrote them. `planned`: a
    /// rename to the old name changes a link in it. `left`: why a link of this rename stays then.
    fn back(&self, planned: bool, left: Option<&str>, links: &impl Returns) -> Back {
        if matches!(self.undo.path().try_exists(), Ok(false)) {
            return Back::Gone;
        }
        let now =
            match crate::world::file_fault::read_note(&self.root, under(&self.root, &self.path)) {
                Ok(now) => now,
                Err(reason) => return Back::Kept(reason),
            };
        let words = splat_content::normalise_line_endings;
        let (mut changed, mut stayed) = (Vec::new(), Vec::new());
        for link in &self.links {
            if link.new.is_some() {
                &mut changed
            } else {
                &mut stayed
            }
            .push(link);
        }
        if words(&now) == words(self.undo.written())
            && changed
                .iter()
                .all(|link| links.comes_back(&self.path, link))
        {
            Back::Exact(now)
        } else if stayed.iter().any(|link| links.is_caught(&self.path, link)) {
            Back::Kept("Before the rename, it had a link with the new name too. Splat cannot tell which links to change back.".into())
        } else if planned {
            Back::Links
        } else if let Some(left) = left {
            Back::Kept(left.to_owned())
        } else {
            let changed = splat_campaign::file_batch::Refusal::Changed;
            Back::Kept(changed.words(Path::new(&self.path)))
        }
    }

    /// A link with the new name of the note stays. `now` has the links in the file, and the new
    /// words of each one that the Undo changes.
    fn leaves(&self, now: &[Seen], links: &impl Returns) -> bool {
        let mut left = now.iter().filter(|link| link.new.is_none());
        left.any(|link| links.has_new_name(&self.path, &link.to))
    }
}

pub struct LinkEdits {
    written: Vec<Written>,
    pub report: LinkReport,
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

    pub fn plan(files: Vec<Linking>, renames: Renames<'_>) -> PlannedEdits {
        let mut edits = PlannedEdits::default();
        edits.plan(files, renames);
        edits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(files: Vec<(PathBuf, String, String, String)>) -> Self {
        let changes = files
            .into_iter()
            .map(|(root, path, text, after)| (Linking { root, path, text }, after))
            .collect();
        PlannedEdits {
            changes,
            ..PlannedEdits::default()
        }
        .write()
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

    /// The edits of the Undo. `back` holds the edits of a rename to the old name. `stays` is the
    /// reason of each file with a link that keeps the new name: this act did not write the file, or
    /// the link does not lead to the note now.
    pub(crate) fn back(
        &self,
        back: PlannedEdits,
        links: &impl Returns,
        stays: &str,
    ) -> PlannedEdits {
        let edits = back.changes.into_iter();
        let mut edits: BTreeMap<_, _> = edits.map(|edit| (edit.0.path.clone(), edit)).collect();
        let seen = back.seen;
        let mut back = PlannedEdits {
            kept: back.kept,
            ..PlannedEdits::default()
        };
        for Kept { path, reason } in &self.report.kept {
            if back.kept.get(path) == Some(reason) {
                back.kept.remove(path);
            }
        }
        for file in &self.written {
            let edit = edits.remove(&file.path);
            let now = seen.get(&file.path);
            let left = now.is_some_and(|now| file.leaves(now, links));
            let left = left.then_some(stays);
            match file.back(edit.is_some(), left, links) {
                Back::Exact(text) => {
                    back.kept.remove(&file.path);
                    let (root, path) = (file.root.clone(), file.path.clone());
                    let after = file.undo.replaced().to_owned();
                    back.changes.push((Linking { root, path, text }, after));
                }
                Back::Links => {
                    if let Some(left) = left {
                        back.keep(&file.path, left.to_owned());
                    }
                    back.changes.extend(edit);
                }
                Back::Kept(reason) => back.keep(&file.path, reason),
                Back::Gone => {}
            }
        }
        for path in edits.keys() {
            back.keep(path, stays.to_owned());
        }
        back
    }

    pub fn undo(&self) -> Result<(Vec<PathBuf>, LinkReport), LinkReport> {
        let mut kept = Vec::new();
        let mut restored = Vec::new();
        for file in &self.written {
            let path = under(&file.root, &file.path);
            match file_act::restore_entry(&file.undo, &file.root, path) {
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

    fn names<'a>(rule: NewName<'a>) -> Renames<'a> {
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
        let rename =
            |files, old: &str, new: &str| LinkEdits::plan(files, names(&by_name(old, new))).write();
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
        let edits = rename(files, "Old", "New");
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
        // Undo leaves a file that changed since.
        put("B.md", "B meets [[New#^gate]] by boat.\n");
        let left = edits.undo().unwrap().1;
        assert_eq!(
            (on_disk("A.md"), kept(&left)),
            (a.into(), vec!["B.md".into()])
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]] by boat.\n");
        // A later rename in one of the files: the Undo of the first leaves that file.
        put("X.md", "X: [[Old]] by [[Cave]].\n");
        put("Y.md", "Y: [[Old]].\n");
        let first = rename(read(&["X.md", "Y.md"]), "Old", "New");
        rename(read(&["X.md"]), "Cave", "Den");
        assert_eq!(kept(&first.undo().unwrap().1), ["X.md"]);
        assert_eq!(on_disk("X.md"), "X: [[New]] by [[Den]].\n");
        assert_eq!(on_disk("Y.md"), "Y: [[Old]].\n");
    }

    #[test]
    fn properties_that_would_not_read_stay_and_markdown_links_follow_the_file() {
        let note = "---\nrelated: ['[[Old]]'\n---\nSee [[Old]].\n";
        let rule = by_name("Old", "New");
        let renamed = renamed_in(note, "A.md", names(&rule));
        assert_eq!(
            (&*renamed.asked.stays, renamed.count),
            (&[PROPERTIES_STAY.into()][..], 1)
        );
        assert_eq!(renamed.text, note.replace("See [[Old]]", "See [[New]]"));
        // The value reads before the rename and not after it.
        let note = "---\nrelated: See [[Old]]\n---\nSee [[Old]].\n";
        let renamed = renamed_in(note, "A.md", names(&by_name("Old", "Lee: the Red")));
        assert_eq!(
            (&*renamed.asked.stays, renamed.text),
            (
                &[PROPERTIES_STAY.into()][..],
                note.replace("See [[Old]].", "See [[Lee: the Red]].")
            )
        );
        // YAML writes an apostrophe twice in `'…'` and one time elsewhere.
        let note = |name: &str, twice: &str| {
            format!(
                "---\na: ['It''s [[{twice}]]', \"[[{name}|Ann's]]\"]\nb: Ann's [[{name}]]\n---\nSee [[{name}]].\n"
            )
        };
        let (old, new) = (note("Rook's", "Rook''s"), note("Lee's Inn", "Lee''s Inn"));
        // Only the mark that opens the value counts, and not the nearest one.
        let quoted = "---\n\
            said: Ann said '[[Rook's]]' today\n\
            - more: \"Ann's '[[Rook's]]'\" # '[[Rook's]]\n  text: |-\n    '[[Rook's]]'\n\n    'and [[Rook's]]'\n\
            - 'By [[Rook''s]]'\n\
            - Ann, '[[Rook's]]\n  '[[Rook's]]'\n\
            list: [a, 'By\n  [[Rook''s]]', \"[[Rook's]]\", {b: '[[Rook''s]]'}]\n\
            last: '[[Rook''s]]'\n---\n";
        let read = |words: &str| words.replace("Rook''s", "Rook's");
        assert_eq!(names_as_read(quoted), read(quoted));
        let edits =
            names(&by_name("Rook's", "Lee's")).in_properties("A.md", quoted, &mut Asked::default());
        assert_eq!(with_edits(quoted, &edits), quoted.replace("Rook", "Lee"));
        for (from, to, before, after) in [
            ("Rook's", "Lee's Inn", &old, &new),
            ("Rook's", "Lee", &old, &note("Lee", "Lee")),
            ("Lee", "Rook's", &note("Lee", "Lee"), &old),
        ] {
            let rule = by_name(from, to);
            let renamed = renamed_in(before, "A.md", names(&rule));
            assert_eq!((&renamed.text, renamed.count), (after, 4));
        }
        let markdown = |_: &str, to: &str, angled: bool| {
            let leads = to.split('#').next() == Some("Places/Old.md");
            Ok(leads.then(|| to.replace("Old", &encoded("Gull (old)", angled))))
        };
        let renames = Renames {
            link: &by_name("Old", "Gull"),
            markdown: Some(&markdown),
        };
        for (old, new) in [
            (
                "[a](Places/Old.md#Door)",
                "[a](Places/Gull%20%28old%29.md#Door)",
            ),
            ("[b](<Places/Old.md>)", "[b](<Places/Gull (old).md>)"),
            ("[c](Places/Older.md)", "[c](Places/Older.md)"),
            (
                "[c][inn] and [inn]\n\n[inn]: Places/Old.md#Door",
                "[c][inn] and [inn]\n\n[inn]: Places/Gull%20%28old%29.md#Door",
            ),
            // Code stays. A link in a comment follows.
            (
                "``[[Old]] ` [d](Places/Old.md)`` [[Old]]\n\n    [[Old]]\n",
                "``[[Old]] ` [d](Places/Old.md)`` [[Gull]]\n\n    [[Old]]\n",
            ),
            (
                "%% [[Old]] %% <!-- [[ Old |it]] -->\n\n<!--\nBy [d](<Places/Old.md>), `[[Old]]`\n-->\n",
                "%% [[Gull]] %% <!-- [[ Gull |it]] -->\n\n<!--\nBy [d](<Places/Gull (old).md>), `[[Old]]`\n-->\n",
            ),
            (
                "[e](Places/Old.md \"see [e](Places/Old.md)\")",
                "[e](Places/Gull%20%28old%29.md \"see [e](Places/Old.md)\")",
            ),
        ] {
            assert_eq!(renamed_in(old, "A.md", renames).text, new);
        }
    }
}
