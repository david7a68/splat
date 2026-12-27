//! The one writer of YAML. A block that the DM can edit goes through `edit`, which keeps each comment.
use super::{Mapping, Value, links::with_edits};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;

/// The YAML of a value: for new text or for the screen. Over a block of a file it would take the
/// DM's comments: `edit` does that.
#[allow(clippy::disallowed_methods, reason = "the one place that makes YAML")]
pub fn words(value: &(impl serde::Serialize + ?Sized)) -> Result<String, String> {
    serde_yaml_ng::to_string(value).map_err(|error| error.to_string())
}

fn read(yaml: &str) -> Option<Value> {
    serde_yaml_ng::from_str(yaml).ok()
}

/// Where each comment of some YAML is, to the end of its line: one letter more after its `#`
/// changes no value.
pub fn comments(yaml: &str) -> Vec<Range<usize>> {
    match yaml.contains('#') {
        true => read(yaml).map_or_else(Vec::new, |value| comments_of(yaml, &value)),
        false => Vec::new(),
    }
}

/// How many of the lines of a property are its value: from its key to its last line that is not
/// blank and no comment. A line of its text can start with `#`.
pub fn value_lines(lines: &[&str]) -> usize {
    let marked = |line: &str| line.trim_start().starts_with('#');
    let block = lines.join("\n") + "\n";
    let value = lines.iter().any(|line| marked(line)).then(|| read(&block));
    let comments = value.flatten().map(|value| comments_of(&block, &value));
    let mut start = block.len();
    let last = lines.iter().rposition(|line| {
        start -= line.len() + 1;
        let at = start + line.len() - line.trim_start().len();
        let none = |comments: &Vec<Range<usize>>| comments.iter().all(|own| own.start != at);
        !line.trim().is_empty() && (!marked(line) || comments.as_ref().is_some_and(none))
    });
    last.map_or(0, |last| last + 1)
}

fn comments_of(yaml: &str, value: &Value) -> Vec<Range<usize>> {
    // Splat's own form has no comment.
    if words(value).is_ok_and(|own| own == yaml) {
        return Vec::new();
    }
    let starts = |at: &usize| {
        let before = yaml[..*at].chars().next_back();
        !before.is_some_and(|before| before.is_alphanumeric() || before == '#')
    };
    let marks: Vec<usize> = yaml.match_indices('#').map(|(at, _)| at).collect();
    let marks: Vec<usize> = marks.into_iter().filter(starts).collect();
    // Each mark gets its number. The numbers that come back in the value are no comments.
    let mut tag = "#x".to_owned();
    while yaml.contains(&tag) {
        tag.push('x');
    }
    let numbered = |of: &[usize]| {
        let marks = of.iter().enumerate();
        let edits = marks.map(|(number, &at)| (at..at + 1, format!("{tag}{number}y")));
        with_edits(yaml, &edits.collect::<Vec<_>>())
    };
    let mut inside = HashSet::new();
    if let Some(value) = read(&numbered(&marks)) {
        numbers_in(&value, &tag, &mut inside);
    }
    let own: Vec<usize> = (0..marks.len()).filter(|n| !inside.contains(n)).collect();
    let mut own: Vec<usize> = own.into_iter().map(|number| marks[number]).collect();
    let same = |of: &[usize]| read(&numbered(of)).as_ref() == Some(value);
    if !same(&own) {
        own = marks.into_iter().filter(|at| same(&[*at])).collect();
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    for at in own {
        if found.last().is_none_or(|last| at >= last.end) {
            let end = yaml[at..].find('\n').map_or(yaml.len(), |len| at + len);
            found.push(at..end);
        }
    }
    found
}

fn numbers_in(value: &Value, tag: &str, found: &mut HashSet<usize>) {
    match value {
        Value::String(words) => {
            let marks = words.split(tag).skip(1);
            found.extend(marks.filter_map(|mark| mark.split_once('y')?.0.parse::<usize>().ok()));
        }
        Value::Sequence(rows) => rows.iter().for_each(|row| numbers_in(row, tag, found)),
        Value::Mapping(map) => map.iter().for_each(|(key, value)| {
            numbers_in(key, tag, found);
            numbers_in(value, tag, found);
        }),
        Value::Tagged(tagged) => numbers_in(&tagged.value, tag, found),
        _ => {}
    }
}

fn hashes(words: &str) -> usize {
    words.matches('#').count()
}

fn hashes_in(value: &Value) -> usize {
    match value {
        Value::String(words) => hashes(words),
        Value::Sequence(rows) => rows.iter().map(hashes_in).sum(),
        Value::Mapping(map) => map.iter().map(|(k, v)| hashes_in(k) + hashes_in(v)).sum(),
        Value::Tagged(tagged) => hashes_in(&tagged.value),
        _ => 0,
    }
}

/// The words of each comment, in one order, and the count of `#` that are in no value and in no
/// comment. A change of a block keeps both.
#[derive(PartialEq)]
struct Marks<'a>(Vec<&'a str>, isize);

