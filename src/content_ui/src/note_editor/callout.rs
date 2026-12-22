//! A callout is a quote whose first line starts with `[!kind]`, as in Obsidian.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    None,
    Open,
    Folded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callout {
    pub kind: Range<usize>,
    pub marker: Range<usize>,
    pub fold: Fold,
    pub title: Option<Range<usize>>,
    pub line_end: usize,
}

impl Callout {
    pub fn title_words<'a>(&self, quote: &'a str) -> std::borrow::Cow<'a, str> {
        match &self.title {
            Some(title) => std::borrow::Cow::Borrowed(&quote[title.clone()]),
            None => std::borrow::Cow::Owned(self.kind_words(quote)),
        }
    }

    pub fn kind_words(&self, quote: &str) -> String {
        let kind = quote[self.kind.clone()]
            .replace(['-', '_'], " ")
            .to_lowercase();
        let mut letters = kind.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(letters).collect()
    }
}

pub fn callout(quote: &str) -> Option<Callout> {
    let line_end = quote.find('\n').unwrap_or(quote.len());
    let blanks = [' ', '\t'];
    let mark = quote[..line_end].trim_start_matches(blanks);
    let rest = mark.strip_prefix('>')?.trim_start().strip_prefix("[!")?;
    let (kind, after) = rest.split_once(']')?;
    if kind.is_empty()
        || !kind
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    let (fold, tail) = match after.as_bytes().first() {
        Some(b'-') => (Fold::Folded, &after[1..]),
        Some(b'+') => (Fold::Open, &after[1..]),
        _ => (Fold::None, after),
    };
    let start = |part: &str| line_end - part.len();
    let title = start(tail.trim_start())..start(tail) + tail.trim_end().len();
    Some(Callout {
        kind: start(rest)..start(rest) + kind.len(),
        marker: start(rest) - 2..start(tail),
        fold,
        title: (!tail.trim().is_empty()).then_some(title),
        line_end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callout_is_read_from_its_first_line() {
        for (quote, marker, fold, kind, title) in [
            (
                "> [!warning]- Out\n> Deep.",
                "[!warning]-",
                Fold::Folded,
                "Warning",
                "Out",
            ),
            ("> [!NOTE]", "[!NOTE]", Fold::None, "Note", "Note"),
            (">[!to-do]+ Next", "[!to-do]+", Fold::Open, "To do", "Next"),
        ] {
            let found = callout(quote).unwrap();
            assert_eq!((&quote[found.marker.clone()], found.fold), (marker, fold));
            assert_eq!(
                (&*found.kind_words(quote), &*found.title_words(quote)),
                (kind, title)
            );
            assert_eq!(found.line_end, quote.lines().next().unwrap().len());
        }
        for quote in [
            "> Plain",
            "> [x] task",
            "> [!] a",
            "> [!a b] c",
            "> see [!note]",
        ] {
            assert_eq!(callout(quote), None, "{quote:?}");
        }
    }
}
