//! Carry-over: what the last session left, added to this session's note in one act with its Undo.
use super::plan::{self, Paused, Targets};
use super::{EmbedFrom, NotePreview, NotePreviews, PreviewContent};
use super::{Plan, Sessions, plan_order::item_words, recap::has_prose, written_prose};
use crate::note_editor::comments::Commented;
use crate::sessions::folder_read::relative_to;
use crate::{
    content_workspace::patch_fields,
    design,
    sessions::{
        ActFault, CampaignFolders, Headings, Kind, Note, PlanLink, add_below, bare, body_of,
        checkbox, headings, inserted_in, properties_yaml, section, section_text, split_note,
        ticked,
    },
    timeline::Book,
};
#[cfg(test)]
use crate::{encounter_run::RunGroup, encounters::PlanFight};
use serde::Deserialize;
use serde_yaml_ng::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

const DRAFT_LINE: &str = "> This draft was written automatically. Check it against your memory.";
use crate::sessions::{PLAN, RECAP, Section, WHAT_HAPPENED, plan_section, said_of_plan};
const PARTS: [&str; 3] = ["recap", "plan", "threads"];

pub(super) fn threads_heading(found: &Headings<'_>) -> &'static str {
    let names = crate::sessions::THREAD_HEADINGS;
    let comments = Commented::of(found.body());
    let shown = |name: &&str| {
        let section = found.section(name);
        section.is_some_and(|section| !comments.holds(section.heading.start))
    };
    names.into_iter().find(shown).unwrap_or(names[0])
}

#[derive(Debug, Deserialize)]
struct Carried {
    session_id: Uuid,
    carried_from: Option<Uuid>,
    #[serde(default)]
    carried_parts: Vec<String>,
    #[serde(default)]
    carried_fights: plan::Carried,
}

/// Replacing an unknown part with our own list could erase the DM's words.
fn markers(text: &str) -> Option<Carried> {
    let note: Carried = serde_yaml_ng::from_str(properties_yaml(text)?).ok()?;
    if claims(&note.carried_fights, note.session_id)
        && (note.carried_from.is_none() || !note.carried_parts.iter().any(|part| part == "plan"))
    {
        return None;
    }
    note.carried_parts
        .iter()
        .all(|part| PARTS.contains(&part.as_str()))
        .then_some(note)
}

fn claims(links: &plan::Carried, session: Uuid) -> bool {
    links.values().any(|place| place.session == session)
}

fn checked_markers(
    text: &str,
    path: &Path,
    folder: &Path,
    expected: Uuid,
) -> Result<Carried, String> {
    let file = relative_to(path, Some(folder));
    let Some(note) = markers(text) else {
        return Err(format!(
            "Check the session ID, carried_from, carried_parts and carried_fights in {file}."
        ));
    };
    if note.session_id != expected {
        return Err(format!(
            "{file} now belongs to another session. Check the file, then try again."
        ));
    }
    Ok(note)
}

/// A note without fight links can have older, unrelated carry properties. Only
/// a map needs its source and list of parts to decide which setup belongs here.
pub(super) fn fights(text: &str, session: Uuid, file: impl std::fmt::Display) -> plan::FightLinks {
    use plan::LinkFault::{Elsewhere, Hidden};
    if let Some(note) = markers(text)
        && note.session_id == session
    {
        return Ok(note.fights());
    }
    // An absent or null map makes no claims, even if Carry over itself needs
    // another property fixed. Never accept the header of a different session.
    #[derive(Deserialize)]
    struct Links {
        session_id: Uuid,
        carried_fights: Option<plan::Carried>,
    }
    let links = properties_yaml(text).and_then(|yaml| serde_yaml_ng::from_str::<Links>(yaml).ok());
    let Some(note) = links else {
        return Err(Hidden(format!("Check carried_fights in {file}.")));
    };
    if note.session_id != session {
        return Err(Hidden(format!("Check the session ID in {file}.")));
    }
    if let Some(links) = note.carried_fights.filter(|links| !links.is_empty()) {
        let why = format!("Check carried_from and carried_parts in {file}.");
        return Err(if claims(&links, session) {
            Hidden(why)
        } else {
            Elsewhere(why)
        });
    }
    Ok(plan::Carried::new())
}

impl Carried {
    fn fights(mut self) -> plan::Carried {
        self.carried_fights
            .retain(|_, place| place.session == self.session_id);
        self.carried_fights
    }
}

/// Carry over accepts numbered tasks, too. Keep the checkbox position for shared fight lines.
fn carry_task(line: &str) -> Option<(bool, &str)> {
    let rest = item_words(line)?;
    let (done, _) = checkbox(rest)?;
    Some((done, rest))
}

fn units(found: &Headings<'_>, section: Option<Section>, part: &str) -> Vec<String> {
    let body = found.body();
    let comments = Commented::of(body);
    let source: Vec<_> = body.lines().collect();
    let words = section.map_or(0..0, |section| section.words);
    let (mut units, mut next) = (Vec::new(), 0);
    for block in found.blocks(words) {
        if block.number < next || comments.holds(block.lines.start) {
            continue;
        }
        let text = &body[block.lines.clone()];
        match block.kind {
            Kind::Words(line)
                if carry_task(line).is_some() || part == "plan" && item_words(line).is_some() =>
            {
                next = crate::sessions::item_end(&source, block.number);
                units.push(source[block.number..next].join("\n"));
            }
            Kind::Code { .. } => {
                let text = text.trim_end_matches(['\r', '\n']);
                units.push(splat_content::normalise_line_endings(text).into_owned());
            }
            _ => units.extend(text.lines().map(str::to_owned)),
        }
    }
    units.retain(|unit| !unit.trim().is_empty());
    units
}

fn holds_open_code(words: &str) -> bool {
    let found = headings(words);
    let mut blocks = found.blocks(0..words.len());
    blocks.any(|block| block.kind == Kind::Code { closed: false })
}

/// One item can contain several plan lines. Keep each paused run with the
/// line and surviving link that will actually be inserted for it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Unit {
    words: String,
    runs: Vec<Waiting>,
}

/// Directions stay with their played fights, even when no plan item comes over.
#[derive(Default)]
struct Omitted {
    directions: usize,
    names: BTreeSet<String>,
}

impl Omitted {
    /// Count every direction, but add its parent's names only on the first one.
    fn direction(&mut self, fights: &mut Vec<String>) {
        self.directions += 1;
        self.names
            .extend(fights.drain(..).map(|name| format!("“{name}”")));
    }

