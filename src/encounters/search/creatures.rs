//! The creatures in a single read of the campaign, in the order used to break ties.
use super::*;
use crate::matching::shelf::RoaringBitmap as Set;

type Ranks = BTreeMap<Rank, Set>;

#[derive(Default)]
pub(in crate::encounters) struct CreatureIndex {
    entries: Vec<Arc<Creature>>,
    by_id: HashMap<Uuid, u32>,
    /// Suggestions only. A name and a stat block do not establish a person's identity.
    people: HashMap<(Uuid, String), Vec<Arc<Creature>>>,
    shelf: OnceLock<Shelf>,
    all: Set,
    linked: Set,
    stat_blocks: Set,
    unavailable: Set,
    /// The source, place in challenge order and whether the rating is missing.
    classes: BTreeMap<(Origin, usize, bool), Set>,
    ratings: Vec<f64>,
    numbered: HashMap<String, Set>,
}

impl std::ops::Deref for CreatureIndex {
    type Target = [Arc<Creature>];
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl CreatureIndex {
    pub(in crate::encounters) fn new(entries: Vec<Arc<Creature>>) -> Arc<Self> {
        let mut index = Self::default();
        index.all.insert_range(0..entries.len() as u32);
        let cr = |c: &Arc<Creature>| c.cr.unwrap_or(f64::INFINITY);
        let mut ratings: Vec<_> = entries.iter().map(cr).collect();
        ratings.sort_unstable_by(f64::total_cmp);
        ratings.dedup_by(|a, b| a.total_cmp(b).is_eq());
        for (at, creature) in entries.iter().enumerate() {
            let at = at as u32;
            index.by_id.insert(creature.id, at);
            if let Some(stat) = creature.stat {
                index
                    .people
                    .entry((stat, creature.lower.clone()))
                    .or_default()
                    .push(creature.clone());
            }
            if creature.linked {
                index.linked.insert(at);
            }
            if creature.can_repeat() {
                index.stat_blocks.insert(at);
            }
            if creature.unavailable.is_some() {
                index.unavailable.insert(at);
            }
            let rating = ratings.partition_point(|r| r.total_cmp(&cr(creature)).is_lt());
            let class = (creature.origin, rating, creature.cr.is_none());
            index.classes.entry(class).or_default().insert(at);
            if let Some(word) = creature.lower.split_whitespace().next()
                && word.starts_with(|c: char| c.is_ascii_digit() || c == '+')
            {
                index
                    .numbered
                    .entry(word.to_owned())
                    .or_default()
                    .insert(at);
            }
        }
        index.ratings = ratings;
        index.entries = entries;
        Arc::new(index)
    }

    pub(in crate::encounters) fn creature(&self, id: Uuid) -> Option<&Arc<Creature>> {
        Some(&self.entries[*self.by_id.get(&id)? as usize])
    }

    pub(in crate::encounters) fn people(&self, stat: Uuid, name: &str) -> &[Arc<Creature>] {
        self.people
            .get(&(stat, name.trim().to_lowercase()))
            .map_or(&[], Vec::as_slice)
    }

    /// An NPC's row identifies the person. Their stat block can have namesakes of its own.
    pub(in crate::encounters) fn member_file(
        &self,
        npc: Option<Uuid>,
        stat: Uuid,
    ) -> Option<&crate::library::FileClue> {
        self.creature(npc.unwrap_or(stat))?.file.as_ref()
    }

    /// One-word searches find the rank of each set of names in the index.
    fn ranked(&self, words: &str, filter: &Filter, most: f64) -> (bool, Ranks) {
        let asked = asked::Asked::read(words);
        let shelf = || self.shelf.get_or_init(|| super::shelf(self));
        let restriction = if asked.facts.names_facts() || !filter.is_empty() {
            shelf().facts.matching(filter, &asked.facts)
        } else {
            None
        };
        let answer = asked.has_words().then(|| shelf().search(asked, &()));
        let mut of = match &answer {
            Some(answer) => {
                let mut hits = &answer.typed | &answer.close;
                if let Some(restriction) = restriction {
                    hits &= restriction;
                }
                hits
            }
            None => restriction.unwrap_or_else(|| self.all.clone()),
        };
        // Only Fits the party has no low end. A missing rating is not too strong.
        if most != f64::INFINITY {
            for (&(_, rating, missing), group) in &self.classes {
                if !missing && self.ratings[rating] > most {
                    of -= group;
                }
            }
        }
        match answer {
            Some(answer) => (true, shelf().ranks(&answer, of, &self.all)),
            None => (false, BTreeMap::from([(Rank::typed(0), of)])),
        }
    }

    pub(super) fn search(self: &Arc<Self>, asked: &Asked) -> Found {
        let mut filter = asked.filter.clone();
        let most = match filter.challenge {
            (None, Some(most)) => {
                filter.challenge = (None, None);
                most
            }
            _ => f64::INFINITY,
        };
        let mut words = asked.words.as_str();
        let mut count = None;
        let mut matches = None;
        // "3 blind" finds 3 Blind Mice before it means three creatures.
        if let Some((n, rest)) = counted(words) {
            if let Some(numbered) = words
                .split_whitespace()
                .next()
                .and_then(|s| self.numbered.get(s))
            {
                let all = self.ranked(words, &filter, most);
                if all.1.values().any(|group| !group.is_disjoint(numbered)) {
                    matches = Some(all);
                }
            }
            if matches.is_none() {
                words = rest;
                count = Some(n);
            }
        }
        let (by_rank, mut ranks) = matches.unwrap_or_else(|| self.ranked(words, &filter, most));
        for found in ranks.values_mut() {
            if asked.unlinked {
                *found -= &self.linked;
            }
            if asked.words.is_empty() {
                for (at, creature) in self.iter().take_while(|c| c.party).enumerate() {
                    if asked.here.contains(&creature.id) {
                        found.remove(at as u32);
                    }
                }
            }
        }
        let unavailable = ranks
            .values()
            .any(|found| !found.is_disjoint(&self.unavailable));
        let close_names = ranks
            .iter()
            .find(|(_, found)| !found.is_empty())
            .is_some_and(|(rank, _)| rank.typo);
        let mut rows = self.order(ranks, by_rank, Some(asked.sort), &asked.recent);
        rows.here = asked.here.clone();
        Found {
            rows,
            unavailable,
            close_names,
            count,
            words: words.to_owned(),
        }
    }

    pub(super) fn replacements(self: &Arc<Self>, words: &str) -> ResultRows {
        let (by_rank, mut ranks) = self.ranked(words, &Filter::default(), f64::INFINITY);
        ranks.retain(|rank, found| {
            // Repair changes only the stat block. It must keep the person already on the row.
            *found &= &self.stat_blocks;
            !rank.typo && !found.is_empty()
        });
        self.order(ranks, by_rank, None, &[])
    }

    /// Within a rank, prefer a local source, then the weaker creature for a name match.
    /// CR and Recent go ahead of rank but never put a close spelling ahead of a typed one.
    /// A replacement keeps rank order even for a book creature with no rating.
    fn order(
        self: &Arc<Self>,
        ranks: Ranks,
        by_rank: bool,
        sort: Option<ResultSort>,
        recent: &[Uuid],
    ) -> ResultRows {
        let mut ordered = BTreeMap::<_, Set>::new();
        for (rank, mut found) in ranks {
            for (place, id) in recent.iter().enumerate() {
                if let Some(&at) = self.by_id.get(id)
                    && found.remove(at)
                {
                    ordered
                        .entry((rank.typo, place, rank, false, None, 0))
                        .or_default()
                        .insert(at);
                }
            }
            for (&(origin, cr, missing), group) in &self.classes {
                let row = &found & group;
                if row.is_empty() {
                    continue;
                }
                let first = if sort == Some(ResultSort::Cr) {
                    cr
                } else {
                    recent.len()
                };
                let unrated = sort == Some(ResultSort::Name) && missing && origin == Origin::Book;
                let strength = if by_rank && rank.is_in_name() { cr } else { 0 };
                let key = (
                    rank.typo,
                    first,
                    rank,
                    unrated,
                    by_rank.then_some(origin),
                    strength,
                );
                *ordered.entry(key).or_default() |= row;
            }
        }
        let mut rows = ResultRows {
            index: self.clone(),
            groups: Vec::with_capacity(ordered.len()),
            len: 0,
            here: RosterEntries::new(),
        };
        for group in ordered.into_values() {
            let start = rows.len;
            rows.len += group.len() as usize;
            rows.groups.push((start, group));
        }
        rows
    }
}

/// Each group has one start position and a set of entries in catalogue order.
#[derive(Default)]
pub struct ResultRows {
    index: Arc<CreatureIndex>,
    groups: Vec<(usize, Set)>,
    len: usize,
    here: RosterEntries,
}

impl ResultRows {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, row: usize) -> Option<ResultRow> {
        if row >= self.len {
            return None;
        }
        let at = self.groups.partition_point(|(start, _)| *start <= row);
        let (start, group) = &self.groups[at - 1];
        let creature = &self.index[group.select((row - start) as u32)? as usize];
        #[cfg(any(test, feature = "test-support"))]
        content::work::entry_work(content::work::EntryWork::SearchRow);
        Some(ResultRow {
            creature: creature.clone(),
            in_roster: self.here.contains(&creature.id),
        })
    }

    pub fn row_of(&self, id: Uuid, party: bool) -> Option<usize> {
        let at = *self.index.by_id.get(&id)?;
        if self.index[at as usize].party != party {
            return None;
        }
        let (start, group) = self.groups.iter().find(|(_, group)| group.contains(at))?;
        Some(start + group.rank(at) as usize - 1)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn iter(&self) -> impl Iterator<Item = ResultRow> + '_ {
        (0..self.len).filter_map(|row| self.get(row))
    }
}
