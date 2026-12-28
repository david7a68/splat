//! One search over the names, the facts and the text of entries. An entry must have each part of
//! what the DM asks for, in any of the three. The indexes answer: only a rank reads a name.
use super::asked::{Asked, Part, is_number, one_letter, stem};
use super::labels::{Spellings, name_length};
use super::{Labels, Rank, SearchIndex, assign, fts::Vocabulary, name_rank, typos_allowed, words};
use crate::content::creature_filter::FactIndex;
#[cfg(any(test, feature = "test-support"))]
use crate::content::work::{EntryWork, entry_work};
pub use roaring::{MultiOps, RoaringBitmap};
use std::collections::{BTreeMap, BTreeSet};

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
        has_word(text, words, matches!(self, Self::Word(_)))
    }
}

/// A word of the text starts so, or is the whole word.
fn has_word(text: &str, word: &str, whole: bool) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let ends = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        let starts = || ends(text[..at].chars().next_back());
        starts() && (!whole || ends(text[at + word.len()..].chars().next()))
    })
}

/// The words start or end with a number, which must be whole there.
pub(super) fn ends_in_number(words: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    words.starts_with(digit) || words.ends_with(digit)
}

/// The text has these words, and no longer number goes on at their ends.
pub fn has_words(text: &str, words: &str) -> bool {
    if !ends_in_number(words) {
        return text.contains(words);
    }
    let mut places = text.match_indices(words);
    places.any(|(at, _)| !cuts_number(text, at..at + words.len()))
}

/// This place starts or ends inside a number: `cr 1` in `cr 1/4`.
pub fn cuts_number(text: &str, at: std::ops::Range<usize>) -> bool {
    let (digit, words) = (|c: char| c.is_ascii_digit(), &text[at.clone()]);
    words.starts_with(digit) && in_number(text, at.start)
        || words.ends_with(digit) && in_number(text, at.end)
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
    /// The entries whose text has one of the forms, of these entries only.
    fn holding(&self, forms: &[Form], of: Option<&RoaringBitmap>) -> RoaringBitmap;
    fn vocabulary(&self, read: &mut dyn FnMut(&Vocabulary));
}

/// A search of names and facts only.
impl Texts for () {
    fn holding(&self, _: &[Form], _: Option<&RoaringBitmap>) -> RoaringBitmap {
        RoaringBitmap::new()
    }

    fn vocabulary(&self, _: &mut dyn FnMut(&Vocabulary)) {}
}

/// The line of each entry (its names with a tab between them, then its facts, in lower case) and
/// its numbers.
#[derive(Clone, Default)]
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
    text: RoaringBitmap,
    /// The entries that have it as a number, and not as words.
    number: Option<RoaringBitmap>,
    /// The words close to it, and the entries that have one of them in their line.
    close: Vec<Form>,
    near: RoaringBitmap,
}

impl Had {
    /// A word of a name is this one, the start of it or another form.
    fn fits(&self, name: &str) -> bool {
        let starts = |word: &String| !is_number(word) && name.starts_with(word.as_str());
        starts(&self.words[0]) || self.words.iter().any(|form| form == name)
    }
}

/// The headings at one position in each note. A change to the text
/// replaces only the headings of that note.
#[derive(Clone, Default)]
pub struct HeadingNames {
    names: Labels,
    notes: RoaringBitmap,
}

impl HeadingNames {
    pub fn replace(&mut self, at: usize, old: &str, new: &str) {
        let lower = |s: &str| {
            if s.is_empty() {
                vec![]
            } else {
                vec![s.to_lowercase()]
            }
        };
        self.names.replace(at, &lower(old), &lower(new));
        if new.is_empty() {
            self.notes.remove(at as u32);
        } else {
            self.notes.insert(at as u32);
        }
    }

    /// A heading has a rank only when its parent is a match.
    pub fn ranks(
        &self,
        answer: &Answer,
        name: impl Fn(u32) -> String,
    ) -> BTreeMap<Rank, RoaringBitmap> {
        let mut ranks = BTreeMap::<Rank, RoaringBitmap>::new();
        let mut typed = &self.notes & &answer.typed;
        let mut close = &self.notes & &answer.close;
        if plain_words(&answer.parts, &answer.phrases) {
            answer.group_names(&self.names, &RoaringBitmap::new(), &mut typed, &mut ranks);
            answer.group_words(&self.names, true, &mut close, &mut ranks);
        } else {
            for at in typed | close {
                #[cfg(any(test, feature = "test-support"))]
                entry_work(EntryWork::Rank);
                if let Some(rank) = answer.name_rank(at, &name(at), false) {
                    ranks.entry(rank).or_default().insert(at);
                }
            }
        }
        ranks
    }
}

