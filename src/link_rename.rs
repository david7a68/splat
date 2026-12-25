//! The one rename of `[[links]]` across a campaign's notes. Each file is its own guarded write;
//! a file that changed or cannot be written is kept and named.
use crate::design::Acts;
use crate::file_act::{self, WriteUndo};
use splat::content::{
    links::{
        Edit, Inside, LinkText, NOTE_LINK, RelativePath, percent_decoded, same_name, with_edits,
    },
    written::{Written as Read, first_lost, keep_leads},
};
use splat_content::markdown_events::only_a_name;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
};

pub struct Linking {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

impl Linking {
    /// The path of the file from `root`.
    pub(crate) fn relative(&self) -> &str {
        under(&self.root, &self.path)
    }

    /// The words of the file now, and those words with the links back that `after` has as text. A
    /// canvas gets them only when nothing else in it changed.
    pub(crate) fn back(&self, after: &str) -> Result<(String, String), String> {
        let now = crate::world::file_fault::read_note(&self.root, self.relative())?;
        let before = if now == after {
            self.text.clone()
        } else if self.path.ends_with(".canvas") {
            let changed = splat_campaign::file_batch::Refusal::Changed;
            return Err(changed.words(Path::new(&self.path)));
        } else {
            file_act::put_back(&self.text, after, &now)?
        };
        Ok((now, before))
    }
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

/// Keep the warning beside the note independently of the completed action and its Undo.
/// Each rename (and its Undo) replaces the warning for that note.
pub fn kept_links<W: ?Sized>(acts: &mut Acts<W>, owner: String, why: String) {
    let key = format!("{owner}/kept links");
    if why.is_empty() {
        acts.changed(key);
    } else {
        acts.warn(key, why);
        acts.owned_by(owner);
    }
}

impl LinkReport {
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
        Some(match self.kept.len() - 1 {
            0 => first,
            more => format!("{first} {more} more."),
        })
    }

    /// A line for each file, when the short words name only one of them.
    pub(crate) fn list(&self) -> Option<String> {
        (self.kept.len() > 1).then(|| self.details().collect::<Vec<_>>().join("\n"))
    }
}

/// The file of a link, and the property that holds it.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub path: &'a str,
    pub key: Option<&'a str>,
}

/// The new name of a link, or why a link that must change stays. When links become text, the name is
/// the text of a link that has no other words.
pub type Follows = Result<Option<String>, String>;

type NewName<'a> = &'a dyn Fn(Place<'_>, &str) -> Follows;

/// Asked with the file, the destination of a Markdown link, and whether it is in `<…>`.
type NewDestination<'a> = &'a dyn Fn(&str, &str, bool) -> Follows;

/// What a link that changes shows after it.
#[derive(Clone, Copy)]
pub enum Shows<'a> {
    /// Its own words.
    Same,
    /// Its own words, or the new name when they are the old name. In a file of `own`, only the
    /// words that a rename wrote.
    Name {
        old: &'a str,
        new: &'a str,
        own: &'a OwnWords,
    },
    /// The link becomes its words.
    Text,
}

/// By file: for each link that shows the name of the note, whether a rename wrote those words.
pub type OwnWords = BTreeMap<String, Vec<bool>>;

#[derive(Clone, Copy)]
pub struct Renames<'a> {
    pub link: NewName<'a>,
    pub markdown: Option<NewDestination<'a>>,
    pub shows: Shows<'a>,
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
        let name = match self {
            Self::Markdown(to, _) => match to.strip_prefix(NOTE_LINK) {
                Some(name) => name,
                None => return Some(RelativePath::of(to)?.path),
            },
            Self::Name(_, name) | Self::Card(name) => name,
        };
        let name = name.split('#').next().unwrap_or(name).trim();
        Some(crate::world::files::path_and_stem(name).0.to_owned())
    }
}

/// A link that a rename read, and its new words when the rename changed it.
#[derive(Debug)]
pub(crate) struct Seen {
    pub to: To,
    pub new: Option<String>,
}

/// A link of the note whose words are the old or the new name.
#[derive(Debug)]
struct Shown {
    /// Where these words start.
    at: usize,
    /// The line of the link before the rename and after it.
    line: [String; 2],
    /// They were the old name, and the rename changed them.
    own: bool,
}

