//! Typed words against names and note text: each word on its own, in any order, and with a
//! small typo allowed. "healing potion" and "potoin of healng" both find Potion of Healing.

pub mod choices;
pub mod fts;
mod index;
mod names;
mod postings;
#[cfg(any(test, feature = "test-support"))]
pub use index::DOCUMENTS_TOKENISED;
pub use index::{LiteralIndex, SearchIndex};
pub use names::{KeyedNames, NameList, Shown};
#[cfg(any(test, feature = "test-support"))]
pub use names::{NAMES_INDEXED, NAMES_TESTED};
#[cfg(any(test, feature = "test-support"))]
pub use postings::POSTINGS_READ;
pub use postings::Postings;

/// Small words a search can leave out, so that word order does not matter.
const FILLER: [&str; 5] = ["a", "an", "and", "of", "the"];

/// The words in `text`, split where a letter or digit stops.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// Where a result sorts. Every result found as typed sorts before every result found only
/// with a typo. Inside each group, a lower tier sorts first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Rank {
    pub typo: bool,
    tier: u8,
}

impl Rank {
    pub const fn typed(tier: u8) -> Self {
        Self { typo: false, tier }
    }

    const fn typo(tier: u8) -> Self {
        Self { typo: true, tier }
    }

    /// A correction in the body sorts after a correction in the name.
    pub const fn text_typo() -> Self {
        Self::typo(1)
    }

    /// FI5, M3: where the creature order puts a name rank: a name that holds the search as a
    /// whole word (2) sorts with any other name that holds it (3). Private, so that only
    /// [`Typed::creature`] and [`creature_tier`] rank a creature.
    const fn creature(self) -> Self {
        if !self.typo && self.tier == 3 {
            Self::typed(2)
        } else {
            self
        }
    }
}

/// FI5, M3: the one creature search order for the search as typed, Arrivals' order: the exact
/// name (0), then a name that starts with the search (1), then a name that holds it anywhere
/// (2). Names in one tier keep the list's order. [`Typed::creature`] adds the typed words and
/// typos after these tiers.
pub fn creature_tier(name: &str, query: &str) -> Option<u8> {
    name_rank(name, query).map(|tier| Rank::typed(tier).creature().tier)
}

/// How a lower-case name fits a lower-case search as typed: the exact name (0), a prefix (1),
/// a whole word or phrase (2), or anywhere in the name (3).
pub fn name_rank(name: &str, query: &str) -> Option<u8> {
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else {
        occurrence(name, query)
    }
}

/// True if lower-case `name` appears in lower-case `text` as whole words. Each place the name
/// starts counts, also one inside an earlier copy that is not whole words: `a-a` in `xa-a-a`.
pub fn names_lower_word(text: &str, name: &str) -> bool {
    occurrence(text, name) == Some(2)
}

fn occurrence(text: &str, name: &str) -> Option<u8> {
    if name.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(found) = text[from..].find(name) {
        let at = from + found;
        if whole_words_at(text, at..at + name.len()) {
            return Some(2);
        }
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    (from != 0).then_some(3)
}

/// True if the words of `text` in `range` stand alone: no letter or digit just before or just
/// after. The one word-bound rule of `names_lower_word` and of a scan for many names at once.
pub fn whole_words_at(text: &str, range: std::ops::Range<usize>) -> bool {
    let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    boundary(text[..range.start].chars().next_back()) && boundary(text[range.end..].chars().next())
}

/// A row that can also match another way, such as by its facts, path or section: the name as
/// typed, then the other match (tier 6), then a typo in the name.
pub fn with_other(name: Option<Rank>, other: bool) -> Option<Rank> {
    match name {
        Some(rank) if !rank.typo => Some(rank),
        _ if other => Some(Rank::typed(6)),
        name => name,
    }
}

/// How well a typed word fits a word. Better fits sort first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Fit {
    Exact,
    /// The typed word starts the word, as when the DM is still typing.
    Start,
    /// The typed word is a small typo away from the word.
    Typo,
}

