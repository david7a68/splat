//! What other pages say about the one on show. A fact has one home, and these lists bring it
//! here: what is in this place, what is part of this group, the events that concern it, and
//! each line elsewhere that names it. See `docs/design/world-data.md`.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::{
    Role, WorldType, date_words, lines::Line, stories, type_group, type_label, world_type,
};
use crate::lookup::{ContentIndex, Item, Mention};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A group with more lines than this starts closed, so a page with many links stays short.
const OPEN_LINES: usize = 8;
/// About two rows of a reader's width.
const LINE_WIDTH: usize = 220;

/// Built-in links already have a row on the note that owns them. A custom
/// relationship has the DM's own label, with no inverse we can infer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Relation {
    Inverse(&'static str),
    Named(String),
}

/// The index and the note's warnings must agree on which links resolve.
/// Only a custom relationship has a label supplied by the DM.
pub(super) fn each_relationship(
    entry: &splat::content::Entry,
    index: &ContentIndex,
    mut visit: impl FnMut(&'static str, Option<&str>, Option<usize>),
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
                visit(key, None, index.world_value_target(value).filter(usable));
            }
        }
    }
    for value in super::link_values(entry, "relationships") {
        if let Some(words) = value.as_str().filter(|words| !words.trim().is_empty()) {
            match super::named_relationship(words) {
                Some((label, link)) => visit(
                    "relationships",
                    Some(label),
                    index.named_relationship_target(link).filter(usable),
                ),
                None => visit("relationships", None, None),
            }
        }
    }
}

