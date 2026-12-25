//! The one reader of the links in a note. The parser says what is code, what is a comment and what
//! is the destination of a link, so that a rename, a check before a delete, a count and the reader
//! do not disagree about one `[[link]]`.
use super::{
    comments,
    links::{Edit, Inside, with_edits},
    note_events,
    uses::link_spans,
};
use crate::markdown_events::borrowed_range;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Tag};
use std::{collections::BTreeMap, iter::once, ops::Range};

/// The words after the mark of a list item.
pub fn bullet(line: &str) -> Option<&str> {
    let markers = ["- ", "* ", "+ "];
    markers.iter().find_map(|marker| line.strip_prefix(marker))
}

pub struct Written<'w> {
    pub words: &'w str,
    code: Vec<Range<usize>>,
    /// The comments of Obsidian and of HTML, in order and apart.
    comments: Vec<Range<usize>>,
    drawn: Vec<usize>,
    paths: Vec<Path>,
    tables: Vec<Range<usize>>,
    /// By its start: a destination, and whether it stands in `<>`. Links with one definition share it,
    /// and a definition that no link here uses has one too: a value of the Timeline is read apart.
    pub destinations: BTreeMap<usize, (Range<usize>, bool)>,
    pub markdown: Vec<MarkdownLink>,
}

/// A `[[link]]` that is not code.
pub struct Link<'w> {
    /// The brackets and the words in them, without the `!` of an embed.
    pub at: Range<usize>,
    pub embed: bool,
    pub inside: Inside<'w>,
    /// In a comment.
    pub hidden: bool,
    /// The parser reads a link here. It does not in a cell that a bar in the link cuts, or in HTML.
    pub drawn: bool,
}

/// The destination of a Markdown link or picture, as the parser reads it.
pub struct Path {
    pub at: usize,
    pub picture: bool,
    pub to: String,
    /// Where the destination starts in the words, with its `<`.
    start: Option<usize>,
}

pub struct MarkdownLink {
    pub at: Range<usize>,
    pub label: Range<usize>,
    /// Another name in the label would lose the definition: `[label]` or `[label][]`.
    pub label_is_key: bool,
    /// The key of its destination.
    pub to: usize,
}

impl<'w> Written<'w> {
    /// One line, with its blanks: they do not make it code.
    pub fn of_line(line: &'w str) -> Self {
        Self::of_parts(line, once(line.len() - line.trim_start().len()..line.len()))
    }

    /// Words with no properties: a `---` at their start is a line across the page.
    pub fn of_body(body: &'w str) -> Self {
        Self::of_parts(body, once(0..body.len()))
    }

    /// A whole file. In its properties each line stands alone: a mark there hides nothing in the
    /// body.
    pub fn of_note(text: &'w str) -> Self {
        let front = crate::split_note(text).map_or(0, |(front, _)| front.len());
        let mut end = 0;
        let lines = text[..front].split_inclusive('\n').filter_map(|line| {
            end += line.len();
            let part = end - line.trim_start().len()..end;
            line.contains('[').then_some(part)
        });
        Self::of_parts(text, lines.chain(once(front..text.len())))
    }

    fn of_parts(words: &'w str, parts: impl Iterator<Item = Range<usize>>) -> Self {
        let mut written = Self {
            words,
            code: Vec::new(),
            comments: Vec::new(),
            drawn: Vec::new(),
            paths: Vec::new(),
            tables: Vec::new(),
            destinations: BTreeMap::new(),
            markdown: Vec::new(),
        };
        parts.for_each(|part| written.read(part, true));
        // A comment of Obsidian can lie around one of HTML.
        written.comments.sort_by_key(|at| at.start);
        written.comments.dedup_by(|next, before| {
            let joins = next.start <= before.end;
            if joins {
                before.end = before.end.max(next.end);
            }
            joins
        });
        written
    }