/// A lower-case search, prepared once for each search.
pub struct Typed {
    phrase: String,
    words: Vec<String>,
}

impl Typed {
    pub fn new(query: &str) -> Self {
        let all: Vec<&str> = words(query).collect();
        let last = all.len().saturating_sub(1);
        // The last word stays: "a" in "dragon a" can be the start of a word still being typed.
        let words = all
            .iter()
            .enumerate()
            .filter(|&(at, word)| at == last || !FILLER.contains(word))
            .map(|(_, word)| (*word).to_owned())
            .collect();
        Self {
            phrase: query.to_owned(),
            words,
        }
    }

    /// The literal phrase and the significant words with their edit limits, for full-text indexes.
    pub fn phrase(&self) -> &str {
        &self.phrase
    }

    pub fn terms(&self) -> impl Iterator<Item = (&str, usize)> {
        self.words.iter().map(|w| (w.as_str(), typos_allowed(w)))
    }

    /// How a lower-case name fits: as `name_rank` ranks the search as typed, then each typed
    /// word in any order, as whole words (tier 4) or as the start of words (5), then with a
    /// typo.
    pub fn name(&self, name: &str) -> Option<Rank> {
        self.name_with_words(name, words(name))
    }

    /// M3: the one creature rank. Every search that lists creatures ranks a creature's
    /// lower-case name here (Lookup, the creature pickers, the encounter and group editors;
    /// Arrivals through [`creature_tier`]), so the DM meets one order on every screen: the exact
    /// name, then a name that starts with the search, then a name that holds it anywhere (a
    /// whole word or inside a word: `wolf` puts Werewolf before Winter Wolf, in the list's
    /// order), then the typed words in any order, then a typo. Other kinds keep
    /// [`Typed::name_with_words`], where a whole word ranks before a word that only holds it.
    pub fn creature<'a>(
        &self,
        name: &str,
        name_words: impl IntoIterator<Item = &'a str>,
    ) -> Option<Rank> {
        self.name_with_words(name, name_words).map(Rank::creature)
    }

    /// [`Typed::creature`] for a list that keeps only the names found as typed (the encounter
    /// search's `Use it`, the replacement picker): the same rank where the name fits as typed,
    /// and `None` where it fits only with a typo. No typo is worked out (review of PR 450).
    pub fn creature_as_typed<'a>(
        &self,
        name: &str,
        name_words: impl IntoIterator<Item = &'a str>,
    ) -> Option<Rank> {
        if let Some(tier) = name_rank(name, &self.phrase) {
            return Some(Rank::typed(tier).creature());
        }
        self.assign_name(name_words, fit_as_typed)
            .map(|fit| match fit {
                Fit::Exact => Rank::typed(4),
                _ => Rank::typed(5),
            })
            .map(Rank::creature)
    }

    /// `name`, for a name whose words are already split.
    pub fn name_with_words<'a>(
        &self,
        name: &str,
        name_words: impl IntoIterator<Item = &'a str>,
    ) -> Option<Rank> {
        if let Some(tier) = name_rank(name, &self.phrase) {
            return Some(Rank::typed(tier));
        }
        self.in_name(name_words).map(|fit| match fit {
            Fit::Exact => Rank::typed(4),
            Fit::Start => Rank::typed(5),
            Fit::Typo => Rank::typo(0),
        })
    }

    /// A row found by its name or its lower-case text: the name as typed, then the text as
    /// typed (tier `from`), then each typed word in the text (`from + 1`) or the start of each
    /// (`from + 2`), then a typo in the name, then, last of all, a typo in the text.
    pub fn with_text(&self, name: Option<Rank>, text: &str, from: u8) -> Option<Rank> {
        if name.is_some_and(|rank| !rank.typo) {
            return name;
        }
        if !self.phrase.is_empty() && text.contains(&self.phrase) {
            return Some(Rank::typed(from));
        }
        match self.in_text(text) {
            Some(Fit::Exact) => Some(Rank::typed(from + 1)),
            Some(Fit::Start) => Some(Rank::typed(from + 2)),
            _ if name.is_some() => name,
            Some(Fit::Typo) => Some(Rank::text_typo()),
            None => None,
        }
    }

    /// The worst fit when each typed word fits a different word of the name, in any order.
    /// The assignment with the best worst fit wins.
    fn in_name<'a>(&self, name: impl IntoIterator<Item = &'a str>) -> Option<Fit> {
        self.assign_name(name, fit)
    }

    fn assign_name<'a>(
        &self,
        name: impl IntoIterator<Item = &'a str>,
        matches: fn(&str, &str) -> Option<Fit>,
    ) -> Option<Fit> {
        if self.words.is_empty() {
            return None;
        }
        if let [typed] = self.words.as_slice() {
            return name.into_iter().filter_map(|w| matches(w, typed)).min();
        }
        let name: Vec<&str> = name.into_iter().collect();
        if name.len() < self.words.len() {
            return None;
        }
        let fits: Vec<Vec<Option<Fit>>> = self
            .words
            .iter()
            .map(|typed| name.iter().map(|word| matches(word, typed)).collect())
            .collect();
        [Fit::Exact, Fit::Start, Fit::Typo]
            .into_iter()
            .find(|&worst| assign(&fits, worst))
    }

    /// A text word may satisfy several typed words. Only candidates selected
    /// by the index need this check when several fields share one row.
    fn in_text(&self, text: &str) -> Option<Fit> {
        if self.words.is_empty() || text.is_empty() {
            return None;
        }
        self.words.iter().try_fold(Fit::Exact, |worst, typed| {
            let best = words(text)
                .filter_map(|w| fit_as_typed(w, typed))
                .min()
                .or_else(|| {
                    let limit = typos_allowed(typed);
                    (limit > 0 && words(text).any(|w| within(w, typed, limit))).then_some(Fit::Typo)
                })?;
            Some(worst.max(best))
        })
    }
}