/// Each link that a rename read in one file, and why some of them stay.
#[derive(Default)]
pub(crate) struct Asked {
    links: Vec<Seen>,
    shown: Vec<Shown>,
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

    /// The new words of a link that changes. `label`: its own words, at `at`.
    fn label<'a>(
        &mut self,
        shows: Shows<'a>,
        path: &str,
        label: &str,
        at: &Range<usize>,
    ) -> Option<&'a str> {
        let Shows::Name { old, new, own } = shows else {
            return None;
        };
        let label = label.trim();
        if old == new || label != old && label != new {
            return None;
        }
        let own = own.get(path).is_none_or(|own| {
            let turn = self.shown.iter().filter(|shown| shown.own).count();
            own.get(turn) == Some(&true)
        });
        self.shown.push(Shown {
            at: at.start,
            line: Default::default(),
            own: label == old,
        });
        (label == old && own).then_some(new)
    }

    /// Fills the lines of a whole file, and names a link that leads nowhere after `edits`.
    pub(crate) fn file(&mut self, text: &str, edits: &[Edit]) {
        self.lines(0, text, edits);
        self.stays
            .extend(first_lost(text, edits).map(leads_nowhere));
    }

    /// Fills the lines of the links from `first` on, which `edits` changes in `words`.
    fn lines(&mut self, first: usize, words: &str, edits: &[Edit]) {
        for shown in &mut self.shown[first..] {
            let start = words[..shown.at].rfind('\n').map_or(0, |line| line + 1);
            let end = words[shown.at..].find('\n');
            let end = end.map_or(words.len(), |line| shown.at + line);
            let edits = edits[edits.partition_point(|(at, _)| at.start < start)..].iter();
            // The id of an event comes at the end of its line.
            let edits = edits.take_while(|(at, _)| at.start <= end);
            let own =
                edits.map(|(at, new)| (at.start - start..at.end.min(end) - start, new.clone()));
            let line = &words[start..end];
            shown.line = [line.to_owned(), with_edits(line, &own.collect::<Vec<_>>())];
        }
    }

    /// For each link in `now` that shows the name that this rename wrote, whether the rename wrote
    /// it there. A link in a line that changed since keeps its words, and so does one more line of
    /// the same words. Also whether words of this rename can be in such a line.
    fn own_words(&self, now: &Self) -> (Vec<bool>, bool) {
        let now = now.shown.iter().filter(|shown| shown.own);
        let now: Vec<&str> = now.map(|shown| &*shown.line[0]).collect();
        let mut times = BTreeMap::<&str, usize>::new();
        for line in &now {
            *times.entry(line).or_default() += 1;
        }
        let mut lines = BTreeMap::<&str, VecDeque<bool>>::new();
        for shown in &self.shown {
            let was = lines.entry(&shown.line[1]).or_default();
            was.push_back(shown.own);
        }
        lines.retain(|line, was| times.get(line) == Some(&was.len()));
        let same = |line: &str| lines.contains_key(line);
        let lost = self
            .shown
            .iter()
            .any(|shown| shown.own && !same(&shown.line[1]));
        let left = lost && !now.iter().all(|line| same(line));
        let own = now.iter().map(|line| lines.get_mut(line)?.pop_front());
        (own.map(Option::unwrap_or_default).collect(), left)
    }
}

impl<'a> Renames<'a> {
    pub fn names(link: NewName<'a>) -> Self {
        Self {
            link,
            markdown: None,
            shows: Shows::Same,
        }
    }
}