/// Keep the facts only at their source. The reverse index holds pairs of item
/// positions, so a change to one note can remove its old links without a scan.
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

    /// Return all the endpoints whose histories and checks can change.
    pub(crate) fn replace(&mut self, index: &ContentIndex, at: usize, item: &Item) -> Vec<usize> {
        let mut next = Targets::new();
        if item.entry.kind == "world" && !index.duplicate_world.contains_key(&item.entry.path) {
            each_relationship(&item.entry, index, |key, label, target| {
                if let Some(target) = target.filter(|&target| target != at) {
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
        // Use one link per page, even when the note has several roles.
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

/// The World page's order: people, places, the DM's other types, plain notes, then play.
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

/// A source note's name: a session's as the Sessions page gives it (`ContentIndex::shown_name`).
/// A copy of this note, or any file with its name, is named by its path, as search rows name
/// duplicates.
fn source_name(index: &ContentIndex, item: &Item, source: usize) -> String {
    let entry = &index.items[source].entry;
    if entry.name.eq_ignore_ascii_case(&item.entry.name)
        || index.duplicate_world.contains_key(&entry.path)
    {
        entry.path.clone()
    } else {
        index.name_of(&index.items[source]).to_owned()
    }
}

/// One page in a related list, as data: its place, name and what it is.
#[derive(Clone)]
pub struct PageFacts {
    pub position: usize,
    pub name: String,
    pub detail: String,
}

/// A line from another page: its label, its words and the heading it opens at.
#[derive(Clone)]
pub struct LineFacts {
    pub label: String,
    pub text: String,
    pub heading: Option<String>,
    pub source: super::lines::SourceLine,
}

/// Each page keeps all its excerpts. A reader takes only the slice on screen.
#[derive(Clone)]
pub struct FromGroup {
    pub mentions: bool,
    pub title: String,
    pub count: usize,
    pub open: bool,
    pub pages: Vec<(usize, String, Arc<[LineFacts]>)>,
}

/// Evidence from play. The line and the note it belongs to travel together, even
/// when it names several people. The session number comes from the session's own label.
#[derive(Clone)]
pub struct PlayedLine {
    pub source: usize,
    pub origin: super::lines::SourceLine,
    pub name: String,
    pub words: String,
    pub heading: Option<String>,
    line: usize,
}

/// What the reader shows of related notes, as data.
#[derive(Default, Clone)]
pub struct RelatedFacts {
    pub recent: Vec<PlayedLine>,
    pub relationships: Vec<PageFacts>,
    pub linked: Vec<PageFacts>,
    pub here: Vec<PageFacts>,
    pub residents: Vec<PageFacts>,
    /// Members by kind; the kind's title only when there are several kinds.
    pub members: Vec<(Option<String>, Vec<PageFacts>)>,
    pub history: Vec<(Option<String>, PageFacts)>,
    pub from: Vec<FromGroup>,
    /// Sources with a bare link or name and no excerpt to show.
    pub also: Vec<(usize, String, bool)>,
}

fn page_facts(index: &ContentIndex, position: usize) -> PageFacts {
    let item = &index.items[position];
    let detail = match item.summary() {
        "" if item.entry.kind == "world" => type_label(&world_type(&item.entry)),
        summary => summary.to_owned(),
    };
    PageFacts {
        position,
        name: index.name_of(item).to_owned(),
        detail,
    }
}

/// What is here, who is part of this, its history, and what other pages say about it, as data.
pub fn related_facts(item: &Item, index: &ContentIndex) -> RelatedFacts {
    let mut facts = RelatedFacts::default();
    if stories::is_story(item) {
        let mut seen = std::collections::HashSet::new();
        for target in item.lines.iter().flat_map(Line::link_targets) {
            if let super::Go::Item(at, _) = index.follow(target, item)
                && index.items[at].entry.id != item.entry.id
                && super::is_world(&index.items[at])
                && seen.insert(at)
            {
                facts.linked.push(page_facts(index, at));
            }
        }
    }
    let here = index.inside(&item.entry);
    let mut listed: std::collections::HashSet<_> = here.iter().copied().collect();
    if let Some(at) = index.position(item.entry.id)
        && index.items[at].entry.path == item.entry.path
    {
        facts.relationships = index.relationships.pages(index, at);
        listed.extend(facts.relationships.iter().map(|page| page.position));
    }
    facts.here = here.iter().map(|&at| page_facts(index, at)).collect();
    let residents = index.residents(item.entry.id);
    listed.extend(residents);
    facts.residents = residents
        .iter()
        .map(|&at| {
            let mut page = page_facts(index, at);
            let entry = &index.items[at].entry;
            let place = index.place_of(entry.id);
            if place.is_none_or(|at| index.items[at].entry.id != item.entry.id) {
                page.detail = place.map_or_else(
                    || "Place unknown".into(),
                    |at| format!("Now at {}", index.shown_name(at)),
                );
            }
            page
        })
        .collect();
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
        .map(|((_, title), positions)| {
            (
                several.then_some(title),
                positions.iter().map(|&at| page_facts(index, at)).collect(),
            )
        })
        .collect();
    let history = index.history_of(item.entry.id);
    listed.extend(history);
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
    type Pages<'a> = Vec<(usize, Vec<&'a Line>)>;
    let mut groups: BTreeMap<(bool, (u8, String)), Pages> = BTreeMap::new();
    for page in mentions.chunk_by(|a, b| a.source == b.source) {
        let source = page[0].source;
        let said = listed.contains(&source);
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
                // Consume one occurrence per visible cue, even for identical bullets.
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
            .collect();
        // A note can link here in one paragraph and use the same name
        // in plain text in another. Classify each paragraph separately.
        let from = &index.items[source];
        let file = crate::lookup::NoteFile::of(&from.entry);
        let linked = |line: &Line| {
            line.resolved_targets(index, &file)
                .any(|at| index.items[at].entry.id == item.entry.id)
        };
        if lines.is_empty() {
            if !said && !prompted {
                let backlink = page
                    .iter()
                    .filter_map(|m| m.line)
                    .any(|at| linked(&from.lines[at]));
                facts
                    .also
                    .push((source, source_name(index, item, source), backlink));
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
            FromGroup {
                mentions,
                title,
                count,
                open: count <= OPEN_LINES,
                pages: pages
                    .into_iter()
                    .map(|(source, lines)| {
                        let shown = lines
                            .iter()
                            .map(|line| {
                                let words = line.snippet(&names, LINE_WIDTH);
                                let (label, text) = match &line.label {
                                    Some(label) if words.starts_with(&format!("{label}:")) => {
                                        let (label, text) = words.split_at(label.len() + 1);
                                        (label.to_owned(), text.to_owned())
                                    }
                                    _ => (String::new(), words.clone()),
                                };
                                LineFacts {
                                    label,
                                    text,
                                    heading: line.heading.clone(),
                                    source: line.source,
                                }
                            })
                            .collect();
                        (source, source_name(index, item, source), shown)
                    })
                    .collect(),
            }
        })
        .collect();
    facts
}

/// Session lines about this entry and other entries’ Log lines. Its own Log is already here.
/// A past task is never an active thread. Keep that decision with the session reader.
pub fn recent_play(item: &Item, index: &ContentIndex) -> Vec<PlayedLine> {
    const LIMIT: usize = 8;
    let mut recent = Vec::<(u32, usize, usize)>::new();
    let mut add = |source: usize, at: usize| {
        let from = &index.items[source];
        let line = &from.lines[at];
        let session = from.note_role() == Some(Role::Session);
        if line.bare || line.task.is_some() || !(session || line.in_log()) {
            return;
        }
        let label = if session {
            Some(index.name_of(from))
        } else {
            line.links()
                .iter()
                .find_map(|link| index.session_names().get(link).map(String::as_str))
        };
        let number = label
            .and_then(|label| label.strip_prefix("Session "))
            .and_then(|number| number.split(':').next()?.parse().ok())
            .unwrap_or(0);
        // Newest session first. Within a session the last line comes first.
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
                words: from.lines[line].words(),
                heading: from.lines[line].heading.clone(),
            }
        })
        .collect()
}