/// True if each typed word can have its own word with a fit no worse than `worst`. This is a
/// bipartite matching (Kuhn's augmenting paths), so repeated words cannot make it slow.
fn assign(fits: &[Vec<Option<Fit>>], worst: Fit) -> bool {
    let words = fits.first().map_or(0, Vec::len);
    let mut owner = vec![None; words];
    (0..fits.len()).all(|typed| augment(fits, worst, typed, &mut vec![false; words], &mut owner))
}

/// Give `typed` a word, moving other typed words to other words if that makes room.
fn augment(
    fits: &[Vec<Option<Fit>>],
    worst: Fit,
    typed: usize,
    seen: &mut [bool],
    owner: &mut [Option<usize>],
) -> bool {
    for word in 0..owner.len() {
        if seen[word] || fits[typed][word].is_none_or(|fit| fit > worst) {
            continue;
        }
        seen[word] = true;
        if owner[word].is_none_or(|other| augment(fits, worst, other, seen, owner)) {
            owner[word] = Some(typed);
            return true;
        }
    }
    false
}

/// `fit` as typed: no typo.
fn fit_as_typed(word: &str, typed: &str) -> Option<Fit> {
    if word == typed {
        Some(Fit::Exact)
    } else if word.starts_with(typed) {
        Some(Fit::Start)
    } else {
        None
    }
}

fn fit(word: &str, typed: &str) -> Option<Fit> {
    fit_as_typed(word, typed)
        .or_else(|| within(word, typed, typos_allowed(typed)).then_some(Fit::Typo))
}

