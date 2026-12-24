//! A note as lines: one list item, one paragraph or one table row each. A line that links to
use super::each_link;
use crate::note_draft::headings::{block_id_start, heading_of};
use splat::content::written::{self, Fenced};
use std::collections::HashMap;

pub const LOG: &str = "Log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    Item,
    Row,
    Heading,
}

/// The name of an open or ticked task: its words, the headings above it, and which of the
/// tasks with that name it is, of how many.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Task {
    pub words: String,
    pub under: Vec<String>,
    pub which: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLine {
    pub number: usize,
    start: usize,
    end: usize,
    stamp: u64,
    original_stamp: u64,
}

impl SourceLine {
    pub fn session_start(self, body: &str, title: &str) -> Option<usize> {
        let editor = super::edit::editor_body(body, title);
        lines(body, title, &HashMap::new())
            .into_iter()
            .map(|line| line.source)
            .find(|line| line.number == self.number && line.stamp == self.original_stamp)?
            .range(editor)
            .map(|range| body.len() - editor.len() + range.start)
    }

    pub fn replaced(self, body: &str, added: usize, removed: usize) -> Self {
        let end = self.end - removed + added;
        Self {
            end,
            stamp: crate::lookup::text_hash(&body[self.start..end]),
            ..self
        }
    }

    pub fn range(self, body: &str) -> Option<std::ops::Range<usize>> {
        let bytes = self.start..self.end;
        let raw = body.get(bytes.clone())?;
        (!raw.is_empty()
            && crate::lookup::text_hash(raw) == self.stamp
            && (self.start == 0 || body[..self.start].ends_with('\n'))
            && (self.end == body.len() || body[self.end..].starts_with('\n')))
        .then_some(bytes)
    }
}

pub(crate) fn indexed_note(
    note: &super::PlainNote,
    images: &super::Images,
    names: &HashMap<String, String>,
) -> (String, Vec<Line>) {
    let mut lines = lines(&note.body, &note.name, names);
    let shown = note
        .body
        .trim_start()
        .strip_prefix(&format!("# {}\n", note.name))
        .unwrap_or(&note.body);
    let body = super::with_named_links(shown, images, names, true);
    if note.role != super::Role::World {
        // New link words leave each line break in its place, and both texts have one end.
        let editor = super::edit::editor_body(&note.body, &note.name);
        let breaks = |text: &str| text.matches('\n').count();
        let above = (breaks(&body) + 1).saturating_sub(breaks(editor) + 1);
        let ends: Vec<_> = body.match_indices('\n').map(|(at, _)| at).collect();
        let (mut first, mut counted) = (above, 0);
        for line in &mut lines {
            let source = &mut line.source;
            first += breaks(&editor[counted..source.start]);
            counted = source.start;
            let last = first + breaks(&editor[source.start..source.end]);
            source.start = first.checked_sub(1).map_or(0, |line| ends[line] + 1);
            source.end = ends.get(last).copied().unwrap_or(body.len());
            source.stamp = crate::lookup::text_hash(&body[source.start..source.end]);
        }
    }
    (body, lines)
}

pub(super) fn by_name(
    index: &crate::lookup::ContentIndex,
    target: &str,
    from: Option<&crate::lookup::NoteFile>,
) -> Option<usize> {
    match index.resolve_link(target, from) {
        super::Go::Item(at, _) => Some(at),
        _ => None,
    }
}

pub(super) fn by_path(
    index: &crate::lookup::ContentIndex,
    path: &str,
    from: Option<&crate::lookup::NoteFile>,
) -> Option<usize> {
    use crate::lookup::RelativeLink;
    match index.relative_link(path, from)? {
        RelativeLink::Note(at, _) => Some(at),
        RelativeLink::Name(name, _) => by_name(index, &name, from),
        RelativeLink::Missing(..) | RelativeLink::Canvas(_) => None,
    }
}

