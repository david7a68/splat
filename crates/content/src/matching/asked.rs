//! What the DM asks for with the words of a search. Every page reads them here, so the same words
//! mean the same everywhere.
use super::words;
use crate::content::creature_filter::{Number, Query, Range, quoted_tokens};

/// These say nothing about an entry. They count only in the words as typed.
const SMALL: [&str; 20] = [
    "a", "an", "and", "are", "at", "by", "for", "from", "i", "in", "is", "of", "on", "or", "that",
    "the", "this", "to", "was", "with",
];
/// Words that start with one of these are a question.
const QUESTION: [&str; 12] = [
    "can", "did", "do", "does", "how", "what", "when", "where", "which", "who", "whose", "why",
];
/// These say nothing about an entry in a question.
const IN_QUESTION: [&str; 20] = [
    "about", "could", "far", "it", "long", "many", "mean", "means", "much", "said", "say", "says",
    "should", "they", "we", "will", "work", "works", "would", "you",
];

/// `type:` takes these too. The line of each entry has its kind as a word.
const KINDS: [&str; 14] = [
    "creature",
    "monster",
    "spell",
    "item",
    "rule",
    "class",
    "species",
    "background",
    "feat",
    "encounter",
    "npc",
    "location",
    "organization",
    "event",
];

/// These can stand beside a word.
const SIGNS: [char; 5] = [',', '.', ':', '?', '!'];

/// One thing that an entry must have.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// A word, the start of one, or another form of it.
    Word(String),
    /// What the DM put in quotes, a number with its sign (`+1`), or with its name (`dc 15`).
    Together(String),
    /// A number of an entry, as `cr 3` is, or these words together. Another word and a number stand
    /// apart: `lantern 3` finds `Session 3: The Lantern`.
    Number(Number, Range, String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    /// The words as typed, and then without the small words when that differs.
    pub phrases: Vec<String>,
    pub parts: Vec<Part>,
    /// The facts asked for by name (`cr:3`). Only these hide an entry that has all the parts.
    pub facts: Query,
}

impl Asked {
    pub fn read(typed: &str) -> Self {
        let mut facts = Query::default();
        let mut tokens = quoted_tokens(&typed.to_lowercase());
        for (token, _) in &mut tokens {
            let kind = token.strip_prefix("type:").filter(|kind| {
                KINDS.contains(kind) || KINDS.contains(&kind.strip_suffix('s').unwrap_or(kind))
            });
            if let Some(kind) = kind {
                *token = kind.to_owned();
            }
        }
        tokens.retain(|(token, quoted)| *quoted || !facts.take(token));
        let joined = |tokens: &[(String, bool)]| {
            let words: Vec<_> = tokens.iter().map(|(token, _)| token.as_str()).collect();
            words.join(" ")
        };
        let mut phrases = vec![joined(&tokens)];
        let bare = |token: &str| token.trim_matches(SIGNS).to_owned();
        let first = tokens.first().map(|(first, _)| bare(first));
        let question = first.is_some_and(|first| QUESTION.contains(&first.as_str()));
        let last = tokens.len().saturating_sub(1);
        let says = |(at, (token, quoted)): &(usize, &(String, bool))| {
            let token = &*bare(token);
            // The last word can be the start of a longer one: `dragon a`.
            let small = SMALL.contains(&token) && (*at != last || token.len() > 2);
            let asks = question && (QUESTION.contains(&token) || IN_QUESTION.contains(&token));
            *quoted || !small && !asks
        };
        let kept = tokens.iter().enumerate().filter(says);
        let kept: Vec<_> = kept.map(|(_, token)| token.clone()).collect();
        if !kept.is_empty() && kept.len() < tokens.len() {
            phrases.push(joined(&kept));
            tokens = kept;
        }
        phrases.retain(|phrase| !phrase.is_empty());
        Self {
            phrases,
            parts: parts(&tokens),
            facts,
        }
    }

    /// Words, and not only facts by name.
    pub fn has_words(&self) -> bool {
        !self.phrases.is_empty()
    }
}

/// It is in every text, so it finds only names with a word that starts with it.
pub(super) fn one_letter(words: &str) -> bool {
    words.len() == 1 && !words.starts_with(|c: char| c.is_ascii_digit())
}

/// It stands for itself: `3` is not the start of `30`.
pub(super) fn is_number(word: &str) -> bool {
    word.bytes().all(|c| c.is_ascii_digit())
}

/// A number with its sign or its parts is one thing: `+1`, `1/4`, `5.2.1`.
fn is_whole(token: &str) -> bool {
    let digits = token.trim_start_matches(['+', '-', '−']);
    let digit = |c: char| c.is_ascii_digit();
    digits.starts_with(digit)
        && digits.ends_with(digit)
        && digits.chars().all(|c| digit(c) || "/.,".contains(c))
        && !is_number(token)
}

