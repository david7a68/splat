//! One search over the names, the facts and the text of entries. An entry must have each part of
//! what the DM asks for, in any of the three. The indexes answer: only a rank reads a name.
use super::asked::{Asked, Part, is_number, one_letter};
use super::{
    Fit, Postings, Rank, SearchIndex, assign, fts::Vocabulary, name_rank, typos_allowed, words,
};
use crate::content::creature_filter::{FactIndex, Filter};
#[cfg(any(test, feature = "test-support"))]
use crate::content::work::{EntryWork, entry_work};
use roaring::MultiOps;
pub use roaring::RoaringBitmap;
use std::collections::BTreeSet;

/// One way that a text can have a part of a search.
#[derive(Clone, Debug, PartialEq)]
pub enum Form {
    /// These words anywhere. No longer number goes on after them: `cr 1` is not in `cr 1/4`.
    Text(String),
    /// A word that starts so.
    Start(String),
    Word(String),
}

impl Form {
    pub fn words(&self) -> &str {
        let (Self::Text(words) | Self::Start(words) | Self::Word(words)) = self;
        words
    }

    /// The first four bytes are the whole test.
    pub fn is_plain(&self) -> bool {
        matches!(self, Self::Text(words) if words.len() <= 4 && !ends_in_number(words))
    }

    pub fn is_in(&self, text: &str) -> bool {
        let words = self.words();
        if matches!(self, Self::Text(_)) {
            return has_words(text, words);
        }
        text.match_indices(words).any(|(at, _)| {
            let ends = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            let starts = || ends(text[..at].chars().next_back());
            let whole = || ends(text[at + words.len()..].chars().next());
            starts() && (matches!(self, Self::Start(_)) || whole())
        })
    }
}

/// The words start or end with a number, which must be whole there.
pub(super) fn ends_in_number(words: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    words.starts_with(digit) || words.ends_with(digit)
}

/// The text has these words, and no longer number goes on at their ends.
pub(super) fn has_words(text: &str, words: &str) -> bool {
    if !ends_in_number(words) {
        return text.contains(words);
    }
    let cuts = |at: usize, end: usize| {
        let digit = |c: char| c.is_ascii_digit();
        words.starts_with(digit) && in_number(text, at)
            || words.ends_with(digit) && in_number(text, end)
    };
    let mut places = text.match_indices(words);
    places.any(|(at, _)| !cuts(at, at + words.len()))
}

/// This place is between two parts of one number, as in `1|5`, `1|/4` and `5.|2`. The end of a
/// sentence is not: `15|.`.
pub(super) fn in_number(text: &str, at: usize) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let sign = |c: Option<char>| matches!(c, Some('/' | '.' | ','));
    let (mut before, mut after) = (text[..at].chars().rev(), text[at..].chars());
    let (last, next) = (before.next(), after.next());
    match (digit(last), digit(next)) {
        (true, false) => sign(next) && digit(after.next()),
        (false, true) => sign(last) && digit(before.next()),
        (last, next) => last && next,
    }
}

/// The texts that a search reads.
pub trait Texts {
    /// The entries whose text has one of the forms.
    fn holding(&self, forms: &[Form]) -> RoaringBitmap;
    fn vocabulary(&self, read: &mut dyn FnMut(&Vocabulary));
}

/// A search of names and facts only.
impl Texts for () {
    fn holding(&self, _: &[Form]) -> RoaringBitmap {
        RoaringBitmap::new()
    }

    fn vocabulary(&self, _: &mut dyn FnMut(&Vocabulary)) {}
}

/// The line of each entry (its name, then its facts, in lower case) and its numbers.
#[derive(Clone)]
pub struct Shelf {
    pub lines: SearchIndex,
    pub facts: FactIndex,
}

/// A part of a search and the entries that have it in their line.
#[derive(Clone)]
struct Had {
    part: Part,
    /// Its word and the other forms of it, or its words together.
    words: Vec<String>,
    line: RoaringBitmap,
    /// The entries that have it as a number, and not as words.
    number: Option<RoaringBitmap>,
    /// The words close to it, and the entries that have one of them in their line.
    close: Vec<Form>,
    near: RoaringBitmap,
}

/// More parts than this are as far from a name as any: ten tiers come before them.
const FURTHEST: usize = u8::MAX as usize - 10;