fn marks<'a>(yaml: &'a str, value: &Value, comments: &[Range<usize>]) -> Marks<'a> {
    let own = comments.iter().map(|at| yaml[at.clone()].trim_end());
    let mut own: Vec<&str> = own.collect();
    own.sort_unstable();
    let known = own.iter().map(|words| hashes(words)).sum::<usize>() + hashes_in(value);
    Marks(own, hashes(yaml) as isize - known as isize)
}

fn refused(what: &str, comment: &str, way: &str) -> String {
    let comment =
        super::formats::quoted_short(comment).unwrap_or_else(|| super::formats::quoted(comment));
    format!("{what} has a comment that Splat cannot keep: {comment}. {way} The file is unchanged.")
}

const BY_HAND: &str = "Make this change in the file.";

/// The last check of a change of some YAML: `after` has each comment of `before`.
pub fn kept(what: &str, before: &str, after: &str) -> Result<(), String> {
    if !before.contains('#') {
        return Ok(());
    }
    let marks = |yaml| read(yaml).map(|value| marks(yaml, &value, &comments_of(yaml, &value)));
    if marks(before).is_some_and(|had| marks(after) == Some(had)) {
        return Ok(());
    }
    let own = |line: &&str| line.contains('#') && !after.lines().any(|kept| kept == *line);
    let any = |line: &&str| line.contains('#');
    let lost = before.lines().find(own).or(before.lines().find(any));
    let lost = lost.and_then(|line| Some(&line[line.find('#')?..]));
    Err(refused(what, lost.unwrap_or_default().trim_end(), BY_HAND))
}

/// A line of a changed block: one of the old lines, or a new one.
#[derive(Clone, Debug)]
pub enum Line {
    Kept(usize),
    New(String),
}

enum Stop {
    /// The line with the comment that has no place in the new value.
    Comment(usize),
    /// The block has a form that is not walked entry by entry.
    Form,
}
type Step = Result<(), Stop>;

/// The lines of `old` with the value `new`, for a block that has a comment: only the lines of a
/// value that changes are written again. `None` when the block has no comment and the caller can
/// write all of it. A new value of null leaves only the comments. `what` names the block when a
/// comment has no place, and then nothing is written.
pub fn edit(what: &str, old: &str, new: &Value) -> Result<Option<Vec<Line>>, String> {
    // A payload holds independent properties. Keep their lines even without comments.
    let payload = what == super::formats::PAYLOAD;
    if !payload && !old.contains('#') {
        return Ok(None);
    }
    let value = read(old);
    let lines: Vec<&str> = old.lines().collect();
    let same: Vec<Line> = (0..lines.len()).map(Line::Kept).collect();
    if read(&text(old, &same)).as_ref() == Some(new) {
        return Ok(Some(same));
    }
    let known = value.map(|value| {
        let comments = comments_of(old, &value);
        let had = marks(old, &value, &comments);
        (value, comments, had)
    });
    let Some((value, comments, had)) = known.filter(|(.., had)| had.1 == 0) else {
        let hash = old.find('#').map_or("", |at| &old[at..]);
        let hash = hash.lines().next().unwrap_or_default();
        return Err(refused(what, hash.trim_end(), BY_HAND));
    };
    if !payload && comments.is_empty() {
        return Ok(None);
    }
    let mut starts = Vec::with_capacity(lines.len());
    for line in &lines {
        starts.push(line.as_ptr() as usize - old.as_ptr() as usize);
    }
    let mut beside = vec![None; lines.len()];
    for at in &comments {
        let line = starts.partition_point(|start| *start <= at.start) - 1;
        beside[line] = Some(at.start - starts[line]);
    }
    let whole = |out: &[Line]| {
        let after = text(old, out);
        read(&after).is_some_and(|value| {
            value == *new && marks(&after, &value, &comments_of(&after, &value)) == had
        })
    };
    let block = || Block {
        lines: &lines,
        beside: &beside,
        out: Vec::new(),
    };
    let mut merged = block();
    let step = merged.root(&value, new);
    if step.is_ok() && whole(&merged.out) {
        return Ok(Some(merged.out));
    }
    if comments.is_empty() {
        return Ok(None);
    }
    // The whole block again, with the comments that have a line of their own below it.
    let mut again = block();
    let step = match step {
        Err(Stop::Comment(at)) => Err(Stop::Comment(at)),
        _ => again.whole(new),
    };
    match step {
        Ok(()) if whole(&again.out) => Ok(Some(again.out)),
        Err(Stop::Comment(at)) => {
            let comment = &lines[at][beside[at].unwrap_or(0)..];
            let way = "Put the comment on a line of its own, then try again.";
            Err(refused(what, comment.trim_end(), way))
        }
        _ => Err(refused(what, old[comments[0].clone()].trim_end(), BY_HAND)),
    }
}