    fn notice(self, name: &str, previous: bool) -> Option<String> {
        let what = match self.directions {
            0 => return None,
            1 => "The direction".to_owned(),
            n => design::count(n, "direction", "directions"),
        };
        let names = self.names.into_iter().collect::<Vec<_>>();
        let fights = splat_campaign::name_list(&names);
        let open = if previous {
            "Last time"
        } else {
            "that session"
        };
        Some(format!(
            "{what} with {fights} stayed in {name}. Open {open} to copy any words you need."
        ))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Waiting {
    line: usize,
    nth: usize,
    run: Uuid,
    source: Uuid,
    single_key: Option<String>,
}

impl Unit {
    /// Bullets and ticks can change the byte offsets. Each waiting fight must
    /// point back to the same first line, and every line must have the same words.
    fn existing(
        &self,
        lines: &[&str],
        free: &HashMap<Uuid, (usize, PlanLink)>,
        session: Uuid,
    ) -> Option<plan::Carried> {
        let mut places = plan::Carried::new();
        let mut start = None;
        let (mut offset, mut line) = (0, 0);
        for row in &self.runs {
            let (at, link) = free.get(&row.source)?;
            if &link.key != row.single_key.as_ref()? {
                return None;
            }
            line += self.words[offset..row.line].matches('\n').count();
            offset = row.line;
            let first = at.checked_sub(line)?;
            if first != *start.get_or_insert(first) {
                return None;
            }
            places.insert(row.run, link.place(session));
        }
        let mut here = lines.iter().skip(start?);
        for words in self.words.lines() {
            if bare(words) != bare(here.next()?) {
                return None;
            }
        }
        Some(places)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub(super) id: Uuid,
    pub(super) name: String,
    link: String,
    written: bool,
    pub(super) processed: Option<String>,
    plan: Vec<Unit>,
    /// Why Splat cannot tell which fights of `plan` were played.
    unread: Option<String>,
    unmatched: Option<String>,
    omitted: Option<String>,
    threads: Vec<String>,
}

impl Source {
    #[cfg(test)]
    pub(super) fn read(
        note: &Note,
        folder: &Path,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Result<Self, String> {
        Self::read_in(note, folder, plan, book, None, note.id)
    }

    fn read_in(
        note: &Note,
        folder: &Path,
        plan: &Plan<'_>,
        book: &Book,
        sessions: Option<&Sessions>,
        previous: Uuid,
    ) -> Result<Self, String> {
        let campaign = sessions.and_then(|page| page.campaign.as_ref());
        if let Some(campaign) = campaign {
            campaign.files_in(folder).check_note(&note.path)?;
        }
        let name = match sessions {
            Some(page) if page.folder_read.shared_number(note.number) => page.distinct_label(note),
            _ => format!("Session {}", note.number),
        };
        let text = fs::read_to_string(&note.path).map_err(|_| {
            let file = relative_to(&note.path, Some(folder));
            format!("Splat cannot read {file}.")
        })?;
        // We only read this note. Its older carry properties matter if they describe a fight.
        let carried =
            fights(&text, note.id, relative_to(&note.path, Some(folder))).map_err(|fault| {
                match fault {
                    plan::LinkFault::Hidden(why) | plan::LinkFault::Elsewhere(why) => why,
                }
            })?;
        let mut played = plan::finished_in(book, note.id, &carried, plan.saved_runs);
        let paused = Paused::new(Some(note.id), &carried, plan.saved_runs);
        let found = headings(body_of(&text));
        let waits = plan.group_blocked.or(plan.initiative_blocked);
        let (lines, unread, omitted) = to_come(&found, &plan.targets, &mut played, &paused, waits);
        let mut threads = units(&found, found.section(threads_heading(&found)), "threads");
        threads.retain(|unit| !carry_task(unit).is_some_and(|(done, _)| done));
        Ok(Self {
            id: note.id,
            omitted: omitted.notice(&name, note.id == previous),
            name,
            link: note.link(),
            processed: processed_recap(folder, note.id, campaign),
            written: written_prose(&found).is_some(),
            plan: lines,
            unread,
            unmatched: played.warning(),
            threads,
        })
    }
}

pub(super) fn processed_recap(
    folder: &Path,
    session: Uuid,
    campaign: Option<&super::Campaign>,
) -> Option<String> {
    let recordings = crate::sessions::clip::read_recordings(folder, session, campaign).0;
    recordings.into_iter().find_map(|recording| {
        let text = fs::read_to_string(crate::processing::summary_path(&recording.path)).ok()?;
        section_text(body_of(&text), "Recap")
    })
}

/// The plan lines still to come. A line that can name a fight waits until the fights are read:
/// `unread` says why they are not, and comes back when there is such a line.
fn to_come(
    found: &Headings<'_>,
    targets: &Targets,
    played: &mut plan::Played,
    paused: &Paused<'_>,
    unread: Option<&str>,
) -> (Vec<Unit>, Option<String>, Omitted) {
    let mut waits = None;
    let mut entries = plan::fight_entries(found, targets).into_iter().peekable();
    let mut items = Items::default();
    for (at, line) in found.body().lines().enumerate() {
        let Some(entry) = entries.next_if(|entry| entry.at == at) else {
            items.line(line, Part::Detail);
            continue;
        };
        let unread = unread.filter(|_| entry.form().may_plan());
        waits = waits.or(unread);
        let trimmed = line.trim_start();
        let task = carry_task(trimmed).map(|(done, rest)| {
            let mark = line.len() - rest.len();
            (done, mark..mark + "[ ] ".len())
        });
        let part = if entry.is_fight_line(targets) {
            // Consume every occurrence in order, including children of carried scenes.
            let mut pending = false;
            let mut finished = Vec::new();
            let mut waiting = Vec::new();
            for (nth, link) in entry.links.iter().enumerate() {
                let found = targets.resolve(&link.name);
                if found == crate::design::resolved::Resolved::None {
                    continue;
                }
                let source = targets.occurrence_id(&found);
                let setup = source.and_then(|id| paused.at(id, link));
                if plan::take_played(played, source, link, setup) {
                    pending = true;
                    if let Some((source, run)) = source.zip(setup) {
                        waiting.push(Waiting {
                            line: 0,
                            nth: nth - finished.len(),
                            run,
                            source,
                            single_key: link.single.then(|| link.key.clone()),
                        });
                    }
                } else {
                    let span = link.link.start - link.line.start..link.link.end - link.line.start;
                    let label = crate::sessions::plain_links(&line[span.clone()]);
                    finished.push((span, label));
                }
            }
            // A numbered task can mention a fight without starting with it.
            // The task still has work of its own after its last fight.
            let open = match (&task, finished.first()) {
                (Some((false, mark)), Some((link, _))) => {
                    trimmed.starts_with(|c: char| c.is_ascii_digit())
                        && has_words(&line[mark.end..link.start])
                }
                _ => false,
            };
            if pending || open {
                let mut words = splat::content::links::with_edits(line, &finished);
                if let Some((done, mark)) = task.filter(|_| !open) {
                    // A bullet task needs to lead with a fight to keep planning the next one.
                    if !finished.is_empty() && !words[mark.end..].trim_start().starts_with("[[") {
                        words.replace_range(mark, "");
                    } else if done {
                        words = ticked(&words, false);
                    }
                }
                Part::Open(words, waiting)
            } else {
                // This line plans at least one fight and all its fights were played.
                let mut fights = finished.into_iter().map(|(_, name)| name).collect();
                if !matches!(task, Some((true, _))) && direction_with_words(line) {
                    items.omitted.direction(&mut fights);
                }
                Part::Left(LeftBehind::Played(fights))
            }
        } else if unread.is_none() && matches!(task, Some((true, _))) {
            Part::Left(LeftBehind::CompletedTask)
        } else if unread.is_some() || task.is_some() {
            Part::Open(line.to_owned(), Vec::new())
        } else {
            Part::ordinary(line)
        };
        items.line(line, part);
    }
    (items.lines, waits.map(str::to_owned), items.omitted)
}

fn has_words(text: &str) -> bool {
    text.contains(char::is_alphanumeric)
}

/// Ignore links, Markdown punctuation, travel marks and block IDs.
fn direction_with_words(line: &str) -> bool {
    let words = line.trim();
    let words = item_words(words).unwrap_or(words);
    let (words, _) = crate::timeline::checks::marked(words);
    let words = words.trim_end();
    let id = crate::sessions::block_id(words).unwrap_or_default();
    super::recap::outside_links(words.strip_suffix(id).unwrap_or(words), has_words)
}

enum LeftBehind {
    CompletedTask,
    Played(Vec<String>),
}

enum Part {
    Open(String, Vec<Waiting>),
    Left(LeftBehind),
    Reference,
    Direction,
    Detail,
}

impl Part {
    fn ordinary(line: &str) -> Self {
        let trimmed = line.trim_start();
        let item = item_words(trimmed);
        let words = item.unwrap_or(trimmed).trim();
        if words.is_empty() || matches!(words, "[ ]" | "[x]" | "[X]") {
            return Self::Detail;
        }
        match (line == trimmed && item.is_some(), has_prose(words)) {
            (true, true) => Self::Open(line.to_owned(), Vec::new()),
            (true, false) => Self::Reference,
            (false, true) => Self::Direction,
            (false, false) => Self::Detail,
        }
    }
}

/// An ordinary direction follows its enclosing plan item. A task or a fight can
/// outlive that item, in which case it takes the item's indent with its own children.
struct Parent {
    indent: usize,
    cut: usize,
    left: Option<LeftBehind>,
}

#[derive(Default)]
struct Items {
    lines: Vec<Unit>,
    omitted: Omitted,
    // A reference at the start of an item waits for a direction that survives play.
    reference: Option<Unit>,
    parents: Vec<Parent>,
    gap: String,
}

impl Items {
    fn line(&mut self, line: &str, mut part: Part) {
        let words = line.trim_start_matches([' ', '\t']);
        if words.is_empty() {
            self.gap.push('\n');
            self.gap.push_str(line);
            return;
        }
        let indent = line.len() - words.len();
        if indent == 0 {
            self.reference = None;
        }
        while self.parents.pop_if(|item| item.indent >= indent).is_some() {}
        let parent = self.parents.last_mut();
        let cut = parent.as_ref().map_or(indent, |p| {
            if p.left.is_none() {
                p.cut
            } else {
                p.cut + indent - p.indent
            }
        });
        let kept = match &part {
            Part::Open(words, _) => Some(words.as_str()),
            Part::Reference => Some(line),
            Part::Left(_) => None,
            Part::Direction | Part::Detail => parent.and_then(|p| {
                if matches!(part, Part::Direction)
                    && let Some(LeftBehind::Played(fights)) = &mut p.left
                    && direction_with_words(line)
                {
                    self.omitted.direction(fights);
                }
                p.left.is_none().then_some(line)
            }),
        };
        if let Some(line) = kept {
            if matches!(part, Part::Open(..) | Part::Direction)
                && let Some(reference) = self.reference.take()
            {
                self.lines.push(reference);
            }
            let unit = if matches!(part, Part::Reference) {
                self.reference.insert(Unit::default())
            } else if cut < indent
                && let Some(last) = self.reference.as_mut().or_else(|| self.lines.last_mut())
            {
                last.words.push_str(&self.gap);
                last.words.push('\n');
                last
            } else {
                self.lines.push(Unit::default());
                self.lines.last_mut().unwrap()
            };
            let start = unit.words.len();
            unit.words.push_str(&line[cut..]);
            if let Part::Open(_, waiting) = &mut part {
                for row in waiting.iter_mut() {
                    row.line = start;
                }
                unit.runs.append(waiting);
            }
        }
        self.gap.clear();
        let left = match part {
            Part::Open(..) | Part::Reference => None,
            Part::Left(why) => Some(why),
            Part::Direction | Part::Detail => return,
        };
        self.parents.push(Parent { indent, cut, left });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recap {
    Done,
    Kept,
    Later,
    Embed,
    Draft,
    Swap,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    recap: Recap,
    plan: Vec<Unit>,
    threads: Vec<String>,
}

fn draft_block(recap: &str) -> String {
    format!("{DRAFT_LINE}\n\n{}", recap.trim())
}

impl Carried {
    fn accepts(&self, source: &Source) -> bool {
        self.carried_from.is_none_or(|from| from == source.id)
    }

    fn done(&self, part: &str) -> bool {
        self.carried_parts.iter().any(|carried| carried == part)
    }

    fn omitted<'a>(&self, source: &'a Source) -> Option<&'a str> {
        if self.done("plan") || !self.accepts(source) {
            return None;
        }
        source.omitted.as_deref()
    }

    fn offer(&self, text: &str, source: &Source) -> Option<Offer> {
        if !self.accepts(source) {
            return None;
        }
        let body = body_of(text);
        let own = section_text(body, RECAP);
        let draft = source.processed.as_deref().map(draft_block);
        let recap = match (self.done("recap"), source.written) {
            (true, true) if own.is_some() && own == draft => Recap::Swap,
            (true, _) => Recap::Done,
            _ if own.is_some() => Recap::Kept,
            (_, true) => Recap::Embed,
            _ if draft.is_some() => Recap::Draft,
            _ => Recap::Later,
        };
        let found = headings(body);
        let fresh = |part: &str, section| {
            let mut has = HashMap::new();
            for unit in units(&found, section, part) {
                *has.entry(bare(&unit).to_owned()).or_insert(0_usize) += 1;
            }
            let (done, plan) = (self.done(part), part == "plan");
            move |line: &str, paused: bool| {
                if done {
                    return false;
                }
                // A setup can still need a link even when its words are here.
                if paused {
                    return true;
                }
                let Some(n) = has.get_mut(bare(line)).filter(|n| **n > 0) else {
                    return true;
                };
                if plan {
                    *n -= 1;
                }
                false
            }
        };
        let mut plan = fresh("plan", plan_section(&found));
        let mut threads = fresh("threads", found.section(threads_heading(&found)));
        let offer = Offer {
            recap,
            plan: source
                .plan
                .iter()
                .filter(|u| plan(&u.words, !u.runs.is_empty()))
                .cloned()
                .collect(),
            threads: source
                .threads
                .iter()
                .filter(|u| threads(u, false))
                .cloned()
                .collect(),
        };
        (!offer.listed().is_empty()).then_some(offer)
    }
}

#[derive(Clone)]
pub(super) enum OfferText {
    Ready {
        listed: String,
        warning: Option<String>,
    },
    Omitted(String),
}

impl Offer {
    #[cfg(test)]
    fn of(text: &str, source: &Source) -> Option<Self> {
        markers(text)?.offer(text, source)
    }

    /// Match a fight that the DM already put in both plans. The whole item,
    /// its parent and the link must agree. Never replace a local setup.
    fn reuse(&mut self, body: &str, note: &Carried, files: plan::Files<'_>) -> plan::Carried {
        let mut runs = plan::Carried::new();
        if !self.plan.iter().any(|u| !u.runs.is_empty()) {
            return runs;
        }
        let session = note.session_id;
        let paused = Paused::new(Some(session), &note.carried_fights, files.runs);
        let mut free = HashMap::new();
        for entry in plan::fight_entries(&headings(body), files.targets) {
            if !entry.is_fight_line(files.targets) {
                continue;
            }
            for link in entry.links.into_iter().filter(|link| link.single) {
                let target = files.targets.resolve(&link.name);
                if let Some(id) = files.targets.occurrence_id(&target)
                    && paused.at(id, &link).is_none()
                {
                    free.insert(id, (entry.at, link));
                }
            }
        }
        let lines: Vec<_> = body.lines().collect();
        self.plan.retain(|unit| {
            let Some(places) = unit.existing(&lines, &free, session) else {
                return true;
            };
            runs.extend(places);
            false
        });
        runs
    }

    /// Match only links inside the new block, after de-indenting surviving
    /// children and removing played links. A line elsewhere can be identical.
    fn inserted(
        &self,
        body: &str,
        mut at: usize,
        session: Uuid,
        targets: &Targets,
    ) -> Result<plan::Carried, ActFault> {
        let mut pending = HashMap::new();
        for item in &self.plan {
            for row in &item.runs {
                pending.insert((at + row.line, row.nth), row);
            }
            at += item.words.len() + 1;
        }
        let mut runs = plan::Carried::new();
        if pending.is_empty() {
            return Ok(runs);
        }
        for entry in plan::fight_entries(&headings(body), targets) {
            if !entry.is_fight_line(targets) {
                continue;
            }
            for (nth, link) in entry.links.iter().enumerate() {
                let Some(row) = pending.remove(&(link.line.start, nth)) else {
                    continue;
                };
                if targets.occurrence_id(&targets.resolve(&link.name)) != Some(row.source)
                    || runs.insert(row.run, link.place(session)).is_some()
                {
                    return Err(ActFault::LineChanged);
                }
            }
        }
        pending
            .is_empty()
            .then_some(runs)
            .ok_or(ActFault::LineChanged)
    }

    fn listed(&self) -> String {
        let recap = match self.recap {
            Recap::Embed | Recap::Draft => "recap",
            Recap::Swap => "recap link",
            Recap::Done | Recap::Kept | Recap::Later => "",
        };
        let mut parts = vec![
            recap.to_owned(),
            design::count(self.plan.len(), "plan line", "plan lines"),
            design::count(self.threads.len(), "open thread", "open threads"),
        ];
        parts.retain(|part| !part.is_empty());
        splat_campaign::and_list(&parts)
    }

    fn warning(&self, source: &Source) -> Option<String> {
        if self.plan.is_empty() {
            return None;
        }
        let why = source.unmatched.as_ref()?;
        Some(format!("Check the plan from {}. {why}", source.name))
    }

    fn result(&self, source: &Source, note: &Carried) -> String {
        let after = match self.recap {
            Recap::Kept => " Your recap was kept.",
            Recap::Later => " The recap is still to come.",
            _ => "",
        };
        let listed = self.listed();
        let mut words = format!("Carried over from {}: {listed}.{after}", source.name);
        if let Some(warning) = self.warning(source) {
            words.push(' ');
            words.push_str(&warning);
        }
        if let Some(why) = note.omitted(source) {
            words.push(' ');
            words.push_str(why);
        }
        words
    }
}

fn apply_carry(
    text: &str,
    source: &Source,
    note: Carried,
    files: plan::Files<'_>,
) -> Result<(String, String), ActFault> {
    let mut offer = note.offer(text, source).ok_or(ActFault::LineChanged)?;
    let (prefix, body) = split_note(text).unwrap_or(("", text));
    let mut body = body.to_owned();
    let recap = match offer.recap {
        Recap::Embed | Recap::Swap => format!("![[{}#{WHAT_HAPPENED}]]", source.link),
        Recap::Draft => draft_block(source.processed.as_deref().unwrap_or_default()),
        Recap::Done | Recap::Kept | Recap::Later => String::new(),
    };
    if offer.recap == Recap::Swap {
        let old = section(&body, RECAP).ok_or(ActFault::LineChanged)?.words;
        let tail = if old.end < body.len() { "\n" } else { "" };
        body.replace_range(old, tail);
    }
    let mut said = offer.result(source, &note);
    if !offer.plan.is_empty() {
        said = said_of_plan(&body, said);
    }
    let mut runs = offer.reuse(&body, &note, files);
    let threads = threads_heading(&headings(&body));
    let mut parts = note.carried_parts;
    for (part, heading, block) in [
        (PARTS[0], RECAP, recap),
        (
            PARTS[1],
            PLAN,
            offer
                .plan
                .iter()
                .map(|u| u.words.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (PARTS[2], threads, offer.threads.join("\n")),
    ] {
        if holds_open_code(&block) {
            let name = &source.name;
            return Err(ActFault::Why(format!(
                "A code block in {name} is not closed. Close it, then try again."
            )));
        }
        if !block.is_empty() {
            let place = |found: &Headings<'_>| match heading {
                PLAN => plan_section(found),
                _ => found.section(heading),
            };
            let at = add_below(&mut body, place, heading, &block);
            inserted_in(&body, place, at.clone())?;
            if heading == PLAN {
                runs.extend(offer.inserted(&body, at.start, note.session_id, files.targets)?);
            }
        }
        if !block.is_empty()
            || part == PARTS[0] && offer.recap == Recap::Kept
            || part == PARTS[1] && !runs.is_empty()
        {
            parts.push(part.to_owned());
        }
    }
    let parts = PARTS
        .into_iter()
        .filter(|part| parts.iter().any(|carried| carried == part));
    let parts = parts.map(|part| Value::String(part.to_owned())).collect();
    let whole = format!("{prefix}{body}");
    let mut fields = vec![
        ("carried_from", Some(Value::String(source.id.to_string()))),
        ("carried_parts", Some(Value::Sequence(parts))),
    ];
    if !runs.is_empty() {
        let bad =
            || ActFault::Why("Check the carry-over properties of this session note.".to_owned());
        if !note.carried_fights.is_empty() {
            return Err(bad());
        }
        let value = serde_yaml_ng::to_value(runs).map_err(|_| bad())?;
        fields.push(("carried_fights", Some(value)));
    }
    let text = patch_fields(&whole, &fields).map_err(ActFault::Why)?;
    Ok((text, said))
}

impl Sessions {
    pub(super) fn preparing(&self, session: Uuid, book: &Book) -> bool {
        // The newest one can be for next week, while today's session is still the current one.
        let newest = self.notes.first().map(|note| note.id);
        [self.current(), newest].contains(&Some(session))
            && self
                .live
                .as_ref()
                .is_none_or(|live| live.session != session)
            && !book.shape().fought(session)
    }

    pub(super) fn carry_source(
        &self,
        previous: &Note,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Option<Result<Source, String>> {
        let draft = self.draft.as_ref()?;
        let folder = self.folder.as_deref()?;
        let markers = match checked_markers(draft.header(), &draft.path, folder, draft.owner()?) {
            Ok(markers) => markers,
            Err(why) => return Some(Err(why)),
        };
        let note = match markers.carried_from {
            Some(id) => &self.notes[self.place_of(id)?],
            None => previous,
        };
        Some(Source::read_in(
            note,
            folder,
            plan,
            book,
            Some(self),
            previous.id,
        ))
    }

    pub(super) fn carry_offer(&mut self) -> Option<Result<OfferText, String>> {
        let draft = self.draft.as_ref()?;
        let last = self.last_time.as_mut()?.1.as_mut()?;
        let source = match last.source.as_ref()? {
            Ok(source) => source,
            Err(why) => return Some(Err(why.clone())),
        };
        let make = |_: &_| {
            let text = draft.text();
            let note = markers(&text)?;
            Some(match note.offer(&text, source) {
                Some(offer) => OfferText::Ready {
                    listed: offer.listed(),
                    warning: offer.warning(source),
                },
                None => OfferText::Omitted(note.omitted(source)?.to_owned()),
            })
        };
        let offer = design::memo::kept(&mut last.offer, draft.revision(), make);
        let listed = offer.clone()?;
        Some(source.unread.clone().map_or(Ok(listed), Err))
    }

    pub fn gv_carry_over(&mut self, previous: Uuid, plan: &Plan<'_>, book: &Book) {
        let Some(session) = self.selected.filter(|id| self.preparing(*id, book)) else {
            return;
        };
        let Some(previous) = self.place_of(previous).map(|at| &self.notes[at]) else {
            return;
        };
        let shown = self.last_time.as_ref();
        let shown = shown.and_then(|(_, last)| last.as_ref()?.source.clone());
        let source = match self.carry_source(previous, plan, book) {
            None => return,
            Some(
                Err(why)
                | Ok(Source {
                    unread: Some(why), ..
                }),
            ) => {
                return self.acts.refuse(format!("Nothing was carried over. {why}"));
            }
            Some(Ok(now)) if shown != Some(Ok(now.clone())) => {
                self.last_time = None;
                let why = "The last session changed. Check the offer, then try again.";
                return self.acts.refuse(format!("Nothing was carried over. {why}"));
            }
            Some(Ok(now)) => now,
        };
        let (Some(draft), Some(folder)) = (self.draft.as_mut(), self.folder.as_deref()) else {
            return;
        };
        let path = draft.path.clone();
        let mut said = String::new();
        let result = draft.apply_with_properties(session, |text| {
            // The draft may have followed an outside change since the offer.
            let note = checked_markers(text, &path, folder, session).map_err(ActFault::Why)?;
            let (text, words) = apply_carry(text, &source, note, plan.files())?;
            said = words;
            Ok(text)
        });
        match result {
            Ok(undo) => {
                let label = format!("Undo carry over from {}", source.name);
                self.note_done(said, label, undo);
            }
            Err(fault) => {
                let why = fault.words();
                let file = relative_to(&path, Some(folder));
                let message = match fault {
                    ActFault::Changed
                    | ActFault::Missing
                    | ActFault::OtherNote
                    | ActFault::Unreadable => {
                        format!("Nothing was carried over. Check {file}. {why}")
                    }
                    _ => format!("Nothing was carried over. {why}"),
                };
                self.acts.refuse(message);
            }
        }
    }
}

use crate::lookup::embed::Fault as EmbedFault;

type EmbedKey = (Option<Uuid>, Option<u64>, design::memo::Revision);

#[derive(Default)]
pub(super) struct Previews {
    read: Option<(ReadKey, NotePreviews)>,
    embeds: Option<(EmbedKey, HashMap<String, Option<PreviewContent>>)>,
}

#[derive(PartialEq)]
struct ReadKey {
    revision: splat_content_ui::note_editor::history::BodyRevision,
    embeds: EmbedKey,
}

// A plain note can live in either folder. The path decides who owns it.
struct EmbedFolders {
    sessions: CampaignFolders,
    campaign: CampaignFolders,
}

impl Sessions {
    pub fn note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
    ) -> Option<NotePreviews> {
        let embed_key = (
            self.selected,
            index.map(crate::lookup::ContentIndex::generation),
            self.notes.revision(),
        );
        let key = ReadKey {
            revision: self.draft.as_ref()?.body.revision(),
            embeds: embed_key,
        };
        if let Some((seen, items)) = &self.previews.read
            && *seen == key
        {
            return Some(items.clone());
        }
        let open = self.gv_selected_note();
        let draft = &self.draft.as_ref()?.body;
        let found = draft.headings();
        let body = found.body();
        let start = open.map_or(0, |note| {
            crate::sessions::editor_body_start(body, note, self.campaign_names())
        });
        let mut items = Vec::new();
        let mut show = |range, content| items.push(NotePreview { range, content });
        let previous = self.previews.embeds.as_ref();
        let previous = previous.filter(|(seen, _)| *seen == embed_key);
        let mut embeds = HashMap::new();
        if let Some(index) = index
            && body.contains("![[")
        {
            let mut folders = EmbedFolders {
                sessions: CampaignFolders::new(self.file_owner()),
                campaign: CampaignFolders::new(self.campaign.as_ref().map(|c| c.files())),
            };
            let comments = Commented::of(body);
            for block in found.blocks(start..body.len()) {
                if let Kind::Words(line) = block.kind
                    && let Some((name, heading)) = crate::lookup::embed::target(line)
                    && !comments.holds(block.lines.start)
                {
                    let line = line.trim_end();
                    let content = embeds.entry(line.to_owned()).or_insert_with(|| {
                        let kept = previous.and_then(|(_, old)| old.get(line)).cloned();
                        kept.unwrap_or_else(|| {
                            self.embed_preview(index, open, name, heading, &mut folders)
                        })
                    });
                    if let Some(content) = content {
                        show(block.lines, content.clone());
                    }
                }
            }
        }
        let items = NotePreviews::new(Arc::from(items));
        self.previews = Previews {
            read: Some((key, items.clone())),
            embeds: Some((embed_key, embeds)),
        };
        Some(items)
    }

    fn sessions_named(&self, link: &str) -> Vec<&Note> {
        let link = link.trim_start_matches('/').to_lowercase();
        let link = link.trim_end_matches(".md");
        let named = |note: &&Note| {
            let path = note
                .path
                .with_extension("")
                .to_string_lossy()
                .to_lowercase();
            Path::new(&path).ends_with(link)
        };
        self.notes.iter().filter(named).collect()
    }

    fn embed_preview(
        &self,
        index: &crate::lookup::ContentIndex,
        open: Option<&Note>,
        name: &str,
        heading: Option<&str>,
        folders: &mut EmbedFolders,
    ) -> Option<PreviewContent> {
        use crate::{lookup::NoteFile, world::Go};
        let gone = |heading: &str| {
            PreviewContent::Warning(format!(
                "The recap’s source is gone: {name} › {heading}. Link the session again."
            ))
        };
        let fault = |fault: EmbedFault| PreviewContent::Warning(fault.words(name));
        let root = self.campaign_root()?;
        let mut part = |path: &Path| {
            let owner = if path.starts_with(&root) {
                &mut folders.campaign
            } else {
                &mut folders.sessions
            };
            owner.check_note(path).ok()?;
            let text = fs::read_to_string(path).ok()?;
            Some(crate::lookup::embed::part(body_of(&text), heading))
        };
        let source = open.map(|note| NoteFile::session(&root, &note.path));
        Some(match index.resolve_link(name, source.as_ref()) {
            Go::Missing(_) => match (self.sessions_named(name).as_slice(), heading) {
                ([], Some(heading)) => gone(heading),
                ([], None) => fault(EmbedFault::Missing),
                ([note], Some(heading)) if part(&note.path).flatten().is_none() => gone(heading),
                _ => return None,
            },
            Go::Item(at, _) => {
                let item = &index.items[at];
                let path = root.join(&item.entry.path);
                if open.is_some_and(|note| note.path == path) {
                    return Some(fault(EmbedFault::Itself));
                } else if !item.is_private() {
                    return None;
                }
                let session = if item.note_role() == Some(crate::world::Role::Session) {
                    Some(self.notes.iter().find(|note| note.path == path)?)
                } else {
                    None
                };
                let words = match (part(&path), session) {
                    (Some(Some(words)), _) => words,
                    (_, Some(_)) => return Some(gone(heading.unwrap_or_default())),
                    (None, _) => return Some(fault(EmbedFault::Unreadable)),
                    (Some(None), _) => return Some(fault(EmbedFault::NoSection(heading?))),
                };
                let entry = (EmbedFrom::Note(item.entry.id), item.entry.name.clone());
                let (from, label) =
                    session.map_or(entry, |note| (EmbedFrom::Session(note.id), note.label()));
                PreviewContent::Embed {
                    from,
                    file: NoteFile::of(&item.entry),
                    label,
                    words: super::words_to_read(&words),
                }
            }
            Go::Many(found, _) => fault(EmbedFault::Many(found.len())),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::super::tests::{note_in as note, says, typed, undo};
    use super::*;
    use crate::{sessions::Draft, timeline::Kind};

    fn carry(
        text: &str,
        source: &Source,
        files: plan::Files<'_>,
    ) -> Result<(String, String), ActFault> {
        apply_carry(
            text,
            source,
            markers(text).ok_or(ActFault::LineChanged)?,
            files,
        )
    }

    const LAST: &str = "## Recap of last time\n\nThe party left at dawn.\n\n\
        ## Plan for tonight\n\n- [[Bridge Ambush]]\n- [[Ford Ambush]]\n- [x] [[Shrine of Cinders]]\n\
        - [ ] Talk to [[Hobb]] about the ropes\n- [x] Read the rumours\nRemember the toll.\n\n\
        ## What happened\n\nWolves at the ford.\n\n\
        ## Open threads\n\n- [ ] Who burned the ropes?\n- [x] Who paid the toll?\nThe ferry is gone.\n";
    const TONIGHT: &str =
        "## Recap of last time\n\n## Plan for tonight\n\n- [[Ashfall]]\n\n## What happened\n\n";

    fn carry_without_fights(text: &str, source: &Source) -> Result<(String, String), ActFault> {
        with_plan(&[], |plan| carry(text, source, plan.files()))
    }

    fn fight(name: &str) -> PlanFight {
        PlanFight::unprepared(
            uuid::Uuid::new_v4(),
            name.into(),
            format!("Encounters/{name}.md"),
        )
    }

    const FORD_RUN: Uuid = Uuid::from_u128(7);

    fn played(session: Uuid) -> Book {
        let mut book = Book::default();
        for (order, title, run) in [
            (1, "Bridge Ambush", Uuid::from_u128(6)),
            (2, "Ford Ambush", FORD_RUN),
        ] {
            book.add(Kind::Encounter, Some(session));
            let event = book.events_mut().last_mut().unwrap();
            event.title = title.into();
            event.run = Some(run);
            event.record_play(Some(session), order);
        }
        book
    }

    fn paused() -> crate::encounter_run::SavedRunInfo {
        crate::encounter_run::SavedRunInfo {
            id: Some(FORD_RUN),
            label: "Ford Ambush".into(),
            ..crate::encounter_run::SavedRunInfo::fixture(
                "Ford Ambush.json",
                "Ford Ambush",
                crate::encounter_run::Standing::Unfinished,
            )
        }
    }

    fn with_runs<R>(
        fights: &[PlanFight],
        saved_runs: &[crate::encounter_run::SavedRunInfo],
        add: impl FnOnce(&Plan<'_>) -> R,
    ) -> R {
        thread_local! {
            static STILL: crate::design::memo::Revision =
                crate::design::memo::Revised::new(()).revision();
        }
        let mut runs = saved_runs.to_vec();
        for (name, id) in [
            ("Bridge Ambush", Uuid::from_u128(6)),
            ("Ford Ambush", FORD_RUN),
        ] {
            if let Some(fight) = fights.iter().find(|fight| fight.name == name)
                && !runs.iter().any(|run| run.id == Some(id))
            {
                let ended = crate::encounter_run::Standing::Ended;
                runs.push(crate::encounter_run::SavedRunInfo {
                    id: Some(id),
                    source: fight.id,
                    ..crate::encounter_run::SavedRunInfo::fixture(name, name, ended)
                });
            }
        }
        add(&Plan {
            targets: super::super::plan::targets(fights, &[]),
            fights,
            fight_of_run: &crate::encounters::fight_of_run(fights),
            saved_runs: &crate::saved_runs::SavedRuns::new(runs),
            ..Plan::empty(STILL.with(|still| *still))
        })
    }

    fn with_plan<R>(fights: &[PlanFight], add: impl FnOnce(&Plan<'_>) -> R) -> R {
        with_runs(fights, &[], add)
    }

    #[test]
    fn read_draws_a_session_embed_by_its_target() {
        let root = tempfile::tempdir().unwrap();
        let campaign = crate::persistence::Campaign::local(Uuid::new_v4(), "Sample", root.path());
        let dir = root.path().join(crate::sessions::DEFAULT_FOLDER);
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            splat_campaign::file_batch::outside::create(path, text).unwrap();
        };
        fs::create_dir_all(&dir).unwrap();
        let last = note(&dir, 1, "The Road", LAST);
        for (number, folder) in [(5, "Archive"), (6, "Recent")] {
            let body = format!("## What happened\n\nThe {folder} session.\n");
            let one = note(&dir, number, folder, &body);
            fs::create_dir_all(dir.join(folder)).unwrap();
            fs::rename(&one.path, dir.join(folder).join("Same.md")).unwrap();
        }
        let gate = "The gate is iron.\n\n## Guards\n\nTwo guards stand watch.\n";
        write("Gate.md", gate);
        write("North/Twin.md", "A twin.\n");
        write("South/Twin.md", "A twin.\n");
        let tonight = note(&dir, 2, "The Crossing", "");
        let body = format!(
            "Rune \u{E000}0\u{E000} here.\n\n![[{}#What happened]]\n\n![[Sessions/Archive/Same#What happened]]\n\n![[Archive/Same#What happened]]\n\n![[Sessions/Deleted/Same#What happened]]\n\n![[Recent/Same#No such part]]\n\n```md\n![[Sessions/Deleted/Same#What happened]]\n```\n\n![[Gate]]\n\n![[Gate#Guards]]\n\n![[Gate#Nobody]]\n\n![[Twin]]\n\n![[Nowhere]]\n\n![[{}]]\n\n%%\n![[Secret]]\n{}%%\n\nAfter the comment.\n",
            last.link(),
            tonight.link(),
            "A hidden line.\n".repeat(80),
        );
        let text = format!("{}{body}", fs::read_to_string(&tonight.path).unwrap());
        fs::write(&tonight.path, &text).unwrap();
        let mut page = Sessions {
            folder: Some(dir),
            campaign: Some(campaign.clone()),
            ..Sessions::default()
        };
        page.refresh();
        page.select(Some(tonight.id));
        let read = |page: &mut Sessions, index: &crate::lookup::ContentIndex| {
            let previews = page.note_previews(Some(index));
            let mut shown = page.draft.as_ref().unwrap().body.as_str().to_owned();
            for preview in previews.unwrap().iter().rev() {
                let words = match &preview.content {
                    PreviewContent::Warning(words) => format!("{words}\n"),
                    PreviewContent::Embed { label, words, .. } => format!("{label}\n{words}\n"),
                };
                shown.replace_range(preview.range.clone(), &words);
            }
            crate::note_editor::comments::without_comments(&shown).into_owned()
        };
        let load = || crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let shown = read(&mut page, &load());
        for words in [
            "Rune \u{E000}0\u{E000} here.",
            "Wolves at the ford.",
            "The Archive session.",
            "Gate\nThe gate is iron.",
            "After the comment.",
            "The recap’s source is gone: Recent/Same › No such part.",
            // The same line in a code block stays.
            "The recap’s source is gone: Sessions/Deleted/Same › What happened.",
            "![[Sessions/Deleted/Same#What happened]]",
            "![[Archive/Same#What happened]]",
            "Gate has no heading “Nobody”, so its embed shows nothing.",
            "2 notes are named Twin, so its embed shows nothing.",
            "No note is named Nowhere, so its embed shows nothing.",
            "This note embeds itself (",
        ] {
            assert_eq!(shown.matches(words).count(), 1, "{words}: {shown}");
        }
        assert_eq!(shown.matches("Two guards stand watch.").count(), 2);
        for words in "A twin.|The Recent session.|Secret|%%|hidden line".split('|') {
            assert!(!shown.contains(words), "{words}: {shown}");
        }
        // All three readers still have the archive's path when a campaign arrives.
        let archive = root.path().join("Sessions/Archive");
        let file = archive.join("Same.md");
        let before = fs::read_to_string(&file).unwrap();
        let linked = format!("{before}\n[[Gate|Old gate]]\n");
        fs::write(&file, &linked).unwrap();
        page.refresh();
        let index = load();
        let recent = page
            .gv_notes()
            .iter()
            .find(|note| note.number == 6)
            .unwrap()
            .id;
        let last_time = |page: &mut Sessions| {
            page.select(Some(recent));
            with_plan(&[], |plan| page.gv_last_time(&Book::default(), plan))
        };
        let preview = last_time(&mut page).unwrap().preview;
        assert!(preview.contains("The Archive session."), "{preview}");
        let notice = |page: &Sessions| page.links_that_show(&index, "Gate", "Old gate").0;
        assert!(notice(&page).contains("Archive/Same.md"));
        page.select(Some(tonight.id));
        page.refresh();
        let other = crate::persistence::Campaign::local(Uuid::new_v4(), "Other", &archive);
        crate::content_workspace::CampaignDocument::new(&other)
            .unwrap()
            .save()
            .unwrap();
        fs::write(
            &file,
            linked.replace("The Archive session.", "Their words."),
        )
        .unwrap();
        let shown = read(&mut page, &index);
        assert!(!shown.contains("Their words."), "{shown}");
        assert!(last_time(&mut page).is_none());
        assert!(notice(&page).is_empty());
        assert!(
            shown.contains("source is gone: Sessions/Archive/Same"),
            "{shown}"
        );
        fs::remove_file(archive.join("Campaign.md")).unwrap();
        fs::write(&file, before).unwrap();
        page.select(Some(tonight.id));
        // The files change: the embed reads them now, also with an old index.
        write("Gate.md", "The gate is bronze.\n");
        fs::rename(&last.path, last.path.with_file_name("The Old Road.md")).unwrap();
        page.refresh();
        let index = load();
        let shown = read(&mut page, &index);
        assert!(shown.contains("Gate\nThe gate is bronze."), "{shown}");
        assert!(shown.contains(&format!("source is gone: {} ›", last.link())));
        fs::remove_file(root.path().join("Gate.md")).unwrap();
        page.refresh();
        let shown = read(&mut page, &index);
        assert!(shown.contains("Gate cannot be read now, so its embed shows nothing."));
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), text);

        // An external session can quote notes from both folders in one read.
        // A new campaign also has the spell Gate, so use a distinct note name.
        let root = tempfile::tempdir().unwrap();
        let campaign = crate::persistence::Campaign::local(Uuid::new_v4(), "Sample", root.path());
        let outside = tempfile::tempdir().unwrap();
        crate::content_workspace::CampaignDocument::new(&campaign)
            .unwrap()
            .save()
            .unwrap();
        let dir =
            crate::sessions::save_folder(&campaign, outside.path().to_str().unwrap()).unwrap();
        let east = dir.join("East");
        fs::create_dir_all(&east).unwrap();
        let road = note(&east, 7, "On the road", LAST);
        fs::write(root.path().join("Harbor Gate.md"), gate).unwrap();
        fs::write(dir.join("Harbor Handout.md"), "The ferry sails at dawn.\n").unwrap();
        fs::write(
            east.join("Toll Book.md"),
            "## Price\n\nThe toll is three silver.\n",
        )
        .unwrap();
        splat_campaign::file_batch::outside::create(
            root.path().join("North/Inn.md"),
            "The inn is warm.\n",
        )
        .unwrap();
        let body = format!(
            "![[Harbor Gate]]\n\n![[{}#What happened]]\n\n![[Harbor Gate#Guards]]\n\n![[Inn]]\n\n![[Harbor Handout]]\n\n![[Toll Book#Price]]\n",
            road.link()
        );
        let night = note(&dir, 8, "At the inn", &body);
        let mut page = Sessions {
            folder: Some(crate::sessions::open_folder(&campaign).unwrap()),
            campaign: Some(campaign.clone()),
            ..Sessions::default()
        };
        page.refresh();
        page.select(Some(night.id));
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let shown = read(&mut page, &index);
        assert!(shown.contains("Harbor Gate\nThe gate is iron."), "{shown}");
        assert_eq!(
            shown.matches("Two guards stand watch.").count(),
            2,
            "{shown}"
        );
        assert!(shown.contains("Wolves at the ford."), "{shown}");
        assert!(shown.contains("The inn is warm."), "{shown}");
        assert!(shown.contains("The ferry sails at dawn."), "{shown}");
        assert!(shown.contains("The toll is three silver."), "{shown}");

        // Sync claims one branch in each tree after the last scan.
        page.refresh();
        for folder in [east, root.path().join("North")] {
            let other = crate::persistence::Campaign::local(Uuid::new_v4(), "Other", folder);
            crate::content_workspace::CampaignDocument::new(&other)
                .unwrap()
                .save()
                .unwrap();
        }
        let shown = read(&mut page, &index);
        assert!(!shown.contains("Wolves at the ford."), "{shown}");
        assert!(
            shown.contains(&format!("source is gone: {} ›", road.link())),
            "{shown}"
        );
        assert!(
            shown.contains("Inn cannot be read now, so its embed shows nothing."),
            "{shown}"
        );
        assert!(!shown.contains("The inn is warm."), "{shown}");
        assert!(shown.contains("The ferry sails at dawn."), "{shown}");
        assert!(!shown.contains("The toll is three silver."), "{shown}");
        assert!(shown.contains("Toll Book cannot be read now"), "{shown}");
        assert_eq!(
            shown.matches("Two guards stand watch.").count(),
            2,
            "{shown}"
        );

        // An old index must not let the new folder read the previous one.
        let next = tempfile::tempdir().unwrap();
        let dir = crate::sessions::save_folder(&campaign, next.path().to_str().unwrap()).unwrap();
        let next_night = note(
            &dir,
            9,
            "At the ferry",
            "![[Harbor Handout]]\n\n![[Harbor Gate]]\n",
        );
        let mut page = Sessions {
            folder: Some(dir),
            campaign: Some(campaign),
            ..Sessions::default()
        };
        page.refresh();
        page.select(Some(next_night.id));
        let shown = read(&mut page, &index);
        assert!(
            shown.contains("Harbor Handout cannot be read now"),
            "{shown}"
        );
        assert!(!shown.contains("The ferry sails at dawn."), "{shown}");
        assert!(shown.contains("The gate is iron."), "{shown}");
    }

    #[test]
    fn carry_over_adds_each_part_once_and_its_undo_is_the_exact_inverse() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let names = [
            "Bridge Ambush",
            "Ford Ambush",
            "Shrine of Cinders",
            "Ashfall",
        ];
        // The played fight stays out. The paused one comes over.
        let source = with_runs(&names.map(fight), &[paused()], |plan| {
            Source::read(&last, dir.path(), plan, &played(last.id)).unwrap()
        });
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        let before = read(&tonight.path);
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        let mut words = String::new();
        let undo = draft
            .apply_with_properties(tonight.id, |text| {
                let (text, done) = carry_without_fights(text, &source)?;
                words = done;
                Ok(text)
            })
            .unwrap();
        let after = read(&tonight.path);
        let link = last.link();
        assert!(after.contains(&format!(
            "## Recap of last time\n\n![[{link}#What happened]]\n\n## Plan for tonight\n\n\
             - [[Ashfall]]\n- [[Ford Ambush]]\n- [ ] [[Shrine of Cinders]]\n- [ ] Talk to [[Hobb]] about the ropes\n\n\
             ## What happened\n\n## Open threads\n\n- [ ] Who burned the ropes?\nThe ferry is gone.\n"
        )), "{after}");
        assert!(after.contains(&format!("carried_from: {}\n", last.id)));
        assert!(!after.contains("carried_fights"), "no chosen setup here");
        let done = "Carried over from Session 1: recap, 3 plan lines and 2 open threads.";
        assert_eq!(words, done);
        // Nothing is offered twice, also when the DM deletes a carried line.
        for text in [&after, &after.replace("- [ ] Who burned the ropes?\n", "")] {
            assert_eq!(Offer::of(text, &source), None);
        }
        undo.undo(&mut draft).unwrap();
        assert_eq!(read(&tonight.path), before);

        // The write fails: the lines and their marks wait together, also through a move, a
        // reload with its Undo, and a crash.
        splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
        drop(draft.apply_with_properties(tonight.id, |text| {
            Ok(carry_without_fights(text, &source)?.0)
        }));
        assert!(draft.problem().is_some());
        splat_content_ui::note_draft::FAILING_WRITES.set(None);
        let mut moved = draft.clone();
        let renamed = dir.path().join("Renamed.md");
        fs::rename(&tonight.path, &renamed).unwrap();
        moved.save();
        moved.discard();
        moved.undo_dropped();
        moved.save();
        assert_eq!(read(&renamed), after);
        fs::remove_file(&renamed).unwrap();
        let mut reloaded = draft.clone();
        fs::write(&tonight.path, format!("{before}Outside.\n")).unwrap();
        reloaded.save();
        reloaded.reload_keeping_undo().unwrap();
        reloaded.undo_dropped();
        assert_eq!(reloaded.text(), after);
        fs::write(&tonight.path, &before).unwrap();
        let saved = serde_json::to_value(draft.backup()).unwrap();
        let mut resumed = splat_content_ui::note_draft::FileDraft::recover(
            None,
            &tonight.path,
            crate::sessions::SessionNote,
            Some(tonight.id),
            serde_json::from_value(saved).unwrap(),
        );
        assert!(resumed.save().is_some());
        assert_eq!(read(&tonight.path), after);

        // The DM's own recap stays, and a line that is here already is not added.
        let here = "- [x] Talk to [[Hobb]] about the ropes\n";
        let own = before.replace("last time\n\n", "last time\n\nMy own words.\n\n");
        let own = own.replace("- [[Ashfall]]\n", here);
        let (text, words) = carry_without_fights(&own, &source).unwrap();
        assert!(text.contains("## Recap of last time\n\nMy own words.\n\n## Plan"));
        assert_eq!(text.matches("about the ropes").count(), 1);
        assert!(words.ends_with("2 plan lines and 2 open threads. Your recap was kept."));
        // So it is under a plan with the DM's own name, above secrets inside the plan.
        let prep = own.replace("## Plan for tonight", "## Prep");
        let prep = prep.replace("## What happened", "### Secrets and clues");
        let (written, said) = carry_without_fights(&prep, &source).unwrap();
        let plan = format!(
            "\n\n## Prep\n\n{here}- [[Ford Ambush]]\n- [ ] [[Shrine of Cinders]]\n\n### Secrets and clues"
        );
        assert!(written.contains(&plan), "{written:?}");
        assert!(said.ends_with("Your recap was kept."), "{said}");
        // With no plan section the lines get one, and the result says so.
        let road = own.replace("## Plan for tonight", "## On the road");
        let (written, said) = carry_without_fights(&road, &source).unwrap();
        assert!(written.contains("## Plan for tonight\n\n- [[Ford Ambush]]\n"));
        assert!(
            said.ends_with("Splat added the section “Plan for tonight”."),
            "{said}"
        );
        // Copy a whole ordinary list item. Equal titles with different directions are distinct.
        let dusk = "- [[Ford Ambush]]\n  - at dusk\n    - from the west";
        let dawn = "- [[Ford Ambush]]\n  - at dawn";
        let from = LAST.replace("- [[Ford Ambush]]", dusk);
        let last = note(dir.path(), 3, "River", &from);
        let source = with_plan(&names.map(fight), |plan| {
            Source::read(&last, dir.path(), plan, &Book::default()).unwrap()
        });
        let here = before.replace("- [[Ashfall]]", dawn);
        let (written, _) = carry_without_fights(&here, &source).unwrap();
        assert!(
            written.contains(dusk) && written.contains(dawn),
            "{written}"
        );
        let here = before.replace("- [[Ashfall]]", dusk);
        let (written, _) = carry_without_fights(&here, &source).unwrap();
        assert_eq!(written.matches("Ford Ambush").count(), 1);
        let mut twice = source;
        twice.plan.push(Unit {
            words: dusk.into(),
            ..Unit::default()
        });
        let (written, _) = carry_without_fights(&here, &twice).unwrap();
        assert_eq!(written.matches(dusk).count(), 2);

        let scene = "- [ ] Meet Wren";
        let direction = "  If caught, [[Ford Ambush]]. Otherwise they find the ledger.";
        let old = format!("## Plan for tonight\n\n{scene}\n{direction}\n  Keep quiet.\n");
        let last = note(dir.path(), 4, "The warehouse", &old);
        let original = read(&last.path);
        with_plan(&[fight("Ford Ambush")], |plan| {
            let source = Source::read(&last, dir.path(), plan, &played(last.id)).unwrap();
            let (written, said) = carry_without_fights(&before, &source).unwrap();
            let kept = section_text(body_of(&written), PLAN).unwrap();
            assert_eq!(kept, format!("- [[Ashfall]]\n{scene}\n  Keep quiet."));
            assert!(
                said.contains("The direction with “Ford Ambush” stayed in Session 4."),
                "{said}"
            );
            assert!(said.contains("Open Last time"), "{said}");
            assert_eq!(read(&last.path), original);
            let unplayed = Source::read(&last, dir.path(), plan, &Book::default()).unwrap();
            let (written, said) = carry_without_fights(&before, &unplayed).unwrap();
            assert!(written.contains(direction), "{written}");
            assert!(!said.contains("stayed"), "{said}");
        });
    }

    #[test]
    fn a_draft_recap_becomes_the_embed_and_undo_gives_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let unwritten = LAST.replace("Wolves at the ford.\n\n", "");
        let last = note(dir.path(), 1, "The Road", &unwritten);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let recordings = crate::sessions::recordings_folder(dir.path(), last.id);
        fs::create_dir_all(&recordings).unwrap();
        fs::write(
            crate::processing::summary_path(&recordings.join("2026-11-01 20-00.wav")),
            "---\nsummary_model: \"test\"\n---\n\n> This is a draft from an LLM. Check it against your own memory.\n\n## Recap\n\nThe wolves came at dusk.\n",
        )
        .unwrap();
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        // The source of the act, the note after it, what it said and its Undo.
        let press = |draft: &mut Draft| {
            let source = with_plan(&[], |plan| {
                Source::read(&last, dir.path(), plan, &Book::default()).unwrap()
            });
            let mut words = String::new();
            let undo = draft.apply_with_properties(tonight.id, |text| {
                let (text, done) = carry_without_fights(text, &source)?;
                words = done;
                Ok(text)
            });
            let text = fs::read_to_string(&tonight.path).unwrap();
            (source, text, words, undo.unwrap())
        };
        let (source, drafted, words, _) = press(&mut draft);
        assert!(words.starts_with("Carried over from Session 1: recap, 1 plan line"));
        assert!(drafted.contains(&format!(
            "## Recap of last time\n\n{DRAFT_LINE}\n\nThe wolves came at dusk.\n\n## Plan"
        )));
        assert_eq!(Offer::of(&drafted, &source), None);

        // The DM writes What happened in the last note: the draft gives way to the embed.
        let heading = "## What happened\n\n";
        let written = fs::read_to_string(&last.path).unwrap();
        let written = written.replace(heading, &format!("{heading}Wolves at the ford.\n\n"));
        fs::write(&last.path, written).unwrap();
        let (source, swapped, words, undo) = press(&mut draft);
        assert_eq!(words, "Carried over from Session 1: recap link.");
        assert!(swapped.contains(&format!(
            "## Recap of last time\n\n![[{}#What happened]]\n\n## Plan",
            last.link()
        )));
        // A draft the DM changed stays.
        let changed = drafted.replace("at dusk.", "at dusk, and I added this.");
        assert_eq!(Offer::of(&changed, &source), None);
        undo.undo(&mut draft).unwrap();
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), drafted);
    }

    fn open(folder: &Path, session: Uuid) -> Sessions {
        let mut page = Sessions {
            folder: Some(folder.to_owned()),
            ..Sessions::default()
        };
        page.refresh();
        page.select(Some(session));
        page
    }

    #[test]
    fn carry_over_from_the_last_time_line_keeps_its_undo_by_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [fight("Bridge Ambush"), fight("Shrine of Cinders")];
        let read = || fs::read_to_string(&tonight.path).unwrap();
        let before = read();
        let label = "Undo carry over from Session 1";
        let open_page = || open(dir.path(), tonight.id);
        let carry_over = |page: &mut Sessions, book: &Book| {
            with_plan(&fights, |plan| page.gv_carry_over(last.id, plan, book));
        };
        let offer = |page: &mut Sessions, book: &Book| {
            page.follow_left();
            with_plan(&fights, |plan| {
                let view = page.gv_last_time(book, plan).expect("the Last time line");
                view.carry
            })
        };
        let offers = |page: &mut Sessions, book: &Book| offer(page, book).is_some();

        // Splat reads the notes before it reads the fights. The offer waits for them, and the press
        // then takes what the line says.
        let book = played(last.id);
        let mut page = open_page();
        let reading = Plan {
            group_blocked: Some("Still reading."),
            ..Plan::empty(crate::design::memo::Revised::new(()).revision())
        };
        let waits = page.gv_last_time(&book, &reading).unwrap().carry;
        assert_eq!(waits, Some(Err("Still reading.".to_owned())));
        let parts = "recap, 2 plan lines and 2 open threads";
        assert_eq!(offer(&mut page, &book), Some(Ok(parts.to_owned())));
        carry_over(&mut page, &book);
        assert!(says(
            &page,
            &format!("Carried over from Session 1: {parts}.")
        ));
        // The bridge was played. The shrine and the task wait below the line of tonight.
        let waits = "- [ ] [[Shrine of Cinders]]\n- [ ] Talk to [[Hobb]] about the ropes";
        let plan = section_text(body_of(&read()), PLAN).unwrap();
        assert_eq!(plan, format!("- [[Ashfall]]\n{waits}"));
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), before);

        // A played fight of tonight ends the offer; a planned Travel or rest does not. A press
        // from a line that is one frame old writes nothing.
        let mut book = played(last.id);
        for kind in [Kind::Day, Kind::Travel, Kind::LongRest] {
            book.add(kind, Some(tonight.id));
        }
        let elsewhere = book.add(Kind::Encounter, None);
        book.edit_event(&elsewhere, |event| event.run = Some(Uuid::new_v4()));
        let mut page = open_page();
        assert!(offers(&mut page, &book));
        book.edit_event(&elsewhere, |event| event.session = Some(tonight.id));
        assert!(offers(&mut page, &book));
        book.edit_event(&elsewhere, |event| {
            event.record_play(Some(tonight.id), 3);
        });
        carry_over(&mut page, &book);
        assert_eq!(read(), before);
        assert!(!offers(&mut page, &book));

        // The last note changes after the line read it: the act writes nothing and says so.
        let book = played(last.id);
        let mut page = open_page();
        assert!(offers(&mut page, &book));
        let last_text = fs::read_to_string(&last.path).unwrap();
        fs::write(&last.path, format!("{last_text}The bridge burned.\n")).unwrap();
        carry_over(&mut page, &book);
        assert_eq!(read(), before);
        assert!(says(&page, "The last session changed."));
        fs::write(&last.path, &last_text).unwrap();
        page.refresh();
        assert!(offers(&mut page, &book));

        // An edit on disk a moment before is in the words that the act changes.
        let heading = "## What happened\n\n";
        let outside = before.replace(heading, &format!("{heading}From Obsidian.\n\n"));
        fs::write(&tonight.path, &outside).unwrap();
        carry_over(&mut page, &book);
        let carried = read();
        assert!(carried.contains("From Obsidian.") && carried.contains("Who burned the ropes?"));
        let done = "Carried over from Session 1: recap, 2 plan lines and 2 open threads.";
        assert!(says(&page, done));
        assert!(!offers(&mut page, &book), "nothing is left to carry");
        assert!(!offers(&mut open_page(), &book), "nor after a restart");

        // An act on another session, then back: the Undo is this session's.
        page.select(Some(last.id));
        typed(page.draft.as_mut().unwrap(), "More.\n");
        page.flush();
        page.follow_left();
        page.select(Some(tonight.id));
        page.follow_left();
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), outside);
        assert!(!says(&page, "Carried over from"));

        // Unsaved words meet a changed file: nothing is written, and the line says why.
        assert!(offers(&mut page, &book));
        typed(page.draft.as_mut().unwrap(), "Typed.\n");
        let changed = outside.replace("From Obsidian.", "Changed in Obsidian.");
        fs::write(&tonight.path, &changed).unwrap();
        carry_over(&mut page, &book);
        assert_eq!(read(), changed);
        assert!(says(&page, "Nothing was carried over."));

        // A save that failed: the lines wait in the draft, and Undo takes them out of it.
        let mut page = open_page();
        let fail = |code| splat_content_ui::note_draft::FAILING_WRITES.set(code);
        assert!(offers(&mut page, &book));
        fail(Some(28));
        carry_over(&mut page, &book);
        assert_eq!(read(), changed);
        let words = |page: &Sessions| page.draft.as_ref().unwrap().text();
        assert!(words(&page).contains("Who burned the ropes?"));
        undo(&mut page, label);
        assert_eq!(words(&page), changed);
        carry_over(&mut page, &book);
        fail(None);
        page.draft.as_mut().unwrap().save();
        assert!(read().contains("Who burned the ropes?"));
        page.follow_left();
        undo(&mut page, label);
        assert_eq!(read(), changed, "a later save keeps the Undo");

        // A scene can stay open through a fight. Its later occurrence has its own directions.
        let first = "- [ ] Meet Wren\n  - [[Bridge Ambush]]\n  - Ask about the road";
        let later = "- [[Bridge Ambush]]\n  - at dusk\n    - from the west";
        let from = format!("## Plan for tonight\n\n{first}\n{later}\n");
        let text = fs::read_to_string(&last.path).unwrap();
        let from = text.replace(body_of(&text), &from);
        fs::write(&last.path, &from).unwrap();
        let mut page = open_page();
        assert_eq!(offer(&mut page, &book), Some(Ok("2 plan lines".into())));
        carry_over(&mut page, &book);
        let rows = with_plan(&fights, |plan| page.open_plan(&book, plan, None));
        assert_eq!(
            rows.list.len(),
            1,
            "only the later Bridge Ambush is pending"
        );
        assert_eq!(rows.list[0].name, "Bridge Ambush");
        let expected = format!("- [[Ashfall]]\n- [ ] Meet Wren\n  - Ask about the road\n{later}");
        assert_eq!(section_text(body_of(&read()), PLAN).unwrap(), expected);
        assert_eq!(fs::read_to_string(&last.path).unwrap(), from);
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), changed);
        assert_eq!(fs::read_to_string(&last.path).unwrap(), from);
        with_plan(&fights, |plan| {
            assert!(page.open_plan(&book, plan, None).list.is_empty());
        });

        // A mistaken property can be present at the offer or arrive just before the press.
        for field in [
            "carried_parts: [my notes]",
            "carried_parts: my notes",
            "carried_from: my notes",
            "carried_fights: my notes",
        ] {
            let bad = before.replacen("---\n", &format!("---\n{field}\n"), 1);
            fs::write(&tonight.path, &bad).unwrap();
            let mut page = open_page();
            let listed = offer(&mut page, &book);
            carry_over(&mut page, &book);
            assert_eq!(read(), bad, "{field}");
            let file = tonight.path.file_name().unwrap().to_str().unwrap();
            assert!(listed.unwrap().unwrap_err().contains(file));
            assert!(says(&page, "Nothing was carried over.") && says(&page, file));

            fs::write(&tonight.path, &before).unwrap();
            let mut page = open_page();
            assert_eq!(offer(&mut page, &book), Some(Ok("2 plan lines".into())));
            fs::write(&tonight.path, &bad).unwrap();
            carry_over(&mut page, &book);
            assert_eq!(read(), bad, "{field}");
            assert_eq!(fs::read_to_string(&last.path).unwrap(), from);
            let notice = &page.acts.newest_first().next().unwrap().words;
            assert!(notice.starts_with("Nothing was carried over."), "{notice}");
            assert!(
                notice.contains(file) && notice.contains("carried_parts"),
                "{notice}"
            );
        }

        // A sync tool can replace the file after the offer appears. The words
        // still match, but this is a different session at the same path.
        fs::write(&tonight.path, &before).unwrap();
        let mut page = open_page();
        assert!(offer(&mut page, &book).unwrap().is_ok());
        let changed_id = from.replace(&last.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&last.path, &changed_id).unwrap();
        carry_over(&mut page, &book);
        assert_eq!(read(), before, "same words from another session");
        let file = last.path.file_name().unwrap().to_str().unwrap();
        assert!(says(&page, "Nothing was carried over.") && says(&page, file));
        assert_eq!(fs::read_to_string(&last.path).unwrap(), changed_id);

        // The previous note can itself have received a paused fight. A bad
        // link there must not silently turn Resume into Start on the next carry.
        let broken = from.replacen("---\n", "---\ncarried_fights: my notes\n", 1);
        fs::write(&last.path, &broken).unwrap();
        let mut page = open_page();
        let listed = offer(&mut page, &book);
        carry_over(&mut page, &book);
        assert_eq!(read(), before, "bad source must leave tonight alone");
        let file = last.path.file_name().unwrap().to_str().unwrap();
        assert!(listed.unwrap().unwrap_err().contains(file));
        assert!(says(&page, "Nothing was carried over.") && says(&page, file));
        assert_eq!(fs::read_to_string(&last.path).unwrap(), broken);

        // A previous transfer without a fight map has no bearing on this open thread.
        let thread = "- [ ] Who burned the ropes?";
        let source = from
            .replacen(body_of(&from), &format!("## Open threads\n\n{thread}\n"), 1)
            .replacen("---\n", "---\ncarried_parts: [my notes]\n", 1);
        fs::write(&last.path, &source).unwrap();
        let mut page = open_page();
        assert_eq!(offer(&mut page, &book), Some(Ok("1 open thread".into())));
        carry_over(&mut page, &book);
        assert_eq!(
            section_text(body_of(&read()), "Open threads").as_deref(),
            Some(thread)
        );
        assert_eq!(fs::read_to_string(&last.path).unwrap(), source);
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), before);
        assert_eq!(fs::read_to_string(&last.path).unwrap(), source);

        // After a played fight, keep the numbered task and only start the other fight.
        let task = "12) [ ] Meet [[Wren]] at [[Bridge Ambush]], then [[Shrine of Cinders]]";
        let plan_from =
            |line: &str| from.replace(body_of(&from), &format!("## Plan for tonight\n\n{line}\n"));
        let old = plan_from(task);
        fs::write(&last.path, &old).unwrap();
        let mut page = open_page();
        assert_eq!(offer(&mut page, &book), Some(Ok("1 plan line".into())));
        carry_over(&mut page, &book);
        assert_eq!(
            section_text(body_of(&read()), PLAN).unwrap(),
            "- [[Ashfall]]\n\n12) [ ] Meet [[Wren]] at Bridge Ambush, then [[Shrine of Cinders]]"
        );
        let rows = with_plan(&fights, |plan| page.open_plan(&book, plan, None));
        assert_eq!(rows.list.len(), 1);
        assert_eq!(rows.list[0].name, "Shrine of Cinders");
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), before);
        assert_eq!(fs::read_to_string(&last.path).unwrap(), old);

        // A top-level direction can be the only thing left in the old plan.
        let direction = "- If caught, [[Bridge Ambush]]. Otherwise, cross the ford.";
        let old = plan_from(direction);
        fs::write(&last.path, &old).unwrap();
        let mut page = open_page();
        with_plan(&fights, |plan| {
            let view = page.gv_last_time(&book, plan).unwrap();
            assert_eq!(view.carry, None);
            assert_eq!(
                view.carry_warning.as_deref(),
                Some(
                    "The direction with “Bridge Ambush” stayed in Session 1. Open Last time to copy any words you need."
                )
            );
        });
        carry_over(&mut page, &book);
        assert_eq!(read(), before, "a notice alone cannot write carry markers");

        // The played fight keeps its own directions. A pending child takes its directions along.
        let left = concat!(
            "1. [ ] [[Bridge Ambush|the bridge]], then question the captain\n",
            "  The guards surrender.\n",
            "  - [[Shrine of Cinders]]\n    At dawn.\n",
            "  - Ask for the key."
        );
        let old_plan = plan_from(left);
        fs::write(&last.path, &old_plan).unwrap();
        let mut page = open_page();
        assert_eq!(offer(&mut page, &book), Some(Ok("1 plan line".into())));
        carry_over(&mut page, &book);
        assert_eq!(
            section_text(body_of(&read()), PLAN).unwrap(),
            "- [[Ashfall]]\n- [[Shrine of Cinders]]\n  At dawn."
        );
        assert!(says(
            &page,
            "3 directions with “the bridge” stayed in Session 1."
        ));
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), before);
        assert_eq!(fs::read_to_string(&last.path).unwrap(), old_plan);

        // Two directions, one within a scene. Another Session 1 has a different title.
        let other = note(dir.path(), 1, "The Wind", "");
        let old = format!("{old}- [ ] Ask Wren\n  If she runs, [[Ford Ambush]].\n");
        fs::write(&last.path, &old).unwrap();
        let mut page = open_page();
        with_plan(&[fight("Bridge Ambush"), fight("Ford Ambush")], |plan| {
            let view = page.gv_last_time(&book, plan).unwrap();
            assert_eq!(view.id, last.id);
            assert_eq!(view.carry, Some(Ok("1 plan line".into())));
            page.gv_carry_over(last.id, plan, &book);
        });
        assert_eq!(
            section_text(body_of(&read()), PLAN).unwrap(),
            "- [[Ashfall]]\n- [ ] Ask Wren"
        );
        let act = page.acts.newest_first().next().unwrap();
        let result = &act.words;
        assert!(
            result.starts_with("Carried over from Session 1: The Road"),
            "{result}"
        );
        assert!(
            result.contains(
                "2 directions with “Bridge Ambush” and “Ford Ambush” stayed in Session 1: The Road."
            ),
            "{result}"
        );
        assert!(result.contains("Open Last time"), "{result}");
        assert_eq!(fs::read_to_string(&last.path).unwrap(), old);
        let action = act.undo.clone().unwrap();
        assert_eq!(action, "Undo carry over from Session 1: The Road");
        assert_eq!(undo(&mut page, &action), None);
        assert_eq!(read(), before);

        // Two identical labels need the file on the notice, too.
        let other_text = fs::read_to_string(&other.path).unwrap();
        fs::write(&other.path, other_text.replace("The Wind", "The Road")).unwrap();
        fs::write(&last.path, plan_from(direction)).unwrap();
        let mut page = open_page();
        with_plan(&fights, |plan| {
            let view = page.gv_last_time(&book, plan).unwrap();
            assert_eq!(view.id, last.id);
            let file = last.path.file_name().unwrap().to_str().unwrap();
            assert!(view.label.contains(file), "{}", view.label);
            assert!(
                view.carry_warning
                    .as_deref()
                    .is_some_and(|why| why.contains(&view.label))
            );
        });
    }

    #[test]
    fn carry_over_keeps_a_paused_setup_with_the_inserted_copy() {
        // The receiving note already has this same line. A paused setup belongs
        // to the copy that replaces its completed parent, never the earlier one.
        let dir = tempfile::tempdir().unwrap();
        let line = "- [[Bridge Ambush]]";
        let old = format!("## Plan for tonight\n\n- [x] Take the road\n  {line}\n");
        let last = note(dir.path(), 1, "The Road", &old);
        let from = fs::read_to_string(&last.path).unwrap();
        let tonight = note(
            dir.path(),
            2,
            "The Crossing",
            &TONIGHT.replace("- [[Ashfall]]", line),
        );
        let read = || fs::read_to_string(&tonight.path).unwrap();
        let here = read();
        let label = "Undo carry over from Session 1";
        let fights = [fight("Bridge Ambush")];
        let book = Book::default();
        let mut setup = paused();
        setup.source = fights[0].id;
        setup.round = 0;
        let targets = plan::targets(&fights, &[]);
        let rows = plan::fight_entries(&headings(&old), &targets);
        setup.plan = Some(
            rows.iter()
                .flat_map(|row| &row.links)
                .next()
                .unwrap()
                .place(last.id),
        );
        let press = |text: &str, available: bool| {
            fs::write(&tonight.path, text).unwrap();
            let mut page = open(dir.path(), tonight.id);
            page.follow_left();
            with_runs(&fights, std::slice::from_ref(&setup), |plan| {
                let offer = page.gv_last_time(&book, plan).unwrap().carry.unwrap();
                assert_eq!(offer.is_ok(), available, "{offer:?}");
                page.gv_carry_over(last.id, plan, &book);
            });
            page
        };
        let mut page = press(&here, true);
        let copied = read();
        let carried = super::fights(&copied, tonight.id, tonight.path.display()).unwrap();
        let rows = plan::fight_entries(&headings(body_of(&copied)), &targets);
        let links: Vec<_> = rows.iter().flat_map(|row| &row.links).collect();
        assert_eq!(links.len(), 2);
        assert_eq!(carried[&FORD_RUN], links[1].place(tonight.id));
        assert!(!links[0].matches(&carried[&FORD_RUN]));
        assert_eq!(fs::read_to_string(&last.path).unwrap(), from);

        // Another note is open while the screen watches this file. Breaking a
        // companion field must not make a good map look empty.
        let mut other = open(dir.path(), last.id);
        with_runs(&fights, std::slice::from_ref(&setup), |plan| {
            let watched = |page: &mut Sessions| {
                page.disk_checks += 1;
                page.plan_rows(tonight.id, &book, plan.files(), None)
                    .unwrap()
            };
            assert_eq!(watched(&mut other).list.len(), 2);
            for (field, value) in [
                ("carried_from", None),
                ("carried_parts", None),
                ("carried_from", Some("my notes".into())),
                ("carried_parts", Some("my notes".into())),
                ("carried_fights", Some("my notes".into())),
            ] {
                let bad = patch_fields(&copied, &[(field, value)]).unwrap();
                fs::write(&tonight.path, &bad).unwrap();
                assert!(
                    watched(&mut other).list.is_empty(),
                    "{field} cannot be read"
                );
                assert_eq!(other.open_plan(&book, plan, None).list.len(), 1);
                assert_eq!(read(), bad);
                fs::write(&tonight.path, &copied).unwrap();
                assert_eq!(watched(&mut other).list.len(), 2);
            }
            let old = here.replacen(
                "---\n",
                "---\ncarried_parts: null\ncarried_fights: null\n",
                1,
            );
            fs::write(&tonight.path, &old).unwrap();
            assert_eq!(watched(&mut other).list.len(), 1);
            fs::write(&tonight.path, &copied).unwrap();
        });

        // A later edit in another section stays. Editing the new property itself
        // refuses the named Undo. A malformed field refuses the initial act.
        let edit = "The bridge fell.\n";
        typed(page.draft.as_mut().unwrap(), edit);
        page.flush();
        assert_eq!(undo(&mut page, label), None);
        assert_eq!(read(), format!("{here}{edit}"));
        let mut page = press(&here, true);
        let other = read().replace(&FORD_RUN.to_string(), &Uuid::new_v4().to_string());
        fs::write(&tonight.path, &other).unwrap();
        assert!(undo(&mut page, label).is_some());
        assert_eq!(read(), other);
        let bad = here.replacen("---\n", "---\ncarried_fights: my notes\n", 1);
        let page = press(&bad, false);
        assert!(says(&page, "Nothing was carried over."));
        assert_eq!(read(), bad);

        // A single fight already in the plan needs only the setup. Keep the DM's
        // spelling of the list item, including its tick and trailing spaces.
        let simple = from.replace("- [x] Take the road\n  ", "");
        let place = |text: &str, id| {
            let rows = plan::fight_entries(&headings(body_of(text)), &targets);
            rows.iter()
                .flat_map(|row| &row.links)
                .next()
                .unwrap()
                .place(id)
        };
        let local_id = Uuid::from_u128(32);
        let one = &[FORD_RUN][..];
        let both = &[local_id, FORD_RUN][..];
        for (incoming, existing, owners) in [
            (line, line, one),
            (line, line, both),
            (line, "- [[Bridge Ambush]] ", one),
            (line, "- [ ] [[Bridge Ambush]]", one),
            (line, "- [x] [[Bridge Ambush]]", one),
            ("- [ ] [[Bridge Ambush]]", line, one),
            ("* [ ] [[Bridge Ambush]]", "+ [X] [[Bridge Ambush]]  ", one),
            (line, "+ [x] [[Bridge Ambush]] ", both),
        ] {
            let original = simple.replace(line, incoming);
            let here = here.replace(line, existing);
            fs::write(&last.path, &original).unwrap();
            fs::write(&tonight.path, &here).unwrap();
            setup.plan = Some(place(&original, last.id));
            let mut runs = vec![setup.clone()];
            if owners.len() == 2 {
                runs.push(crate::encounter_run::SavedRunInfo {
                    id: Some(local_id),
                    source: setup.source,
                    plan: Some(place(&here, tonight.id)),
                    ..crate::encounter_run::SavedRunInfo::fixture(
                        "Local.json",
                        "Bridge Ambush",
                        crate::encounter_run::Standing::Unfinished,
                    )
                });
            }
            let mut page = open(dir.path(), tonight.id);
            page.follow_left();
            with_runs(&fights, &runs, |plan| {
                let offer = page
                    .gv_last_time(&book, plan)
                    .unwrap()
                    .carry
                    .unwrap()
                    .unwrap();
                assert!(offer.contains("1 plan line"), "{offer}");
                page.gv_carry_over(last.id, plan, &book);
                let copied = read();
                assert_eq!(
                    copied.matches("[[Bridge Ambush]]").count(),
                    owners.len(),
                    "{copied}"
                );
                if owners.len() == 1 {
                    assert_eq!(body_of(&copied), body_of(&here));
                }
                let carried = super::fights(&copied, tonight.id, tonight.path.display()).unwrap();
                let waiting = Paused::new(Some(tonight.id), &carried, plan.saved_runs);
                let rows = plan::fight_entries(&headings(body_of(&copied)), &targets);
                let links: Vec<_> = rows.iter().flat_map(|row| &row.links).collect();
                assert_eq!(links.len(), owners.len());
                assert_eq!(carried[&FORD_RUN], links.last().unwrap().place(tonight.id));
                assert_eq!(links[0].words, existing);
                for (row, &owner) in links.into_iter().zip(owners) {
                    assert_eq!(waiting.at(fights[0].id, row), Some(owner));
                }
                assert!(page.gv_last_time(&book, plan).unwrap().carry.is_none());
            });
            assert_eq!(undo(&mut page, label), None);
            assert_eq!(read(), here);
            assert_eq!(fs::read_to_string(&last.path).unwrap(), original);
        }

        // Two setups within one existing item move together, with no extra rows.
        for parent in ["Escort the cart", "[[Hobb]]"] {
            let scene = format!("- {parent}\n  - [[Bridge Ambush]]\n  - [[Ford Ambush]]");
            let before = here.replace(line, &scene);
            fs::write(&last.path, simple.replace(line, &scene)).unwrap();
            let pair = ["Bridge Ambush", "Ford Ambush"].map(fight);
            let targets = plan::targets(&pair, &[]);
            let rows = plan::fight_entries(&headings(body_of(&before)), &targets);
            let links: Vec<_> = rows
                .iter()
                .filter(|entry| entry.is_fight_line(&targets))
                .flat_map(|row| &row.links)
                .collect();
            assert_eq!(links.len(), 2);
            let runs = [0, 1].map(|i| crate::encounter_run::SavedRunInfo {
                id: Some(Uuid::from_u128(40 + i as u128)),
                source: pair[i].id,
                plan: Some(links[i].place(last.id)),
                ..crate::encounter_run::SavedRunInfo::fixture(
                    format!("{i}.json"),
                    &pair[i].name,
                    crate::encounter_run::Standing::Unfinished,
                )
            });
            with_runs(&pair, &runs, |plan| {
                let source = Source::read(&last, dir.path(), plan, &book).unwrap();
                let other =
                    format!("* {parent}  \n  - [X] [[Bridge Ambush]]\n  + [ ] [[Ford Ambush]]");
                for written in [&before, &here.replace(line, &other)] {
                    let (after, _) = carry(written, &source, plan.files()).unwrap();
                    assert_eq!(body_of(&after), body_of(written));
                    let choices =
                        super::fights(&after, tonight.id, tonight.path.display()).unwrap();
                    for i in [0, 1] {
                        assert_eq!(choices[&runs[i].id.unwrap()], links[i].place(tonight.id));
                    }
                }
            });
        }
    }

    #[test]
    fn carry_over_reads_scenes_paths_and_code_blocks() {
        let fights = ["Bridge Ambush", "Ford Ambush"].map(fight);
        let id = Uuid::from_u128(72);
        let group = RunGroup::empty(id, "Groups/Ash Pack.md".into(), "Ash Pack".into());
        let targets = super::super::plan::targets(&fights, &[Arc::new(group)]);
        let carry_plan = |plan: &str, played: usize| {
            let played = (played > 0).then_some((fights[1].id, played));
            let plan = format!("## Plan for tonight\n\n{plan}\n");
            let mut plays = plan::Played::default();
            plays.counts.extend(played);
            let (lines, _, omitted) = to_come(
                &headings(&plan),
                &targets,
                &mut plays,
                &Paused::default(),
                None,
            );
            let pending = lines
                .into_iter()
                .map(|line| line.words)
                .collect::<Vec<_>>()
                .join("\n");
            (pending, omitted.notice("Session 1", true))
        };
        let pending = |plan: &str, played| carry_plan(plan, played).0;
        let ford = "- [[Ford Ambush]]";
        let done = format!("- [x] Cross the ford\n  {ford}");
        let open = format!("- [ ] Cross the ford\n  {ford}");
        let later = "- [[Ford Ambush]] after dark";
        let paths =
            "- [ ] [[Encounters/Bridge Ambush|the bridge]]\n- [[Groups/Ash Pack.md|wolves]]";
        assert_eq!(pending(paths, 0), paths);
        assert_eq!(pending(&done, 0), ford, "a fight outlives its scene");
        assert_eq!(pending(&format!("{done}\n{later}"), 1), later);
        let both = format!("{open}\n{later}");
        assert_eq!(pending(&both, 0), both);
        assert_eq!(pending(&both, 1), format!("- [ ] Cross the ford\n{later}"));
        let group = "- [[Groups/Ash Pack.md|wolves]]\n  - at dusk\n    - from the west";
        assert_eq!(pending(group, 0), group);
        let nested = format!("{done}\n    - from the shore\n  - completed scene detail");
        assert_eq!(pending(&nested, 0), format!("{ford}\n  - from the shore"));
        let mixed = "- [[Ford Ambush|the ford]], then [[Bridge Ambush]]\n  - at dusk";
        assert_eq!(
            pending(mixed, 1),
            "- the ford, then [[Bridge Ambush]]\n  - at dusk"
        );
        let task = "- [ ] [[Ford Ambush]], then [[Bridge Ambush]]";
        assert_eq!(pending(task, 1), "- Ford Ambush, then [[Bridge Ambush]]");
        let rest = "- [ ] Ask about the road\n  - [x] Find a map\n    - red ink\n  - [ ] Read it";
        assert_eq!(
            pending(rest, 0),
            "- [ ] Ask about the road\n  - [ ] Read it"
        );
        let ordinary = "1. Visit the pier\n   * when it gets dark";
        assert_eq!(pending(ordinary, 0), ordinary);
        let numbered = "1. [x] Buy rope\n2. [ ] Meet the guide\n   12) [X] Pay the toll";
        assert_eq!(pending(numbered, 0), "2. [ ] Meet the guide");
        let numbered_fights = "12) [X] [[Ford Ambush]], then [[Bridge Ambush]]";
        assert_eq!(
            pending(numbered_fights, 0),
            "12) [ ] [[Ford Ambush]], then [[Bridge Ambush]]"
        );
        assert_eq!(
            pending(numbered_fights, 1),
            "12) Ford Ambush, then [[Bridge Ambush]]"
        );
        let crossing = "1. [ ] Cross the ford. If it rains, [[Ford Ambush|the ambush]]";
        assert_eq!(pending(crossing, 0), crossing);
        assert_eq!(
            pending(crossing, 1),
            "1. [ ] Cross the ford. If it rains, the ambush"
        );
        let shared = "  12) [ ] Meet Wren at [[Ford Ambush]], then [[Bridge Ambush]]";
        assert_eq!(
            pending(&format!("1. Scout\n{shared}"), 1),
            "1. Scout\n  12) [ ] Meet Wren at Ford Ambush, then [[Bridge Ambush]]"
        );
        assert_eq!(
            pending("1. [ ] [[Wren]] crosses at [[Ford Ambush]]", 1),
            "1. [ ] [[Wren]] crosses at Ford Ambush"
        );
        assert_eq!(pending("1. [ ] [[Ford Ambush]]", 1), "");
        assert_eq!(pending("1. [x] Cross at [[Ford Ambush]]", 1), "");
        let notice = "The direction with “Ford Ambush” stayed in Session 1. Open Last time to copy any words you need.";
        let after = "1. [ ] [[Ford Ambush]], then question the captain";
        let below = "- [[Ford Ambush]]\n  The guards surrender";
        assert_eq!(carry_plan(after, 1), (String::new(), Some(notice.into())));
        assert_eq!(carry_plan(below, 1), (String::new(), Some(notice.into())));
        assert_eq!(
            carry_plan("1. [ ] **Cross** at [[Ford Ambush]]", 1),
            ("1. [ ] **Cross** at Ford Ambush".into(), None)
        );
        for line in [
            "1. [ ] **[[Ford Ambush]]**",
            "1. [ ] [[Ford Ambush]] ^dusk",
            "- [[Ford Ambush]]\n  [[Wren]]",
            "1. [x] Cross at [[Ford Ambush]]",
            "- [x] Meet Wren\n  The guards surrender",
        ] {
            assert_eq!(carry_plan(line, 1), (String::new(), None), "{line}");
        }
        for line in [after, below] {
            assert_eq!(carry_plan(line, 0), (line.to_owned(), None), "{line}");
        }
        let visit = "- Buy rope\n- Meet [[Hobb]] at the mill\n  - he wants the ledger";
        assert_eq!(pending(visit, 0), visit);
        let calls = "1) [[NPCs/Hobb|The miller]] visits [[Wren]]\n   * bring the key";
        assert_eq!(pending(calls, 0), calls);
        // A list of references is not an instruction. An open task is explicit.
        let links = "- [[Hobb]]\n1. [[Hobb]] [[Wren]]\n- [ ] [[Wren]]";
        assert_eq!(pending(links, 0), "- [ ] [[Wren]]");
        // A link inserted from the canvas can be the parent of the instruction.
        for item in [
            "- [[Hobb]]\n  - he wants the ledger",
            "1) [[NPCs/Hobb|The miller]] [[Wren]]\n\n   * bring the key",
            "+ [[Wren]]\n  Meet before noon",
            "* [[Hobb]]\n  - [[Wren]]\n    - Ask about the road",
            "- [[Hobb]]\n  - [ ] Talk to Wren",
            "- [[Hobb]]\n  - [[Ford Ambush]]\n    - at the mill",
        ] {
            assert_eq!(pending(item, 0), item);
            let between = format!("- Buy rope\n{item}\n- Buy oil");
            assert_eq!(pending(&between, 0), between);
        }
        for skipped in [
            "- [[Hobb]]\n  - [[Wren]]",
            "- [[Hobb]]\n  - [x] Talk to Wren\n    - by noon",
            "- [[Hobb]]\n  - [[Ford Ambush]]\n    - at the mill",
        ] {
            assert_eq!(pending(skipped, 1), "");
            assert_eq!(pending(&format!("{skipped}\n- Buy oil"), 1), "- Buy oil");
        }
        let mixed = "- [[Hobb]]\n  - [[Ford Ambush]]\n    - at the mill\n  - bring the ledger";
        assert_eq!(pending(mixed, 1), "- [[Hobb]]\n  - bring the ledger");
        assert_eq!(pending("- \n- [ ] \n+ [x] ", 0), "");

        let dir = tempfile::tempdir().unwrap();
        let read = |from: &Note| {
            let book = Book::default();
            with_plan(&[], |plan| {
                Source::read(from, dir.path(), plan, &book).unwrap()
            })
        };
        let template = crate::sessions::BUILT_IN_TEMPLATES[0].1;
        let plan = "## Plan for tonight\n\n";
        let happened = "## What happened\n";
        let threads = format!("{template}1. [X] Ferry found\n   east bank\n2. [ ] Scout ahead\n");
        let source = read(&note(dir.path(), 19, "Ferry", &threads));
        assert_eq!(source.threads, ["2. [ ] Scout ahead"]);
        // A closed code block is one thread and comes over whole. Lines in code or in a comment
        // are no plan lines, and a line in tonight's code is not one that tonight has.
        let example = "```\n- [ ] Bell tower\n\n- [x] Bell checked\n```";
        let lines =
            "~~~\n- [ ] Meet Wren\n~~~\n- [ ] Ring the bell\n\n%%\n- [ ] Bribe the guard\n%%\n\n";
        let lake =
            format!("{template}- [x] Ferry found\n\n{example}\n\n%%\n- [ ] Pay the spy\n%%\n");
        let lake = lake.replace(plan, &format!("{plan}{lines}"));
        let lake = note(dir.path(), 1, "Lake", &lake);
        let shore = note(dir.path(), 2, "Shore", template);
        let tide = format!("{happened}\n```\nTide table\n- [ ] Ring the bell\n```\n");
        let shore = fs::read_to_string(&shore.path)
            .unwrap()
            .replace(happened, &tide);
        let expected = body_of(&shore).replace(plan, &format!("{plan}- [ ] Ring the bell\n\n"));
        for ending in ["\n", "\r\n"] {
            let text = fs::read_to_string(&lake.path).unwrap();
            fs::write(&lake.path, text.replace('\n', ending)).unwrap();
            let (written, _) = carry_without_fights(&shore, &read(&lake)).unwrap();
            assert_eq!(body_of(&written), format!("{expected}{example}\n"));
        }
        // An open code block in either note stops the act.
        let marsh = format!("{template}```\nWest gate\n");
        let marsh = note(dir.path(), 12, "Marsh", &marsh);
        let why = "A code block in Session 12 is not closed. Close it, then try again.";
        assert_eq!(
            carry_without_fights(&shore, &read(&marsh))
                .unwrap_err()
                .words(),
            why
        );
        let mark = "## Recap of last time\n";
        let open = shore.replace(mark, &format!("{mark}\n```\nNorth signal\n"));
        assert!(carry_without_fights(&open, &read(&lake)).is_err());

        // Each built-in template has a place for threads. Its secrets stay.
        for (number, (name, template)) in (20..).zip(crate::sessions::BUILT_IN_TEMPLATES) {
            let mut headings = crate::sessions::THREAD_HEADINGS.into_iter();
            let mark = headings.find(|heading| template.contains(heading)).unwrap();
            let secrets = "## Secrets and clues\n";
            let thread = format!("## {mark}\n\n- [ ] Who burned the ropes?\n");
            let from = template
                .replace(&format!("## {mark}\n"), &thread)
                .replace(secrets, &format!("{secrets}\n- The thief\n"));
            let from = note(dir.path(), number, name, &from);
            let into = note(dir.path(), number + 10, name, template);
            let into = fs::read_to_string(&into.path).unwrap();
            let (written, _) = carry_without_fights(&into, &read(&from)).unwrap();
            assert!(written.contains(&thread) && !written.contains("The thief"));
        }
    }
}