    /// The links in their order. One with no target, or with a target over two lines, is text, and so
    /// is `\[[text]]`. A label goes on in the next line where the parser draws the link.
    pub fn links(&self) -> impl Iterator<Item = Link<'w>> {
        let words = self.words;
        let destinations = self.destinations.values().map(|(at, _)| at.clone());
        let mut skip: Vec<_> = self.code.iter().cloned().chain(destinations).collect();
        skip.sort_by_key(|at| at.start);
        skip.push(words.len()..words.len());
        let mut from = 0;
        let parts = skip.into_iter().map(move |skipped| {
            let part = from..skipped.start.max(from);
            from = from.max(skipped.end);
            part
        });
        let links = parts.flat_map(move |part| {
            let start = part.start;
            let spans = link_spans(&words[part], "[[");
            spans.map(move |(at, inside)| (start + at.start..start + at.end, Inside::of(inside)))
        });
        links.filter_map(|(at, inside)| {
            let before = &words[..at.start];
            let slashes = before.len() - before.trim_end_matches('\\').len();
            let drawn = |at| self.drawn.binary_search(&at).is_ok();
            let (plain, embed) = (drawn(at.start), before.ends_with('!'));
            let link = Link {
                embed: embed && !plain,
                inside,
                hidden: holds(&self.comments, at.start),
                drawn: plain || embed && drawn(at.start - 1),
                at,
            };
            let target = !inside.target.trim().is_empty() && !inside.target.contains('\n');
            let label = link.drawn || !words[link.at.clone()].contains('\n');
            (slashes.is_multiple_of(2) && target && label).then_some(link)
        })
    }

    /// The bar of a new label at this place: a bar alone ends the cell of a table.
    pub fn bar(&self, at: usize) -> &'static str {
        match holds(&self.tables, at) {
            true => "\\|",
            false => "|",
        }
    }

    /// The links that a reader does not hide.
    pub fn shown(&self) -> impl Iterator<Item = Link<'w>> {
        self.links().filter(|link| !link.hidden)
    }

    /// The words and the destination of each Markdown link that a reader does not hide.
    pub fn shown_markdown(&self) -> impl Iterator<Item = (&'w str, &'w str)> {
        let shown = self.markdown.iter();
        let shown = shown.filter(|link| !holds(&self.comments, link.at.start));
        shown.filter_map(|link| {
            let (to, _) = self.destinations.get(&link.to)?;
            Some((&self.words[link.label.clone()], &self.words[to.clone()]))
        })
    }

    /// The destinations of the Markdown links and pictures outside comments.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let shown = |path: &&Path| !holds(&self.comments, path.at);
        self.paths.iter().filter(shown)
    }

    /// By the start of each link and picture: where its destination starts, when that is apart from
    /// it, and whether a reader shows it as a link.
    fn leads(&self) -> BTreeMap<usize, (Option<usize>, bool)> {
        let wiki = self.links();
        let wiki = wiki.map(|link| (link.at.start, (None, link.drawn && !link.hidden)));
        let paths = self.paths.iter();
        let paths = paths.map(|path| (path.at, (path.start, !holds(&self.comments, path.at))));
        wiki.chain(paths).collect()
    }

    fn read(&mut self, part: Range<usize>, shown: bool) {
        let words = self.words;
        let within = |at: Range<usize>| part.start + at.start..part.start + at.end;
        let mut marks = comments::Marks::of(&words[part.clone()]).filter(|_| shown);
        let (mut wiki_end, mut html_end) = (0, part.start);
        let part_words = &words[part.clone()];
        let mut events = note_events(part_words);
        for (dest, at) in events.definitions() {
            if let Some(to) = defined(part_words, dest, at) {
                self.destination(within(to));
            }
        }
        while let Some((event, own)) = events.next() {
            if let Some(marks) = &mut marks {
                marks.read(&event, &own);
            }
            let at = within(own.clone());
            let picture = matches!(event, Event::Start(Tag::Image { .. }));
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
                ) => {
                    self.drawn.push(at.start);
                    wiki_end = at.end;
                }
                // Code in the label of a link is a part of the link.
                Event::Code(_) if at.start < wiki_end => {}
                Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => self.code.push(at),
                Event::Start(Tag::Table(_)) => self.tables.push(at),
                Event::Html(_) | Event::InlineHtml(_) => {
                    let from = |html_end: usize| html_end.max(at.start);
                    while let Some(open) = words
                        .get(from(html_end)..at.end)
                        .and_then(|html| html.find("<!--"))
                    {
                        let open = from(html_end) + open;
                        let inside = &words[open + 4..part.end];
                        let inside =
                            open + 4..open + 4 + inside.find("-->").unwrap_or(inside.len());
                        html_end = part.end.min(inside.end + 3);
                        if shown {
                            self.comments.push(open..html_end);
                        }
                        self.read(inside, false);
                    }
                }
                Event::Start(
                    Tag::Link {
                        link_type,
                        dest_url,
                        id,
                        ..
                    }
                    | Tag::Image {
                        link_type,
                        dest_url,
                        id,
                        ..
                    },
                ) => {
                    let to = match link_type {
                        LinkType::Inline => borrowed_range(&dest_url, part_words)
                            .or_else(|| escaped(part_words, own, &dest_url)),
                        _ => events
                            .definition(&id)
                            .and_then(|(dest, at)| defined(part_words, dest, at)),
                    };
                    let to = to.map(within);
                    let angled = |start: usize| usize::from(words[..start].ends_with('<'));
                    let start = to.as_ref().map(|to| to.start - angled(to.start));
                    self.paths.push(Path {
                        at: at.start,
                        picture,
                        to: dest_url.into_string(),
                        start,
                    });
                    if let Some(to) = to.filter(|_| !picture) {
                        self.read_markdown(link_type, to, at);
                    }
                }
                _ => {}
            }
        }
        let hidden = marks.into_iter().flat_map(comments::Marks::comments);
        self.comments.extend(hidden.map(within));
    }

    fn read_markdown(&mut self, link_type: LinkType, to: Range<usize>, at: Range<usize>) {
        let words = self.words;
        // The parser leaves the `[]` of `[label][]` out.
        let brackets = link_type == LinkType::Collapsed
            && !words[at.clone()].ends_with("[]")
            && words[at.end..].starts_with("[]");
        let at = at.start..at.end + if brackets { 2 } else { 0 };
        let written = match link_type {
            LinkType::Inline => &words[at.start..to.start],
            _ => &words[at.clone()],
        };
        let end = match link_type {
            LinkType::Inline => written.rfind("]("),
            LinkType::Reference => written.rfind("]["),
            LinkType::Collapsed => written.len().checked_sub(3),
            _ => written.len().checked_sub(1),
        };
        if let Some(end) = end {
            self.markdown.push(MarkdownLink {
                label: at.start + 1..at.start + end,
                at,
                label_is_key: !matches!(link_type, LinkType::Inline | LinkType::Reference),
                to: to.start,
            });
        }
        self.destination(to);
    }

    fn destination(&mut self, to: Range<usize>) {
        let angled = self.words[..to.start].ends_with('<');
        self.destinations.insert(to.start, (to, angled));
    }
}