impl Renames<'_> {
    /// The words of a note with other links, when it has one that changes.
    pub(crate) fn changed(self, path: &str, words: &str) -> Option<String> {
        let renamed = renamed_in(words, path, self);
        (renamed.count > 0).then_some(renamed.text)
    }

    /// Whether the words have a link that changes, or one that must change and stays.
    pub(crate) fn concerns(self, path: &str, words: &str) -> bool {
        let renamed = renamed_in(words, path, self);
        renamed.count > 0 || !renamed.asked.stays.is_empty()
    }

    /// The edits of Markdown words that have no properties.
    pub(crate) fn in_body(self, path: &str, words: &str, asked: &mut Asked) -> Vec<Edit> {
        let first = asked.shown.len();
        let edits = self.in_words(path, words, Read::of_body, asked);
        asked.lines(first, words, &edits);
        let (edits, lost) = keep_leads(words, edits);
        asked.stays.extend(lost.map(leads_nowhere));
        edits
    }

    /// The same for the whole Timeline, where a link in the properties is a link like the others.
    /// `value`: these words are the value that starts there, and its line decides for each link. Its
    /// links can use the `definitions` of the file.
    /// The caller fills the lines, because it knows the words that the file gets.
    pub(crate) fn in_timeline(
        self,
        path: &str,
        words: &str,
        (value, definitions): (Option<usize>, &str),
        asked: &mut Asked,
    ) -> Vec<Edit> {
        let first = asked.shown.len();
        let read = match value {
            Some(_) => format!("{words}{definitions}"),
            None => words.to_owned(),
        };
        let mut edits = self.in_words(path, &read, Read::of_note, asked);
        // The file itself gives the edits of its definitions.
        edits.retain(|(at, _)| at.end <= words.len());
        if let Some(at) = value {
            asked.shown[first..]
                .iter_mut()
                .for_each(|shown| shown.at = at);
        }
        edits
    }

    fn in_words<'w>(
        self,
        path: &str,
        words: &'w str,
        read: fn(&'w str) -> Read<'w>,
        asked: &mut Asked,
    ) -> Vec<Edit> {
        if !words.contains('[') {
            return Vec::new();
        }
        let read = read(words);
        let place = Place { path, key: None };
        let mut edits = link_edits(
            &read,
            matches!(self.shows, Shows::Text),
            &|_| false,
            |name, label, at| {
                let new = asked.link(To::Name(None, name.to_owned()), (self.link)(place, name))?;
                let label = label.and_then(|label| asked.label(self.shows, path, label, at));
                Some((new, label.map(str::to_owned)))
            },
        );
        let Some(markdown) = self.markdown else {
            return edits;
        };
        let mut new = BTreeMap::new();
        for (key, (at, angled)) in &read.destinations {
            let to = &words[at.clone()];
            let follows = markdown(path, to, *angled);
            if let Some(mut words) = asked.link(To::Markdown(to.to_owned(), *angled), follows) {
                // With `[him]` alone, or with a link only in a value of the Timeline, the name alone
                // would be text.
                let mut uses = read
                    .markdown
                    .iter()
                    .filter(|link| link.to == *key)
                    .peekable();
                let as_text = uses.peek().is_none() || uses.any(|link| link.label_is_key);
                let text = !angled && as_text && only_a_name(&words);
                if text && !matches!(self.shows, Shows::Text) {
                    words = format!("<{words}>");
                }
                new.insert(*key, (at.clone(), words));
            }
        }
        for link in &read.markdown {
            let Some((_, name)) = new.get(&link.to) else {
                continue;
            };
            let label = &words[link.label.clone()];
            if matches!(self.shows, Shows::Text) {
                let name = if label.is_empty() { name } else { "" };
                edits.push((link.at.start..link.label.start, name.to_owned()));
                edits.push((link.label.end..link.at.end, String::new()));
            } else if let Some(name) = asked.label(self.shows, path, label, &link.label) {
                edits.push(match link.label_is_key {
                    true => (link.label.start..link.at.end, format!("{name}][{label}]")),
                    false => (link.label.clone(), name.to_owned()),
                });
            }
        }
        if !matches!(self.shows, Shows::Text) {
            let other = |(at, new): &Edit| words[at.clone()] != **new;
            edits.extend(new.into_values().filter(other));
        }
        edits.sort_by_key(|(at, _)| at.start);
        // A link in the title of a link goes with the title.
        edits.dedup_by(|(at, _), (before, _)| at.start < before.end);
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
                let doubled = |at| values.iter().any(|value| value.contains(&(start + at)));
                let first = asked.shown.len();
                let found = link_edits(
                    &Read::of_line(line),
                    matches!(self.shows, Shows::Text),
                    &doubled,
                    |name, label, at| {
                        let to = To::Name(key.map(str::to_owned), name.to_owned());
                        let new = asked.link(to, (self.link)(Place { path, key }, name))?;
                        let label =
                            label.and_then(|label| asked.label(self.shows, path, label, at));
                        Some((new, label.map(str::to_owned)))
                    },
                );
                asked.lines(first, line, &found);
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

/// The edits that give each `[[link]]` another name, or with `as_text` make it the text that it
/// shows. The rest of a link stays with another name.
/// `doubled`: whether the words at this place have two apostrophes for one, as in a `'…'` value of
/// the properties. `new_name` gets the name, the words after `|` and their place, and gives the new
/// name and the new words.
fn link_edits(
    read: &Read<'_>,
    as_text: bool,
    doubled: &dyn Fn(usize) -> bool,
    mut new_name: impl FnMut(&str, Option<&str>, &Range<usize>) -> Option<(String, Option<String>)>,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    for link in read.links() {
        let Inside { target, label, .. } = link.inside;
        if LinkText::of(target).event().is_some() {
            continue;
        }
        let name = target.split('#').next().unwrap_or_default();
        let at = link.at.start + 2 + (name.len() - name.trim_start().len());
        let name = name.trim();
        let quoted = doubled(at);
        let plain = |words: &str| match quoted {
            true => words.replace("''", "'"),
            false => words.to_owned(),
        };
        let written = |words: &str| match quoted {
            true => words.replace('\'', "''"),
            false => words.to_owned(),
        };
        let shown = label.map(plain);
        let end = link.at.end - 2;
        let label_at = end - label.map_or(0, str::len)..end;
        let Some((new, new_label)) = new_name(&plain(name), shown.as_deref(), &label_at) else {
            continue;
        };
        if as_text {
            let shown = label.map(str::trim).filter(|label| !label.is_empty());
            let shown = shown.map_or_else(|| written(&new), str::to_owned);
            edits.push((link.at.start - usize::from(link.embed)..link.at.end, shown));
            continue;
        }
        if new != plain(name) {
            edits.push((at..at + name.len(), written(&new)));
        }
        if let Some(new) = new_label {
            edits.push((label_at, written(&new)));
        }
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
    let new = |name: &str, _: Option<&str>, _: &Range<usize>| Some((new_name(name)?, None));
    let edits = link_edits(&Read::of_body(words), false, &|_| false, new);
    let count = edits.len();
    (with_edits(words, &keep_leads(words, edits).0), count)
}

/// The words with each `[[link]]` to `old` at the file `target`. A link with no label keeps the
/// words that the DM reads.
pub fn relink(words: &str, old: &str, target: &str) -> (String, usize) {
    let to_old = |name: &str, _: Option<&str>, _: &Range<usize>| {
        same_name(name, old).then(|| (target.to_owned(), None))
    };
    let read = Read::of_body(words);
    let mut edits = link_edits(&read, false, &|_| false, to_old);
    for (at, new) in &mut edits {
        // The heading, and the label of a link that has one.
        let rest = words[at.end..].split("]]").next().unwrap_or_default();
        if !rest.contains('|') {
            let bar = read.bar(at.start);
            let end = at.end + rest.len();
            *new = format!("{new}{}{bar}{}", rest.trim_end(), &words[at.start..end]);
            at.end = end;
        }
    }
    let count = edits.len();
    (with_edits(words, &keep_leads(words, edits).0), count)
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
    seen: BTreeMap<String, Asked>,
    /// Why each of these files stays, or a part of it. The result names a file one time.
    kept: BTreeMap<String, String>,
    /// The files that have the name of a note that goes, and no link that must change.
    pub named: BTreeSet<String>,
}

impl PlannedEdits {
    /// The file and the reason, when one stays that must change.
    pub(crate) fn stays(&self) -> Option<(&str, &str)> {
        let (path, reason) = self.kept.first_key_value()?;
        Some((path, reason))
    }

    pub fn changes(&self) -> impl Iterator<Item = (&Linking, &str)> {
        self.changes.iter().map(|(file, after)| (file, &**after))
    }

    pub(crate) fn into_changes(self) -> Vec<(Linking, String)> {
        self.changes
    }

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
        mut asked: Asked,
    ) {
        let why = edit.as_ref().err().cloned();
        for reason in why.into_iter().chain(asked.stays.drain(..)) {
            self.keep(&path, reason);
        }
        self.seen.insert(path.clone(), asked);
        if let Ok(Some((text, after))) = edit {
            let root = root.to_owned();
            self.changes.push((Linking { root, path, text }, after));
        }
    }

    /// Names a file in the result. Its first reason stays.
    pub(crate) fn keep(&mut self, path: &str, reason: String) {
        self.kept.entry(path.to_owned()).or_insert(reason);
    }

    pub fn plan(&mut self, files: Vec<Linking>, renames: Renames<'_>) {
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

pub(crate) fn escaped_paths(body: &str, add: &mut dyn FnMut(&str)) {
    if body.contains(['%', '\\']) && (body.contains("](") || body.contains("]:")) {
        for (at, _) in Read::of_body(body).destinations.into_values() {
            let destination = &body[at];
            if !destination.contains(['%', '\\']) {
                continue;
            }
            let path = match RelativePath::of(destination) {
                Some(link) => Some(link.path),
                None => percent_decoded(destination),
            };
            if let Some(path) = path {
                add(&path.to_lowercase());
            }
        }
    }
}

pub(crate) const PROPERTIES_STAY: &str = "Its properties have the name, and Splat could not change them so that they still read. Change them in Obsidian.";

/// `link`: the words of the file from a link on.
fn leads_nowhere(link: &str) -> String {
    let start: String = link.chars().take(40).collect();
    let more = if start.len() < link.len() { "…" } else { "" };
    format!("After this change, “{start}{more}” no longer works as a link. Check that line.")
}

const WORDS_STAY: &str =
    "A link there still shows the new name, because its line changed since the rename.";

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
    links: Asked,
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
        for link in &self.links.links {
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

    /// The edits of the Undo. `plan` gives the edits of a rename to the old name, and leaves the
    /// words that it gets. `stays` is the reason of each file with a link that keeps the new name:
    /// this act did not write the file, or the link does not lead to the note now.
    pub(crate) fn back(
        &self,
        links: &impl Returns,
        stays: &str,
        plan: impl Fn(&OwnWords) -> Result<PlannedEdits, String>,
    ) -> Result<PlannedEdits, String> {
        let mut back = plan(&OwnWords::new())?;
        let (mut own, mut show) = (OwnWords::new(), BTreeSet::new());
        for file in &self.written {
            let Some(now) = back.seen.get(&file.path) else {
                continue;
            };
            let (words, left) = file.links.own_words(now);
            if left {
                show.insert(&file.path);
            }
            if words.contains(&false) {
                own.insert(file.path.clone(), words);
            }
        }
        if !own.is_empty() {
            back = plan(&own)?;
        }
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
            let left = now.is_some_and(|now| file.leaves(&now.links, links));
            let left = left.then_some(stays);
            match file.back(edit.is_some(), left, links) {
                Back::Exact(text) => {
                    back.kept.remove(&file.path);
                    let (root, path) = (file.root.clone(), file.path.clone());
                    let after = file.undo.replaced().to_owned();
                    back.changes.push((Linking { root, path, text }, after));
                }
                Back::Links => {
                    let show = show.contains(&file.path);
                    if let Some(why) = left.or(show.then_some(WORDS_STAY)) {
                        back.keep(&file.path, why.to_owned());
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
        Ok(back)
    }

    pub fn undo(&self) -> Result<LinkReport, LinkReport> {
        let mut kept = Vec::new();
        for file in &self.written {
            let path = under(&file.root, &file.path);
            if let Err(reason) = file_act::restore_entry(&file.undo.by_words(), &file.root, path) {
                let path = file.path.clone();
                kept.push(Kept { path, reason });
            }
        }
        let none = !kept.is_empty() && kept.len() == self.written.len();
        let report = LinkReport { kept };
        if none { Err(report) } else { Ok(report) }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "outside edits and fixtures")]
mod tests {
    use super::*;
    use std::fs;

    /// Each line with the number of its links to Hob: those that a reader draws, those that count as
    /// a use of the note, and those that a rename changes. A comment hides a link from the first two.
    /// A cell that a bar cuts and HTML show the brackets, but the DM wrote a link there.
    const AWKWARD: &[(&str, [usize; 3])] = &[
        ("Ask [[Hob]] and [[ hob ]].", [2, 2, 2]),
        ("![[Hob]] [[Hob#Past|his past]] [[Hob|a|b]]", [3, 3, 3]),
        ("[[Hob|`x`]] [[[Hob]]]", [2, 2, 2]),
        ("> [!note] Talk\n> - [ ] **[[Hob]]**", [1, 1, 1]),
        // A mark that opens no code, and a mark of a comment in code, hide nothing.
        ("Don`t ask [[Hob]].", [1, 1, 1]),
        ("`` a`b `` [[Hob]]", [1, 1, 1]),
        ("x\\`y [[Hob]] `z", [1, 1, 1]),
        ("~~~\n```\n~~~\n[[Hob]]", [1, 1, 1]),
        ("```\n%%\n```\n[[Hob]]", [1, 1, 1]),
        ("`%%` [[Hob]] `<!--` [[Hob]]", [2, 2, 2]),
        // Code, and brackets that are no link.
        ("`[[Hob]]` `a\nb [[Hob]]`", [0, 0, 0]),
        ("Text.\n\n    [[Hob]]\n\n- a\n\n      [[Hob]]", [0, 0, 0]),
        ("\\[[Hob]] [x]([[Hob]]) [[]]", [0, 0, 0]),
        // To the parser these are the definitions of a link. To the DM they are text with a link.
        ("[Owner]: [[Hob]]", [1, 1, 1]),
        ("[Owner] is out.\n\n[Owner]: [[Hob]]", [1, 1, 1]),
        ("Met him.[^1]\n\n[^1]: [[Hob]]", [1, 1, 1]),
        // A label over two lines, where the parser draws a link and where it does not.
        ("Of [[Hob|the old\nsmith]], [[Hob]].", [2, 2, 2]),
        ("<div>\n[[Hob|the old\nsmith]]\n</div>", [0, 0, 0]),
        // A body that starts with a line across the page has no properties.
        ("---\n~~~\n[[Hob]]\n---\n~~~\n[[Hob]] [[Hob]]", [2, 2, 2]),
        // Comments.
        ("%% [[Hob]] %% [[Hob]] 50%% [[Hob]]", [1, 1, 3]),
        ("a <!-- [[Hob]] --> [[Hob]]", [1, 1, 2]),
        ("<!-- a\n[[Hob]]\n`[[Hob]]` -->\n\n[[Hob]]", [1, 1, 2]),
        ("%% a <!-- b --> [[Hob]] %% [[Hob]]", [1, 1, 2]),
        // Tables and HTML.
        ("| a |\n| --- |\n| [[Hob\\|x]] |", [1, 1, 1]),
        ("| a | b |\n| --- | --- |\n| [[Hob|x]] | c |", [0, 1, 1]),
        ("<div>\n[[Hob]]\n</div>", [0, 1, 1]),
    ];

    #[test]
    fn every_reader_of_links_agrees() {
        use pulldown_cmark::{Event, LinkType, Tag};
        use splat::content::uses::{UseTarget, of_body, of_file};
        let count = |words: &str, name: &str, wanted: [usize; 3], renamed: usize| {
            let is = |target: &str| same_name(LinkText::of(target).name, name);
            let hidden = crate::note_editor::comments::Commented::of(words);
            let events = crate::note_editor::parse(words).filter(|(event, at)| match event {
                Event::Start(
                    Tag::Link {
                        link_type,
                        dest_url,
                        ..
                    }
                    | Tag::Image {
                        link_type,
                        dest_url,
                        ..
                    },
                ) => {
                    let wiki = matches!(link_type, LinkType::WikiLink { .. });
                    wiki && is(dest_url.trim_end_matches('\\')) && !hidden.holds(at.start)
                }
                _ => false,
            });
            let events: Vec<_> = events.map(|(_, at)| at.start).collect();
            let drawn = crate::world::visible_links(words).filter(|(.., target)| is(target));
            let drawn: Vec<_> = drawn.map(|(at, ..)| at).collect();
            assert_eq!(drawn, events, "the reader draws: {words}");
            let uses = crate::world::links_in(words).into_iter();
            let uses = uses.filter(|(_, link)| is(link)).count();
            assert_eq!([drawn.len(), uses, renamed], wanted, "{words}");
            let used = of_body(words, "", None).contains(&UseTarget::Name(name.to_lowercase()));
            assert_eq!(used, uses > 0, "the check before a delete: {words}");
        };
        let rename = |words: &str, old: &str, new: &str| {
            rename_links_with(words, |name| same_name(name, old).then(|| new.to_owned()))
        };
        for &(words, wanted) in AWKWARD {
            let (after, renamed) = rename(words, "Hob", "Bram");
            count(words, "Hob", wanted, renamed);
            let (back, renamed) = rename(&after, "Bram", "Hob");
            count(&after, "Bram", wanted, renamed);
            assert_eq!(
                back.to_lowercase(),
                words.to_lowercase(),
                "a rename and back"
            );
            let same = rename_links_with(words, |name| Some(name.to_owned())).0;
            assert_eq!(same, words, "a write with no change");
            // The mark of code or of a comment in a property hides no link in the properties or in
            // the body.
            let note = |link: &str| {
                format!("---\nsay: a ` b\nhint: 50%% off\nin: '{link}'\nby: c ` d\n---\n{words}")
            };
            let found = crate::world::links_in_file(&note("[[Hob]]"));
            assert_eq!(found.len(), wanted[1] + 1, "{words}");
            let uses = |link: &str| {
                of_file(&note(link), "", None).contains(&UseTarget::Name("hob".into()))
            };
            assert_eq!(
                [uses("[[Hob]]"), uses("Ash")],
                [true, wanted[1] > 0],
                "{words}"
            );
        }
        for (words, used) in [
            ("[x](  Hob.md) ![x](<Hob.md>)", true),
            ("[x][h]\n\n[h]: Hob.md", true),
            ("[h]: Hob.md", false),
            ("`[x](Hob.md)` %% [x](Hob.md) %%", false),
        ] {
            let targets = of_body(words, "", None);
            assert_eq!(
                targets.contains(&UseTarget::Name("hob".into())),
                used,
                "{words}"
            );
        }
        let id = uuid::Uuid::from_u128(7);
        assert_eq!(
            crate::world::redirect_links("| [[Hob\\|x]] |", |_| Some(id)),
            format!("| [[{id}\\|x]] |"),
            "a bar in a table keeps its mark"
        );
        assert_eq!(
            crate::world::redirect_links("| a |\n| --- |\n| [[Hob]] |", |_| Some(id)),
            format!("| a |\n| --- |\n| [[{id}\\|Hob]] |"),
            "a new bar in a table gets the mark"
        );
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
            let mut edits = PlannedEdits::default();
            edits.plan(files, Renames::names(&by_name(old, new)));
            edits.write()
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
        let left = edits.undo().unwrap();
        assert_eq!(
            (on_disk("A.md"), kept(&left)),
            (a.into(), vec!["B.md".into()])
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]] by boat.\n");
        // A later rename in one of the files: the Undo of the first leaves that file.
        put("X.md", "X: [[Old]] by [[Cave]].\n");
        put("Y.md", "Y: [[Old]].\n");
        put("Z.md", "Z: [[Old]].\n");
        let first = rename(read(&["X.md", "Y.md", "Z.md"]), "Old", "New");
        rename(read(&["X.md"]), "Cave", "Den");
        // A write of Splat and its Undo leave the words of the first in place.
        let root = root.to_path_buf();
        file_act::replace(
            Some(&root),
            &root.join("Z.md"),
            "Z: [[New]].\n",
            "Z: rain.\n",
        )
        .unwrap();
        file_act::replace(
            Some(&root),
            &root.join("Z.md"),
            "Z: rain.\n",
            "Z: [[New]].\n",
        )
        .unwrap();
        assert_eq!(kept(&first.undo().unwrap()), ["X.md"]);
        assert_eq!(on_disk("X.md"), "X: [[New]] by [[Den]].\n");
        assert_eq!(on_disk("Y.md"), "Y: [[Old]].\n");
        assert_eq!(on_disk("Z.md"), "Z: [[Old]].\n", "the same words are back");
    }

    #[test]
    fn links_become_the_words_that_they_show() {
        let shown = |_: &str, to: &str, _: bool| {
            let leads = to.split('#').next() == Some("Old.md");
            Ok(leads.then(|| "Old".to_owned()))
        };
        let renames = Renames {
            link: &by_name("Old", "Old"),
            markdown: Some(&shown),
            shows: Shows::Text,
        };
        for (before, after) in [
            (
                "[[Old]], ![[old#Door]], [[ Old | the inn ]] and [[New]]",
                "Old, Old, the inn and [[New]]",
            ),
            ("| a |\n|---|\n| [[Old\\|it]] |", "| a |\n|---|\n| it |"),
            (
                "[the *inn*](Old.md#Door), [](<Old.md>), [a][b], [b][] and [b]\n\n[b]: Old.md",
                "the *inn*, Old, a, b and b\n\n[b]: Old.md",
            ),
            (
                "[see](Old.md \"by [[Old]]\"), [c](New.md)",
                "see, [c](New.md)",
            ),
            (
                "`[[Old]]` \\[[Old]] <!-- [[Old]] -->",
                "`[[Old]]` \\[[Old]] <!-- Old -->",
            ),
            // The text of a footnote.
            (
                "Met.[^1]\n\n[^1]: [the](Old.md),[[Old]]",
                "Met.[^1]\n\n[^1]: the,Old",
            ),
            // No `]]` ends the first link, so its words are text.
            (
                "[[Old#Log] has the key. Ask [[New]] or [[Old|the inn [[Old]].",
                "[[Old#Log] has the key. Ask [[New]] or [[Old|the inn Old.",
            ),
            (
                "---\na: '[[Old|Ann''s]]'\nb: ['By [[Old]]']\n---\n[[Old]]",
                "---\na: 'Ann''s'\nb: ['By Old']\n---\nOld",
            ),
        ] {
            assert_eq!(renamed_in(before, "A.md", renames).text, after);
        }
    }

    #[test]
    fn the_words_of_a_link_follow_the_name_only_when_they_are_the_old_name() {
        let markdown = |_: &str, to: &str, _: bool| Ok((to == "Old.md").then(|| "Lee's.md".into()));
        let renames = Renames {
            link: &by_name("Old", "Lee's"),
            markdown: Some(&markdown),
            shows: Shows::Name {
                old: "Old",
                new: "Lee's",
                own: &OwnWords::new(),
            },
        };
        for (before, after) in [
            (
                "---\na: '[[Old|Old]]'\nb: '[[Old|Old Lee]]'\n---\n[[Old| Old ]] [[Old|old]] [[New|Old]]",
                "---\na: '[[Lee''s|Lee''s]]'\nb: '[[Lee''s|Old Lee]]'\n---\n[[Lee's|Lee's]] [[Lee's|old]] [[New|Old]]",
            ),
            (
                "[Old](Old.md), [Old Lee](Old.md), [Old](New.md), [Old][a], [Old][] and [Old]\n\n[a]: Old.md\n[old]: Old.md",
                "[Lee's](Lee's.md), [Old Lee](Lee's.md), [Old](New.md), [Lee's][a], [Lee's][Old] and [Lee's][Old]\n\n[a]: Lee's.md\n[old]: Lee's.md",
            ),
        ] {
            assert_eq!(renamed_in(before, "A.md", renames).text, after);
        }
    }

    #[test]
    fn properties_that_would_not_read_stay_and_markdown_links_follow_the_file() {
        let note = "---\nrelated: ['[[Old]]'\n---\nSee [[Old]].\n";
        let rule = by_name("Old", "New");
        let renamed = renamed_in(note, "A.md", Renames::names(&rule));
        assert_eq!(
            (&*renamed.asked.stays, renamed.count),
            (&[PROPERTIES_STAY.into()][..], 1)
        );
        assert_eq!(renamed.text, note.replace("See [[Old]]", "See [[New]]"));
        // The value reads before the rename and not after it.
        let note = "---\nrelated: See [[Old]]\n---\nSee [[Old]].\n";
        let renamed = renamed_in(
            note,
            "A.md",
            Renames::names(&by_name("Old", "Lee: the Red")),
        );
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
        let edits = Renames::names(&by_name("Rook's", "Lee's")).in_properties(
            "A.md",
            quoted,
            &mut Asked::default(),
        );
        assert_eq!(with_edits(quoted, &edits), quoted.replace("Rook", "Lee"));
        for (from, to, before, after) in [
            ("Rook's", "Lee's Inn", &old, &new),
            ("Rook's", "Lee", &old, &note("Lee", "Lee")),
            ("Lee", "Rook's", &note("Lee", "Lee"), &old),
        ] {
            let rule = by_name(from, to);
            let renamed = renamed_in(before, "A.md", Renames::names(&rule));
            assert_eq!((&renamed.text, renamed.count), (after, 4));
        }
        let markdown = |_: &str, to: &str, angled: bool| {
            let leads = to.split('#').next() == Some("Places/Old.md");
            Ok(leads.then(|| to.replace("Old", &encoded("Gull (old)", angled))))
        };
        let renames = Renames {
            link: &by_name("Old", "Gull"),
            markdown: Some(&markdown),
            shows: Shows::Same,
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