/// The text of a changed block of `old`.
pub fn text(old: &str, lines: &[Line]) -> String {
    let old: Vec<&str> = old.lines().collect();
    let line = |line: &Line| match line {
        Line::Kept(at) => format!("{}\n", old[*at]),
        Line::New(words) => format!("{words}\n"),
    };
    lines.iter().map(line).collect()
}

struct Block<'a> {
    lines: &'a [&'a str],
    /// The column of the comment on each line.
    beside: &'a [Option<usize>],
    out: Vec<Line>,
}

fn filled(value: &Value) -> bool {
    match value {
        Value::Mapping(map) => !map.is_empty(),
        Value::Sequence(rows) => !rows.is_empty(),
        _ => false,
    }
}

fn one(key: &Value, value: &Value) -> Value {
    Value::Mapping([(key.clone(), value.clone())].into_iter().collect())
}

impl Block<'_> {
    /// The words of a line before its comment.
    fn before(&self, at: usize) -> &str {
        &self.lines[at][..self.beside[at].unwrap_or(self.lines[at].len())]
    }

    /// A blank line, or a comment on a line of its own.
    fn free(&self, at: usize) -> bool {
        self.before(at).trim().is_empty()
    }

    fn indent(&self, at: usize) -> usize {
        let line = self.lines[at];
        line.len() - line.trim_start_matches(' ').len()
    }

    /// The range without the free lines at its end.
    fn own(&self, range: Range<usize>) -> Range<usize> {
        let last = range.clone().rev().find(|at| !self.free(*at));
        range.start..last.map_or(range.start, |last| last + 1)
    }

    fn keep(&mut self, range: Range<usize>) {
        self.out.extend(range.map(Line::Kept));
    }

    /// The lines of a value that goes. A comment on a line of its own stays.
    fn left(&self, range: Range<usize>) -> Result<Vec<usize>, Stop> {
        let mut stay = Vec::new();
        for at in range {
            match self.beside[at] {
                Some(_) if self.free(at) => stay.push(at),
                Some(_) => return Err(Stop::Comment(at)),
                None => {}
            }
        }
        Ok(stay)
    }

    fn add(&mut self, value: &Value, col: usize) -> Step {
        let words = words(value).map_err(|_| Stop::Form)?;
        let lines = words.lines().map(|line| match line {
            "" => Line::New(String::new()),
            line => Line::New(format!("{:col$}{line}", "")),
        });
        self.out.extend(lines);
        Ok(())
    }

    fn root(&mut self, old: &Value, new: &Value) -> Step {
        let range = 0..self.lines.len();
        let own = self.own(range.clone());
        let col = own.clone().find(|at| !self.free(*at));
        let col = col.map_or(0, |at| self.indent(at));
        self.nested(own.clone(), col, old, new)?;
        self.keep(own.end..range.end);
        Ok(())
    }

    fn whole(&mut self, new: &Value) -> Step {
        let range = 0..self.lines.len();
        let stay = self.left(range)?;
        if !new.is_null() {
            self.add(new, 0)?;
        }
        self.out.extend(stay.into_iter().map(Line::Kept));
        Ok(())
    }

    /// A mapping or a list with a line for each entry.
    fn nested(&mut self, range: Range<usize>, col: usize, old: &Value, new: &Value) -> Step {
        match (old, new) {
            (Value::Mapping(old), Value::Mapping(new)) if !old.is_empty() => {
                self.mapping(range, col, old, new)
            }
            (Value::Sequence(old), Value::Sequence(new)) if !old.is_empty() => {
                self.sequence(range, col, old, new)
            }
            _ => Err(Stop::Form),
        }
    }

    /// Where the value of `key` starts, when an entry with this key starts here.
    fn value_of(&self, at: usize, col: usize, key: &Value) -> Option<usize> {
        let line = self.before(at).get(col..)?;
        let ends = line.match_indices(':').map(|(end, _)| end);
        let mut ends = ends
            .filter(|end| line[end + 1..].is_empty() || line[end + 1..].starts_with([' ', '\t']));
        let same = |end: &usize| Some(line[..*end].trim_end()) == key.as_str();
        ends.find(|end| same(end) || read(&line[..*end]).as_ref() == Some(key))
            .map(|end| col + end + 1)
    }

    fn mapping(&mut self, range: Range<usize>, col: usize, old: &Mapping, new: &Mapping) -> Step {
        let first = range.clone().find(|at| !self.free(*at)).ok_or(Stop::Form)?;
        let mut entries = Vec::with_capacity(old.len());
        let mut at = first;
        for key in old.keys() {
            let found = (at..range.end).find_map(|at| {
                let here = at == first || !self.free(at) && self.indent(at) == col;
                Some((at, here.then(|| self.value_of(at, col, key))??))
            });
            let found = found.ok_or(Stop::Form)?;
            entries.push(found);
            at = found.0 + 1;
        }
        // An entry before the first key that was found, or between two, is one that was not read.
        if entries[0].0 != first {
            return Err(Stop::Form);
        }
        self.keep(range.start..first);
        let mut below = range.start..range.start;
        for (nth, ((key, was), &(at, start))) in old.iter().zip(&entries).enumerate() {
            self.keep(below);
            let next = entries.get(nth + 1).map_or(range.end, |(next, _)| *next);
            let own = self.own(at..next);
            match new.get(key) {
                Some(now) if now == was => self.keep(own.clone()),
                Some(now) => self.value(own.clone(), (col, start), was, now)?,
                None => {
                    let stay = self.left(own.clone())?;
                    self.out.extend(stay.into_iter().map(Line::Kept));
                }
            }
            below = own.end..next;
        }
        for (key, value) in new.iter().filter(|(key, _)| !old.contains_key(*key)) {
            self.add(&one(key, value), col)?;
        }
        self.keep(below);
        Ok(())
    }

    /// The value of a key: `start` is the column after its colon.
    fn value(
        &mut self,
        own: Range<usize>,
        (col, start): (usize, usize),
        was: &Value,
        now: &Value,
    ) -> Step {
        let below = own.start + 1..own.end;
        let child = below.clone().find(|at| !self.free(*at));
        if self.before(own.start)[start..].trim().is_empty()
            && let Some(child) = child
            && filled(now)
        {
            let (lines, col) = (self.out.len(), self.indent(child));
            self.keep(own.start..own.start + 1);
            match self.nested(below, col, was, now) {
                Err(Stop::Form) => self.out.truncate(lines),
                done => return done,
            }
        }
        let words = words(&one(&"k".into(), now)).map_err(|_| Stop::Form)?;
        self.replace(
            own,
            (col, start),
            words.strip_prefix("k:").ok_or(Stop::Form)?,
        )
    }

    /// New words for a value. A comment on its first line stays on that line.
    fn replace(&mut self, own: Range<usize>, (col, start): (usize, usize), words: &str) -> Step {
        let stay = self.left(own.start + 1..own.end)?;
        let (line, before) = (self.lines[own.start], self.before(own.start));
        let old = &before[start..];
        let pad = match old.trim().is_empty() {
            true => " ",
            false => &old[..old.len() - old.trim_start().len()],
        };
        let mut words = words.lines();
        let mut first = line[..start].to_owned();
        let now = words.next().unwrap_or_default().trim_start();
        if !now.is_empty() {
            first.push_str(pad);
            first.push_str(now);
        }
        if self.beside[own.start].is_some() {
            let gap = &line[before.trim_end().len()..];
            first.push_str(if gap.starts_with('#') { " " } else { "" });
            first.push_str(gap);
        }
        self.out.push(Line::New(first));
        let new = words.map(|line| match line {
            "" => Line::New(String::new()),
            line => Line::New(format!("{:col$}{line}", "")),
        });
        self.out.extend(new);
        self.out.extend(stay.into_iter().map(Line::Kept));
        Ok(())
    }

    fn sequence(&mut self, range: Range<usize>, col: usize, old: &[Value], new: &[Value]) -> Step {
        let row = |at: &usize| {
            let line = self.before(*at).get(col..).unwrap_or_default();
            !self.free(*at) && self.indent(*at) == col && (line == "-" || line.starts_with("- "))
        };
        let starts: Vec<usize> = range.clone().filter(row).collect();
        if starts.len() != old.len() || self.own(range.start..starts[0]).end != range.start {
            return Err(Stop::Form);
        }
        // The lines above a row go with it. Those of a row that goes stay above the next one.
        let mut above = vec![(range.start..starts[0]).collect::<Vec<_>>()];
        let mut rows = Vec::with_capacity(old.len());
        for (nth, start) in starts.iter().enumerate() {
            let next = starts.get(nth + 1).copied().unwrap_or(range.end);
            let own = self.own(*start..next);
            above.push((own.end..next).collect());
            rows.push(own);
        }
        let from = paired(old, new);
        let mut stays = vec![false; old.len()];
        from.iter().flatten().for_each(|at| stays[*at] = true);
        for at in (0..old.len()).filter(|at| !stays[*at]) {
            let mut lines = std::mem::take(&mut above[at]);
            lines.extend(self.left(rows[at].clone())?);
            above[at + 1].splice(0..0, lines);
        }
        for (now, from) in new.iter().zip(from) {
            let Some(from) = from else {
                self.add(&Value::Sequence(vec![now.clone()]), col)?;
                continue;
            };
            let lines = std::mem::take(&mut above[from]);
            self.out.extend(lines.into_iter().map(Line::Kept));
            let own = rows[from].clone();
            if old[from] == *now {
                self.keep(own);
                continue;
            }
            let line = &self.before(own.start)[col + 1..];
            let inner = col + 1 + line.len() - line.trim_start_matches(' ').len();
            let length = self.out.len();
            match self.nested(own.clone(), inner, &old[from], now) {
                Err(Stop::Form) => {
                    self.out.truncate(length);
                    let words = words(&[now]).map_err(|_| Stop::Form)?;
                    let words = words.strip_prefix('-').ok_or(Stop::Form)?;
                    self.replace(own, (col, col + 1), words)?;
                }
                done => done?,
            }
        }
        let last = above.pop().unwrap_or_default();
        self.out.extend(last.into_iter().map(Line::Kept));
        Ok(())
    }
}