/// Short words get no typo, because too many other short words are one change away.
fn typos_allowed(typed: &str) -> usize {
    match typed.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// True if no more than `limit` changes turn `a` into `b`. A change adds, removes or replaces
/// one letter, or swaps two letters beside each other.
fn within(a: &str, b: &str, limit: usize) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    TYPO_CHECKS.with(|checks| checks.set(checks.get() + 1));
    if a == b {
        return true;
    }
    if limit == 0 || a.len().abs_diff(b.len()) > limit * 4 {
        return false;
    }

    // Only the first difference needs a decision. With at most two edits
    // this visits at most 1 + 4 + 16 branches, even for a pasted long word.
    fn fits<T: Eq>(a: &[T], b: &[T], left: usize) -> bool {
        if left == 0 {
            return a == b;
        }
        if a.len().abs_diff(b.len()) > left {
            return false;
        }
        let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[same..], &b[same..]);
        a.is_empty()
            || b.is_empty()
            || fits(&a[1..], &b[1..], left - 1)
            || fits(&a[1..], b, left - 1)
            || fits(a, &b[1..], left - 1)
            || (a.get(1) == b.first() && b.get(1) == a.first() && fits(&a[2..], &b[2..], left - 1))
    }
    if a.is_ascii() && b.is_ascii() {
        fits(a.as_bytes(), b.as_bytes(), limit)
    } else {
        fits(
            &a.chars().collect::<Vec<_>>(),
            &b.chars().collect::<Vec<_>>(),
            limit,
        )
    }
}