/// A link that some edits end, though they do not make it text: where it starts, and where its
/// destination starts when that is apart from it.
type Lost = (usize, Option<usize>);

/// The links that `edits` end, also those that no edit touches. A name with a blank ends the
/// definition `[^1]: [[Hob]]`, and the definition in the next line ends with it.
fn lost(words: &str, edits: &[Edit], read: fn(&str) -> Written<'_>) -> Vec<Lost> {
    if edits.is_empty() {
        return Vec::new();
    }
    let after = with_edits(words, edits);
    let after = read(&after).leads();
    let mut moved = vec![0];
    for (at, new) in edits {
        moved.push(moved[moved.len() - 1] + new.len() as isize - at.len() as isize);
    }
    let place = |at: usize| {
        let next = edits.partition_point(|(edit, _)| edit.end <= at);
        (next, at.saturating_add_signed(moved[next]))
    };
    let ends = |&(at, (to, shown)): &(usize, (Option<usize>, bool))| {
        let (next, at_after) = place(at);
        let is_text = edits.get(next).is_some_and(|(edit, _)| edit.start <= at);
        let to = to.map(|to| place(to).1);
        let same = |&(led, drawn): &(Option<usize>, bool)| led == to && (drawn || !shown);
        !is_text && !after.get(&at_after).is_some_and(same)
    };
    let before = read(words).leads().into_iter().filter(ends);
    before.map(|(at, (to, _))| (at, to)).collect()
}

/// The words from the first lost link on, in its line.
fn first<'w>(words: &'w str, lost: &[Lost]) -> Option<&'w str> {
    words[lost.first()?.0..].lines().next()
}

/// `edits` of the links in a body, with an empty line after each definition that they end, where a
/// definition below it needs one. Also the words from the first link on that leads nowhere then.
pub fn keep_leads(body: &str, edits: Vec<Edit>) -> (Vec<Edit>, Option<&str>) {
    let own = lost(body, &edits, |words| Written::of_body(words));
    let mut whole = breaks(body, &edits, &own);
    if whole.is_empty() {
        return (edits, first(body, &own));
    }
    // An empty line goes before an edit at the same place.
    whole.extend(edits.iter().cloned());
    whole.sort_by_key(|(at, _)| at.start);
    let left = lost(body, &whole, |words| Written::of_body(words));
    match left.len() < own.len() {
        true => (whole, first(body, &left)),
        false => (edits, first(body, &own)),
    }
}

/// The words of a file from the first link on that leads nowhere after `edits`.
pub fn first_lost<'w>(text: &'w str, edits: &[Edit]) -> Option<&'w str> {
    first(text, &lost(text, edits, |words| Written::of_note(words)))
}