fn take_group(
    ranks: &mut BTreeMap<Rank, RoaringBitmap>,
    left: &mut RoaringBitmap,
    rank: Rank,
    set: RoaringBitmap,
) {
    let group = &*left & &set;
    if !group.is_empty() {
        *left -= &group;
        ranks.insert(rank, group);
    }
}

/// One or two ordinary words remain after dropping small words and
/// a final question mark. Both phrases still count when ranking names.
fn plain_words(parts: &[Had], phrases: &[String]) -> bool {
    let ([phrase] | [_, phrase]) = phrases else {
        return false;
    };
    let phrase = phrase.strip_suffix('?').unwrap_or(phrase);
    matches!(parts, [_] | [_, _])
        && parts
            .iter()
            .all(|part| matches!(&part.part, Part::Word(word) if !ends_in_number(word)))
        && phrase
            .split(' ')
            .eq(parts.iter().map(|part| part.words[0].as_str()))
}

/// More parts than this are as far from a name as any: eleven tiers come before them.
const FURTHEST: usize = u8::MAX as usize - 11;

/// The entries that a search finds, in no order.
#[derive(Clone)]
pub struct Answer {
    /// The words as typed, and without the small words.
    phrases: Vec<String>,
    /// The same with another form of one word, with its place in `phrases`: `dire wolf` for
    /// `dire wolves`.
    other_forms: Vec<(usize, String)>,
    parts: Vec<Had>,
    /// The words as typed occur in the text and can affect the answer.
    phrase: RoaringBitmap,
    pub typed: RoaringBitmap,
    /// Only a word close to a typed one brings them in.
    pub close: RoaringBitmap,
}

fn other_forms(phrases: &[String], parts: &[Had]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (at, phrase) in phrases.iter().enumerate() {
        let typed: Vec<_> = phrase.split(' ').collect();
        for part in parts {
            let Some(place) = typed.iter().position(|word| *word == part.words[0]) else {
                continue;
            };
            for form in &part.words[1..] {
                let mut words = typed.clone();
                words[place] = form;
                out.push((at, words.join(" ")));
            }
        }
    }
    out
}

fn all(sets: impl Iterator<Item = RoaringBitmap>) -> RoaringBitmap {
    sets.collect::<Vec<_>>().intersection()
}

impl Shelf {
    pub fn search(&self, asked: Asked, text: &impl Texts) -> Answer {
        let mut answer = self.look(asked, text, None);
        let none = answer.typed.is_empty();
        self.look_close(&mut answer, text, None, none);
        answer
    }

    /// The entries that have all the parts as typed. `of`: only these entries, and each of them
    /// when there are no words.
    pub fn look(&self, asked: Asked, text: &impl Texts, of: Option<&RoaringBitmap>) -> Answer {
        let parts = asked.parts.into_iter();
        let parts: Vec<_> = parts.map(|part| self.had(part, text, of)).collect();
        let phrases = asked.phrases.iter().filter(|phrase| !one_letter(phrase));
        let phrases: Vec<_> = phrases.cloned().map(Form::Text).collect();
        let ordinary = self.lines.fields.is_some() && plain_words(&parts, &asked.phrases);
        // For a single spelling, a hit in the line already gives the
        // best available rank and the exact words to mark. A World note
        // often repeats its name in the first heading of its text.
        let rest = match (parts.as_slice(), phrases.as_slice()) {
            ([part], [Form::Text(phrase)])
                if part.words.len() == 1
                    && matches!(&part.part, Part::Word(word) if word == phrase && !ends_in_number(word)) =>
            {
                self.missing(of, &part.line)
            }
            ([a, b], [Form::Text(phrase)]) if ordinary && self.lines.at_most(phrase) > 32 => {
                // An exact phrase already in the title has no excerpt.
                // An alias or a path can still need one beside the title.
                self.lines.fields.as_ref().and_then(|lines| {
                    let shown = lines.names.in_title(phrase) & &a.line & &b.line;
                    self.missing(of, &shown)
                })
            }
            _ => None,
        };
        let phrase = text.holding(&phrases, rest.as_ref().or(of));
        let mut typed = all(parts.iter().map(|part| &part.line | &part.text));
        typed |= &phrase;
        // A literal phrase already implies each word in the line, except
        // for a single letter, which normally finds only names.
        if !ordinary || parts.iter().any(|part| one_letter(&part.words[0])) {
            typed |= self.lines.holding(&phrases, of);
        }
        if asked.phrases.is_empty() {
            typed = of.cloned().unwrap_or_default();
        }
        let other_forms = other_forms(&asked.phrases, &parts);
        Answer {
            phrases: asked.phrases,
            other_forms,
            parts,
            phrase,
            typed,
            close: RoaringBitmap::new(),
        }
    }