/// The notes that `text` links to, by a name or by a path, in the order of the links.
pub fn linked_notes(
    text: &str,
    index: &crate::lookup::ContentIndex,
    from: Option<&crate::lookup::NoteFile>,
) -> Vec<usize> {
    let names = super::visible_links(text);
    let names = names.filter(|(_, embed, _)| !embed);
    let names = names.map(|(at, _, target)| (at, by_name(index, &target, from)));
    let paths = super::checks::markdown_paths(text);
    let paths = paths.map(|(at, path)| (at, by_path(index, &path, from)));
    let mut all: Vec<_> = names.chain(paths).collect();
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().filter_map(|(_, note)| note).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub source: SourceLine,
    pub heading: Option<String>,
    pub label: Option<String>,
    pub text: String,
    lower: String,
    links: Vec<String>,
    targets: Vec<String>,
    pub(super) markdown_paths: Box<[String]>,
    pub bare: bool,
    pub task: Option<bool>,
    /// The task or the question of a list item, and the line of the note that it is on.
    pub open_box: Option<Box<(usize, Task)>>,
    pub(super) reminder: Option<Box<str>>,
    log: bool,
}

impl Line {
    pub fn links_to(&self, keys: &[String]) -> bool {
        self.links.iter().any(|link| keys.contains(link))
    }

    pub fn names(&self, lower_name: &str) -> bool {
        crate::matching::names_lower_word(&self.lower, lower_name)
    }

    pub(crate) fn lower(&self) -> &str {
        &self.lower
    }

    pub(crate) fn links(&self) -> &[String] {
        &self.links
    }

    pub fn link_targets(&self) -> &[String] {
        &self.targets
    }

    pub fn resolved_targets<'a>(
        &'a self,
        index: &'a crate::lookup::ContentIndex,
        from: Option<&'a crate::lookup::NoteFile>,
    ) -> impl Iterator<Item = usize> + 'a {
        let wiki = self.targets.iter();
        let wiki = wiki.filter_map(move |target| by_name(index, target, from));
        let paths = self.markdown_paths.iter();
        wiki.chain(paths.filter_map(move |path| by_path(index, path, from)))
    }

    pub fn has_date(&self) -> bool {
        let words: Vec<&str> = self
            .lower
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .collect();
        words.windows(3).any(|w| {
            w[2] == "ago"
                && ["year", "month", "week", "day"].contains(&w[1].trim_end_matches('s'))
                && w[0].parse::<f64>().is_ok()
        })
    }

    pub fn sentences(&self, words: usize) -> Vec<String> {
        let mut found = Vec::new();
        let mut sentence = String::new();
        let mut chars = self.lower.chars().peekable();
        let mut close = |sentence: &mut String| {
            let plain: Vec<&str> = sentence.split_whitespace().collect();
            if plain.len() >= words {
                found.push(plain.join(" "));
            }
            sentence.clear();
        };
        while let Some(c) = chars.next() {
            if matches!(c, '.' | '?' | '!') && chars.peek().is_none_or(|next| next.is_whitespace())
            {
                close(&mut sentence);
            } else if c.is_alphanumeric() || c.is_whitespace() {
                sentence.push(c);
            } else if matches!(c, '-' | '–' | '—' | '/') {
                sentence.push(' ');
            }
        }
        close(&mut sentence);
        found
    }

    pub fn in_log(&self) -> bool {
        self.log
    }

    pub fn words(&self) -> String {
        match &self.label {
            Some(label) if self.text.is_empty() => label.clone(),
            Some(label) => format!("{label}: {}", self.text),
            None => self.text.clone(),
        }
    }

    /// The words that a list shows for the line. A link can be an id, which says nothing: a line of
    /// only such links has the names of their notes.
    pub(crate) fn words_in(
        &self,
        index: &crate::lookup::ContentIndex,
        from: &crate::lookup::NoteFile,
    ) -> String {
        let words = self.words();
        if !words.is_empty() {
            return words;
        }
        let names = self.targets.iter().map(|target| {
            let note = by_name(index, target, Some(from));
            note.map_or_else(|| target.clone(), |at| index.shown_name(at))
        });
        names.collect::<Vec<_>>().join(", ")
    }

    pub fn search_excerpt(&self, terms: &[String]) -> Option<(String, super::Passage)> {
        let words = self.words();
        let at = crate::matching::first_found(&words, terms)?;
        let term = words[at.clone()].to_lowercase();
        let shown =
            crate::matching::cut_around(&words, at.start, crate::matching::MATCH_LINE_WIDTH);
        Some((shown, super::Passage::Excerpt(self.source, Some(term))))
    }

    pub fn snippet(&self, names: &[String], width: usize) -> String {
        let words = self.words();
        let names: Vec<String> = names
            .iter()
            .filter(|name| !name.is_empty())
            .cloned()
            .collect();
        let at = crate::matching::first_found(&words, &names).map_or(0, |found| found.start);
        crate::matching::cut_around(&words, at, width)
    }
}