/// The old row that each new row was: the same value, else the same `id` or `key`. In a list that
/// keeps its length, a row without these is the one at its place.
fn paired(old: &[Value], new: &[Value]) -> Vec<Option<usize>> {
    fn mark(row: &Value) -> Option<&Value> {
        let row = row.as_mapping()?;
        row.get("id").or_else(|| row.get("key"))
    }
    let mut from = vec![None; new.len()];
    let mut free = vec![true; old.len()];
    let marks: [fn(&Value) -> Option<&Value>; 2] = [|row| Some(row), mark];
    for mark in marks {
        let mut places: HashMap<&Value, VecDeque<usize>> = HashMap::new();
        for (at, row) in old.iter().enumerate().filter(|(at, _)| free[*at]) {
            if let Some(mark) = mark(row) {
                places.entry(mark).or_default().push_back(at);
            }
        }
        for (row, from) in new.iter().zip(&mut from).filter(|(_, from)| from.is_none()) {
            *from = mark(row).and_then(|mark| places.get_mut(mark)?.pop_front());
            from.iter().for_each(|at| free[*at] = false);
        }
    }
    let plain = |row: &Value| mark(row).is_none();
    if old.len() == new.len() {
        for at in 0..old.len() {
            if free[at] && from[at].is_none() && plain(&old[at]) && plain(&new[at]) {
                from[at] = Some(at);
            }
        }
    }
    from
}

#[cfg(test)]
#[path = "yaml_tests.rs"]
mod tests;