    /// The entries that only a word close to a typed one brings in. `read`: their text counts,
    /// because nothing fits as typed.
    pub fn look_close(
        &self,
        answer: &mut Answer,
        text: &impl Texts,
        of: Option<&RoaringBitmap>,
        read: bool,
    ) {
        let parts = &mut answer.parts;
        if parts.iter().all(|part| part.close.is_empty()) {
            return;
        }
        for part in parts.iter_mut() {
            part.near = self.lines.holding(&part.close, of);
        }
        let near = |part: &Had| {
            let mut found = &part.line | &part.near;
            if read {
                found |= &part.text;
                if !part.close.is_empty() {
                    // The body often repeats the title and headings. A
                    // correction there can only add a remaining entry.
                    let rest = self.missing(of, &found);
                    found |= text.holding(&part.close, rest.as_ref().or(of));
                }
            }
            found
        };
        answer.close = all(parts.iter().map(near)) - &answer.typed;
    }

    /// Only the text of remaining entries can add matches. A small set
    /// costs less to check in place than to subtract from the full index.
    fn missing(&self, of: Option<&RoaringBitmap>, line: &RoaringBitmap) -> Option<RoaringBitmap> {
        if line.len() <= 32 {
            return None;
        }
        if let Some(of) = of {
            return Some(of - line);
        }
        let mut rest = RoaringBitmap::new();
        rest.insert_range(0..self.lines.len() as u32);
        rest -= line;
        Some(rest)
    }

    fn had(&self, part: Part, text: &impl Texts, of: Option<&RoaringBitmap>) -> Had {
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
        let forms_of = |word: &str| {
            let mut forms = BTreeSet::new();
            read(&mut |known| known.forms_of(stem(word), word, &mut forms));
            // `wolves` is `wolf`, and `knives` is `knife`. But `saves` is `save`, and not `safe`.
            if let Some(start) = word.strip_suffix("ves").filter(|_| forms.is_empty()) {
                let stem = format!("{start}f");
                read(&mut |known| known.forms_of(&stem, word, &mut forms));
            }
            forms
        };
        let (mut forms, mut near, mut close) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
        if let Some(word) = word {
            forms = forms_of(word);
            read(&mut |known| near.append(&mut known.nearby(word, typos_allowed(word))));
            near.retain(|other| !other.starts_with(word.as_str()) && !forms.contains(other));
            let others: BTreeSet<_> = near.iter().flat_map(|near| forms_of(near)).collect();
            close.extend(near.into_iter().map(Form::Start));
            close.extend(others.into_iter().map(Form::Word));
        }
        let mut own = vec![Form::Text(words.clone())];
        own.extend(forms.iter().cloned().map(Form::Word));
        let mut line = match one_letter(words) {
            true => self.lines.named(&Form::Start(words.clone()), of),
            false => self.lines.holding(&own, of),
        };
        let mut own_number = None;
        if let Part::Number(number, range, _) = &part {
            let mut with = self.facts.in_range(*number, *range);
            if let Some(of) = of {
                with &= of;
            }
            line |= &with;
            own_number = Some(with);
        }
        // In the text, a number is whole and a word can go on.
        match &part {
            Part::Word(word) if one_letter(word) => own.clear(),
            Part::Word(word) if !is_number(word) => own[0] = Form::Start(word.clone()),
            _ => {}
        }
        let words = [words.clone()].into_iter().chain(forms);
        let rest = self.missing(of, &line);
        Had {
            words: words.collect(),
            line,
            text: text.holding(&own, rest.as_ref().or(of)),
            number: own_number,
            close,
            near: RoaringBitmap::new(),
            part,
        }
    }