fn bullet(line: &str) -> Option<&str> {
    let markers = ["- ", "* ", "+ "];
    markers.iter().find_map(|marker| line.strip_prefix(marker))
}

fn list_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if let Some(rest) = bullet(trimmed) {
        return Some(rest);
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 10 {
        let rest = &trimmed[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(rest);
        }
    }
    None
}

fn past_quotes(line: &str) -> &str {
    let mut text = line.trim_start();
    while let Some(rest) = text.strip_prefix('>') {
        text = rest.trim_start();
    }
    text
}

/// Where the words of a list item start.
pub(super) fn item_words(line: &str) -> Option<usize> {
    list_marker(past_quotes(line)).map(|rest| line.len() - rest.len())
}

fn separator_row(line: &str) -> bool {
    line.contains('-')
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

/// The words of a link in either form. An id with no name says nothing to the DM.
fn said(words: &str) -> &str {
    match uuid::Uuid::try_parse(words) {
        Ok(_) => "",
        Err(_) => words,
    }
}

fn link_words(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(close) = rest.find("](") {
        let (before, after) = (&rest[..close], &rest[close + 2..]);
        let open = before
            .rfind(['[', '\n'])
            .filter(|at| before[*at..].starts_with('['));
        if let Some(open) = open {
            let Some(end) = after.find(')') else { break };
            output.push_str(&before[..open]);
            output.push_str(said(&before[open + 1..]));
            rest = &after[end + 1..];
        } else {
            output.push_str(&rest[..close + 2]);
            rest = after;
        }
    }
    output.push_str(rest);
    output
}

pub(crate) fn plain(raw: &str) -> String {
    plain_named(raw, &HashMap::new())
}

fn plain_named(raw: &str, names: &HashMap<String, String>) -> String {
    let mut words = without_marks(raw, names);
    if let Some(at) = block_id_start(&words) {
        words.truncate(at);
    }
    words.trim_end().to_owned()
}

fn without_marks(raw: &str, names: &HashMap<String, String>) -> String {
    let text = written::shown(raw);
    let mut linked = String::with_capacity(text.len());
    let mut copied = 0;
    for (range, embed, target, words) in each_link(&text) {
        linked.push_str(&text[copied..range.start]);
        copied = range.end;
        if !embed {
            linked.push_str(said(
                &words.unwrap_or_else(|| super::link_words(&target, names)),
            ));
        }
    }
    linked.push_str(&text[copied..]);
    let text = link_words(&linked);
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::with_capacity(text.len());
    for (at, &c) in chars.iter().enumerate() {
        let edge = |other: Option<&char>| other.is_none_or(|c| !c.is_alphanumeric());
        match c {
            '*' | '`' => {}
            '\\' if chars
                .get(at + 1)
                .is_some_and(|next| !next.is_alphanumeric()) => {}
            '_' if edge(at.checked_sub(1).and_then(|before| chars.get(before)))
                || edge(chars.get(at + 1)) => {}
            _ => output.push(c),
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn row_words(raw: &str, names: &HashMap<String, String>) -> String {
    let cells = raw.replace("\\|", "\u{1}");
    cells
        .trim_matches('|')
        .split('|')
        // An id ends a line, and a bar ends a cell: `^2` in a cell is words.
        .map(|cell| without_marks(&cell.replace('\u{1}', "|"), names))
        .filter(|cell| !cell.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The words of each line without its marks, as [`lines`] reads them. Each line keeps its place in
/// the note, and the number at its start: `1345. The siege` can be a year.
pub(crate) fn plain_lines(body: &str) -> String {
    let (visible, code) = (visible(body), Fenced::of(body));
    let words = visible.lines().map(|line| {
        let text = past_quotes(line);
        if code.holds(text.as_ptr() as usize - visible.as_ptr() as usize) {
            return plain(line);
        }
        if text.starts_with('|') {
            return match separator_row(text) {
                true => String::new(),
                false => row_words(text.trim_end(), &HashMap::new()),
            };
        }
        let item =
            |rest: &str| plain(task_prefix(rest.trim_start()).map_or(rest, |(_, rest)| rest));
        let heading = heading_of(text).map(|(_, words)| plain(words));
        heading
            .or_else(|| bullet(text).map(item))
            .unwrap_or_else(|| plain(text))
    });
    words.collect::<Vec<_>>().join("\n")
}

fn split_label(raw: &str) -> (Option<String>, &str) {
    let Some(rest) = raw.trim_start().strip_prefix("**") else {
        return (None, raw);
    };
    let Some(end) = rest.find("**") else {
        return (None, raw);
    };
    let (inside, after) = (&rest[..end], &rest[end + 2..]);
    let (label, after) = if let Some(label) = inside.strip_suffix(':') {
        (label, after)
    } else if let Some(after) = after.strip_prefix(':') {
        (inside, after)
    } else {
        return (None, raw);
    };
    let label = plain(label);
    if label.is_empty() || label.len() > 60 {
        return (None, raw);
    }
    (Some(label), after)
}

fn bare(raw: &str) -> bool {
    let text = written::shown(raw);
    let links = each_link(&text);
    if links.is_empty() {
        return false;
    }
    let mut rest = String::new();
    let mut copied = 0;
    for (range, ..) in links {
        rest.push_str(&text[copied..range.start]);
        rest.push(' ');
        copied = range.end;
    }
    rest.push_str(&text[copied..]);
    rest.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| {
            ["see", "also", "and", "or", "the"]
                .iter()
                .any(|filler| word.eq_ignore_ascii_case(filler))
        })
}

fn task_prefix(words: &str) -> Option<(bool, &str)> {
    for (mark, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
        if let Some(rest) = words.strip_prefix(mark) {
            return Some((done, rest));
        }
    }
    None
}

fn line(
    kind: Kind,
    source: SourceLine,
    heading: &Option<String>,
    log: bool,
    raw: &str,
    names: &HashMap<String, String>,
) -> Option<Line> {
    let mut raw = raw.trim();
    let mut task = None;
    if kind == Kind::Item
        && let Some((done, rest)) = task_prefix(raw)
    {
        task = Some(done);
        raw = rest;
    }
    let (label, rest) = if kind == Kind::Row {
        (None, raw)
    } else {
        split_label(raw)
    };
    let text = if kind == Kind::Row {
        row_words(raw, names)
    } else {
        plain_named(rest, names)
    };
    let mut links = Vec::new();
    let mut targets = Vec::new();
    for (_, embed, target) in super::visible_links(raw) {
        let name = target.split('#').next().unwrap_or("").trim();
        let name = name.strip_suffix(".md").unwrap_or(name);
        if !name.is_empty() {
            links.push(name.to_lowercase());
            if !embed {
                targets.push(target);
            }
        }
    }
    // A link can be an id, which has no words to show.
    if text.is_empty() && label.is_none() && targets.is_empty() {
        return None;
    }
    let lower = match &label {
        Some(label) => format!("{label}: {text}").to_lowercase(),
        None => text.to_lowercase(),
    };
    Some(Line {
        kind,
        source,
        heading: heading.clone(),
        bare: kind == Kind::Heading || bare(raw),
        label,
        text,
        lower,
        links,
        targets,
        markdown_paths: Box::default(),
        task,
        open_box: None,
        reminder: None,
        log,
    })
}

/// The same text with spaces in place of its comments: each line keeps its number.
pub(crate) fn visible(body: &str) -> std::borrow::Cow<'_, str> {
    let comments = crate::note_editor::comments::comments(body);
    if comments.is_empty() {
        return body.into();
    }
    let mut bytes = body.as_bytes().to_vec();
    for range in comments {
        for byte in &mut bytes[range] {
            if !matches!(*byte, b'\r' | b'\n') {
                *byte = b' ';
            }
        }
    }
    String::from_utf8(bytes)
        .expect("comments cover whole characters")
        .into()
}

pub fn lines(body: &str, title: &str, names: &HashMap<String, String>) -> Vec<Line> {
    type Open = Option<(Kind, String, Option<(usize, String)>, usize, usize)>;
    type Section = (Option<String>, Option<usize>, Vec<(usize, String)>);
    let editor = super::edit::editor_body(body, title);
    let head = body.len() - editor.len();
    let prefix = body[..head].lines().count();
    let offsets: Vec<_> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let passage = |first: usize, last: usize| {
        let start = offsets[first];
        let end = offsets.get(last + 1).map_or(body.len(), |at| at - 1);
        let stamp = crate::lookup::text_hash(&body[start..end]);
        SourceLine {
            number: first.saturating_sub(prefix),
            start: start.saturating_sub(head),
            end: end.saturating_sub(head),
            stamp,
            original_stamp: stamp,
        }
    };
    let close = |found: &mut Vec<Line>,
                 open: &mut Open,
                 (heading, log, above): &Section,
                 names: &HashMap<String, String>| {
        if let Some((kind, raw, first, start, last)) = open.take() {
            found.extend(
                line(
                    kind,
                    passage(start, last),
                    heading,
                    log.is_some(),
                    &raw,
                    names,
                )
                .map(|mut line| {
                    if line.task.is_some() || super::checks::asks(&line) {
                        let under = above.iter().map(|(_, words)| words.clone()).collect();
                        line.open_box = first.map(|(at, words)| {
                            let which = (0, 0);
                            Box::new((
                                at,
                                Task {
                                    words,
                                    under,
                                    which,
                                },
                            ))
                        });
                    } else {
                        line.reminder = first.map(|(_, raw)| raw.into_boxed_str());
                    }
                    line
                }),
            );
        }
    };
    let mut found = Vec::new();
    let mut heading: Section = (None, None, Vec::new());
    let mut open: Open = None;
    let code = Fenced::of(body);
    let mut header_row = false;
    let visible = visible(body);
    for (number, (source, shown)) in body.lines().zip(visible.lines()).enumerate() {
        let text = past_quotes(shown);
        if code.holds(offsets[number] + shown.len() - text.len()) {
            close(&mut found, &mut open, &heading, names);
            continue;
        }
        if text.is_empty() || text.starts_with("[!") {
            close(&mut found, &mut open, &heading, names);
            header_row = false;
            continue;
        }
        if let Some((level, words)) = heading_of(text) {
            close(&mut found, &mut open, &heading, names);
            let name = plain(words);
            let is_title = name.eq_ignore_ascii_case(title.trim())
                || (level == 1 && found.is_empty() && heading.0.is_none());
            if heading.1.is_some_and(|log| level <= log) {
                heading.1 = None;
            }
            if name.eq_ignore_ascii_case(LOG) {
                heading.1 = Some(level);
            }
            heading.0 = (!is_title).then_some(name);
            heading.2.retain(|(above, _)| *above < level);
            heading
                .2
                .extend(heading.0.clone().map(|name| (level, name)));
            if heading.0.is_some() {
                found.extend(line(
                    Kind::Heading,
                    passage(number, number),
                    &heading.0,
                    heading.1.is_some(),
                    words,
                    names,
                ));
            }
            header_row = false;
            continue;
        }
        if text.starts_with('|') {
            close(&mut found, &mut open, &heading, names);
            if separator_row(text) {
                if header_row {
                    found.pop();
                }
                header_row = false;
            } else {
                let before = found.len();
                found.extend(line(
                    Kind::Row,
                    passage(number, number),
                    &heading.0,
                    heading.1.is_some(),
                    text,
                    names,
                ));
                header_row = found.len() > before;
            }
            continue;
        }
        header_row = false;
        if let Some(rest) = list_marker(text) {
            close(&mut found, &mut open, &heading, names);
            let question = match task_prefix(rest.trim_start()) {
                Some(_) => source.find('[') == shown.find('['),
                // A comment before the marker became spaces.
                None => {
                    source.trim_start().len() == shown.trim_start().len()
                        && super::checks::under_questions(heading.0.as_deref())
                }
            };
            let reminder = source.starts_with("- [[")
                && heading
                    .0
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Reminders"));
            let first = (question || reminder).then(|| (number, source.to_owned()));
            open = Some((Kind::Item, rest.to_owned(), first, number, number));
            continue;
        }
        match &mut open {
            Some((_, raw, first, _, last)) => {
                *last = number;
                raw.push(' ');
                raw.push_str(text);
                if let Some((_, question)) = first {
                    question.push('\n');
                    question.push_str(source);
                }
            }
            None => open = Some((Kind::Paragraph, text.to_owned(), None, number, number)),
        }
    }
    close(&mut found, &mut open, &heading, names);
    let mut equal = HashMap::<Task, Vec<&mut Task>>::new();
    for (_, task) in found
        .iter_mut()
        .filter_map(|line| line.open_box.as_deref_mut())
    {
        equal.entry(task.clone()).or_default().push(task);
    }
    for tasks in equal.into_values() {
        let of = tasks.len();
        for (nth, task) in tasks.into_iter().enumerate() {
            task.which = (nth, of);
        }
    }
    if editor.contains("](") || editor.contains("]:") {
        let mut links = super::checks::markdown_paths(editor).peekable();
        for line in &mut found {
            let source = line.source;
            line.markdown_paths = std::iter::from_fn(|| links.next_if(|(at, _)| *at < source.end))
                .filter_map(|(at, path)| (at >= source.start).then_some(path))
                .collect();
        }
    }
    found
}

pub(super) fn log_range(file: &str) -> Option<std::ops::Range<usize>> {
    let mut log = None;
    let mut end = file.len();
    let (front, body) = crate::session_notes::split_note(file).unwrap_or(("", file));
    let mut at = front.len();
    let (visible, code) = (visible(body), Fenced::of(body));
    for line in visible.split_inclusive('\n') {
        let text = line.trim();
        let lead = line.len() - line.trim_start().len();
        if !code.holds(at - front.len() + lead)
            && let Some((level, heading)) = heading_of(text)
        {
            if log.is_some_and(|(log, _)| level <= log) && end == file.len() {
                end = at;
            }
            if plain(heading).eq_ignore_ascii_case(LOG) {
                log = Some((level, at + line.len()));
                end = file.len();
            }
        }
        at += line.len();
    }
    log.map(|(_, start)| start..end)
}

pub fn add_log(file: &str, words: &str) -> Result<String, String> {
    let file = &*splat_content::normalise_line_endings(file);
    let entry = format!("- {words}\n");
    let log = log_range(file);
    let at = log.as_ref().map_or(file.len(), |range| range.end);
    if file.contains("%%") {
        let body = crate::session_notes::split_note(file).map_or(file, |(_, body)| body);
        let offset = at - (file.len() - body.len());
        if crate::note_editor::comments::Commented::of(&format!("{body}\n")).holds(offset) {
            return Err("Close the unfinished comment with %% before adding to the Log.".into());
        }
    }
    Ok(match log {
        Some(std::ops::Range { end, .. }) => {
            let kept = file[..end].trim_end();
            let rest = &file[end..];
            let gap = if kept
                .lines()
                .last()
                .is_some_and(|l| heading_of(l.trim()).is_some())
            {
                "\n\n"
            } else {
                "\n"
            };
            let separator = if rest.is_empty() { "" } else { "\n" };
            format!("{kept}{gap}{entry}{separator}{rest}")
        }
        None => {
            let kept = file.trim_end();
            format!("{kept}\n\n## {LOG}\n\n{entry}")
        }
    })
}

pub fn summary(lines: &[Line]) -> &str {
    lines
        .iter()
        .find(|line| line.kind != Kind::Heading && !line.words().is_empty())
        .filter(|line| line.kind == Kind::Paragraph && line.heading.is_none())
        .map_or("", |line| line.text.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(body: &str, title: &str) -> Vec<Line> {
        super::lines(body, title, &HashMap::new())
    }

    const ZAREL: &str = "\n# Zarel Second\n\nTiefling. The Games-Master, who runs the race for the [[Arena Guild]].\n\n- **Look:** Gilded [[Horn Rings|horn rings]], loud and new. A [[Verrash Gunworks|Verrash]] pistol.\n- **Says:** \"Filed!\"\n\n## Ties\n\n| Team | Sponsor |\n|---|---|\n| [[The Ledger\\|the Ledger]] | Merchant bank |\n\n```yaml\nlook: [[Horn Rings]]\n```\n\nSee [[Tournament]] and [[Undercroft]].\n\n## Log\n\n- [[Session 1]], Day 1: Met the party. ^w-1a2b\n- [ ] Does Zarel know about the _fix_? %% splat id=1 %%\n";

    #[test]
    fn a_note_reads_as_lines_with_their_headings_labels_and_links() {
        let found = lines(ZAREL, "Zarel Second");
        let words: Vec<_> = found.iter().map(Line::words).collect();
        assert_eq!(
            words,
            [
                "Tiefling. The Games-Master, who runs the race for the Arena Guild.",
                "Look: Gilded horn rings, loud and new. A Verrash pistol.",
                "Says: \"Filed!\"",
                "Ties",
                "the Ledger · Merchant bank",
                "See Tournament and Undercroft.",
                "Log",
                "Session 1, Day 1: Met the party.",
                "Does Zarel know about the fix?",
            ]
        );
        assert_eq!(summary(&found), words[0]);
        let look = &found[1];
        assert_eq!(look.label.as_deref(), Some("Look"));
        assert!(look.links_to(&["horn rings".into()]));
        assert!(look.names("verrash"));
        assert!(!look.names("verr"));
        assert_eq!(found[4].kind, Kind::Row);
        assert_eq!(found[4].heading.as_deref(), Some("Ties"));
        assert!(found[4].links_to(&["the ledger".into()]));
        assert!(found[5].bare && found[3].bare && !found[1].bare);
        assert!(found[7].in_log() && !found[5].in_log());
        assert_eq!(found[8].task, Some(false));
        assert_eq!(found[7].task, None);
        let (at, task) = *found[8].open_box.clone().expect("the open question's box");
        let (line, under) = (task.words, task.under);
        assert_eq!((under, task.which), (vec!["Log".to_owned()], (0, 1)));
        assert_eq!(ZAREL.lines().nth(at), Some(line.as_str()));
        assert!(line.starts_with("- [ ] Does Zarel know"));
        assert_eq!(found[7].open_box, None);
        assert_eq!(found[5].link_targets(), ["Tournament", "Undercroft"]);
        let (_, editor) = crate::world::edit::split_text(ZAREL, "Zarel Second").unwrap();
        let snapshot = crate::note_draft::NoteBody::new(editor).snapshot();
        let (_, marked) = look.search_excerpt(&["horn rings".into()]).unwrap();
        assert_eq!(
            &editor[marked.range(&snapshot).unwrap()],
            "horn rings",
            "mark the visible link label, not its hidden destination"
        );
        let task = found[8].source;
        assert_eq!(&editor[task.range(editor).unwrap()], line);
        assert!(task.range(&editor.replace("fix", "fog")).is_none());
        let repeated = "## Quay\n\nA bell rings.\n\n## Ford\n\nA bell rings.\n";
        let second = lines(repeated, "Road").last().unwrap().source;
        let span = second.range(repeated).unwrap();
        assert_eq!(span.start, repeated.rfind("A bell rings.").unwrap());
        assert_eq!(second.number, 6);
        assert_eq!(&repeated[span], "A bell rings.");
        let examples = lines("Ask [[Ira]] %% [[Spy]] %% or `[[Esen]]`.", "");
        assert_eq!(
            examples[0].link_targets(),
            ["Ira"],
            "only visible links connect notes"
        );
        let id = "00000000-0000-0000-0000-000000000007";
        let only = lines(&format!("[[{id}]]\n\nA smith.\n\n- [ ] [[{id}]]"), "");
        for line in [&only[0], &only[2]] {
            assert_eq!(line.link_targets(), [id], "a link with no words");
        }
        assert_eq!(summary(&only), "A smith.");
        assert_eq!(plain_lines("| 3 | x ^2 |\nRain. ^r-1"), "3 · x ^2\nRain.");
        assert_eq!(plain_lines("## Song in C#\n## Rain ##"), "Song in C#\nRain");
        let task = "- [ ] Ask [[Ira]]. %% keep me %%";
        let body = format!("%% Private\n\n- [ ] Ask [[Spy]].\n\n## Log\n%%\n\n{task}\n");
        let visible = lines(&body, "");
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].link_targets(), ["Ira"]);
        assert!(!visible[0].in_log());
        let (at, found) = visible[0].open_box.as_deref().unwrap();
        assert_eq!((*at, &*found.words), (7, task));
        let names = HashMap::from([("session 1".to_owned(), "Session 1: The Crossing".to_owned())]);
        let named = super::lines(ZAREL, "Zarel Second", &names);
        assert_eq!(
            named[7].words(),
            "Session 1: The Crossing, Day 1: Met the party."
        );
        assert!(named[7].links_to(&["session 1".into()]));
        assert_eq!(named[1].words(), words[1]);
        // A session's lines have their places in the text that the reader shows.
        let note = crate::world::PlainNote {
            path: "Sessions/Ferry.md".into(),
            name: "Ferry".into(),
            role: crate::world::Role::Session,
            body: "# Ferry\n\nRain all day,\nand fog.\n\n- [[Session 1]] closed\n  at dusk.\n- Bells.\n"
                .into(),
            source_text: 0,
            session_front: None,
            session_links: None,
            properties: None,
        };
        let (body, lines) = indexed_note(&note, &Default::default(), &names);
        let places = lines
            .iter()
            .map(|line| &body[line.source.range(&body).unwrap()]);
        let places: Vec<_> = places.map(|words| words.split(' ').next_back()).collect();
        assert_eq!(places, ["fog.", "dusk.", "Bells."].map(Some), "{body}");
    }

    #[test]
    fn the_first_heading_is_the_title_and_a_log_keeps_its_own_headings() {
        let found = lines(
            "# Kabrigar, the Coal City\n\nThe capital of Kaun.\n\n## **Log**\n\n### Day 2\n\n- Burned.\n\n## Notes\n\n- Cold.\n",
            "Kabrigar",
        );
        assert_eq!(summary(&found), "The capital of Kaun.");
        let logged: Vec<_> = found
            .iter()
            .filter(|line| line.in_log())
            .map(Line::words)
            .collect();
        assert_eq!(logged, ["Log", "Day 2", "Burned."]);
        let file = "---\n# a comment\n---\n# Hob\n\n## **Log**\n\n### Day 2\n\n- Burned.\n\n## Notes\n\n- Cold.\n";
        assert_eq!(
            add_log(file, "Rebuilt.").unwrap(),
            "---\n# a comment\n---\n# Hob\n\n## **Log**\n\n### Day 2\n\n- Burned.\n- Rebuilt.\n\n## Notes\n\n- Cold.\n"
        );
        let hidden = "# Hob\n\n%% Previous notes\n## Log\n- Private.\n%%\n";
        assert_eq!(
            add_log(hidden, "Rebuilt.").unwrap(),
            format!("{hidden}\n## Log\n\n- Rebuilt.\n")
        );
    }

    #[test]
    fn a_line_knows_its_dates_and_its_long_sentences() {
        let found = lines(
            "About 90 years ago, Kaun won its revolt with Velash's money. Short one. It was 3 days long.\n\n- Verori settled Kabrigar for its coal and iron — losing it hurt!\n",
            "Note",
        );
        assert!(found[0].has_date() && !found[1].has_date());
        assert_eq!(
            found[0].sentences(8),
            ["about 90 years ago kaun won its revolt with velashs money"]
        );
        assert_eq!(
            found[1].sentences(8),
            ["verori settled kabrigar for its coal and iron losing it hurt"]
        );
    }

    #[test]
    fn a_log_line_goes_at_the_end_of_the_log_and_makes_one_when_needed() {
        let made = add_log(
            "---\na: 1\n---\n\n# Hob\n\nGoblin.\n",
            "[[Session 1]], Day 1: Status alive → dead.",
        )
        .unwrap();
        assert_eq!(
            made,
            "---\na: 1\n---\n\n# Hob\n\nGoblin.\n\n## Log\n\n- [[Session 1]], Day 1: Status alive → dead.\n"
        );
        let second = add_log(&made, "[[Session 2]]: Status dead → risen.").unwrap();
        assert!(
            second.ends_with("dead.\n- [[Session 2]]: Status dead → risen.\n"),
            "{second}"
        );
        let middle = "# Hob\n\n## Log\n\n- One.\n\n```\n## Log\n```\n\n## Notes\n\nKeep.\n";
        assert_eq!(
            add_log(middle, "Two.").unwrap(),
            "# Hob\n\n## Log\n\n- One.\n\n```\n## Log\n```\n- Two.\n\n## Notes\n\nKeep.\n"
        );
        let found = lines(&second, "Hob");
        assert!(
            found
                .iter()
                .filter(|line| line.in_log() && !line.bare)
                .count()
                == 2
        );
        assert_eq!(
            add_log("# Hob\r\n", "One.").unwrap(),
            "# Hob\n\n## Log\n\n- One.\n"
        );
    }

    #[test]
    fn a_note_that_starts_with_a_list_has_no_summary() {
        assert_eq!(summary(&lines("# Hob\n\n- **Look:** A hat.\n", "Hob")), "");
        assert_eq!(summary(&lines("## People\n\nNot a summary.\n", "Hob")), "");
        assert_eq!(
            summary(&lines("Goblin.\nThe oldest.\n", "Hob")),
            "Goblin. The oldest."
        );
    }

    #[test]
    fn a_long_line_shows_the_words_around_the_name() {
        let text = format!(
            "{} Verori fired on the miners. {}",
            "word ".repeat(60),
            "end ".repeat(60)
        );
        let found = lines(&text, "Note");
        let shown = found[0].snippet(&["verori".into()], 80);
        assert!(shown.contains("Verori fired"), "{shown}");
        assert!(shown.starts_with('…') && shown.ends_with('…'));
        assert!(shown.chars().count() <= 82);
        assert_eq!(lines("Short.", "Note")[0].snippet(&[], 80), "Short.");
    }
}
