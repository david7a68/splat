pub use splat_content::matching::*;
use std::ops::Range;

/// Shown when every result was found only with a typo.
pub const CLOSE_NAMES: &str = "No exact matches. These results are close.";

/// The matches of `query` in `text[within]`, in order and not overlapping, ignoring case
/// (`Needle::matches`). Empty for an empty query.
pub fn find_ignoring_case(text: &str, within: Range<usize>, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    Needle::new(query).matches(text, within)
}

/// The two independent choices in a find bar. Ordinary searches keep the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

/// Prepare the DM's words only once for all the paragraphs of a note.
pub struct Needle {
    words: String,
    options: FindOptions,
    finder: Finder,
}

enum Finder {
    Anywhere(Box<memchr::memmem::Finder<'static>>),
    // Check overlapping candidates in one pass. Rejecting "a-a" in "xa-a-a"
    // still leaves a whole match starting at the second a.
    Whole(aho_corasick::AhoCorasick),
}

impl Needle {
    /// The words as the DM typed them.
    pub fn words(&self) -> &str {
        &self.words
    }

    pub fn new(words: &str) -> Self {
        Self::with_options(words, FindOptions::default())
    }

    pub fn options(&self) -> FindOptions {
        self.options
    }

    pub fn with_options(words: &str, options: FindOptions) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        FIND_NEEDLES.with(|needles| needles.set(needles.get() + 1));
        let folded;
        let pattern = if options.match_case {
            words
        } else {
            folded = words
                .chars()
                .flat_map(char::to_lowercase)
                .collect::<String>();
            folded.as_str()
        };
        // The boundary check below also applies if the pattern exceeds the
        // automaton's limits. The byte finder retries after a rejected start.
        let finder = if options.whole_word
            && let Ok(finder) = aho_corasick::AhoCorasick::new([pattern])
        {
            Finder::Whole(finder)
        } else {
            Finder::Anywhere(Box::new(
                memchr::memmem::Finder::new(pattern.as_bytes()).into_owned(),
            ))
        };
        Self {
            words: words.to_owned(),
            options,
            finder,
        }
    }

    /// Non-overlapping matches in `text[within]`. Check word boundaries in the full
    /// text. When ignoring case, a character that expands must still match as a whole.
    pub fn matches(&self, text: &str, within: Range<usize>) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let (Some(hay), false) = (text.get(within.clone()), self.words.is_empty()) else {
            return found;
        };
        let lower = (!self.options.match_case).then(|| folded(hay));
        let searched = lower.as_ref().map_or(hay, |(text, _)| text.as_str());
        let byte = |at: usize| lower.as_ref().map_or(Some(at), |(_, source)| source[at]);
        let mut accept = |start, end| {
            #[cfg(any(test, feature = "test-support"))]
            FIND_TRIED.with(|tried| tried.set(tried.get() + 1));
            let (Some(first), Some(last)) = (byte(start), byte(end)) else {
                return false;
            };
            let range = within.start + first..within.start + last;
            if self.options.whole_word && !whole_words_at(text, range.clone()) {
                return false;
            }
            found.push(range);
            true
        };
        let mut from = 0;
        match &self.finder {
            Finder::Anywhere(finder) => {
                while let Some(at) = finder.find(&searched.as_bytes()[from..]) {
                    let start = from + at;
                    let end = start + finder.needle().len();
                    from = if accept(start, end) { end } else { start + 1 };
                }
            }
            Finder::Whole(finder) => {
                for hit in finder.find_overlapping_iter(searched) {
                    if hit.start() >= from && accept(hit.start(), hit.end()) {
                        from = hit.end();
                    }
                }
            }
        }
        found
    }
}

/// `hay` in lower case, and for each of its bytes (and its end) the byte of `hay` whose
/// character's lower case starts there; `None` inside one character's lower case.
fn folded(hay: &str) -> (String, Vec<Option<usize>>) {
    let mut folded = String::with_capacity(hay.len());
    let mut source = Vec::with_capacity(hay.len() + 1);
    for (at, letter) in hay.char_indices() {
        folded.extend(letter.to_lowercase());
        source.push(Some(at));
        source.resize(folded.len(), None);
    }
    source.push(Some(hay.len()));
    (folded, source)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The places `Needle::matches` tried a match at, for the near-miss bound.
    pub static FIND_TRIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The needles made (`Needle::new`), for the bound of one per query.
    pub static FIND_NEEDLES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many characters a search's match line keeps (`match_line`): the row cuts it anyway.
pub const MATCH_LINE_WIDTH: usize = 72;

/// The search's words in a lower-case query: each word, or the whole phrase for a search that
/// finds its words together (`phrase`). Empty for no words.
pub fn search_terms(query: &str, phrase: bool) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        Vec::new()
    } else if phrase {
        vec![query]
    } else {
        query.split_whitespace().map(str::to_owned).collect()
    }
}

/// About `width` characters of `words` around the byte `at`: from a word's start about a third
/// of `width` before it, with `…` where it cuts the words. The one cut of a line around a match
/// (a search's match line, a mention's line).
pub fn cut_around(words: &str, at: usize, width: usize) -> String {
    if words.chars().count() <= width {
        return words.to_owned();
    }
    let at = (0..=at.min(words.len()))
        .rev()
        .find(|&at| words.is_char_boundary(at))
        .unwrap_or(0);
    let mut start = words[..at]
        .char_indices()
        .rev()
        .nth(width / 3)
        .map_or(0, |(back, _)| back);
    if start > 0 {
        start = words[start..]
            .find(' ')
            .filter(|&space| start + space < at)
            .map_or(start, |space| start + space + 1);
    }
    let shown: String = words[start..].chars().take(width).collect();
    let cut = start + shown.len() < words.len();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        shown.trim_end(),
        if cut { "…" } else { "" }
    )
}

/// The first place one of `terms` is in `words`, ignoring case.
pub fn first_found(words: &str, terms: &[String]) -> Option<Range<usize>> {
    terms
        .iter()
        .filter_map(|term| {
            find_ignoring_case(words, 0..words.len(), term)
                .first()
                .cloned()
        })
        .min_by_key(|found| found.start)
}

/// The words around the first place one of `terms` is in `lines`, for a result's quiet second
/// line (`cut_around`, `MATCH_LINE_WIDTH`). None when no line holds a term. It reads the lines
/// only up to the first match.
pub fn match_line<S: AsRef<str>>(
    lines: impl IntoIterator<Item = S>,
    terms: &[String],
) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    lines.into_iter().find_map(|line| {
        let line = line.as_ref().trim();
        let first = first_found(line, terms)?;
        Some(cut_around(line, first.start, MATCH_LINE_WIDTH))
    })
}

/// The places `terms` are in `words`, in order, with marks that touch or overlap made one: what
/// a marked result line marks (`kit::marked`).
pub fn marks(words: &str, terms: &[String]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = terms
        .iter()
        .flat_map(|term| find_ignoring_case(words, 0..words.len(), term))
        .collect();
    found.sort_by_key(|mark| mark.start);
    let mut marks: Vec<Range<usize>> = Vec::with_capacity(found.len());
    for mark in found {
        match marks.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => marks.push(mark),
        }
    }
    marks
}
