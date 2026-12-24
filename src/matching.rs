pub use splat_content::matching::*;
use std::ops::Range;

pub const CLOSE_NAMES: &str = "No exact matches. These results are close.";

/// The matches of `query` in `text[within]`, in order and not overlapping, ignoring case.
pub fn find_ignoring_case(text: &str, within: Range<usize>, query: &str) -> Vec<Range<usize>> {
    Needle::new(query).matches(text, within)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

pub struct Needle {
    words: String,
    options: FindOptions,
    finder: memchr::memmem::Finder<'static>,
}

impl Needle {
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
        let (pattern, _) = folded(words, options.match_case);
        Self {
            words: words.to_owned(),
            options,
            finder: memchr::memmem::Finder::new(&pattern).into_owned(),
        }
    }

    /// Non-overlapping matches in `text[within]`, with the word boundaries of the full text. A
    /// character whose lower case is longer must match as a whole.
    pub fn matches(&self, text: &str, within: Range<usize>) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let (Some(hay), false) = (text.get(within.clone()), self.words.is_empty()) else {
            return found;
        };
        let (searched, source) = folded(hay, self.options.match_case);
        let mut from = 0;
        while let Some(at) = self.finder.find(&searched.as_bytes()[from..]) {
            let (start, end) = (from + at, from + at + self.finder.needle().len());
            let range = source[start]
                .zip(source[end])
                .map(|(first, last)| within.start + first..within.start + last)
                .filter(|range| !self.options.whole_word || whole_words_at(text, range.clone()));
            from = if range.is_some() { end } else { start + 1 };
            found.extend(range);
        }
        found
    }
}

/// `hay` as a search reads it: with plain spaces and hyphens for the ones that keep words on a line,
/// and in lower case unless the case counts. For each of its bytes (and its end) the byte of `hay`
/// whose character starts there; `None` inside one character.
fn folded(hay: &str, match_case: bool) -> (String, Vec<Option<usize>>) {
    let mut folded = String::with_capacity(hay.len());
    let mut source = Vec::with_capacity(hay.len() + 1);
    for (at, letter) in hay.char_indices() {
        match letter {
            '\u{a0}' => folded.push(' '),
            '\u{2011}' => folded.push('-'),
            _ if match_case => folded.push(letter),
            _ => folded.extend(letter.to_lowercase()),
        }
        source.push(Some(at));
        source.resize(folded.len(), None);
    }
    source.push(Some(hay.len()));
    (folded, source)
}

/// How many characters a search's match line keeps: the row cuts it anyway.
pub const MATCH_LINE_WIDTH: usize = 72;

pub fn search_terms(query: &str, phrase: bool) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if phrase && !query.is_empty() {
        return vec![query];
    }
    query.split_whitespace().map(str::to_owned).collect()
}

/// About `width` characters of `words` around the byte `at`, with `…` where it cuts the words.
pub fn cut_around(words: &str, at: usize, width: usize) -> String {
    match words.chars().count() <= width {
        true => words.to_owned(),
        false => cut_from(words, at, width / 3, width),
    }
}

/// About `width` characters of `words`, from about `lead` bytes before the byte `at`: wide letters
/// have more bytes. It starts and ends at a word. Where that would take much more, as in a text
/// without spaces, the cut is between two letters.
pub fn cut_from(words: &str, at: usize, lead: usize, width: usize) -> String {
    let at = words.floor_char_boundary(at);
    let back = |bytes| words.floor_char_boundary(at.saturating_sub(bytes));
    let (near, far) = (back(lead), back(lead * 2));
    let space = words[near..at].find(' ').map(|space| near + space);
    let start = match space.or_else(|| Some(far + words[far..near].rfind(' ')?)) {
        Some(space) if near > 0 => space + 1,
        None if far > 0 => near,
        _ => 0,
    };
    let limit = words[start..].char_indices().nth(width);
    let near = limit.map_or(words.len(), |(limit, _)| (start + limit).max(at));
    let far = words.ceil_char_boundary(near + lead);
    let space = words[at..near].rfind(' ').map(|space| at + space);
    let end = match space.or_else(|| Some(near + words[near..far].find(' ')?)) {
        Some(space) if near < words.len() => space,
        None if far < words.len() => near,
        _ => words.len(),
    };
    let mark = |cut: bool| if cut { "…" } else { "" };
    let shown = words[start..end].trim_end();
    format!("{}{shown}{}", mark(start > 0), mark(end < words.len()))
}

/// The first place that has one of `terms`, with its numbers whole, as the index finds them: `cr 1`
/// is not in `CR 1/4`.
pub fn first_found(words: &str, terms: &[String]) -> Option<Range<usize>> {
    let first = |term: &String| {
        let mut places = find_ignoring_case(words, 0..words.len(), term).into_iter();
        places.find(|at| !shelf::cuts_number(words, at.clone()))
    };
    terms
        .iter()
        .filter_map(first)
        .min_by_key(|found| found.start)
}

/// The words around the first place one of `terms` is in `lines`, for a result's second line.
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

/// The places `terms` are in `words`, in order; marks that touch or overlap are one. The index
/// finds `ferry man` for `ferry-man`, so a term without a space marks its words too.
pub fn marks(words: &str, terms: &[String]) -> Vec<Range<usize>> {
    let places = |term: &str| find_ignoring_case(words, 0..words.len(), term);
    let typed = terms.iter().map(String::as_str);
    let parts = typed.clone().filter(|term| !term.contains(' '));
    let parts = parts.flat_map(self::words).filter(|part| part.len() > 1);
    let mut found: Vec<Range<usize>> = typed.chain(parts).flat_map(places).collect();
    found.sort_by_key(|mark| mark.start);
    found.dedup_by(|mark, last| {
        let joined = mark.start <= last.end;
        if joined {
            last.end = last.end.max(mark.end);
        }
        joined
    });
    found
}