    /// Group by rank before asking for rows. Ordinary one- and two-word
    /// searches can use sets of names, facts and paths.
    pub fn ranks(
        &self,
        answer: &Answer,
        mut of: RoaringBitmap,
        flat: &RoaringBitmap,
    ) -> BTreeMap<Rank, RoaringBitmap> {
        let mut ranks = BTreeMap::<Rank, RoaringBitmap>::new();
        // A filter alone gives every name the same rank.
        if !of.is_empty() && answer.parts.is_empty() && answer.phrases.is_empty() {
            return BTreeMap::from([(Rank::typed(8), of)]);
        }
        if of.len() > 32
            && let Some(lines) = &self.lines.fields
            && plain_words(&answer.parts, &answer.phrases)
        {
            let mut left = &of & &answer.typed;
            of -= &left;
            answer.group_names(&lines.names, flat, &mut left, &mut ranks);
            if !left.is_empty() {
                let line = answer.parts.iter().map(|part| &part.line);
                let present = line.clone().intersection();
                let mut whole = &left & &present;
                // The last word is often unfinished. Stop as soon as no
                // entry can have all the words as whole words.
                for part in answer.parts.iter().rev() {
                    if whole.is_empty() {
                        break;
                    }
                    whole &= lines.whole(part.words.iter().map(String::as_str));
                }
                take_group(&mut ranks, &mut left, Rank::typed(10), whole);
                take_group(
                    &mut ranks,
                    &mut left,
                    Rank::typed(11),
                    present | &answer.phrase,
                );
                if answer.parts.len() == 2 {
                    take_group(&mut ranks, &mut left, Rank::typed(12), line.union());
                }
                if !left.is_empty() {
                    ranks.insert(Rank::typed(11 + answer.parts.len() as u8), left);
                }
            }
            let mut close = &of & &answer.close;
            of -= &close;
            answer.group_words(&lines.names, true, &mut close, &mut ranks);
            if !close.is_empty() {
                // Each missing word is a match in the body only.
                let line = answer.parts.iter().map(|part| &part.line | &part.near);
                take_group(
                    &mut ranks,
                    &mut close,
                    Rank::typo(4),
                    line.clone().intersection(),
                );
                if answer.parts.len() == 2 {
                    take_group(&mut ranks, &mut close, Rank::typo(5), line.union());
                }
                if !close.is_empty() {
                    ranks.insert(Rank::typo(4 + answer.parts.len() as u8), close);
                }
            }
        }
        for at in of {
            let rank = self.rank(answer, at, flat.contains(at));
            ranks.entry(rank).or_default().insert(at);
        }
        ranks
    }

    /// How well an entry that the search found fits. `flat`: a word of the name is as good as a
    /// piece of one, for creatures.
    pub fn rank(&self, answer: &Answer, at: u32, flat: bool) -> Rank {
        #[cfg(any(test, feature = "test-support"))]
        entry_work(EntryWork::Rank);
        let line = self.lines.text(at as usize);
        let names = line.split('\n').next().unwrap_or_default().split('\t');
        let far = answer.far(at).min(FURTHEST) as u8;
        let named = names.filter_map(|name| answer.name_rank(at, name, flat));
        named
            .min()
            .unwrap_or_else(|| match (answer.close.contains(at), far) {
                (true, far) => Rank::typo(4 + far),
                (_, 0) if answer.whole_in(at, line) => Rank::typed(10),
                // The word goes on in the fact, as `war` does in `Warlock`.
                (_, 0) => Rank::typed(11),
                _ if answer.phrase.contains(at) => Rank::typed(11),
                (_, far) => Rank::typed(11 + far),
            })
    }
}

