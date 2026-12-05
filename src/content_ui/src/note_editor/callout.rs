//! What a callout is: a block quote whose first line starts with `[!kind]`, as Obsidian reads
//! one (`> [!note] Title`, `> [!warning]- Folded`). The one function that decides it
//! (`callout`): the Reader draws by it, and a caller that manages a callout of its own (World's
//! Splat data) names it by it.
use std::ops::Range;

/// Whether a callout opens folded, as its first line says: `-` after the kind folds it, `+`
/// opens it and lets the DM fold it, nothing keeps it open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// No sign: always open.
    None,
    /// `+`: open.
    Open,
    /// `-`: folded.
    Folded,
}

/// A callout's first line, by bytes of the quote's source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callout {
    /// The kind's own bytes (`note` in `[!note]`).
    pub kind: Range<usize>,
    /// From the `[` to the fold sign, or to the `]` without one.
    pub marker: Range<usize>,
    pub fold: Fold,
    /// The title's bytes after the marker, without spaces around it; none when the line has no
    /// title.
    pub title: Option<Range<usize>>,
    /// The end of the first line, before its line break.
    pub line_end: usize,
}

impl Callout {
    /// The title the Reader draws: the written one, else the kind with a capital first letter
    /// (`Note`), as Obsidian shows one.
    pub fn title_words<'a>(&self, quote: &'a str) -> std::borrow::Cow<'a, str> {
        match &self.title {
            Some(title) => std::borrow::Cow::Borrowed(&quote[title.clone()]),
            None => std::borrow::Cow::Owned(self.kind_words(quote)),
        }
    }

    /// The kind in words: its first letter a capital, the rest lower case, `-` and `_` as
    /// spaces (`[!to-do]` is `To do`).
    pub fn kind_words(&self, quote: &str) -> String {
        let kind = quote[self.kind.clone()]
            .replace(['-', '_'], " ")
            .to_lowercase();
        let mut letters = kind.chars();
        letters
            .next()
            .map(|first| first.to_uppercase().chain(letters).collect())
            .unwrap_or_default()
    }
}

/// The callout that `quote` (a block quote's source, from its first `>`) is, or none when it is
/// an ordinary quote. Its first line is `>`, spaces, `[!kind]`, an optional `+` or `-`, and an
/// optional title. A kind is one or more letters, digits, `-` and `_`; it is read in any case.
pub fn callout(quote: &str) -> Option<Callout> {
    let line_end = quote.find('\n').unwrap_or(quote.len());
    let line = &quote[..line_end];
    let after_mark = line.find('>')? + 1;
    if !line[..after_mark - 1]
        .chars()
        .all(|c| matches!(c, ' ' | '\t'))
    {
        return None;
    }
    let open = after_mark + (line[after_mark..].len() - line[after_mark..].trim_start().len());
    let rest = line[open..].strip_prefix("[!")?;
    let kind_len = rest.find(']')?;
    let kind = open + 2..open + 2 + kind_len;
    if kind.is_empty()
        || !quote[kind.clone()]
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    let mut marker_end = kind.end + 1;
    let fold = match quote[marker_end..line_end].chars().next() {
        Some('-') => Fold::Folded,
        Some('+') => Fold::Open,
        _ => Fold::None,
    };
    if fold != Fold::None {
        marker_end += 1;
    }
    let tail = &quote[marker_end..line_end];
    let title = (!tail.trim().is_empty()).then(|| {
        let start = marker_end + (tail.len() - tail.trim_start().len());
        start..marker_end + tail.trim_end().len()
    });
    Some(Callout {
        kind,
        marker: open..marker_end,
        fold,
        title,
        line_end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callout_is_read_from_its_first_line() {
        let quote = "> [!warning]- Bridge out\n> The ford is deep.";
        let found = callout(quote).expect("a callout");
        assert_eq!(&quote[found.kind.clone()], "warning");
        assert_eq!(&quote[found.marker.clone()], "[!warning]-");
        assert_eq!(found.fold, Fold::Folded);
        assert_eq!(found.title_words(quote), "Bridge out");
        assert_eq!(found.line_end, 24);
        let plain = "> [!NOTE]";
        let found = callout(plain).expect("a callout with no title");
        assert_eq!((found.fold, found.title.clone()), (Fold::None, None));
        assert_eq!(found.title_words(plain), "Note");
        assert_eq!(callout(">[!to-do]+ Next").map(|c| c.fold), Some(Fold::Open));
        assert_eq!(
            callout(">[!to-do]").map(|c| c.kind_words(">[!to-do]")),
            Some("To do".to_owned())
        );
        // Ordinary quotes are not callouts.
        for quote in [
            "> Plain words",
            "> [x] task",
            "> [!] empty",
            "> [!a b] spaced",
            "> see [!note]",
        ] {
            assert_eq!(callout(quote), None, "{quote:?}");
        }
    }
}
