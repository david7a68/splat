//! What other pages say about the one on show.
use super::lines::{Line, SourceLine};
use super::{Role, WorldType, date_words, stories, type_group, type_label, world_type};
use crate::lookup::{ContentIndex, Item, Mention, NoteFile};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const OPEN_LINES: usize = 8;
const LINE_WIDTH: usize = 220;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Relation {
    Inverse(&'static str),
    Named(String),
}

pub(super) fn each_relationship(
    entry: &splat::content::Entry,
    index: &ContentIndex,
    mut visit: impl FnMut(&'static str, Option<&str>, Result<usize, &serde_yaml_ng::Value>),
) {
    let usable = |&target: &usize| {
        let note = &index.items[target];
        super::is_world(note) && !index.duplicate_world.contains_key(&note.entry.path)
    };
    for &key in super::EXTRA_LINKS {
        let Some(value) = super::reader_field(entry, key) else {
            continue;
        };
        let values = value
            .as_sequence()
            .map_or(std::slice::from_ref(value), Vec::as_slice);
        for value in values {
            if !super::empty_optional(value) {
                visit(
                    key,
                    None,
                    index.world_value_target(value).filter(usable).ok_or(value),
                );
            }
        }
    }
    for value in super::link_values(entry, "relationships") {
        if let Some(words) = value.as_str().filter(|words| !words.trim().is_empty()) {
            match super::named_relationship(words) {
                Some((label, link)) => {
                    let target = index.named_relationship_target(link).filter(usable);
                    match target {
                        Some(at) => visit("relationships", Some(label), Ok(at)),
                        None => visit("relationships", Some(label), Err(&link.into())),
                    }
                }
                None => visit("relationships", None, Err(value)),
            }
        }
    }
}

type Targets = BTreeMap<usize, BTreeSet<Relation>>;

#[derive(Clone, Debug, Default)]
pub(crate) struct Relationships {
    by_source: imbl::OrdMap<usize, Arc<Targets>>,
    incoming: imbl::OrdSet<(usize, usize)>,
}

impl Relationships {
    pub(crate) fn load(index: &ContentIndex) -> Self {
        let mut links = Self::default();
        for &at in index.world_pages() {
            links.replace(index, at, &index.items[at]);
        }
        links
    }

    pub(crate) fn replace(&mut self, index: &ContentIndex, at: usize, item: &Item) -> Vec<usize> {
        let mut next = Targets::new();
        if item.entry.kind == "world" && !index.duplicate_world.contains_key(&item.entry.path) {
            each_relationship(&item.entry, index, |key, label, target| {
                if let Ok(target) = target
                    && target != at
                {
                    let role = match label {
                        Some(label) => Relation::Named(label.to_owned()),
                        None => Relation::Inverse(super::inverse_label(key)),
                    };
                    next.entry(target).or_default().insert(role);
                }
            });
        }
        if self.by_source.get(&at).is_some_and(|old| **old == next) {
            return Vec::new();
        }
        let mut changed = Vec::new();
        if let Some(previous) = self.by_source.remove(&at) {
            for &target in previous.keys() {
                self.incoming.remove(&(target, at));
                changed.push(target);
            }
        }
        if !next.is_empty() {
            for &target in next.keys() {
                self.incoming.insert((target, at));
                changed.push(target);
            }
            self.by_source.insert(at, Arc::new(next));
        }
        changed
    }

    pub(crate) fn sources(&self, target: usize) -> impl Iterator<Item = usize> + '_ {
        self.incoming
            .range((target, 0)..=(target, usize::MAX))
            .map(|&(_, source)| source)
    }

    pub(crate) fn connected(&self, at: usize) -> bool {
        self.by_source.contains_key(&at) || self.sources(at).next().is_some()
    }

    fn pages(&self, index: &ContentIndex, at: usize) -> Vec<PageFacts> {
        let mut rows = BTreeMap::<usize, Vec<String>>::new();
        let named = |source, label: &str, target| {
            format!(
                "{} · {label} {}",
                index.shown_name(source),
                index.shown_name(target)
            )
        };
        for source in self.sources(at) {
            for relation in &self.by_source[&source][&at] {
                let detail = match relation {
                    Relation::Inverse(label) => (*label).to_owned(),
                    Relation::Named(label) => named(source, label, at),
                };
                rows.entry(source).or_default().push(detail);
            }
        }
        if let Some(targets) = self.by_source.get(&at) {
            for (&target, relations) in targets.iter() {
                for relation in relations {
                    if let Relation::Named(label) = relation {
                        rows.entry(target)
                            .or_default()
                            .push(named(at, label, target));
                    }
                }
            }
        }
        rows.into_iter()
            .map(|(position, labels)| PageFacts {
                position,
                name: index.shown_name(position),
                detail: labels.join(" · "),
            })
            .collect()
    }
}

pub(crate) fn page_group(item: &Item) -> (u8, String) {
    match item.note_role() {
        Some(Role::World) => (3, "Notes".into()),
        Some(Role::Session) => (4, "Sessions".into()),
        Some(Role::Transcript) => (5, "Transcripts".into()),
        None => {
            let kind = world_type(&item.entry);
            let order = if kind == WorldType::NPC {
                0
            } else if kind == WorldType::LOCATION {
                1
            } else {
                2
            };
            (order, type_group(&kind))
        }
    }
}

fn source_name(index: &ContentIndex, item: &Item, source: usize) -> String {
    let entry = &index.items[source].entry;
    if entry.name.eq_ignore_ascii_case(&item.entry.name)
        || index.duplicate_world.contains_key(&entry.path)
    {
        entry.path.clone()
    } else {
        index.shown_name(source)
    }
}

pub struct PageFacts {
    pub position: usize,
    pub name: String,
    pub detail: String,
}

/// The short words of a line, and its place.
type Said = (String, SourceLine);

/// The notes of one kind that link to a note or name it, each with the lines that do.
pub struct FromGroup {
    pub mentions: bool,
    pub title: String,
    pub count: usize,
    pub open: bool,
    pub pages: Vec<(usize, String, Vec<Said>)>,
}

pub struct PlayedLine {
    pub source: usize,
    pub origin: SourceLine,
    pub name: String,
    pub words: String,
    line: usize,
}

#[derive(Default)]
pub struct RelatedFacts {
    pub recent: Vec<PlayedLine>,
    pub relationships: Vec<PageFacts>,
    pub linked: Vec<PageFacts>,
    pub here: Vec<PageFacts>,
    pub residents: Vec<PageFacts>,
    pub members: Vec<(Option<String>, Vec<PageFacts>)>,
    pub history: Vec<(Option<String>, PageFacts)>,
    pub from: Vec<FromGroup>,
    /// The notes with no line to show: those that link to this one, and those that name it.
    pub also: [Vec<(usize, String)>; 2],
}

fn page_facts(index: &ContentIndex, position: usize) -> PageFacts {
    let item = &index.items[position];
    let detail = match item.summary() {
        "" if item.entry.kind == "world" => type_label(&world_type(&item.entry)),
        summary => summary.to_owned(),
    };
    PageFacts {
        position,
        name: index.shown_name(position),
        detail,
    }
}

/// The notes of a list, without the type when each says only one and the same type.
fn page_list(index: &ContentIndex, positions: &[usize]) -> Vec<PageFacts> {
    let mut pages: Vec<_> = positions.iter().map(|&at| page_facts(index, at)).collect();
    let bare = |page: &PageFacts| {
        page.detail == pages[0].detail && index.items[page.position].summary().is_empty()
    };
    if pages.len() > 1 && pages.iter().all(bare) {
        pages.iter_mut().for_each(|page| page.detail.clear());
    }
    pages
}

/// A line such as `Member of [[Guild]].` that only repeats what a list says of the note. `said` has
/// the openings of the sentences that the lists with this note prove.
fn only_places(line: &str, names: &[String], said: &[&str]) -> bool {
    let line = line.trim_end_matches('.').to_lowercase();
    let mut before = names.iter().filter_map(|name| line.strip_suffix(&**name));
    before.any(|words| {
        let words = words.trim();
        said.contains(&words.strip_suffix(" the").unwrap_or(words))
    })
}

fn leads_to(line: &Line, item: &Item, index: &ContentIndex, from: &NoteFile) -> bool {
    let mut targets = line.resolved_targets(index, Some(from));
    targets.any(|at| index.items[at].entry.id == item.entry.id)
}

/// How many notes have the name of `item` in a line with no link to it. A rename changes only links,
/// so without an alias these notes no longer lead to it.
pub fn named_without_link(item: &Item, index: &ContentIndex) -> usize {
    let name = item.entry.name.to_lowercase();
    let pages = index.lines_about(item.entry.id);
    let pages = pages.chunk_by(|a, b| a.source == b.source).filter(|page| {
        let from = &index.items[page[0].source];
        let file = NoteFile::of(&from.entry);
        let mut lines = page.iter().filter_map(|m| Some(&from.lines[m.line?]));
        lines.any(|line| line.names(&name) && !leads_to(line, item, index, &file))
    });
    pages.count()
}

pub fn related_facts(item: &Item, index: &ContentIndex) -> RelatedFacts {
    let mut facts = RelatedFacts::default();
    if stories::is_story(item) {
        let (mut linked, mut seen) = (Vec::new(), std::collections::HashSet::new());
        for target in item.lines.iter().flat_map(|line| &line.targets) {
            if let super::Go::Item(at, _) = index.follow(target, item)
                && index.items[at].entry.id != item.entry.id
                && super::is_world(&index.items[at])
                && seen.insert(at)
            {
                linked.push(at);
            }
        }
        facts.linked = page_list(index, &linked);
    }
    let here = index.inside(&item.entry);
    let mut listed: std::collections::HashSet<_> = here.iter().copied().collect();
    if let Some(at) = index.position(item.entry.id)
        && index.items[at].entry.path == item.entry.path
    {
        facts.relationships = index.relationships.pages(index, at);
        listed.extend(facts.relationships.iter().map(|page| page.position));
    }
    facts.here = page_list(index, &here);
    let residents = index.residents(item.entry.id);
    listed.extend(residents);
    facts.residents = page_list(index, residents);
    for page in &mut facts.residents {
        let place = index.place_of(index.items[page.position].entry.id);
        if place.is_none_or(|at| index.items[at].entry.id != item.entry.id) {
            page.detail = place.map_or_else(
                || "Place unknown".into(),
                |at| format!("Now at {}", index.shown_name(at)),
            );
        }
    }
    let members = index.members(item.entry.id);
    listed.extend(members);
    let mut groups: BTreeMap<(u8, String), Vec<usize>> = BTreeMap::new();
    for &position in members {
        groups
            .entry(page_group(&index.items[position]))
            .or_default()
            .push(position);
    }
    let several = groups.len() > 1;
    facts.members = groups
        .into_iter()
        .map(|((_, title), notes)| (several.then_some(title), page_list(index, &notes)))
        .collect();
    let history = index.history_of(item.entry.id);
    listed.extend(&history);
    facts.history = history
        .iter()
        .map(|&at| (date_words(&index.items[at].entry), page_facts(index, at)))
        .collect();
    facts.recent = recent_play(item, index);
    listed.extend(facts.recent.iter().map(|line| line.source));
    let mentions = index.lines_about(item.entry.id);
    if mentions.is_empty() {
        return facts;
    }
    let mut shown: Vec<_> = index
        .position(item.entry.id)
        .into_iter()
        .flat_map(|at| stories::cues(index, at))
        .take(stories::INLINE)
        .collect();
    let mut names = vec![item.entry.name.to_lowercase()];
    names.extend(super::aliases(&item.entry).iter().map(|a| a.to_lowercase()));
    let mut proved: std::collections::HashMap<usize, Vec<&str>> = Default::default();
    let proofs = [
        (&*here, &["part of", "in", "located in"][..]),
        (residents, &["lives in"]),
        (members, &["member of", "a member of", "part of"]),
    ];
    for (notes, words) in proofs {
        for &at in notes {
            proved.entry(at).or_default().extend(words);
        }
    }
    type Pages<'a> = Vec<(usize, Vec<&'a Line>)>;
    let mut groups: BTreeMap<(bool, (u8, String)), Pages> = BTreeMap::new();
    for page in mentions.chunk_by(|a, b| a.source == b.source) {
        let source = page[0].source;
        let said = listed.contains(&source);
        let proved = proved.get(&source).map_or(&[][..], Vec::as_slice);
        let prompted = shown.iter().any(|&(story, _)| story == source);
        let summary = index.items[source].summary();
        let lines: Vec<&Line> = page
            .iter()
            .filter_map(|&Mention { line, .. }| {
                let line = line?;
                (!facts
                    .recent
                    .iter()
                    .any(|shown| shown.source == source && shown.line == line))
                .then(|| &index.items[source].lines[line])
            })
            .filter(|line| {
                if let Some(i) = shown.iter().position(|&(story, n)| {
                    story == source && index.items[story].reminders[n].matches(line)
                }) {
                    shown.swap_remove(i);
                    return false;
                }
                true
            })
            .filter(|line| !line.bare)
            .filter(|line| {
                line.task.is_none() || index.items[source].note_role() != Some(Role::Session)
            })
            .filter(|line| !(said && line.label.is_none() && line.text == summary))
            .filter(|line| !(line.label.is_none() && only_places(&line.text, &names, proved)))
            .collect();
        let from = &index.items[source];
        let file = NoteFile::of(&from.entry);
        let linked = |line: &Line| leads_to(line, item, index, &file);
        if lines.is_empty() {
            if !said && !prompted {
                let mut said = page.iter().filter_map(|m| m.line);
                let own = |at| index.items[at].entry.id == item.entry.id;
                let backlink =
                    said.any(|at| linked(&from.lines[at])) || index.property_targets(from).any(own);
                facts.also[usize::from(!backlink)].push((source, source_name(index, item, source)));
            }
        } else {
            let (links, plain): (Vec<_>, Vec<_>) = lines.into_iter().partition(|line| linked(line));
            for (mentions, lines) in [(false, links), (true, plain)] {
                if !lines.is_empty() {
                    groups
                        .entry((mentions, page_group(from)))
                        .or_default()
                        .push((source, lines));
                }
            }
        }
    }
    facts.from = groups
        .into_iter()
        .map(|((mentions, (_, title)), pages)| {
            let count: usize = pages.iter().map(|(_, lines)| lines.len()).sum();
            let words = |line: &Line| (line.snippet(&names, LINE_WIDTH), line.source);
            let pages = pages.into_iter().map(|(source, lines)| {
                let lines = lines.into_iter().map(words).collect();
                (source, source_name(index, item, source), lines)
            });
            FromGroup {
                mentions,
                title,
                count,
                open: count <= OPEN_LINES,
                pages: pages.collect(),
            }
        })
        .collect();
    facts
}

