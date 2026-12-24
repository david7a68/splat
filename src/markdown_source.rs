//! Markdown source, styled where it is typed. Only the look changes: every character stays.
use crate::note_editor::{addresses::with_addresses, callout::callout};
use pulldown_cmark::{Event, Tag};
use splat_content::content::source_events;
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Prose,
    Strong,
    Italic,
    StrongItalic,
    InlineCode,
    CodeBlock,
    Heading,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub role: Role,
    /// Syntax and not words, such as `##`, `**` or the target of a link.
    pub markup: bool,
    pub link: bool,
    pub destination: bool,
    pub struck: bool,
    /// Between two `==`, with the signs.
    pub highlight: bool,
    /// A `<!-- splat:… -->` mark that Splat wrote.
    pub folded: bool,
}

pub type Runs = Arc<Vec<(Range<usize>, Look)>>;

/// The look of each stretch of a text. Together they cover all of it.
pub fn source_looks(text: &str) -> Runs {
    let mut bytes = vec![Look::default(); text.len()];
    for (event, range) in with_addresses(text, source_events(text)) {
        // A block's own line break stays plain, or the empty line after it takes its height.
        let words = text[range.clone()].trim_end_matches(['\n', '\r']);
        let looks = &mut bytes[range.start..range.start + words.len()];
        if crate::spelling::destination(&event) {
            looks.iter_mut().for_each(|look| look.destination = true);
        }
        // The words in a block clear its mark, so that only the syntax around them keeps it.
        let mut markup = |change: &dyn Fn(&mut Look)| {
            for look in looks.iter_mut() {
                look.markup = true;
                change(look);
            }
        };
        match event {
            Event::Start(Tag::Heading { .. }) => markup(&|look| look.role = Role::Heading),
            Event::Start(Tag::Emphasis) => markup(&|look| {
                look.role = match look.role {
                    Role::Prose => Role::Italic,
                    Role::Strong => Role::StrongItalic,
                    role => role,
                }
            }),
            Event::Start(Tag::Strong) => markup(&|look| {
                look.role = match look.role {
                    Role::Prose => Role::Strong,
                    Role::Italic => Role::StrongItalic,
                    role => role,
                }
            }),
            Event::Start(Tag::Strikethrough) => markup(&|look| look.struck = true),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => markup(&|look| look.link = true),
            Event::Start(Tag::CodeBlock(_)) => markup(&|look| look.role = Role::CodeBlock),
            Event::Start(Tag::Table(_)) | Event::Html(_) | Event::InlineHtml(_) | Event::Rule => {
                markup(&|_| {});
            }
            Event::Start(Tag::TableHead) => {
                looks.iter_mut().for_each(|look| look.role = Role::Strong);
            }
            Event::Start(Tag::Item) => {
                let marker = words.find(char::is_whitespace).unwrap_or(words.len());
                looks[..marker]
                    .iter_mut()
                    .for_each(|look| look.markup = true);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                // The words of a callout stand upright.
                let (from, to) = match callout(words) {
                    Some(_) => (Role::Italic, Role::Prose),
                    None => (Role::Prose, Role::Italic),
                };
                for look in looks.iter_mut().filter(|look| look.role == from) {
                    look.role = to;
                }
                let mut leading = true;
                for (byte, look) in words.bytes().zip(looks) {
                    leading = byte == b'\n' || (leading && matches!(byte, b' ' | b'>'));
                    look.markup |= leading && byte == b'>';
                }
            }
            Event::Code(_) => {
                markup(&|look| look.role = Role::InlineCode);
                let ticks = words.len() - words.trim_start_matches('`').len();
                let code = &mut looks[ticks..words.len() - ticks];
                code.iter_mut().for_each(|look| look.markup = false);
            }
            Event::Text(_) => looks.iter_mut().for_each(|look| look.markup = false),
            _ => {}
        }
    }
    let word = |at: usize| {
        let Look { role, markup, .. } = bytes[at];
        !markup && !matches!(role, Role::InlineCode | Role::CodeBlock)
    };
    for part in highlights(text, word) {
        let looks = &mut bytes[part.clone()];
        let (last, count) = (part.len() - 2, looks.len());
        for (at, look) in looks.iter_mut().enumerate().take(count) {
            look.highlight = true;
            look.markup |= at < 2 || at >= last;
        }
    }
    for prompt in between(text, "{{", "}}") {
        bytes[prompt].iter_mut().for_each(|look| look.markup = true);
    }
    for mark in between(text, "<!-- splat:", "-->").filter(|mark| generated(&text[mark.clone()])) {
        bytes[mark].iter_mut().for_each(|look| look.folded = true);
    }
    let mut runs = Vec::new();
    let mut start = 0;
    for run in bytes.chunk_by(|a, b| a == b) {
        runs.push((start..start + run.len(), run[0]));
        start += run.len();
    }
    // An empty note still has a font, or the caret has no height.
    if runs.is_empty() {
        runs.push((0..0, Look::default()));
    }
    Arc::new(runs)
}