/// The entries that a search finds, in no order.
#[derive(Clone)]
pub struct Answer {
    /// The words as typed, and without the small words.
    phrases: Vec<String>,
    parts: Vec<Had>,
    /// Their text has the words as typed.
    phrase: RoaringBitmap,
    pub typed: RoaringBitmap,
    /// Only a word close to a typed one brings them in.
    pub close: RoaringBitmap,
}

fn all(sets: impl Iterator<Item = RoaringBitmap>) -> RoaringBitmap {
    sets.collect::<Vec<_>>().intersection()
}

impl Shelf {
    pub fn search(&self, asked: Asked, text: &impl Texts) -> Answer {
        let parts: Vec<_> = asked
            .parts
            .into_iter()
            .map(|part| self.had(part, text))
            .collect();
        let in_text = |part: &Had| match &part.part {
            Part::Word(word) if one_letter(word) => RoaringBitmap::new(),
            Part::Word(word) => {
                let own = match is_number(word) {
                    true => Form::Text(word.clone()),
                    false => Form::Start(word.clone()),
                };
                let forms = part.words[1..].iter().cloned().map(Form::Word);
                text.holding(&[own].into_iter().chain(forms).collect::<Vec<_>>())
            }
            Part::Together(words) | Part::Number(.., words) => {
                text.holding(&[Form::Text(words.clone())])
            }
        };
        let texts: Vec<_> = parts.iter().map(in_text).collect();
        let phrases = asked.phrases.iter().filter(|phrase| !one_letter(phrase));
        let phrases: Vec<_> = phrases.cloned().map(Form::Text).collect();
        let phrase = text.holding(&phrases);
        let each = parts.iter().zip(&texts);
        let mut typed = all(each.clone().map(|(part, text)| &part.line | text));
        typed |= &phrase | self.lines.holding(&phrases);
        let mut close = RoaringBitmap::new();
        if parts.iter().any(|part| !part.close.is_empty()) {
            close = all(parts.iter().map(|part| &part.line | &part.near));
            if typed.is_empty() {
                let near = |(part, own): (&Had, &RoaringBitmap)| {
                    &part.line | &part.near | own | text.holding(&part.close)
                };
                close |= all(each.map(near));
            }
            close -= &typed;
        }
        Answer {
            phrases: asked.phrases,
            parts,
            phrase,
            typed,
            close,
        }
    }

    /// The entries with these names and facts, in no order. The caller still checks the facts
    /// asked for by name and the filter. None: nothing is asked, so each entry fits.
    pub fn by_line(&self, asked: Asked, filter: &Filter, flat: bool) -> Option<Vec<(Rank, u32)>> {
        if asked.has_words() {
            let answer = self.search(asked, &());
            let found = answer.typed.iter().chain(&answer.close);
            return Some(found.map(|at| (self.rank(&answer, at, flat), at)).collect());
        }
        let lists = [
            self.facts.filter_candidates(filter),
            self.facts.term_candidates(&asked.facts),
        ];
        let found = Postings::narrowest(lists, |_| None)?;
        Some(found.iter().map(|&at| (Rank::typed(0), at)).collect())
    }

    fn had(&self, part: Part, text: &impl Texts) -> Had {
        let (word, words) = match &part {
            Part::Word(word) => {
                let other_forms = !one_letter(word) && !is_number(word);
                (other_forms.then_some(word), word)
            }
            Part::Together(words) | Part::Number(.., words) => (None, words),
        };
        let read = |use_words: &mut dyn FnMut(&Vocabulary)| {
            self.lines.vocabulary(use_words);
            text.vocabulary(use_words);
        };
        let (mut forms, mut near, mut close) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
        if let Some(word) = word {
            read(&mut |known| {
                known.forms(word, &mut forms);
                near.append(&mut known.nearby(word, typos_allowed(word)));
            });
            near.retain(|other| !other.starts_with(word.as_str()) && !forms.contains(other));
            let mut others = BTreeSet::new();
            read(&mut |known| near.iter().for_each(|near| known.forms(near, &mut others)));
            close.extend(near.into_iter().map(Form::Start));
            close.extend(others.into_iter().map(Form::Word));
        }
        let mut own = vec![Form::Text(words.clone())];
        own.extend(forms.iter().cloned().map(Form::Word));
        let mut line = match one_letter(words) {
            true => self.lines.named(&Form::Start(words.clone())),
            false => self.lines.holding(&own),
        };
        let mut own_number = None;
        if let Part::Number(number, range, _) = &part {
            let with: RoaringBitmap = self.facts.in_range(*number, *range).read().iter().collect();
            line |= &with;
            own_number = Some(with);
        }
        let own = [words.clone()].into_iter().chain(forms);
        Had {
            words: own.collect(),
            part,
            line,
            number: own_number,
            near: self.lines.holding(&close),
            close,
        }
    }