impl Answer {
    fn group_names(
        &self,
        names: &Labels,
        flat: &RoaringBitmap,
        left: &mut RoaringBitmap,
        ranks: &mut BTreeMap<Rank, RoaringBitmap>,
    ) {
        // Even a partial match of the full phrase beats the exact
        // shorter phrase. Other forms stay with their own phrase.
        for (at, phrase) in self.phrases.iter().enumerate() {
            if left.is_empty() {
                return;
            }
            let tier = 4 * at as u8;
            let [exact, prefix, whole, inside] = names.ranks(phrase);
            let other = self
                .other_forms
                .iter()
                .filter_map(|(n, form)| (*n == at).then_some(form));
            take_group(ranks, left, Rank::typed(tier), exact);
            let alternate = other.clone().map(|form| names.exact(form)).union();
            take_group(ranks, left, Rank::typed(tier + 1), prefix | alternate);
            let forms = other.map(|form| names.word(form, true)).union();
            take_group(
                ranks,
                left,
                Rank::typed(tier + 2),
                whole | forms | (&inside & flat),
            );
            take_group(ranks, left, Rank::typed(tier + 3), inside);
        }
        // A plain single word is already covered by the literal and its forms.
        if !matches!(self.parts.as_slice(), [part] if self.phrases.last() == part.words.first()) {
            self.group_words(names, false, left, ranks);
        }
    }

    /// Each word needs its own position. For a correction, prefer a
    /// complete title or alias within each tier of spelling matches.
    fn group_words(
        &self,
        names: &Labels,
        corrected: bool,
        left: &mut RoaringBitmap,
        ranks: &mut BTreeMap<Rank, RoaringBitmap>,
    ) {
        if left.is_empty() {
            return;
        }
        let mut parts = self.parts.iter().map(|part| Spellings {
            words: &part.words,
            close: if corrected { &part.close } else { &[] },
        });
        let first = parts.next().expect("one or two plain words");
        let second = parts.next();
        for exact in [true, false] {
            let [short, all] = names.with_words(first, second, exact);
            if corrected {
                let tier = if exact { 0 } else { 2 };
                take_group(ranks, left, Rank::typo(tier), short);
                take_group(ranks, left, Rank::typo(tier + 1), all);
            } else {
                take_group(ranks, left, Rank::typed(if exact { 8 } else { 9 }), all);
            }
            if left.is_empty() {
                break;
            }
        }
    }

    /// The entries that the search found: as typed, then those with a close spelling.
    pub fn found(&self) -> impl Iterator<Item = u32> {
        self.typed.iter().chain(&self.close)
    }

    /// How well a name of an entry has all that the DM asks for.
    pub fn name_rank(&self, at: u32, name: &str, flat: bool) -> Option<Rank> {
        let same = |part: &Had, name: &str| part.words[0] == name;
        if self.close.contains(at) {
            let nearby =
                |form: &Form, name: &str| matches!(form, Form::Start(word) if word == name);
            let same = |part: &Had, name: &str| {
                same(part, name) || part.close.iter().any(|form| nearby(form, name))
            };
            let fits = |part: &Had, name: &str| {
                part.fits(name) || part.close.iter().any(|form| form.is_in(name))
            };
            let same = self.in_name(name, same).map(|whole| (0, whole));
            let fits = || self.in_name(name, fits).map(|whole| (2, whole));
            let (from, whole) = same.or_else(fits)?;
            return Some(Rank::typo(from + u8::from(!whole)));
        }
        // All that the DM typed comes before the words without the small ones: `the raven`.
        let tiers = (0..).step_by(4).zip(&self.phrases);
        let tiers = tiers.filter(|(_, phrase)| has_words(name, phrase));
        let tier = tiers.filter_map(|(from, phrase)| {
            let tier = name_rank(name, phrase)?;
            Some(from + if flat { tier.min(2) } else { tier })
        });
        // A whole word in another form comes before a piece of a longer word: `ogres` is the
        // Ogre, and not a `Progression`. The name as typed stays the best one.
        let forms = self.other_forms.iter().filter_map(|(at, phrase)| {
            let tier = name_rank(name, phrase)?;
            let whole = has_word(name, phrase, true);
            whole.then_some(4 * *at as u8 + (tier + 1).min(2))
        });
        let tier = tier.chain(forms).min();
        // `Potion of Healing` comes before `Brewing Potions of Healing` for `healing potion`.
        let same = || self.in_name(name, same).map(|_| 8);
        let fits = || self.in_name(name, Had::fits).map(|_| 9);
        let tier = tier.or_else(same).or_else(fits)?;
        Some(Rank::typed(tier))
    }