// Typo comparisons (`within`) on this thread, for a test that a list as typed works out none.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TYPO_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn typo_checks() -> usize {
    TYPO_CHECKS.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> Vec<&str> {
        words(text).collect()
    }

    #[test]
    fn words_match_in_any_order_without_small_words() {
        let potion = name("potion of healing (50 gp)");
        for (typed, expected) in [
            ("potion of healing", Fit::Exact),
            ("healing potion", Fit::Exact),
            ("potion healing", Fit::Exact),
            ("heal pot", Fit::Start),
            ("of", Fit::Exact),
        ] {
            assert_eq!(
                Typed::new(typed).in_name(potion.iter().copied()),
                Some(expected),
                "{typed}"
            );
        }
    }

    #[test]
    fn a_word_of_the_name_fits_only_one_typed_word() {
        assert_eq!(Typed::new("wolf wolf").in_name(name("wolf")), None);
        assert_eq!(Typed::new("wolf wolf").in_name(name("dire wolf")), None);
        // The second "pot" needs its own word, and "potion" is the only one.
        assert_eq!(
            Typed::new("pot pot").in_name(name("potion of healing")),
            None
        );
        assert_eq!(
            Typed::new("wolf wolf").in_name(name("dire wolf wolf")),
            Some(Fit::Exact)
        );
    }

    #[test]
    fn a_small_typo_fits_only_a_long_enough_word() {
        let potion = name("potion of healing");
        assert_eq!(
            Typed::new("potoin of healng").in_name(potion.iter().copied()),
            Some(Fit::Typo)
        );
        assert_eq!(
            Typed::new("potions of healing").in_name(potion.iter().copied()),
            Some(Fit::Typo)
        );
        // Two changes in a short word, and one change in a word of three letters, are not typos.
        assert_eq!(Typed::new("ptoino").in_name(name("potion")), None);
        assert_eq!(Typed::new("rat").in_name(name("bat")), None);
        assert_eq!(
            Typed::new("tarasquee").in_name(name("tarrasque")),
            Some(Fit::Typo)
        );
    }

    #[test]
    fn the_best_assignment_wins() {
        // "pot" taking "potion" first would leave "potion" only "pots", which does not fit.
        assert_eq!(
            Typed::new("pot potion").in_name(name("potion pots")),
            Some(Fit::Start)
        );
        assert_eq!(
            Typed::new("pot po potion").in_name(name("potion potioner pots")),
            Some(Fit::Start)
        );

        // Try each one-to-one assignment and take the smallest worst fit. With at most
        // three words on each side this is small, even though trying all assignments does
        // not scale to real searches.
        fn best(fits: &[Vec<Option<Fit>>], used: usize, worst: Fit) -> Option<Fit> {
            let Some((choices, remaining)) = fits.split_first() else {
                return Some(worst);
            };
            choices
                .iter()
                .enumerate()
                .filter(|&(at, _)| used & (1 << at) == 0)
                .filter_map(|(at, &fit)| best(remaining, used | (1 << at), worst.max(fit?)))
                .min()
        }

        let ranks = [Fit::Exact, Fit::Start, Fit::Typo];
        let edges = [None, Some(Fit::Exact), Some(Fit::Start), Some(Fit::Typo)];
        // Two queries and three candidate words allow a spare match and a reassignment.
        for mut encoded in 0..edges.len().pow(6) {
            let fits: Vec<Vec<_>> = (0..2)
                .map(|_| {
                    (0..3)
                        .map(|_| {
                            let edge = edges[encoded % edges.len()];
                            encoded /= edges.len();
                            edge
                        })
                        .collect()
                })
                .collect();
            assert_eq!(
                ranks.into_iter().find(|&rank| assign(&fits, rank)),
                best(&fits, 0, Fit::Exact),
                "{fits:?}"
            );
        }
    }

    #[test]
    fn text_needs_each_typed_word_somewhere() {
        let set = "the smugglers hide in the harbor at night";
        assert_eq!(
            Typed::new("harbor smugglers").in_text(set),
            Some(Fit::Exact)
        );
        assert_eq!(Typed::new("smug harb").in_text(set), Some(Fit::Start));
        assert_eq!(Typed::new("smuglers").in_text(set), Some(Fit::Typo));
        assert_eq!(Typed::new("smugglers castle").in_text(set), None);
    }

    #[test]
    fn a_name_ranks_as_typed_then_by_words_then_with_a_typo() {
        let rank = |name: &str, query: &str| Typed::new(query).name(name);
        assert_eq!(
            rank("potion of healing", "potion of healing"),
            Some(Rank::typed(0))
        );
        assert_eq!(rank("potion of healing", "potion"), Some(Rank::typed(1)));
        assert_eq!(rank("potion of healing", "healing"), Some(Rank::typed(2)));
        // A whole-word copy counts when it starts inside an earlier copy that is not one.
        assert_eq!(
            rank("xa-a-a", "a-a"),
            Some(Rank::typed(2)),
            "a whole-word copy inside a partial copy"
        );
        assert_eq!(
            rank("potion of healing", "healing potion"),
            Some(Rank::typed(4))
        );
        assert_eq!(
            rank("potions of healing", "healing potion"),
            Some(Rank::typed(5))
        );
        assert_eq!(
            rank("potion of healing", "healng potion"),
            Some(Rank::typo(0))
        );
        assert_eq!(rank("potion of healing", "fire"), None);
        // A typo sorts after every tier found as typed.
        assert!(Rank::typed(9) < Rank::typo(0));
        // M3: a creature's name holds the search as a whole word or inside a word in one
        // tier, so the list's order decides Werewolf before Winter Wolf. Other kinds keep the
        // whole word first.
        let creature = |name: &str, query: &str| Typed::new(query).creature(name, words(name));
        assert_eq!(creature("wolf", "wolf"), Some(Rank::typed(0)));
        assert_eq!(creature("wolf spider", "wolf"), Some(Rank::typed(1)));
        assert_eq!(creature("winter wolf", "wolf"), Some(Rank::typed(2)));
        assert_eq!(creature("werewolf", "wolf"), Some(Rank::typed(2)));
        assert_eq!(rank("werewolf", "wolf"), Some(Rank::typed(3)));
        assert_eq!(
            creature("potion of healing", "healing potion"),
            Some(Rank::typed(4))
        );
        assert_eq!(creature("winter wolf", "wolf wintr"), Some(Rank::typo(0)));
        // Review of PR 450: the rank as typed is the creature rank where that fits as typed and
        // none where only a typo fits, and it compares no typo.
        let checks = TYPO_CHECKS.get();
        for name in [
            "wolf",
            "wolf spider",
            "winter wolf",
            "werewolf",
            "potion of healing",
            "potions of healing",
            "dire bear",
        ] {
            for query in [
                "wolf",
                "healing potion",
                "wolf wintr",
                "healng potion",
                "bear",
            ] {
                let typed = Typed::new(query);
                assert_eq!(
                    typed.creature_as_typed(name, words(name)),
                    creature(name, query).filter(|rank| !rank.typo),
                    "{name} / {query}"
                );
            }
        }
        let after = TYPO_CHECKS.get();
        let typo = Typed::new("wolf wintr");
        assert_eq!(
            typo.creature_as_typed("winter wolf", words("winter wolf")),
            None
        );
        assert_eq!(TYPO_CHECKS.get(), after, "a rank as typed compares no typo");
        assert!(after > checks, "the creature rank above did compare typos");
        // Arrivals' tiers of the search as typed are the same order.
        for name in [
            "wolf",
            "wolf spider",
            "winter wolf",
            "werewolf",
            "dire bear",
        ] {
            assert_eq!(
                creature_tier(name, "wolf").map(Rank::typed),
                creature(name, "wolf").filter(|rank| rank.tier < 4),
                "{name}"
            );
        }
    }

    #[test]
    fn text_ranks_after_the_name_and_a_typo_in_text_comes_last() {
        let typed = Typed::new("smugglers");
        let set = "the smugglers hide here";
        assert_eq!(
            typed.with_text(Some(Rank::typed(2)), set, 7),
            Some(Rank::typed(2))
        );
        assert_eq!(typed.with_text(None, set, 7), Some(Rank::typed(7)));
        let typed = Typed::new("hide smugglers");
        assert_eq!(typed.with_text(None, set, 7), Some(Rank::typed(8)));
        assert_eq!(
            typed.with_text(Some(Rank::typo(0)), set, 7),
            Some(Rank::typed(8))
        );
        let typed = Typed::new("smuglers");
        assert_eq!(
            typed.with_text(Some(Rank::typo(0)), set, 7),
            Some(Rank::typo(0))
        );
        assert_eq!(typed.with_text(None, set, 7), Some(Rank::typo(1)));
        assert_eq!(Typed::new("castle").with_text(None, set, 7), None);
    }

    #[test]
    fn many_repeated_words_are_matched_quickly() {
        // Backtracking took seconds here. A matching takes no time.
        let query = format!("{}zzzz", "xa ".repeat(30));
        let name = "xab ".repeat(40);
        assert_eq!(Typed::new(&query).in_name(words(&name)), None);
        let query = "xa ".repeat(30);
        assert_eq!(Typed::new(&query).in_name(words(&name)), Some(Fit::Start));
    }

    #[test]
    fn a_small_word_stays_while_it_is_the_last_word() {
        let dragon = name("ancient red dragon");
        // "a" can start "ancient", so the search does not widen while the DM types.
        assert_eq!(
            Typed::new("dragon a").in_name(dragon.iter().copied()),
            Some(Fit::Start)
        );
        assert_eq!(Typed::new("dragon b").in_name(dragon.iter().copied()), None);
        assert_eq!(
            Typed::new("the red dragon").in_name(dragon.iter().copied()),
            Some(Fit::Exact)
        );
    }

    #[test]
    fn swapped_letters_are_one_change() {
        assert!(within("potion", "potoin", 1));
        assert!(within("healing", "healng", 1));
        assert!(!within("healing", "heeling", 0));
        assert!(within("tarrasque", "tarasquee", 2));
        assert!(!within("tarrasque", "tarasqu", 1));
    }
}
