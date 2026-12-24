//! The one reader of the links in a note. The parser says what is code, what is a comment and what
//! is the destination of a link, so that a rename, a check before a delete, a count and the reader
//! do not disagree about one `[[link]]`.
use super::{
    comments,
    links::{Inside, percent_decoded},
    note_events,
    uses::link_spans,
};
use crate::markdown_events::borrowed_range;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Tag};
use std::{collections::BTreeMap, iter::once, ops::Range};

pub struct Written<'w> {
    pub words: &'w str,
    code: Vec<Range<usize>>,
    /// The comments of Obsidian and of HTML, in order and apart.
    comments: Vec<Range<usize>>,
    drawn: Vec<usize>,
    paths: Vec<Path>,
    tables: Vec<Range<usize>>,
    /// By its start: a destination, and whether it stands in `<>`. Links with one definition share it,
    /// and the path of a definition that no link here uses is one too: a value of the Timeline is read
    /// apart.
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
        // The links in the text of a definition come before the others of their part.
        written.paths.sort_by_key(|path| path.at);
        written.markdown.sort_by_key(|link| link.at.start);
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

    fn read(&mut self, part: Range<usize>, shown: bool) {
        let words = self.words;
        let within = |at: Range<usize>| part.start + at.start..part.start + at.end;
        let mut marks = comments::Marks::of(&words[part.clone()]).filter(|_| shown);
        let (mut wiki_end, mut html_end) = (0, part.start);
        let part_words = &words[part.clone()];
        let mut events = note_events(part_words);
        for (_, definition) in events.reference_definitions().iter() {
            let Some(to) = defined(part_words, &definition.dest, &definition.span) else {
                continue;
            };
            if names_file(&definition.dest) {
                self.destination(within(to));
            } else if holds_link(&definition.dest) {
                // The parser gives nothing of this text, and a reader draws no link there.
                let drawn = self.drawn.len();
                self.read(within(to), shown);
                self.drawn.truncate(drawn);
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
                    if !picture {
                        let to = match link_type {
                            LinkType::Inline => borrowed_range(&dest_url, part_words)
                                .or_else(|| escaped(part_words, own, &dest_url)),
                            _ => (events.reference_definitions().get(&id)).and_then(|definition| {
                                let dest = &definition.dest;
                                let to = defined(part_words, dest, &definition.span)?;
                                let alone = link_type == LinkType::Shortcut
                                    && !part_words[..to.start].ends_with('<');
                                is_destination(alone, &id, dest).then_some(to)
                            }),
                        };
                        if let Some(to) = to {
                            self.read_markdown(link_type, within(to), at.clone());
                        }
                    }
                    let (at, to) = (at.start, dest_url.into_string());
                    self.paths.push(Path { at, picture, to });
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

/// Where the destination of an inline link stands when a `\` in it hides it from the parser's range.
fn escaped(words: &str, at: Range<usize>, destination: &str) -> Option<Range<usize>> {
    let link = &words[at.clone()];
    let rest = link.strip_suffix(')')?[link.rfind("](")? + 2..].trim_start();
    written_as(rest, at.end - 1, destination)
}

/// The same for the destination of a definition, which the parser found.
fn defined(words: &str, dest: &CowStr<'_>, span: &Range<usize>) -> Option<Range<usize>> {
    borrowed_range(dest, words).or_else(|| {
        let (_, rest) = words[span.clone()].split_once("]:")?;
        written_as(rest.trim_start(), span.end, dest)
    })
}

/// Whether the words of a definition that a link uses are its destination. To the parser a footnote
/// (`[^1]: Hob`) is a definition too, but its words are text, and so is a link in them. A plain name is
/// text when only `[Owner]` uses it (`alone`): the DM can write `[Owner] is out.` and `[Owner]: Hob`.
/// Nobody writes `<Hob>` as text.
fn is_destination(alone: bool, key: &str, words: &str) -> bool {
    let text = alone && !words.contains(['/', '%', '#', '.']);
    names_file(words) || !(text || key.starts_with('^') || holds_link(words))
}

/// Whether these words of a definition are the path of a note, also when no link uses it. The DM can
/// write `[Owner]: Hob` or `[Owner]: [[Hob]]` as text.
fn names_file(words: &str) -> bool {
    let path = percent_decoded(words).unwrap_or_default();
    let file = path.split('#').next().unwrap_or_default();
    file.to_ascii_lowercase().ends_with(".md") && !holds_link(file)
}

fn holds_link(words: &str) -> bool {
    words.contains("[[") || words.contains("](")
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
}

/// `parts` are in order and apart, so a note with many of them needs few steps for each place.
pub(super) fn holds(parts: &[Range<usize>], at: usize) -> bool {
    let next = parts.partition_point(|part| part.end <= at);
    parts.get(next).is_some_and(|part| part.start <= at)
}

/// The body without its comments, as a reader shows it. A roll, a counter and a number of a rule
/// read this, so that nothing hidden gives one.
pub fn shown(body: &str) -> std::borrow::Cow<'_, str> {
    if !body.contains("%%") && !body.contains("<!--") {
        return body.into();
    }
    let (mut kept, mut at) = (String::with_capacity(body.len()), 0);
    for comment in Written::of_body(body).comments {
        kept.push_str(&body[at..comment.start]);
        at = comment.end;
    }
    (kept + &body[at..]).into()
}