/// The words between two `==` in one paragraph, with the signs. `word`: a sign can stand at this byte.
pub fn highlights(text: &str, word: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let (mut found, mut open) = (Vec::new(), None);
    for (at, _) in text.match_indices("==").filter(|(at, _)| word(*at)) {
        let before = text[..at].chars().next_back().unwrap_or(' ');
        let after = text[at + 2..].chars().next().unwrap_or(' ');
        if before == '=' || after == '=' {
            continue;
        }
        let own = open.filter(|start: &usize| !text[*start..at].contains("\n\n"));
        match own {
            Some(start) if !before.is_whitespace() && !after.is_alphanumeric() => {
                found.push(start..at + 2);
                open = None;
            }
            _ if !after.is_whitespace() && !before.is_alphanumeric() => open = Some(at),
            _ => {}
        }
    }
    found
}

/// Each part from `open` to the first `close` after it.
fn between(text: &str, open: &str, close: &str) -> impl Iterator<Item = Range<usize>> {
    let mut rest = 0;
    std::iter::from_fn(move || {
        let start = rest + text[rest..].find(open)?;
        rest = start + text[start..].find(close)? + close.len();
        Some(start..rest)
    })
}

/// Whether Splat wrote the mark (`timeline::checks::RoadMark::comment`). A mark that the DM
/// typed stays in view.
fn generated(mark: &str) -> bool {
    let words = mark.trim_start_matches("<!-- splat:");
    let words: Vec<_> = words.trim_end_matches("-->").split_whitespace().collect();
    let ["check", journey, at, sum] = words[..] else {
        return false;
    };
    let holds = |word: &str, name: &str, test: fn(&u8) -> bool| {
        let value = word.strip_prefix(name);
        value.is_some_and(|value| !value.is_empty() && value.as_bytes().iter().all(test))
    };
    holds(journey, "journey=", |_| true)
        && holds(at, "at=", u8::is_ascii_digit)
        && holds(sum, "sum=", u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Role::*;

    #[test]
    fn every_character_stays_in_order_whatever_the_markup() {
        for text in [
            "",
            "\n",
            "plain",
            "# Head\n\nbody\n",
            "**unfinished *markup `here\n\n```\nunclosed fence",
            "Ünïcödé *ïtalic* — **bøld** [[Tïmeline#^t-1|wörds]] `cödé` ⅔\n",
            "- \n- \n- a\n\n1. one\n   - nested\n",
            "> quote\n> > deeper\n>\n",
            "| a | b |\n|---|---|\n| 1 | *2* |\n",
            "line\r\n\r\n## Head\r\n\r\n- item\r\n",
            "<!-- comment -->\n\n---\n\n![alt](a.png) <b>x</b> ~~old~~\n",
        ] {
            let mut at = 0;
            for (range, _) in source_looks(text).iter() {
                assert_eq!(range.start, at, "{text:?}");
                at = range.end;
            }
            assert_eq!(at, text.len(), "{text:?}");
        }
    }

    /// The words of each text without the syntax around them, and their looks.
    #[test]
    fn words_show_as_themselves_and_their_marks_are_quiet() {
        for (text, words) in [
            (
                "# Session 4\n\n## What happened\n\n#### Later\n\nBody",
                &[
                    ("Session 4", Heading),
                    ("What happened", Heading),
                    ("Later", Heading),
                    ("Body", Prose),
                ][..],
            ),
            (
                "*Who?* **who** ***both*** **a _word_**",
                &[
                    ("Who?", Italic),
                    ("who", Strong),
                    ("both", StrongItalic),
                    ("a", Strong),
                    ("word", StrongItalic),
                ],
            ),
            ("**not bold yet", &[("**not bold yet", Prose)]),
            (
                "At [[Timeline#^t-1a2b|Bridge Ambush]] on [the map](https://example.com).",
                &[
                    ("At", Prose),
                    ("Bridge Ambush", Prose),
                    ("on", Prose),
                    ("the map", Prose),
                    (".", Prose),
                ],
            ),
            (
                "Roll `1d20 *2*`\n\n```\n# no heading\n```\n",
                &[
                    ("Roll", Prose),
                    ("1d20 *2*", InlineCode),
                    ("# no heading", CodeBlock),
                ],
            ),
            (
                "- first\n- second\n",
                &[("first", Prose), ("second", Prose)],
            ),
            (
                "> *a* said\n> again\n",
                &[("a", Italic), ("said", Italic), ("again", Italic)],
            ),
            (
                "> Fog\n> > [!secret]\n> > the *key*\n",
                &[
                    ("Fog", Italic),
                    ("[!secret]", Prose),
                    ("the", Prose),
                    ("key", Italic),
                ],
            ),
        ] {
            let runs = source_looks(text);
            let shown = runs.iter().filter(|(_, look)| !look.markup);
            let shown = shown.map(|(range, look)| (text[range.clone()].trim(), look.role));
            let shown: Vec<_> = shown.filter(|(words, _)| !words.is_empty()).collect();
            assert_eq!(shown, words, "{text:?}");
            for (range, look) in runs.iter() {
                let link = ["Bridge Ambush", "the map"].contains(&&text[range.clone()]);
                assert!(look.link || !link, "{text:?}");
            }
        }
        // The caret on the line after a heading has its usual height.
        assert_eq!(source_looks("## Head\n").last().unwrap().1, Look::default());
    }

    #[test]
    fn two_signs_highlight_the_words_between_them() {
        for (text, marked) in [
            (
                "Take ==the *left* door== now.",
                &["==the *left* door=="][..],
            ),
            ("==a== and ==b==", &["==a==", "==b=="]),
            ("if x==5 and y==6", &[]),
            ("a == b == c", &[]),
            ("`==a==` and ==b", &[]),
            ("==a\n\nb==", &[]),
            ("Title\n===\n\n==a==", &["==a=="]),
        ] {
            let runs = source_looks(text);
            let parts = runs.chunk_by(|(_, a), (_, b)| a.highlight == b.highlight);
            let parts = parts.filter(|part| part[0].1.highlight);
            let parts = parts.map(|part| &text[part[0].0.start..part[part.len() - 1].0.end]);
            assert_eq!(parts.collect::<Vec<_>>(), marked, "{text:?}");
        }
    }

    #[test]
    fn only_splats_own_generated_mark_folds() {
        let mark = "<!-- splat:check journey=t-road at=24 sum=12345678 -->";
        let text = format!(
            "- [[Ambush]] {mark} Bring silver.\n- <!-- my note -->\n<!-- splat:rolls key=weather dice=1d6 -->\n- <!-- splat:hello -->\n- <!-- splat:check at=x -->\n- <!-- splat:check journey=t at=24 sum=zz -->\n- <!-- splat:check journey=t\n"
        );
        let runs = source_looks(&text);
        let folded = runs.iter().filter(|(_, look)| look.folded);
        let folded: String = folded.map(|(range, _)| &text[range.clone()]).collect();
        assert_eq!(folded, mark);
    }
}