    /// How well an entry that the search found fits. `flat`: a word of the name is as good as a
    /// piece of one, for creatures.
    pub fn rank(&self, answer: &Answer, at: u32, flat: bool) -> Rank {
        #[cfg(any(test, feature = "test-support"))]
        entry_work(EntryWork::Rank);
        let line = self.lines.text(at as usize);
        let name = line.split('\n').next().unwrap_or_default();
        let far = answer.far(at).min(FURTHEST) as u8;
        if !answer.typed.contains(at) {
            return Rank::typo(match (far, answer.in_name(name, true)) {
                (0, Some(whole)) => u8::from(!whole),
                (0, None) => 2,
                (far, _) => 2 + far,
            });
        }
        // All that the DM typed comes before the words without the small ones: `the raven`.
        let tiers = (0..).step_by(4).zip(&answer.phrases);
        let tier = tiers.filter_map(|(from, phrase)| {
            let tier = name_rank(name, phrase)?;
            Some(from + if flat { tier.min(2) } else { tier })
        });
        Rank::typed(tier.min().unwrap_or_else(|| match far {
            0 if answer.in_name(name, false).is_some() => 8,
            0 => 9,
            _ if answer.phrase.contains(at) => 10,
            far => 10 + far,
        }))
    }
}

impl Answer {
    /// The parts that the line of an entry does not have.
    fn missing(&self, at: u32) -> impl Iterator<Item = &Had> {
        let close = !self.typed.contains(at);
        let has = move |part: &Had| part.line.contains(at) || close && part.near.contains(at);
        self.parts.iter().filter(move |part| !has(part))
    }

    /// How many parts are only in the text of an entry, or words in place of its number.
    fn far(&self, at: u32) -> usize {
        let words = |part: &&Had| part.number.as_ref().is_some_and(|own| !own.contains(at));
        let said = self.parts.iter().filter(|part| part.line.contains(at));
        self.missing(at).count() + said.filter(words).count()
    }

    /// Each part has a word of the name for itself. True when no word of the name is left, but
    /// for what stands in brackets: `Grappled [Condition]`.
    fn in_name(&self, name: &str, close: bool) -> Option<bool> {
        let names: Vec<_> = words(name).collect();
        let mut fits = Vec::new();
        for had in &self.parts {
            match &had.part {
                Part::Number(..) => return None,
                Part::Together(words) if name.contains(words) => {}
                Part::Together(_) => return None,
                Part::Word(word) => {
                    let near = |name: &str| close && had.close.iter().any(|form| form.is_in(name));
                    let fit = |name: &&str| {
                        let fits = !is_number(word) && name.starts_with(word.as_str())
                            || had.words.iter().any(|form| form == name)
                            || near(name);
                        fits.then_some(Fit::Start)
                    };
                    fits.push(names.iter().map(fit).collect::<Vec<_>>());
                }
            }
        }
        let whole = words(name.split(" [").next().unwrap_or(name)).count();
        let fits_all = fits.len() <= names.len() && assign(&fits, Fit::Start);
        fits_all.then_some(fits.len() >= whole)
    }

    /// A part of the search is only in the text of the entry.
    pub fn from_text(&self, at: u32) -> bool {
        self.missing(at).next().is_some()
    }

    /// The words to look for in the text of an entry.
    pub fn text_words(&self, at: u32) -> Vec<String> {
        let close = !self.typed.contains(at);
        let words = self.missing(at).flat_map(|part| {
            let near = part.close.iter().filter(move |_| close).map(Form::words);
            part.words.iter().map(String::as_str).chain(near)
        });
        let words: Vec<_> = words.map(str::to_owned).collect();
        match self.phrase.contains(at) {
            true => self.phrases.clone(),
            false => words,
        }
    }

    /// All the words that a name or a fact can have.
    pub fn words(&self) -> Vec<String> {
        self.parts
            .iter()
            .flat_map(|part| part.words.clone())
            .collect()
    }
}