/// The empty lines that can keep the lost definitions. Each one goes after a changed line that was
/// a definition and is a paragraph now, when a lost definition stands below it in the same block.
fn breaks(body: &str, edits: &[Edit], lost: &[Lost]) -> Vec<Edit> {
    let defines = |line: &str| note_events(line.trim_start()).defines();
    let marks = |line: &str| line.len() - line.trim_start_matches([' ', '\t', '>']).len();
    let mut lost: Vec<_> = lost.iter().filter_map(|(_, to)| *to).collect();
    lost.sort_unstable();
    let (mut found, mut next) = (BTreeMap::new(), 0);
    for (first, (at, _)) in edits.iter().enumerate() {
        if at.start < next {
            continue;
        }
        let start = body[..at.start].rfind('\n').map_or(0, |line| line + 1);
        let Some(len) = body[start..].find('\n') else {
            break;
        };
        let line = &body[start..start + len];
        next = start + len + 1;
        let Some(to) = lost.get(lost.partition_point(|to| *to < next)) else {
            break;
        };
        let mut between = body[next..*to].lines();
        if between.any(|line| marks(line) == line.len()) {
            continue;
        }
        let own = edits[first..].iter().take_while(|(at, _)| at.end < next);
        let own = own.map(|(at, new)| (at.start - start..at.end - start, new.clone()));
        let after = with_edits(line, &own.collect::<Vec<_>>());
        if defines(line) && !defines(&after) {
            let below = &body[next..];
            let quote = below[..marks(below)].trim_end();
            // The last one before a lost definition is enough.
            found.insert(to, (next..next, format!("{quote}\n")));
        }
    }
    found.into_values().collect()
}

/// The definitions of a file, as lines that go after a value of it that is read apart. They have no
/// titles.
pub fn definitions(text: &str) -> String {
    if !text.contains("]:") {
        return String::new();
    }
    let body = crate::split_note(text).map_or(text, |(_, body)| body);
    let events = note_events(body);
    let lines = events.definitions().filter_map(|(dest, at)| {
        let to = defined(body, dest, at.clone())?;
        let end = to.end + usize::from(body[to.end..].starts_with('>'));
        Some(format!("\n\n{}", &body[at.start..end]))
    });
    lines.collect()
}

/// Where the destination of an inline link stands when a `\` in it hides it from the parser's range.
fn escaped(words: &str, at: Range<usize>, destination: &str) -> Option<Range<usize>> {
    let link = &words[at.clone()];
    let rest = link.strip_suffix(')')?[link.rfind("](")? + 2..].trim_start();
    written_as(rest, at.end - 1, destination)
}

/// The same for the destination of a definition, which the parser found.
fn defined(words: &str, dest: &CowStr<'_>, span: Range<usize>) -> Option<Range<usize>> {
    borrowed_range(dest, words).or_else(|| {
        let (_, rest) = words[span.clone()].split_once("]:")?;
        written_as(rest.trim_start(), span.end, dest)
    })
}

/// Where `destination` stands with its `\` at the start of `rest`, which ends at `end`.
fn written_as(rest: &str, end: usize, destination: &str) -> Option<Range<usize>> {
    let (own, ends): (_, &[char]) = match rest.strip_prefix('<') {
        Some(own) => (own, &['>']),
        None => (rest, &[' ', '\t', '\n']),
    };
    let start = end - own.len();
    let own = own.split(ends).next()?;
    (own.replace('\\', "") == destination).then(|| start..start + own.len())
}

/// The fenced code of some Markdown, with its fences.
pub struct Fenced(Vec<Range<usize>>);

impl Fenced {
    pub fn of(words: &str) -> Self {
        let any = words.contains("```") || words.contains("~~~");
        let events = any.then(|| note_events(words)).into_iter().flatten();
        let code = events.filter(|(event, _)| {
            matches!(
                event,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
            )
        });
        Self(code.map(|(_, at)| at).collect())
    }

    pub fn holds(&self, at: usize) -> bool {
        holds(&self.0, at)
    }

    /// Whether one of them has no end.
    pub fn is_open(&self, words: &str) -> bool {
        let mut code = self.0.iter();
        code.any(|at| !fence_closed(&words[at.clone()]))
    }
}

/// Whether the last line of fenced code is the mark that ends it. The code can stand in a list or in
/// a quotation.
pub fn fence_closed(block: &str) -> bool {
    let mut lines = block
        .lines()
        .map(|line| line.trim_start_matches([' ', '\t', '>']).trim_end());
    let first = lines.next().unwrap_or_default();
    let Some(mark) = first.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return true;
    };
    let long = first.chars().take_while(|c| *c == mark).count();
    lines
        .next_back()
        .is_some_and(|last| last.len() >= long && last.chars().all(|c| c == mark))
}

/// `parts` are in order and apart, so a note with many of them needs few steps for each place.
pub fn holds(parts: &[Range<usize>], at: usize) -> bool {
    let next = parts.partition_point(|part| part.end <= at);
    parts.get(next).is_some_and(|part| part.start <= at)
}

/// The body without its comments, as a reader shows it. A roll, a counter and a number of a rule
/// read this, so that nothing hidden gives one.
pub fn shown(body: &str) -> std::borrow::Cow<'_, str> {
    if !body.contains("%%") && !body.contains("<!--") {
        return body.into();
    }
    let comments = Written::of_body(body).comments.into_iter();
    let edits = comments.map(|comment| (comment, String::new()));
    with_edits(body, &edits.collect::<Vec<_>>()).into()
}