pub fn recent_play(item: &Item, index: &ContentIndex) -> Vec<PlayedLine> {
    const LIMIT: usize = 8;
    let mut recent = Vec::<(u32, usize, usize)>::new();
    let mut add = |source: usize, at: usize| {
        let from = &index.items[source];
        let line = &from.lines[at];
        let session = from.note_role() == Some(Role::Session);
        if line.bare || line.task.is_some() || !(session || line.log) {
            return;
        }
        let label = if session {
            Some(index.name_of(from))
        } else {
            line.links
                .iter()
                .find_map(|link| index.session_names.get(link).map(String::as_str))
        };
        let number = label
            .and_then(|label| label.strip_prefix("Session "))
            .and_then(|number| number.split(':').next()?.parse().ok())
            .unwrap_or(0);
        let position = recent.partition_point(|&(other, _, _)| other > number);
        recent.insert(position, (number, source, at));
        recent.truncate(LIMIT);
    };
    for mention in index.lines_about(item.entry.id) {
        if let Some(line) = mention.line
            && index.items[mention.source].entry.id != item.entry.id
        {
            add(mention.source, line);
        }
    }
    recent
        .into_iter()
        .map(|(_, source, line)| {
            let from = &index.items[source];
            PlayedLine {
                source,
                origin: from.lines[line].source,
                line,
                name: source_name(index, item, source),
                words: from.lines[line].words_in(index, &NoteFile::of(&from.entry)),
            }
        })
        .collect()
}