    /// The parts that the line of an entry does not have.
    fn missing(&self, at: u32) -> impl Iterator<Item = &Had> {
        let close = self.close.contains(at);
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
    fn in_name(&self, name: &str, fits: impl Fn(&Had, &str) -> bool) -> Option<bool> {
        let names: Vec<_> = words(name).collect();
        let mut found = Vec::new();
        for had in &self.parts {
            match &had.part {
                Part::Number(..) => return None,
                Part::Together(words) if has_words(name, words) => {}
                Part::Together(_) => return None,
                Part::Word(_) => {
                    let fit = |name: &&str| fits(had, name);
                    found.push(names.iter().map(fit).collect::<Vec<_>>());
                }
            }
        }
        let whole = name_length(name);
        let fits_all = found.len() <= names.len() && assign(&found);
        fits_all.then_some(found.len() >= whole)
    }

    /// The line has each part as a whole word, or its number.
    fn whole_in(&self, at: u32, line: &str) -> bool {
        self.parts.iter().all(|part| {
            let own = part.number.as_ref().is_some_and(|own| own.contains(at));
            own || part.words.iter().any(|word| has_word(line, word, true))
        })
    }

    /// A part of the search is only in the text of the entry.
    pub fn from_text(&self, at: u32) -> bool {
        self.missing(at).next().is_some()
    }

    /// The words to look for in the text of an entry.
    pub fn text_words(&self, at: u32) -> Vec<String> {
        match self.phrase.contains(at) {
            true => self.phrases.clone(),
            false => self.words_of(at, self.missing(at)),
        }
    }

    /// The words to show beside this name of an entry: what the name does not say.
    pub fn words_beside(&self, at: u32, name: &str) -> Vec<String> {
        let silent = self.parts.iter().filter(|part| !self.says(at, name, part));
        let words = self.words_of(at, silent);
        match !words.is_empty() && self.phrase.contains(at) {
            true => self.phrases.clone(),
            false => words,
        }
    }

    /// The text has every part of the search.
    pub fn all_in(&self, at: u32, text: &str) -> bool {
        self.parts.iter().all(|part| self.says(at, text, part))
    }

    fn says(&self, at: u32, text: &str, part: &Had) -> bool {
        let close = self.close.contains(at);
        part.words.iter().any(|words| has_words(text, words))
            || close && part.close.iter().any(|form| form.is_in(text))
    }

    /// The words as the DM typed them.
    pub fn phrase(&self) -> &str {
        self.phrases.first().map_or("", String::as_str)
    }

    /// All the words that a name or a fact of an entry can have.
    pub fn words(&self, at: u32) -> Vec<String> {
        self.words_of(at, self.parts.iter())
    }

    fn words_of<'a>(&self, at: u32, parts: impl Iterator<Item = &'a Had>) -> Vec<String> {
        let close = self.close.contains(at);
        let words = parts.flat_map(|part| {
            let near = part.close.iter().filter(move |_| close).map(Form::words);
            part.words.iter().map(String::as_str).chain(near)
        });
        words.map(str::to_owned).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the words find an entry with these names, and only by a close spelling.
    fn finds(names: &str, words: &str) -> Option<(bool, Rank)> {
        let lines = SearchIndex::new(1, |_, add| add(names));
        let shelf = Shelf {
            lines,
            ..Default::default()
        };
        let answer = shelf.search(Asked::read(words), &());
        let at = answer.found().next()?;
        Some((answer.close.contains(at), shelf.rank(&answer, at, false)))
    }

    #[test]
    fn a_name_has_each_word_in_any_order_or_with_a_small_fault() {
        let close = |names, words| finds(names, words).map(|(close, _)| close);
        let potion = "potion of healing (50 gp)";
        for words in [
            "potion of healing",
            "healing potion",
            "potion healing",
            "heal pot",
            "of",
        ] {
            assert_eq!(close(potion, words), Some(false), "{words}");
        }
        for (name, words, found) in [
            (potion, "potoin of healng", true),
            ("tarrasque", "tarasquee", true),
            // Two changes in a short word, and one change in a word of three letters.
            ("potion", "ptoino", false),
            ("bat", "rat", false),
        ] {
            assert_eq!(close(name, words), found.then_some(true), "{words}");
        }
    }

    #[test]
    fn groups_keep_the_same_matches_and_ranks_as_reading_each_name() {
        use crate::content::work::entry_work_done;

        let names = [
            "magic",
            "magic m",
            "magic mirror",
            "magic-mirror",
            "magic  mirror",
            "magic\tmirror",
            "the mirror of magic",
            "market\tred magic mirror",
            "mountain\nguild of magic",
            "blue guild\nmagic m",
            "anti-magic m",
            "wolves dire",
            "wolf dire",
            "dire wolf",
            "wolf wolf",
            "xwolf wolf wolf",
            "river gate",
            "river\tgate",
            "river-gate",
            "river\ngate",
            "gate river",
            "other",
            "café du marché",
            "marché café",
            "magick mirror",
            "magik",
            "magik m",
            "m magik whistle",
            "magik [m]",
            "magik mirror",
            "magik [mirror]",
            "magik-mirror",
            "magik magik",
            "magik mirror moon",
            "magiks [condition]",
            "magiks mirror",
            "magikum merchant",
            "magik\tmirror",
            "tower\tmirror magik",
            "market\tmagik mirror",
            "magik inn\tmagik [mirror]",
            "magik\nmirror",
            "magik\nmeeting",
            "café magik",
            "mirror cafe",
            "wolves [dire]",
            "wolf [dire]",
            "wolf howl",
            "river\nold gate",
            "river wolf",
            "river meeting",
            "magik wolf",
            "river\tmagik m",
            "old magic mirror",
            "mmagic mirror",
            "mirror\tmagik",
            "magik [condition] m",
            "magic [mirror]",
            "what happened",
            "what happened?",
            "happened",
            "somewhat happened",
            "happened\twhat happened yesterday",
            "letter\nwhat happened",
            "the wolves",
            "the wolf",
            "wolves",
            "wolf",
            "wolf\tthe wolves",
            "winter of the wolf",
            "the dire wolf",
            "the magic mirror",
            "magic of the mirror",
        ];
        let count = names.len() * 40;
        let line = |at: usize| names[at % names.len()];
        let mut indexed = Shelf {
            lines: SearchIndex::for_lines(count, |at, add| add(line(at))),
            ..Default::default()
        };
        let mut read = Shelf {
            lines: SearchIndex::new(count, |at, add| add(line(at))),
            ..Default::default()
        };
        let text = SearchIndex::new(count, |at, add| {
            add([
                "magic mirror",
                "wolves",
                "river gate",
                "the magic of mirrors",
                "",
            ][at % 5]);
        });
        let mut headings = HeadingNames::default();
        let title = |at: usize| line(at).split(['\t', '\n']).next().unwrap();
        for at in 0..count {
            headings.replace(at, "", title(at));
        }
        let before = (indexed.clone(), read.clone(), headings.clone());
        let changed = "magic mirror\tgate of the river";
        for at in [0, 1, 3, 5, 14, 16, 18, 20, 25, 26, 27, 28, 32, 33, 38, 40] {
            indexed.lines.replace(at, |add| add(changed));
            read.lines.replace(at, |add| add(changed));
            headings.replace(at, title(at), "magic mirror");
        }
        let flat = (0..count as u32).step_by(2).collect::<RoaringBitmap>();
        for (indexed, read, headings) in [before, (indexed, read, headings)] {
            let as_typed = [
                "magic",
                "magic m",
                "magic mi",
                "magic mirror",
                "mirror magic",
                "wolf wolf",
                "wolves wolf",
                "dire wolves",
                "river g",
                "gate river",
                "café m",
                "marché café",
                "wolff dire",
                "what h",
                "what happened",
                "what happened?",
                "what did the wolves say",
                "what are the wolves?",
                "wolves?",
                "the wolves",
                "the dire wolves",
                "wolf and wolf",
                "the magic m",
                "the magic mirror",
                "magic of the mirror",
                "what is the mirror of magic?",
                "where is the café",
            ];
            let suggested = [
                "magci",
                "magci m",
                "magci mi",
                "magci mirror",
                "magci miror",
                "miror magci",
                "miror magik",
                "magci magci",
                "magik magci",
                "m magci",
                "rivre gate",
                "rivre wolf",
                "rivre meeting",
                "wlof dire",
                "diee wolves",
                "wolf wlof",
                "cafe m",
                "café magci",
                "what hapened",
                "the magci m",
                "where is the rivre gate?",
                "the diee wolves",
            ];
            for query in as_typed.into_iter().chain(suggested) {
                let typed = Asked::read(query);
                let expected = read.search(typed.clone(), &text);
                let before = crate::matching::LINE_LOOKUPS.get();
                let actual = indexed.search(typed, &text);
                if query == "magic" {
                    assert_eq!(
                        crate::matching::LINE_LOOKUPS.get() - before,
                        1,
                        "only the literal needs the line columns, even with close spellings"
                    );
                }
                if as_typed.contains(&query) {
                    assert!(expected.typed.len() > 32, "{query}");
                }
                if suggested.contains(&query) || matches!(query, "magic" | "magic m") {
                    assert!(expected.close.len() > 32, "{query}");
                }
                assert_eq!(actual.typed, expected.typed, "{query}");
                assert_eq!(actual.close, expected.close, "{query}");
                let mut ranks = BTreeMap::<Rank, RoaringBitmap>::new();
                let mut titles = BTreeMap::<Rank, RoaringBitmap>::new();
                let name = |at: u32| {
                    read.lines
                        .text(at as usize)
                        .split(['\t', '\n'])
                        .next()
                        .unwrap()
                };
                for at in expected.found() {
                    let rank = read.rank(&expected, at, flat.contains(at));
                    ranks.entry(rank).or_default().insert(at);
                    if let Some(rank) = expected.name_rank(at, name(at), false) {
                        titles.entry(rank).or_default().insert(at);
                    }
                    assert_eq!(
                        actual.words_beside(at, name(at)),
                        expected.words_beside(at, name(at)),
                        "{query}, {at}"
                    );
                    if expected.from_text(at) {
                        assert_eq!(
                            actual.text_words(at),
                            expected.text_words(at),
                            "{query}, {at}"
                        );
                    }
                }
                let found = actual.found().collect::<RoaringBitmap>();
                assert_eq!(
                    indexed.lines.name_contains(query, &found),
                    read.lines.name_contains(query, &found),
                    "{query}"
                );
                let before = entry_work_done()[EntryWork::Rank as usize];
                assert_eq!(indexed.ranks(&actual, found, &flat), ranks, "{query}");
                assert_eq!(
                    headings.ranks(&actual, |at| name(at).to_owned()),
                    titles,
                    "{query}"
                );
                assert_eq!(
                    entry_work_done()[EntryWork::Rank as usize] - before,
                    0,
                    "individual ranks for {query}"
                );
            }
        }
    }

    #[test]
    fn a_word_of_a_name_stands_for_one_typed_word_and_the_best_name_counts() {
        let rank = |names, words| finds(names, words).unwrap().1;
        let one = rank("dire wolf", "wolf dire");
        assert_eq!(rank("dire wolf wolf", "wolf wolf dire"), one);
        assert!(rank("dire wolf", "wolf wolf dire") > one);
        // Two names of one note do not make one name.
        assert!(rank("dire\twolf", "wolf dire") > one);
        assert_eq!(rank("the keep\tiron door", "iron door"), Rank::typed(0));
        // A plural finds its name before a longer name, and before a piece of another word.
        for (typed, name, longer) in [
            ("ogres", "ogre", "ogre zombie"),
            ("wolves", "wolf", "winter wolf"),
            ("dire wolves", "dire wolf", "young dire wolf"),
            ("knives", "knife", "bone knife"),
            ("the dwarves", "dwarf", "old dwarf"),
        ] {
            assert!(rank(name, typed) < rank(longer, typed), "{typed}");
            assert!(rank(name, typed) > rank(typed, typed), "{typed}");
        }
        assert!(rank("half ogre", "ogres") < rank("bard progression", "ogres"));
        // `safe` is a form of `saves` only where nothing has a `save`.
        for (names, found) in [
            (["death save", "safe house"], vec![0]),
            (["", "safe house"], vec![1]),
        ] {
            let lines = SearchIndex::new(2, |at, add| add(names[at]));
            let shelf = Shelf {
                lines,
                ..Default::default()
            };
            let answer = shelf.search(Asked::read("saves"), &());
            assert_eq!(answer.found().collect::<Vec<_>>(), found, "{names:?}");
        }
    }
}