fn parts(tokens: &[(String, bool)]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = tokens.iter().peekable();
    while let Some((token, quoted)) = rest.next() {
        let number = |(next, quoted): &&(String, bool)| {
            let next = next.trim_end_matches(SIGNS);
            let (number, word) = Number::named(token).filter(|_| !quoted)?;
            let range = Number::range(next)?;
            let words = format!("{word} {next}");
            Some(match number {
                Some(number) => Part::Number(number, range, words),
                None => Part::Together(words),
            })
        };
        if *quoted {
            parts.push(Part::Together(token.clone()));
        } else if let Some(number) = rest.peek().and_then(number) {
            rest.next();
            parts.push(number);
        } else if is_whole(token.trim_end_matches(SIGNS)) {
            let number = token.trim_end_matches(SIGNS);
            parts.push(Part::Together(number.to_owned()));
        } else {
            // `keeper's` is the word `keeper`.
            let letters = words(token).all(one_letter);
            let whole = words(token).filter(|word| letters || !one_letter(word));
            parts.extend(whole.map(|word| Part::Word(word.to_owned())));
        }
    }
    if parts.is_empty() {
        let signs = tokens.iter().map(|(token, _)| token.clone());
        parts.extend(signs.map(Part::Together));
    }
    parts
}

/// What the forms of one word share: `split` for `splits` and `splitting`. It is the start of each.
pub fn stem(word: &str) -> &str {
    const VOWELS: &[char] = &['a', 'e', 'i', 'o', 'u'];
    let long = |rest: &&str| {
        rest.len() > 2
            && (rest.contains(|c: char| VOWELS.contains(&c) || c == 'y' || !c.is_ascii()))
    };
    let cut = |end: &str, not: &[char]| {
        let rest = word.strip_suffix(end).filter(long)?;
        (!rest.ends_with(not)).then_some(rest)
    };
    let cut = cut("ing", &[])
        .or_else(|| cut("ed", &['e']))
        .or_else(|| cut("es", &['e']))
        .or_else(|| cut("s", &['s']));
    let mut stem = cut.unwrap_or(word);
    if stem.len() > 3 {
        let mut ends = stem.char_indices().rev();
        if let (Some((at, last)), Some((_, before))) = (ends.next(), ends.next())
            && last == before
            && !VOWELS.contains(&last)
        {
            stem = &stem[..at];
        }
        stem = stem.strip_suffix('e').unwrap_or(stem);
    }
    let rest = stem.strip_suffix(['y', 'i']);
    let rest = rest.filter(|rest| rest.len() > 1 && !rest.ends_with(VOWELS));
    rest.unwrap_or(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_parts_pairs_and_facts() {
        let read = |typed: &str| {
            let asked = Asked::read(typed);
            let parts = asked.parts.iter().map(|part| match part {
                Part::Word(word) => word.clone(),
                Part::Together(words) => format!("[{words}]"),
                Part::Number(number, _, words) => format!("{number:?}[{words}]"),
            });
            let facts = if asked.facts.names_facts() { " +" } else { "" };
            parts.collect::<Vec<_>>().join(" ") + facts
        };
        for (typed, parts) in [
            ("How does Grapple work?", "grapple"),
            ("what did the abbess say", "abbess"),
            ("the who", "who"),
            // Small words alone all count.
            ("of the", "of the"),
            ("i", "i"),
            ("dragon a", "dragon a"),
            ("dragon at the gate", "dragon gate"),
            ("lvl 3 spell fire", "Level[level 3] spell fire"),
            ("cr 1/4", "Challenge[cr 1/4]"),
            ("cr 3-5 undead", "Challenge[cr 3-5] undead"),
            ("DC 15, perception", "[dc 15] perception"),
            ("hp 22 guard", "[hp 22] guard"),
            ("lantern 3", "lantern 3"),
            ("level 3: fiend", "Level[level 3] fiend"),
            ("potion 2d4", "potion 2d4"),
            ("2 goblins", "2 goblins"),
            ("+1 longsword", "[+1] longsword"),
            ("longsword, +1.", "longsword [+1]"),
            ("srd 5.2.1", "srd [5.2.1]"),
            ("1/4", "[1/4]"),
            ("level-3 spell", "level 3 spell"),
            ("\"delayed blast", "[delayed blast]"),
            ("cr:3 undead", "undead +"),
            ("the keeper’s-ledger", "keeper ledger"),
            ("?", "[?]"),
            ("", ""),
        ] {
            assert_eq!(read(typed), parts, "{typed}");
        }
        assert_eq!(Asked::read("The Who").phrases, ["the who", "who"]);
    }

    #[test]
    fn forms_of_a_word_share_a_start() {
        for forms in [
            &["split", "splits", "splitting"][..],
            &["grapple", "grapples", "grappled", "grappling"],
            &["fly", "flies", "flying"],
            &["class", "classes"],
            &["abbess", "abbesses"],
            &["fire", "fires", "fired", "firing"],
            &["horse", "horses"],
            &["spell", "spells"],
            &["côté", "côtés"],
        ] {
            let shared = stem(forms[0]);
            for form in forms {
                assert_eq!(stem(form), shared, "{form}");
                assert!(form.starts_with(shared), "{form}");
            }
        }
        for (a, b) in [
            ("speed", "spe"),
            ("king", "k"),
            ("string", "str"),
            ("the", "th"),
        ] {
            assert_ne!(stem(a), b, "{a}");
        }
    }
}
