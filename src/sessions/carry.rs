//! Carry-over (F5 of `docs/design/session-cycle.md`): what the last session left, added to this
//! session's note in one act with its exact Undo; and an embed of a session note's heading,
use super::{EmbedFrom, NotePreview, NotePreviews, PreviewContent};
use super::{Plan, Sessions, written_prose};
use crate::note_editor::comments::Commented;
use crate::{
    content_workspace::patch_fields,
    design,
    sessions::{
        ActFault, Headings, Kind, Note, PlanLine, add_below, bare, body_of, headings, inserted_in,
        list_recordings, properties_yaml, section, section_text, split_note, task_parts, ticked,
    },
    timeline::Book,
};
#[cfg(test)]
use crate::{encounter_run::RunGroup, encounters::PlanFight};
use serde::Deserialize;
use serde_yaml_ng::Value;
use std::{collections::BTreeMap, collections::HashMap, fs, path::Path, sync::Arc};
use uuid::Uuid;

const DRAFT_LINE: &str = "> This draft was written automatically. Check it against your memory.";
const RECAP: &str = "Recap of last time";
use crate::sessions::{PLAN, WHAT_HAPPENED};
/// The parts that a note can have carried over, as its properties say them.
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

#[derive(Debug, Default, Deserialize)]
struct Carried {
    carried_from: Option<Uuid>,
    #[serde(default)]
    carried_parts: Vec<String>,
}

fn carried(text: &str) -> Carried {
    properties_yaml(text)
        .and_then(|inner| serde_yaml_ng::from_str(inner).ok())
        .unwrap_or_default()
}

/// What a section holds, in the pieces that go over whole: a task with the lines under it, a
/// block of code, or a line.
fn units(found: &Headings<'_>, heading: &str) -> Vec<String> {
    let body = found.body();
    let comments = Commented::of(body);
    let source: Vec<_> = body.lines().collect();
    let words = found.section(heading).map_or(0..0, |section| section.words);
    let (mut units, mut next) = (Vec::new(), 0);
    for block in found.blocks(words) {
        if block.number < next || comments.holds(block.lines.start) {
            continue;
        }
        let text = &body[block.lines.clone()];
        match block.kind {
            Kind::Words(line) if task_parts(line).is_some() => {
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

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub(super) id: Uuid,
    pub(super) name: String,
    link: String,
    written: bool,
    pub(super) processed: Option<String>,
    plan: Vec<String>,
    threads: Vec<String>,
}

impl Source {
    pub(super) fn read(
        note: &Note,
        folder: &Path,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Result<Self, String> {
        let name = format!("Session {}", note.number);
        let text = fs::read_to_string(&note.path)
            .map_err(|_| format!("Splat cannot read {name}’s note."))?;
        let played = super::plan::played_in(book.events(), Some(note.id), plan.saved_runs, true);
        let found = headings(body_of(&text));
        let mut threads = units(&found, threads_heading(&found));
        threads.retain(|unit| !task_parts(unit).is_some_and(|(done, _)| done));
        Ok(Self {
            id: note.id,
            name,
            link: note.link(),
            processed: processed_recap(folder, note.id),
            written: written_prose(&found).is_some(),
            plan: to_come(&found, &plan.targets, played),
            threads,
        })
    }
}

pub(super) fn processed_recap(folder: &Path, session: Uuid) -> Option<String> {
    let recordings = list_recordings(folder, session).into_iter();
    recordings
        .filter(|recording| recording.summary)
        .find_map(|recording| {
            let text = fs::read_to_string(crate::processing::summary_path(&recording.path)).ok()?;
            section_text(body_of(&text), "Recap")
        })
}

/// The open scenes and the fights that were not played.
fn to_come(
    found: &Headings<'_>,
    targets: &super::plan::Targets,
    mut played: BTreeMap<Uuid, usize>,
) -> Vec<String> {
    let mut lines = Vec::new();
    let source: Vec<_> = found.body().lines().collect();
    let mut copied_until = 0;
    for entry in crate::sessions::plan_entries_in(found) {
        let keep = if entry.is_fight_line(targets) {
            let mut waiting = false;
            for link in &entry.links {
                let found = targets.resolve(&link.name);
                if found != crate::resolved::Resolved::None {
                    waiting |= super::plan::take_played(&mut played, targets, &found);
                }
            }
            waiting
        } else {
            matches!(&entry.line, PlanLine::Task(task) if !task.done)
        };
        if !keep || entry.at < copied_until {
            continue;
        }
        match entry.line {
            PlanLine::Task(_) => {
                copied_until = crate::sessions::item_end(&source, entry.at);
                lines.push(ticked(&source[entry.at..copied_until].join("\n"), false));
            }
            PlanLine::Links(_) => {
                lines.push(source[entry.at].trim_start_matches([' ', '\t']).to_owned())
            }
        }
    }
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recap {
    Done,
    Kept,
    Later,
    Embed,
    Draft,
    /// The DM wrote the notes after a draft went over: a link takes its place.
    Swap,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    recap: Recap,
    plan: Vec<String>,
    threads: Vec<String>,
}

fn draft_block(recap: &str) -> String {
    format!("{DRAFT_LINE}\n\n{}", recap.trim())
}

impl Offer {
    pub(super) fn of(text: &str, source: &Source) -> Option<Self> {
        let carried = carried(text);
        if carried.carried_from.is_some_and(|from| from != source.id) {
            return None;
        }
        let body = body_of(text);
        let done = |part: &str| carried.carried_parts.iter().any(|carried| carried == part);
        let own = section_text(body, RECAP);
        let draft = source.processed.as_deref().map(draft_block);
        let recap = match (done("recap"), source.written) {
            (true, true) if own.is_some() && own == draft => Recap::Swap,
            (true, _) => Recap::Done,
            _ if own.is_some() => Recap::Kept,
            (_, true) => Recap::Embed,
            _ if draft.is_some() => Recap::Draft,
            _ => Recap::Later,
        };
        let found = headings(body);
        let fresh = |part, heading, lines: &[String]| -> Vec<String> {
            let held = units(&found, heading);
            let has: std::collections::HashSet<_> = held.iter().map(|unit| bare(unit)).collect();
            let new = lines
                .iter()
                .filter(|line| !done(part) && !has.contains(bare(line)));
            new.cloned().collect()
        };
        let offer = Self {
            recap,
            plan: fresh("plan", PLAN, &source.plan),
            threads: fresh("threads", threads_heading(&found), &source.threads),
        };
        (!offer.listed().is_empty()).then_some(offer)
    }

    /// What goes over, in words. Empty: nothing.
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

    fn result(&self, source: &Source) -> String {
        let after = match self.recap {
            Recap::Kept => " Your recap was kept.",
            Recap::Later => " The recap is still to come.",
            _ => "",
        };
        let listed = self.listed();
        format!("Carried over from {}: {listed}.{after}", source.name)
    }
}

/// The note with what `source` left, and what to say. `Err`: why nothing goes over.
fn carry(text: &str, source: &Source) -> Result<(String, String), String> {
    let nothing = || ActFault::LineChanged.words().to_owned();
    let offer = Offer::of(text, source).ok_or_else(nothing)?;
    let (prefix, body) = split_note(text).unwrap_or(("", text));
    let mut body = body.to_owned();
    let recap = match offer.recap {
        Recap::Embed | Recap::Swap => format!("![[{}#{WHAT_HAPPENED}]]", source.link),
        Recap::Draft => draft_block(source.processed.as_deref().unwrap_or_default()),
        Recap::Done | Recap::Kept | Recap::Later => String::new(),
    };
    if offer.recap == Recap::Swap {
        let old = section(&body, RECAP).ok_or_else(nothing)?.words;
        let tail = if old.end < body.len() { "\n" } else { "" };
        body.replace_range(old, tail);
    }
    let threads = threads_heading(&headings(&body));
    let mut parts = carried(text).carried_parts;
    for (part, heading, block) in [
        (PARTS[0], RECAP, recap),
        (PARTS[1], PLAN, offer.plan.join("\n")),
        (PARTS[2], threads, offer.threads.join("\n")),
    ] {
        if holds_open_code(&block) {
            let name = &source.name;
            return Err(format!(
                "A code block in {name} is not closed. Close it, then try again."
            ));
        }
        if !block.is_empty() {
            let at = add_below(&mut body, heading, &block);
            inserted_in(&body, heading, at)
                .map_err(|why| ActFault::NotShown(why).words().to_owned())?;
        }
        if !block.is_empty() || part == PARTS[0] && offer.recap == Recap::Kept {
            parts.push(part.to_owned());
        }
    }
    let parts = PARTS
        .into_iter()
        .filter(|part| parts.iter().any(|carried| carried == part));
    let parts = parts.map(|part| Value::String(part.to_owned())).collect();
    let whole = format!("{prefix}{body}");
    let fields = [
        ("carried_from", Some(Value::String(source.id.to_string()))),
        ("carried_parts", Some(Value::Sequence(parts))),
    ];
    let text = patch_fields(&whole, &fields).map_err(|_| nothing())?;
    Ok((text, offer.result(source)))
}

impl Sessions {
    pub(super) fn preparing(&self, session: Uuid, book: &Book) -> bool {
        let shape = book.shape();
        let mut events = shape.of_session(Some(session)).iter();
        self.current() == Some(session)
            && self.live.as_ref().is_none_or(|live| live.session != session)
            && !events.any(|at| book.events()[*at].run.is_some())
    }

    pub(super) fn carry_source(
        &self,
        previous: &Note,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Option<Result<Source, String>> {
        let draft = self.draft.as_ref();
        let from = draft.and_then(|draft| carried(&draft.text()).carried_from);
        let note = match from {
            Some(id) => &self.notes[self.place_of(id)?],
            None => previous,
        };
        Some(Source::read(note, self.folder.as_deref()?, plan, book))
    }

    /// What the button of the last session adds, or why it cannot.
    pub(super) fn carry_offer(&mut self) -> Option<Result<String, String>> {
        let draft = self.draft.as_ref()?;
        let last = self.last_time.as_mut()?.1.as_mut()?;
        let source = match last.source.as_ref()? {
            Ok(source) => source,
            Err(why) => return Some(Err(why.clone())),
        };
        let kept = last.offer.take();
        let kept = kept.filter(|(seen, _)| *seen == draft.revision());
        let (_, offer) = last.offer.insert(kept.unwrap_or_else(|| {
            let offer = Offer::of(&draft.text(), source);
            (draft.revision(), offer.map(|offer| offer.listed()))
        }));
        offer.clone().map(Ok)
    }

    /// Add what the last session left to the open note, if it still is what the DM was shown.
    pub(super) fn carry_over(
        &mut self,
        session: Uuid,
        previous: Uuid,
        plan: &Plan<'_>,
        book: &Book,
    ) {
        if !self.preparing(session, book) {
            return;
        }
        let Some(previous) = self.place_of(previous).map(|at| &self.notes[at]) else {
            return;
        };
        let shown = self.last_time.as_ref();
        let shown = shown.and_then(|(_, last)| last.as_ref()?.source.clone());
        let source = match self.carry_source(previous, plan, book) {
            None => return,
            Some(Err(why)) => {
                return self.acts.refuse(format!("Nothing was carried over. {why}"));
            }
            Some(Ok(now)) if shown != Some(Ok(now.clone())) => {
                self.last_time = None;
                let why = "The last session changed. Check the offer, then try again.";
                return self.acts.refuse(format!("Nothing was carried over. {why}"));
            }
            Some(Ok(now)) => now,
        };
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let mut said = Err(String::new());
        let result = draft.apply_with_properties(session, |text| {
            let (text, words) = carry(text, &source)
                .map_err(|why| said = Err(why))
                .ok()?;
            said = Ok(words);
            Some(text)
        });
        match (result, said) {
            (Ok(undo) | Err(ActFault::NotSaved(_, undo)), said) => {
                let label = format!("Undo carry over from {}", source.name);
                self.note_done(said.unwrap_or_default(), label, undo);
            }
            (Err(fault), said) => {
                let why = said.err().filter(|why| !why.is_empty());
                let why = why.as_deref().unwrap_or(fault.words());
                self.acts.refuse(format!("Nothing was carried over. {why}"));
            }
        }
    }
}

use crate::lookup::embed::Fault as EmbedFault;

/// What the embeds of the open note depend on, beside their own lines.
type EmbedKey = (Option<Uuid>, Option<u64>, design::memo::Revision);

/// The previews of the open note. The embeds stay while the DM types: each reads a file.
#[derive(Default)]
pub(super) struct Previews {
    read: Option<(ReadKey, NotePreviews)>,
    embeds: Option<(EmbedKey, HashMap<String, Option<PreviewContent>>)>,
}

#[derive(PartialEq)]
struct ReadKey {
    revision: splat_content_ui::note_editor::history::BodyRevision,
    embeds: EmbedKey,
    fights: design::memo::Revision,
    beside: bool,
    events: usize,
    playing: bool,
}

impl Sessions {
    pub(super) fn note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        model: &super::plan::PlanModel,
        plan: &Plan<'_>,
        beside: bool,
        events: usize,
    ) -> Option<NotePreviews> {
        let embed_key = (
            self.selected,
            index.map(crate::lookup::ContentIndex::generation),
            self.notes.revision(),
        );
        let key = ReadKey {
            revision: self.draft.as_ref()?.body.revision(),
            embeds: embed_key,
            fights: plan.fights_revision,
            beside,
            events,
            playing: self.selected.is_some() && self.explicit_play() == self.selected,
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
            crate::sessions::editor_body_start(body, note, self.campaign_name())
        });
        let mut items = Vec::new();
        let mut show = |range, content| items.push(NotePreview { range, content });
        if start > 0 && start < body.len() {
            show(0..start, PreviewContent::Header);
        }
        let compact =
            super::compact_plan(&found, &plan.targets, &model.scene_lines(), events, beside)
                .filter(|(range, _)| range.start >= start);
        let written = |range| super::has_written_text(&found, range);
        let rest = compact.as_ref().map_or(start..start, |(range, _)| range.clone());
        if key.playing && (written(start..rest.start) || written(rest.end..body.len())) {
            for range in crate::sessions::empty_sections(&found) {
                if range.start >= start {
                    show(range, PreviewContent::EmptySection);
                }
            }
        }
        if let Some((range, summary)) = compact {
            show(
                range,
                summary.map_or(PreviewContent::Hidden, PreviewContent::Summary),
            );
        }
        let previous = self.previews.embeds.as_ref();
        let previous = previous.filter(|(seen, _)| *seen == embed_key);
        let mut embeds = HashMap::new();
        if let Some(index) = index
            && body.contains("![[")
        {
            let comments = Commented::of(body);
            for block in found.blocks(start..body.len()) {
                if let Kind::Words(line) = block.kind
                    && let Some((name, heading)) = crate::lookup::embed::target(line)
                    && !comments.holds(block.lines.start)
                {
                    let line = line.trim_end();
                    let content = embeds.entry(line.to_owned()).or_insert_with(|| {
                        let kept = previous.and_then(|(_, old)| old.get(line)).cloned();
                        kept.unwrap_or_else(|| self.embed_preview(index, open, name, heading))
                    });
                    if let Some(content) = content {
                        show(block.lines, content.clone());
                    }
                }
            }
        }
        items.sort_by_key(|preview| preview.range.start);
        let items = NotePreviews::new(Arc::from(items));
        self.previews = Previews {
            read: Some((key, items.clone())),
            embeds: Some((embed_key, embeds)),
        };
        Some(items)
    }

    /// The sessions that a link by name or by path can mean.
    fn sessions_named(&self, link: &str) -> Vec<&Note> {
        let link = link.trim_start_matches('/').to_lowercase();
        let link = link.trim_end_matches(".md");
        let named = |note: &&Note| {
            let path = note.path.with_extension("").to_string_lossy().to_lowercase();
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
    ) -> Option<PreviewContent> {
        use crate::{lookup::NoteFile, world::Go};
        let gone = |heading: &str| {
            PreviewContent::Warning(format!(
                "The recap’s source is gone: {name} › {heading}. Link the session again."
            ))
        };
        let name = || name.to_owned();
        let fault = |fault: EmbedFault| {
            PreviewContent::Warning(design::outcome::fault_words(&fault).as_str().to_owned())
        };
        let part = |path: &Path| {
            let text = fs::read_to_string(path).ok()?;
            Some(crate::lookup::embed::part(body_of(&text), heading))
        };
        let root = self.campaign_root()?;
        let source = open.map(|note| NoteFile::session(&root, &note.path));
        Some(match index.resolve_link(&name(), source.as_ref()) {
            Go::Missing(_) => match (self.sessions_named(&name()).as_slice(), heading) {
                ([], Some(heading)) => gone(heading),
                ([], None) => fault(EmbedFault::Missing { name: name() }),
                ([note], Some(heading)) if part(&note.path).flatten().is_none() => gone(heading),
                _ => return None,
            },
            Go::Item(at, _) => {
                let item = &index.items[at];
                let path = root.join(&item.entry.path);
                if open.is_some_and(|note| note.path == path) {
                    return Some(fault(EmbedFault::Itself { name: name() }));
                } else if !item.is_campaign_note() {
                    return None;
                }
                let is_session = item.note_role() == Some(crate::world::Role::Session);
                let session = self.notes.iter().find(|note| is_session && note.path == path);
                if is_session && session.is_none() {
                    return None;
                }
                let words = match (part(&path), session) {
                    (Some(Some(words)), _) => words,
                    (_, Some(_)) => return Some(gone(heading.unwrap_or_default())),
                    (None, _) => return Some(fault(EmbedFault::Unreadable { name: name() })),
                    (Some(None), _) => {
                        let heading = heading?.to_owned();
                        let name = name();
                        return Some(fault(EmbedFault::NoSection { name, heading }));
                    }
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
            Go::Many(found, _) => {
                let (name, count) = (name(), found.len());
                fault(EmbedFault::Many { name, count })
            }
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
    use super::*;
    use crate::{
        sessions::{Draft, NewNote, create_note},
        timeline::Kind,
    };

    const LAST: &str = "## Recap of last time\n\nThe party left at dawn.\n\n\
        ## Plan for tonight\n\n- [[Bridge Ambush]]\n- [[Ford Ambush]]\n- [x] [[Shrine of Cinders]]\n\
        - [ ] Talk to [[Hobb]] about the ropes\n- [x] Read the rumours\nRemember the toll.\n\n\
        ## What happened\n\nWolves at the ford.\n\n\
        ## Open threads\n\n- [ ] Who burned the ropes?\n- [x] Who paid the toll?\nThe ferry is gone.\n";
    const TONIGHT: &str =
        "## Recap of last time\n\n## Plan for tonight\n\n- [[Ashfall]]\n\n## What happened\n\n";

    fn fight(name: &str) -> PlanFight {
        PlanFight::unprepared(
            uuid::Uuid::new_v4(),
            name.into(),
            format!("Encounters/{name}.md"),
        )
    }

    fn note(dir: &Path, number: u32, title: &str, template: &str) -> Note {
        create_note(
            dir,
            &NewNote {
                number,
                title,
                date: "2026-11-01",
                campaign: "Marches",
                template,
            },
        )
        .unwrap()
    }

    /// The run of `Ford Ambush`, which `paused` saves unfinished.
    const FORD_RUN: Uuid = Uuid::from_u128(7);

    /// The book of the last session: `Bridge Ambush` was played and `Ford Ambush` was started;
    /// `Shrine of Cinders` was not.
    fn played(session: Uuid) -> Book {
        let mut book = Book::default();
        for (title, run) in [
            ("Bridge Ambush", Uuid::from_u128(6)),
            ("Ford Ambush", FORD_RUN),
        ] {
            book.add(Kind::Encounter, Some(session));
            let event = book.events_mut().last_mut().unwrap();
            event.title = title.into();
            event.run = Some(run);
        }
        book
    }

    /// `Ford Ambush`'s run, saved and not ended: a paused fight.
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
        // `Plan`'s revisions change only when their lists do (Encounters keeps them): these
        // frames never change the fights or the runs, so one revision each, made once.
        thread_local! {
            static STILL: crate::design::memo::Revision =
                crate::design::memo::Revised::new(()).revision();
        }
        let still = STILL.with(|still| *still);
        let mut runs = saved_runs.to_vec();
        for (name, id) in [
            ("Bridge Ambush", Uuid::from_u128(6)),
            ("Ford Ambush", FORD_RUN),
        ] {
            if let Some(fight) = fights.iter().find(|fight| fight.name == name)
                && !runs.iter().any(|run| run.id == Some(id))
            {
                runs.push(crate::encounter_run::SavedRunInfo {
                    id: Some(id),
                    source: fight.id,
                    ..crate::encounter_run::SavedRunInfo::fixture(
                        format!("{name}.json"),
                        name,
                        crate::encounter_run::Standing::Ended,
                    )
                });
            }
        }
        let saved_runs = &crate::saved_runs::SavedRuns::new(runs);
        let plan = Plan {
            targets: super::super::plan::targets(fights, &[]),
            fights,
            fight_of_run: &crate::encounters::fight_of_run(fights),
            saved_runs,
            ..Plan::empty(still)
        };
        add(&plan)
    }

    fn with_plan<R>(fights: &[PlanFight], add: impl FnOnce(&Plan<'_>) -> R) -> R {
        with_runs(fights, &[], add)
    }

    /// The editor draws a session embed by its target: a target with its folder
    /// shows that note and never another note of the same file name; a part of a path and a name
    /// two notes share stay links, not gone; a path no note has, a missing heading and the DM's own
    /// recap that names nothing are gone, and say how to mend it; a renamed source is then gone,
    /// and the note's file never changes. The note's own private-use letters stay its words.
    #[test]
    fn read_draws_a_session_embed_by_its_target() {
        let root = tempfile::tempdir().unwrap();
        let campaign = crate::persistence::Campaign::local(Uuid::new_v4(), "Sample", root.path());
        let dir = root.path().join(crate::sessions::DEFAULT_FOLDER);
        fs::create_dir_all(&dir).unwrap();
        let last = note(&dir, 1, "The Road", LAST);
        let first = note(
            &dir,
            5,
            "First",
            "## What happened\n\nThe correct first session.\n",
        );
        let second = note(
            &dir,
            6,
            "Second",
            "## What happened\n\nThe WRONG second session.\n",
        );
        for (note, folder) in [(&first, "Archive"), (&second, "Recent")] {
            fs::create_dir_all(dir.join(folder)).unwrap();
            fs::rename(&note.path, dir.join(folder).join("Same.md")).unwrap();
        }
        let own = TONIGHT.replace(
            "## Recap of last time\n\n",
            "## Recap of last time\n\n![[My missing session#What happened]]\n\n",
        );
        let tonight = note(
            &dir,
            2,
            "The Crossing",
            &format!(
                "{own}## Notes\n\nRune \u{E000} here.\n\n\u{E000}0\u{E000}\n\n\
                 ![[{}#What happened]]\n\n![[Sessions/Archive/Same#What happened]]\n\n\
                 ![[Archive/Same#What happened]]\n\n![[Same#What happened]]\n\n\
                 ![[Sessions/Deleted/Same#What happened]]\n\n![[Recent/Same#No such part]]\n\n\
                 ```md\n![[Sessions/Deleted/Same#What happened]]\n```\n\n",
                last.link(),
            ),
        );
        // Embeds of other notes, whole or by heading, and the named states of one that shows
        // nothing: no such heading, a name two notes share, a name no note has, the note itself.
        fs::write(
            root.path().join("Gate.md"),
            "The gate is iron.\n\n## Guards\n\nTwo guards stand watch.\n",
        )
        .unwrap();
        for folder in ["North", "South"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
            fs::write(root.path().join(folder).join("Twin.md"), "A twin.\n").unwrap();
        }
        let mut text = fs::read_to_string(&tonight.path).unwrap();
        text.push_str(&format!(
            "\n![[Gate]]\n\n![[Gate#Guards]]\n\n![[Gate#Nobody]]\n\n![[Twin]]\n\n\
             ![[Nowhere]]\n\n![[{}]]\n\n%%\n![[Secret]]\nAfter the comment.\n{}%%\n\n\
             After the comment.\n",
            tonight.link(),
            // A comment longer than any window a search would look in.
            "A hidden line.\n".repeat(80),
        ));
        fs::write(&tonight.path, text).unwrap();
        let carried = fs::read_to_string(&tonight.path).unwrap();
        let mut page = Sessions {
            selected: Some(tonight.id),
            notes: crate::design::memo::Revised::new(crate::sessions::list_notes(&dir)),
            folder: Some(dir.clone()),
            draft: Some(Draft::open(&tonight.path, tonight.id).unwrap()),
            campaign: Some(campaign.clone()),
            ..Sessions::default()
        };
        let load = || crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let read = |page: &mut Sessions, index: &crate::lookup::ContentIndex| {
            with_plan(&[], |plan| {
                let previews = page
                    .gv_note_previews(Some(index), plan, true, 0)
                    .expect("the note previews");
                let mut shown = page.draft.as_ref().unwrap().body.as_str().to_owned();
                for preview in previews.iter().rev() {
                    let words = match &preview.content {
                        PreviewContent::Header
                        | PreviewContent::Hidden
                        | PreviewContent::EmptySection => String::new(),
                        PreviewContent::Summary(words) | PreviewContent::Warning(words) => {
                            format!("{words}\n")
                        }
                        PreviewContent::Embed { label, words, .. } => format!("{label}\n{words}\n"),
                    };
                    shown.replace_range(preview.range.clone(), &words);
                }
                crate::note_editor::comments::without_comments(&shown).into_owned()
            })
        };
        let index = load();
        let shown = read(&mut page, &index);
        // Quiet reads prepare nothing: the same note, index and plan reach the kept words.
        let counts = |page: &Sessions| {
            (
                page.carries.read_counts.reached,
                page.carries.read_counts.work,
            )
        };
        let (reached, work) = counts(&page);
        for _ in 0..3 {
            assert_eq!(
                read(&mut page, &index),
                shown,
                "a quiet read shows the same"
            );
        }
        assert_eq!(
            counts(&page),
            (reached + 3, work),
            "three quiet reads reached the kept words and prepared nothing"
        );
        // A link names a file by its whole path, by whole folder names, as Obsidian reads it.
        for (link, names) in [
            ("Archive/SAME.MD", true),
            ("/Sessions/Archive/Same", true),
            ("chive/Same", false),
            ("Archive\\Same", false),
        ] {
            let note = Note {
                path: dir.join("Archive/Same.md"),
                ..page.notes[0].clone()
            };
            assert_eq!(
                !SessionPaths::of(std::slice::from_ref(&note))
                    .named(link)
                    .is_empty(),
                names,
                "{link}"
            );
        }
        assert!(shown.contains("Session 1: The Road"), "{shown}");
        assert!(shown.contains("Wolves at the ford."));
        // Previews are in source order and cover only their own Markdown,
        // even after a long hidden comment with the same words as the note.
        let previews = with_plan(&[], |plan| {
            page.gv_note_previews(Some(&index), plan, true, 0)
                .expect("the note previews")
        });
        let body = page.draft.as_ref().expect("the draft").body.as_str();
        assert!(
            previews
                .windows(2)
                .all(|pair| pair[0].range.end <= pair[1].range.start)
        );
        let gate = body.find("![[Gate#Guards]]").expect("the section embed");
        assert!(previews.iter().any(|p| p.range.start == gate &&
            body[p.range.clone()].trim() == "![[Gate#Guards]]"
            && matches!(&p.content, PreviewContent::Embed { words, .. } if words.contains("Two guards"))),
            "the heading's preview covers exactly its link");
        let hidden = crate::note_editor::comments::Commented::of(body);
        let secret = body.find("![[Secret]]").unwrap();
        let twin = body.find("After the comment.").unwrap();
        let after = body.rfind("After the comment.").unwrap();
        assert!(hidden.holds(secret) && hidden.holds(twin) && !hidden.holds(after));
        for at in [secret, twin, after, body.find("Rune ").unwrap()] {
            assert!(
                !previews.iter().any(|part| part.range.contains(&at)),
                "the note keeps its own words at {at}"
            );
        }
        // Private-use letters remain visible, even in a line that looks like a preview marker.
        assert!(
            shown.contains("Rune \u{E000} here.") && shown.contains("\u{E000}0\u{E000}"),
            "the DM's private-use letters stay words: {shown:?}"
        );
        assert!(shown.contains("The correct first session."));
        assert!(!shown.contains("The WRONG second session."));
        assert!(!shown.contains("The recap’s source is gone: Archive/Same "));
        assert!(!shown.contains("The recap’s source is gone: Same "));
        assert!(shown.contains(
            "The recap’s source is gone: Sessions/Deleted/Same › What happened. Link the session again."
        ), "{shown}");
        assert_eq!(
            shown
                .matches("The recap’s source is gone: Sessions/Deleted/Same")
                .count(),
            1,
            "an embed line in a code block shows as code: {shown}"
        );
        assert!(shown.contains("The recap’s source is gone: Recent/Same › No such part."));
        assert!(shown.contains("The recap’s source is gone: My missing session › What happened."));
        assert!(shown.contains("Gate\nThe gate is iron."), "{shown}");
        assert_eq!(
            shown.matches("Two guards stand watch.").count(),
            2,
            "the whole note and its heading: {shown}"
        );
        for named in [
            "Gate has no heading “Nobody”, so its embed shows nothing.",
            "2 notes are named Twin, so its embed shows nothing.",
            "No note is named Nowhere, so its embed shows nothing.",
            "This note embeds itself (",
        ] {
            assert!(shown.contains(named), "{named}: {shown}");
        }
        assert!(!shown.contains("A twin."), "no silent pick: {shown}");
        // An embed between comment lines is hidden with them, and the closing mark ends the
        // comment: the words after it show, and no mark does.
        assert!(
            !shown.contains("Secret"),
            "an embed in a comment is hidden: {shown}"
        );
        assert!(
            shown.contains("After the comment."),
            "the closing mark ends the comment: {shown}"
        );
        assert!(!shown.contains("%%"), "no comment mark shows: {shown}");
        // The last note is renamed outside Splat: its embed now names nothing, and says so.
        fs::rename(&last.path, dir.join("Session 1 - The Old Road.md")).unwrap();
        page.notes = crate::design::memo::Revised::new(crate::sessions::list_notes(&dir));
        page.carries.scanned();
        let shown = read(&mut page, &load());
        assert!(!shown.contains("Wolves at the ford."));
        assert!(shown.contains(&format!(
            "The recap’s source is gone: {} › What happened.",
            last.link()
        )));
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), carried);
        // An embed reads the file when the preview is prepared, even with an old index.
        // The gate's new words show. A missing file is a named fault.
        fs::write(root.path().join("Gate.md"), "The gate is bronze.\n").unwrap();
        page.carries.scanned();
        let shown = read(&mut page, &index);
        assert!(
            shown.contains("Gate\nThe gate is bronze."),
            "the embed reads the file now: {shown}"
        );
        assert!(!shown.contains("The gate is iron."), "{shown}");
        fs::remove_file(root.path().join("Gate.md")).unwrap();
        page.carries.scanned();
        let shown = read(&mut page, &index);
        assert!(
            shown.contains("Gate cannot be read now, so its embed shows nothing."),
            "{shown}"
        );
        // Hiding a plan that is already beside the note must leave a place to write.
        let prompt = "## Plan for tonight\n\n- [ ] Find the ferryman.\n\n## What happened\n\n";
        page.gv_note_set(prompt);
        assert_eq!(read(&mut page, &index), "## What happened\n\n");
        page.gv_note_set(&format!("{prompt}## Open threads\n\nWho rang the bell?\n"));
        let prep = "## What happened\n\n## Open threads\n\nWho rang the bell?";
        assert_eq!(read(&mut page, &index).trim(), prep);
        assert!(page.gv_start_play(tonight.id));
        assert_eq!(
            read(&mut page, &index).trim(),
            "## Open threads\n\nWho rang the bell?"
        );
        assert!(page.gv_end_play());
        assert_eq!(read(&mut page, &index).trim(), prep);
        assert!(page.gv_start_play(tonight.id));
        page.gv_note_set(prompt);
        assert_eq!(read(&mut page, &index), "## What happened\n\n");
    }

    /// T18.3: the recap's embed, the plan lines still to come and the open threads, each once,
    /// below the DM's words, with both properties in the same save; and its Undo is the exact
    /// inverse, also of properties that were absent.
    #[test]
    fn carry_over_adds_each_part_once_and_its_undo_is_the_exact_inverse() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [
            fight("Bridge Ambush"),
            fight("Ford Ambush"),
            fight("Shrine of Cinders"),
            fight("Ashfall"),
        ];
        let group = Arc::new(RunGroup::empty(
            Uuid::from_u128(72),
            "Groups/Ash Pack.md".into(),
            "Ash Pack".into(),
        ));
        let paths = "## Plan for tonight\n\n- [ ] [[Encounters/Bridge Ambush|the bridge]]\n- [[Groups/Ash Pack.md|wolves]]\n";
        assert_eq!(
            to_come(
                &headings(paths),
                &super::super::plan::targets(&fights, &[group]),
                BTreeMap::new()
            ),
            paths.lines().skip(2).collect::<Vec<_>>(),
            "Carry over keeps fight and group paths"
        );
        // A fight has its own place in play order even inside a scene.
        let targets = super::super::plan::targets(&fights, &[]);
        let ford = "- [[Ford Ambush]]";
        let finished = format!("- [x] Cross the ford\n  {ford}");
        let open = format!("- [ ] Cross the ford\n  {ford}");
        let later = "- [[Ford Ambush]] after dark";
        let pending = |plan: &str, played| {
            to_come(
                &headings(&format!("## Plan for tonight\n\n{plan}\n")),
                &targets,
                played,
            )
        };
        let once = BTreeMap::from([(fights[1].id, 1)]);
        assert_eq!(
            [
                pending(&finished, BTreeMap::new()),
                pending(&format!("{finished}\n{later}"), once.clone()),
                pending(&format!("{open}\n{later}"), once),
                pending(&open, BTreeMap::new()),
            ],
            [
                vec![ford],
                vec![later],
                vec![open.as_str(), later],
                vec![open.as_str()]
            ],
            "carry a waiting fight without its finished scene and count each play in note order"
        );
        // The played fight stays out; the paused one carries, and keeps its `Resume`.
        let source = with_runs(&fights, &[paused()], |plan| {
            Source::read(&last, dir.path(), plan, &played(last.id)).unwrap()
        });
        let before = fs::read_to_string(&tonight.path).unwrap();
        // A DM has started a fenced note in the recap of a standard session and not closed it:
        // every carried line would be code. Carry over reads its words back and writes nothing.
        let standard_note = note(
            dir.path(),
            3,
            "River watch",
            crate::sessions::BUILT_IN_TEMPLATES[0].1,
        );
        let standard = fs::read_to_string(standard_note.path).unwrap().replace(
            "## Recap of last time\n",
            "## Recap of last time\n\n```\nNorth signal\n",
        );
        assert!(
            matches!(
                carry(&standard, &source),
                Err(Uncarried::NotShown(crate::sessions::NotShown {
                    in_code: true,
                    ..
                }))
            ),
            "Carry over checks that its lines show"
        );
        // A closed code block in the last session's open threads is carried whole: its own
        // fence is part of the carried words, not an open one before them.
        let template = crate::sessions::BUILT_IN_TEMPLATES[0].1;
        let pond = note(
            dir.path(),
            7,
            "Pond",
            &format!("{template}- Read the inscription.\n\n```\nWest gate\n```\n"),
        );
        let reeds = note(dir.path(), 8, "Reeds", template);
        let from_pond = with_plan(&[], |plan| {
            Source::read(&pond, dir.path(), plan, &Book::default()).unwrap()
        });
        let (written, _) = carry(&fs::read_to_string(reeds.path).unwrap(), &from_pond)
            .expect("a closed code block in Open threads carries");
        assert!(
            written.contains("Read the inscription.") && written.contains("```\nWest gate\n```"),
            "a closed code block in Open threads carries whole: {written}"
        );
        // #991: a fenced example in Open threads is one thread, copied whole: its blank line
        // and the checked line in it stay, and a fence in tonight's note with the same closing
        // delimiter hides none of it. A task line in a code block in the plan is no plan line,
        // and a line in tonight's code block is not a line tonight's note already has.
        // Carry over changes only tonight's note, and only by the carried part. A task between
        // comment lines stays out of both the plan and Open threads.
        let example = "```\n- [ ] Bell tower\n\n- [x] Bell checked\n```";
        let lake = note(
            dir.path(),
            9,
            "Lake",
            &format!("{template}- [x] Ferry found\n\n{example}\n\n%%\n- [ ] Pay the spy\n%%\n")
                .replace(
                    "## Plan for tonight\n",
                    "## Plan for tonight\n\n~~~\n- [ ] Meet Wren\n~~~\n- [ ] Ring the bell\n\n\
                 %%\n- [ ] Bribe the guard\n%%\n",
                ),
        );
        let lake_bytes = fs::read(&lake.path).unwrap();
        let shore = note(dir.path(), 10, "Shore", template);
        let shore_text = fs::read_to_string(&shore.path).unwrap().replace(
            "## What happened\n",
            "## What happened\n\n```\nTide table\n- [ ] Ring the bell\n```\n",
        );
        let from_lake = with_plan(&[], |plan| {
            Source::read(&lake, dir.path(), plan, &Book::default()).unwrap()
        });
        let (written, _) = carry(&shore_text, &from_lake).expect("the fenced thread carries");
        let found = headings(body_of(&written));
        assert_eq!(
            section_units(&found, "Open threads").collect::<Vec<_>>(),
            [Unit::Code(example.into())],
            "the carried block's bytes are the source block's"
        );
        assert_eq!(
            body_of(&written),
            format!(
                "{}{example}\n",
                body_of(&shore_text).replace(
                    "## Plan for tonight\n\n",
                    "## Plan for tonight\n\n- [ ] Ring the bell\n\n"
                )
            ),
            "tonight's note changes only by the carried part"
        );
        assert_eq!(
            fs::read(&lake.path).unwrap(),
            lake_bytes,
            "the source note keeps its bytes"
        );
        // The same note on `\r\n` line endings: its code block carries with `\n` endings, and
        // tonight's note gets the same words.
        let lake_crlf = note(dir.path(), 11, "Lake again", "");
        fs::write(
            &lake_crlf.path,
            String::from_utf8(lake_bytes.clone())
                .unwrap()
                .replace('\n', "\r\n"),
        )
        .unwrap();
        let from_crlf = with_plan(&[], |plan| {
            Source::read(&lake_crlf, dir.path(), plan, &Book::default()).unwrap()
        });
        let (crlf_written, _) = carry(&shore_text, &from_crlf).expect("the CRLF thread carries");
        assert_eq!(
            body_of(&crlf_written),
            body_of(&written),
            "a block compares and carries with its line endings read as \\n"
        );
        // A part is carried only when it closes its own code blocks. Tonight's open threads come
        // before its plan, and a closed block stands in the middle of the note; the last
        // session's threads open a fence they never close. The plan line carries, as a plan
        // row, at a block boundary: every byte of tonight's note before and after it stays.
        // The threads are not carried, and the offer says why.
        let marsh = note(
            dir.path(),
            12,
            "Marsh",
            &format!("{template}```\nWest gate\n").replace(
                "## Plan for tonight\n",
                "## Plan for tonight\n\n- [ ] Ring the bell\n",
            ),
        );
        let fen = note(
            dir.path(),
            13,
            "Fen",
            "## Open threads\n\n- Old oath\n\n## Plan for tonight\n\n## What happened\n\n```\nTide table\n```\n\nWe rode.\n",
        );
        let fen_text = fs::read_to_string(&fen.path).unwrap();
        let from_marsh = with_plan(&[], |plan| {
            Source::read(&marsh, dir.path(), plan, &Book::default()).unwrap()
        });
        let (written_fen, added) = carry(&fen_text, &from_marsh).expect("the plan line carries");
        assert_eq!(added.plan, ["- [ ] Ring the bell"]);
        assert!(added.threads.is_empty(), "{:?}", added.threads);
        assert_eq!(
            added.unclosed_words(),
            "Not carried: the open threads. A code block there is not closed."
        );
        let body = body_of(&fen_text);
        let at = body.find("## What happened").unwrap();
        assert_eq!(
            body_of(&written_fen),
            format!("{}- [ ] Ring the bell\n\n{}", &body[..at], &body[at..]),
            "only the carried line goes in, at a block boundary"
        );
        assert!(
            crate::sessions::plan_lines(body_of(&written_fen))
                .iter()
                .any(|row| matches!(
                    row,
                    crate::sessions::PlanLine::Task(task) if task.line == "- [ ] Ring the bell"
                )),
            "the carried line is a plan row"
        );
        // Nothing else is left to carry: the act is refused, and says why.
        assert!(
            matches!(carry(&written_fen, &from_marsh), Err(Uncarried::Unclosed)),
            "with only an open code block left, Carry over is refused"
        );
        // A plan heading of another level: each carried line is in Plan, by its words.
        let lower = before.replace("## Plan for tonight\n", "### Plan for tonight\n");
        let (written, added) = carry(&lower, &source).expect("carry into the custom plan");
        assert!(!added.plan.is_empty());
        let listed = crate::sessions::plan_lines(body_of(&written));
        let found = headings(body_of(&written));
        let units_now: Vec<Unit<'_>> = section_units(&found, PLAN).collect();
        let texts: Vec<&str> = units_now.iter().map(Unit::text).collect();
        for line in &added.plan {
            let names = crate::sessions::each_linked_name(line);
            // The line's whole text is in the plan, and the plan's reader lists it.
            assert!(
                texts.contains(&line.as_str())
                    && listed.iter().any(|row| match row {
                        crate::sessions::PlanLine::Task(task) => task.line == *line,
                        crate::sessions::PlanLine::Links(links) =>
                            !names.is_empty() && *links == names,
                    }),
                "Carry over reports added lines but Plan is empty: {line}"
            );
        }
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        let mut offer = None;
        let undo = draft
            .apply_with_properties(tonight.id, |text| {
                let (text, done) = carry(text, &source).ok()?;
                offer = Some(done);
                Some(text)
            })
            .unwrap();
        let after = fs::read_to_string(&tonight.path).unwrap();
        // Where the Notes panel's part starts (read from the words), and the heading.
        let panel = |draft: &Draft| {
            let now = draft.body.snapshot();
            (
                crate::sessions::notes_part_start(&now.words),
                now.words.find("## What happened\n").unwrap(),
            )
        };
        let carried_part = panel(&draft);
        let link = last.link();
        assert!(after.contains(&format!(
            "## Recap of last time\n\n![[{link}#What happened]]\n\n## Plan for tonight\n\n\
             - [[Ashfall]]\n- [[Ford Ambush]]\n- [ ] [[Shrine of Cinders]]\n- [ ] Talk to [[Hobb]] about the ropes\n\n\
             ## What happened\n\n## Open threads\n\n- [ ] Who burned the ropes?\nThe ferry is gone.\n"
        )));
        assert!(after.contains(&format!("carried_from: {}\n", last.id)));
        assert_eq!(
            carried(&after).carried_parts,
            [Part::Recap, Part::Plan, Part::Threads]
        );
        assert_eq!(
            offer.unwrap().result(&source),
            "Carried over from Session 1: the recap, 3 plan lines and 2 open threads."
        );
        // Every part is done: no action, also when the DM deletes a carried line later.
        assert_eq!(Offer::of(&after, &source), None);
        let trimmed = after.replace("- [ ] Who burned the ropes?\n", "");
        assert_eq!(Offer::of(&trimmed, &source), None);
        // Undo puts back the exact bytes: no properties, no lines.
        undo.undo(&mut draft).unwrap();
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), before);
        let restored_part = panel(&draft);
        assert_eq!(
            (carried_part.0, restored_part.0),
            (carried_part.1, restored_part.1),
            "the same heading remains visible after Carry over and Undo"
        );
        assert!(!before.contains("carried_"));

        // The body and its carry markers must survive a failed write together.
        splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
        let failed = draft.apply_with_properties(tonight.id, |text| {
            carry(text, &source).ok().map(|(text, _)| text)
        });
        assert!(matches!(failed, Err(ActFault::NotSaved(..))));
        let mut moved = draft.clone();
        splat_content_ui::note_draft::FAILING_WRITES.set(None);
        let renamed = dir.path().join("Renamed.md");
        fs::rename(&tonight.path, &renamed).unwrap();
        moved.save();
        moved.discard();
        moved.undo_dropped();
        moved.save();
        assert_eq!(
            fs::read_to_string(&renamed).unwrap(),
            after,
            "Undo discard follows a move with the pending carry markers"
        );

        let mut gone = draft.clone();
        fs::remove_file(&renamed).unwrap();
        gone.save();
        gone.discard();
        assert_eq!(gone.text(), before, "Discard drops unsaved carry markers");
        gone.save_again();
        assert!(
            gone.restored.is_some() && gone.dropped.is_none(),
            "a new file ends the discarded draft’s Undo"
        );

        // A different session now occupies the original path. Its words and
        // the abandoned carry markers both stay out of the old draft.
        let mut displaced = draft.clone();
        displaced.save();
        displaced.discard();
        assert_eq!(
            displaced.text(),
            split_note(&before).unwrap().0,
            "a displaced draft keeps only its original header"
        );

        let mut reloaded = draft.clone();
        fs::write(&tonight.path, format!("{before}Outside.\n")).unwrap();
        reloaded.save();
        reloaded.reload_keeping_undo().unwrap();
        reloaded.undo_dropped();
        assert_eq!(
            reloaded.text(),
            after,
            "Undo reload restores the pending carry markers"
        );
        fs::write(&tonight.path, &before).unwrap();
        let saved = serde_json::to_value(draft.backup()).unwrap();
        let mut resumed = splat_content_ui::note_draft::FileDraft::recover(
            &tonight.path,
            crate::sessions::SessionNote,
            Some(tonight.id),
            serde_json::from_value(saved).unwrap(),
        );
        assert!(
            resumed.save().is_some() && fs::read_to_string(&tonight.path).unwrap() == after,
            "recover the carry markers with the words"
        );

        // The DM's own recap is kept, and a line this note has, with or without its box, is not
        // added twice. A missing heading is added at the end.
        let own = before
            .replace(
                "## Recap of last time\n\n",
                "## Recap of last time\n\nMy own words.\n\n",
            )
            .replace(
                "- [[Ashfall]]\n",
                "- [[Ashfall]]\n- [x] Talk to [[Hobb]] about the ropes\n",
            )
            .replace("## What happened\n\n", "## What happened\n");
        let (text, offer) = carry(&own, &source).unwrap();
        assert!(text.contains("## Recap of last time\n\nMy own words.\n\n## Plan"));
        assert_eq!(text.matches("about the ropes").count(), 1);
        assert!(text.ends_with(
            "## What happened\n\n## Open threads\n\n- [ ] Who burned the ropes?\nThe ferry is gone.\n"
        ));
        assert_eq!(
            offer.result(&source),
            "Carried over from Session 1: 2 plan lines and 2 open threads. Your recap was kept."
        );
        assert_eq!(
            offer.hover(),
            "Add the last session’s 2 plan lines and 2 open threads to this note."
        );

        // Every built-in template has a heading that Carry over reads, and its threads carry
        // from there into the same heading of the next note.
        for (number, (name, template)) in (3..).zip(crate::sessions::BUILT_IN_TEMPLATES) {
            let from = note(dir.path(), number, name, template);
            let text = fs::read_to_string(&from.path).unwrap();
            let found = headings(body_of(&text));
            let heading = crate::sessions::THREAD_HEADINGS
                .into_iter()
                .find(|heading| found.section(heading).is_some())
                .unwrap_or_else(|| panic!("{name} has no heading that Carry over reads"));
            let mark = format!("## {heading}\n");
            // The Standard session's secrets stay where the DM wrote them.
            let secrets = "## Secrets and clues\n";
            assert_eq!(
                text.contains(secrets),
                name == "Standard session",
                "{name}: the Secrets and clues section"
            );
            fs::write(
                &from.path,
                text.replace(&mark, &format!("{mark}\n- [ ] Who burned the ropes?\n"))
                    .replace(
                        secrets,
                        &format!("{secrets}\n- The ferryman is the thief\n"),
                    ),
            )
            .unwrap();
            let source = with_plan(&[], |plan| {
                Source::read(&from, dir.path(), plan, &Book::default()).unwrap()
            });
            let into = note(dir.path(), number + 10, name, template);
            let into = fs::read_to_string(&into.path).unwrap();
            let (written, _) = carry(&into, &source).expect("the thread carries");
            assert!(
                written.contains(&format!("{mark}\n- [ ] Who burned the ropes?\n")),
                "{name}: {written}"
            );
            assert!(
                !written.contains("The ferryman is the thief"),
                "{name}: a secret does not carry: {written}"
            );
        }
    }

    /// A processed recording's recap is the second source: copied under its warning line. Once
    /// the DM writes `What happened`, the draft that is still that recap becomes the embed, and
    /// Undo gives back the draft and both properties as they were.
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
        let read = |book: &Book| {
            with_plan(&[], |plan| {
                Source::read(&last, dir.path(), plan, book).unwrap()
            })
        };
        let source = read(&Book::default());
        assert_eq!(source.processed(), Some("The wolves came at dusk."));
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        let mut words = String::new();
        draft
            .apply_with_properties(tonight.id, |text| {
                let (text, offer) = carry(text, &source).ok()?;
                words = offer.result(&source);
                Some(text)
            })
            .unwrap();
        assert!(words.starts_with("Carried over from Session 1: the recap, 1 plan line"));
        let drafted = fs::read_to_string(&tonight.path).unwrap();
        assert!(drafted.contains(&format!(
            "## Recap of last time\n\n{DRAFT_LINE}\n\nThe wolves came at dusk.\n\n## Plan"
        )));
        assert_eq!(Offer::of(&drafted, &source), None);

        // The DM writes What happened in the last note: the draft gives way to the embed.
        fs::write(
            &last.path,
            fs::read_to_string(&last.path).unwrap().replace(
                "## What happened\n\n",
                "## What happened\n\nWolves at the ford.\n\n",
            ),
        )
        .unwrap();
        let source = read(&Book::default());
        let undo = draft
            .apply_with_properties(tonight.id, |text| {
                let (text, offer) = carry(text, &source).ok()?;
                words = offer.result(&source);
                Some(text)
            })
            .unwrap();
        assert_eq!(words, "The recap now follows your notes.");
        let swapped = fs::read_to_string(&tonight.path).unwrap();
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

    /// The page's view of the Last time line and its footer, as the GPUI page reads them in a
    /// frame: the line (`gv_last_time`) and the carry results (`carry_in_messages`).
    fn carry_frame(
        page: &mut Sessions,
        book: &Book,
        fights: &[PlanFight],
    ) -> (
        Option<super::super::gpui_facade::LastTimeView>,
        Vec<super::super::gpui_facade::FooterLine>,
    ) {
        with_plan(fights, |plan| {
            page.end_carry_results();
            let view = page.gv_last_time(book, plan);
            let frame = crate::design::outcome::PaneFrame::new();
            let mut messages = crate::design::outcome::Messages::new();
            page.carry_in_messages(&frame, &mut messages);
            (view, messages.into_plain())
        })
    }

    /// The footer line that says `words`, if the footer shows it.
    fn said<'a>(
        lines: &'a [super::super::gpui_facade::FooterLine],
        words: &str,
    ) -> Option<&'a super::super::gpui_facade::FooterLine> {
        lines.iter().find(|line| line.words.contains(words))
    }

    /// Press `Undo carry over from Session 1` in the footer.
    fn undo_carry_line(page: &mut Sessions, lines: &[super::super::gpui_facade::FooterLine]) {
        let press = lines
            .iter()
            .find(|line| {
                line.undo
                    .as_ref()
                    .is_some_and(|undo| undo.label == "Undo carry over from Session 1")
            })
            .and_then(super::super::gpui_facade::FooterLine::press_undo)
            .expect("the footer offers Undo carry over from Session 1");
        if let super::super::SessionAct::UndoCarry(session) = press.id {
            page.undo_carry(session, press.ticket);
        }
    }

    /// The Last time line's `Carry over` and its result, by the session (the page's state and
    /// plain footer lines): no action during play; a last
    /// note changed after the line read it, unsaved words over a changed file and a failed save
    /// each say why; the result and its Undo belong to the session they changed, keep their
    /// order and survive acts on other sessions and a rescan; and after a restart every part
    /// is done.
    #[test]
    fn carry_over_from_the_last_time_line_keeps_its_undo_by_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [fight("Bridge Ambush"), fight("Shrine of Cinders")];
        let read = || fs::read_to_string(&tonight.path).unwrap();
        let before = read();
        let open_page = |selected: Uuid| {
            let notes = crate::sessions::list_notes(dir.path());
            let path = notes
                .iter()
                .find(|note| note.id == selected)
                .unwrap()
                .path
                .clone();
            Sessions {
                selected: Some(selected),
                notes: crate::design::memo::Revised::new(notes),
                folder: Some(dir.path().to_owned()),
                draft: Some(Draft::open(&path, selected).unwrap()),
                ..Sessions::default()
            }
        };
        let carry_over = |page: &mut Sessions, book: &Book| {
            with_plan(&fights, |plan| page.gv_carry_over(last.id, plan, book));
        };

        // During play the line is as today: no action.
        let mut playing = open_page(tonight.id);
        let mut book = played(last.id);
        book.add(Kind::Encounter, Some(tonight.id));
        book.events_mut().last_mut().unwrap().run = Some(Uuid::new_v4());
        let (view, _) = carry_frame(&mut playing, &book, &fights);
        let view = view.expect("the Last time line shows");
        assert_eq!(view.label, "Session 1: The Road");
        assert!(view.carry.is_none(), "no Carry over during play");

        // A Day, Travel or rest planned in prep is not play: Carry over stays.
        let mut prepared = open_page(tonight.id);
        prepared.refresh();
        let mut book = played(last.id);
        for kind in [Kind::Day, Kind::Travel, Kind::LongRest] {
            book.add(kind, Some(tonight.id));
        }
        // A fight played with no session, which a sync later moves into tonight.
        let elsewhere = book.add(Kind::Encounter, None);
        book.event_mut(&elsewhere).unwrap().run = Some(Uuid::new_v4());
        let (view, _) = carry_frame(&mut prepared, &book, &fights);
        assert!(
            view.unwrap().carry.is_some(),
            "a planned Travel or rest keeps Carry over"
        );
        // A sync moves that played fight into tonight: as many events as before, and the last
        // session's words as they were. The press, from a line one frame old, writes nothing;
        // the next frame offers none.
        let count = book.events().len();
        book.event_mut(&elsewhere).unwrap().session = Some(tonight.id);
        book.touch();
        assert_eq!(book.events().len(), count, "no event was added");
        let before_move = read();
        carry_over(&mut prepared, &book);
        assert_eq!(read(), before_move, "a press after the move writes nothing");
        let (view, _) = carry_frame(&mut prepared, &book, &fights);
        assert!(
            view.unwrap().carry.is_none(),
            "a fight moved into tonight ends Carry over"
        );

        let book = played(last.id);
        let mut page = open_page(tonight.id);
        page.refresh();
        let (view, _) = carry_frame(&mut page, &book, &fights);
        let view = view.unwrap();
        assert_eq!(view.preview, "Wolves at the ford.");
        assert!(view.carry.is_some(), "a prepared session offers Carry over");
        // Issue 1057: the last note's words change outside Splat and its row stays the same.
        // The scan reads the Last time line again.
        let at_rest = fs::read_to_string(&last.path).unwrap();
        fs::write(
            &last.path,
            at_rest.replace("Wolves at the ford.", "Wolves at the old ford."),
        )
        .unwrap();
        page.refresh();
        let (view, _) = carry_frame(&mut page, &book, &fights);
        assert_eq!(
            view.unwrap().preview,
            "Wolves at the old ford.",
            "the scan shows the new words"
        );
        fs::write(&last.path, &at_rest).unwrap();
        page.refresh();
        let _ = carry_frame(&mut page, &book, &fights);
        // The last note changes on disk after the line read it: the act writes nothing and says
        // so, and the line reads it again.
        let read_last = fs::read_to_string(&last.path).unwrap();
        fs::write(
            &last.path,
            read_last.replace(
                "The ferry is gone.\n",
                "The ferry is gone.\nThe bridge burned.\n",
            ),
        )
        .unwrap();
        carry_over(&mut page, &book);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        assert_eq!(read(), before);
        assert!(
            said(
                &lines,
                "Nothing was carried over from Session 1: The Road into Session 2: The \
                 Crossing. What Carry over adds changed after it was shown. Check what the \
                 Last time line offers now first."
            )
            .is_some()
        );
        fs::write(&last.path, &read_last).unwrap();
        page.last_time = None;
        let _ = carry_frame(&mut page, &book, &fights);
        // An edit on disk a moment before is in the words the act changes.
        let outside = before.replace(
            "## What happened\n\n",
            "## What happened\n\nFrom Obsidian.\n\n",
        );
        fs::write(&tonight.path, &outside).unwrap();
        carry_over(&mut page, &book);
        let (view, lines) = carry_frame(&mut page, &book, &fights);
        let carried = read();
        assert!(carried.contains("From Obsidian."));
        assert!(carried.contains("- [ ] Who burned the ropes?"));
        assert!(
            said(
                &lines,
                "Carried over from Session 1: the recap, 2 plan lines and 2 open threads."
            )
            .is_some()
        );
        assert!(
            view.is_some_and(|view| view.carry.is_none()),
            "nothing is left to carry"
        );

        // Review of PR 298, item 2: A's result (tonight's) keeps the order its act issued. B's act
        // on another session comes after it, through the one path every act takes, then the DM
        // goes to B and back to A: A's order is unchanged, and older than B's.
        let order = |page: &Sessions, session: Uuid| {
            page.carries
                .marks
                .get(&CarryOwner { session })
                .map(|shown| shown.order_for_caller_test())
        };
        let a_order = order(&page, tonight.id);
        assert!(a_order.is_some(), "A's result is in the page's store");
        page.carries.record(
            last.id,
            Outcome::Refused {
                refusal: carry_refusal(&ActFault::Missing, "Session 1", "Session 2", false),
                seen: 0,
            },
        );
        let b_order = order(&page, last.id);
        page.select(Some(last.id));
        let _ = carry_frame(&mut page, &book, &fights);
        page.select(Some(tonight.id));
        let _ = carry_frame(&mut page, &book, &fights);
        let a_again = order(&page, tonight.id);
        assert!(
            a_again == a_order && b_order > a_order,
            "A's order {a_order:?} stays {a_again:?} after B's act {b_order:?}"
        );
        page.carries.end(last.id);

        // An act on another session, then back: the Undo is this session's, and it still works.
        page.select(Some(last.id));
        page.draft
            .as_mut()
            .unwrap()
            .apply(last.id, crate::sessions::Apply::Now, |text| {
                Some(text.replace("- [x] Read the rumours", "- [ ] Read the rumours"))
            })
            .unwrap();
        let _ = carry_frame(&mut page, &book, &fights);
        page.select(Some(tonight.id));
        let _ = carry_frame(&mut page, &book, &fights);
        // The last session's note goes, and the campaign is read again: the result and its Undo
        // are this note's, and they stay (review of PR 277, finding 3).
        let last_text = fs::read_to_string(&last.path).unwrap();
        fs::remove_file(&last.path).unwrap();
        let rescan = |page: &mut Sessions| {
            page.notes = crate::design::memo::Revised::new(crate::sessions::list_notes(dir.path()));
            page.last_time = None;
            page.carries.scanned();
            carry_frame(page, &book, &fights).1
        };
        let lines = rescan(&mut page);
        assert!(said(&lines, "Carried over from Session 1").is_some());
        fs::write(&last.path, &last_text).unwrap();
        let lines = rescan(&mut page);
        undo_carry_line(&mut page, &lines);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        assert_eq!(read(), outside);
        assert!(
            said(&lines, "Carried over from Session 1").is_none(),
            "the Undo ends the result"
        );

        // Unsaved words meet a changed file: nothing is written, and the line says why.
        let draft = page.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str("Typed.\n"));
        draft.edited();
        let changed = outside.replace("From Obsidian.", "Changed in Obsidian.");
        fs::write(&tonight.path, &changed).unwrap();
        let _ = carry_frame(&mut page, &book, &fights);
        carry_over(&mut page, &book);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        assert_eq!(read(), changed);
        assert!(
            said(
                &lines,
                "Nothing was carried over from Session 1: The Road into Session 2: The \
                 Crossing. The session note has unsaved words, and its file changed on disk. \
                 Choose which words to keep in the session note first."
            )
            .is_some()
        );

        // A failed save: the fragment waits in the draft, the footer says so, and Undo takes it
        // out of the draft.
        page.select(Some(last.id));
        page.draft = None;
        page.select(Some(tonight.id));
        let _ = carry_frame(&mut page, &book, &fights);
        let locked = |mode| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        let not_saved = |page: &mut Sessions| {
            page.gv_draft_footer(&crate::design::outcome::PaneFrame::new(), false)
                .iter()
                .chain(carry_frame(page, &book, &fights).1.iter())
                .any(|line| line.words.contains("Notes not saved."))
        };
        locked(0o555);
        carry_over(&mut page, &book);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        locked(0o755);
        assert_eq!(read(), changed);
        assert!(not_saved(&mut page), "the failed save says so");
        assert!(
            page.draft
                .as_ref()
                .unwrap()
                .body
                .contains("Who burned the ropes?")
        );
        undo_carry_line(&mut page, &lines);
        let draft = page.draft.as_ref().unwrap();
        assert!(!draft.text().contains("carried_"));
        assert!(!draft.body.contains("Who burned the ropes?"));
        // Review of PR 631 (P2): an Undo whose save fails is in the draft. The footer says the
        // save failed, never that Carry over was not undone, until the note saves.
        let _ = carry_frame(&mut page, &book, &fights);
        carry_over(&mut page, &book);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        assert!(
            read().contains("Who burned the ropes?"),
            "the act wrote the note"
        );
        locked(0o555);
        undo_carry_line(&mut page, &lines);
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        locked(0o755);
        assert!(
            !page
                .draft
                .as_ref()
                .unwrap()
                .body
                .contains("Who burned the ropes?"),
            "the Undo is in the draft"
        );
        assert!(not_saved(&mut page), "the failed save says so");
        assert!(
            said(&lines, "was not undone").is_none(),
            "an Undo that is in the draft is not a refusal"
        );
        page.draft.as_mut().unwrap().save();
        assert!(!not_saved(&mut page), "the save ends it");
        // The save fails again, and a later save writes the note with no change of its words:
        // the result says so, and its Undo writes the note back at once.
        let _ = carry_frame(&mut page, &book, &fights);
        locked(0o555);
        carry_over(&mut page, &book);
        let _ = carry_frame(&mut page, &book, &fights);
        locked(0o755);
        page.draft.as_mut().unwrap().save();
        let (_, lines) = carry_frame(&mut page, &book, &fights);
        assert!(read().contains("Who burned the ropes?"));
        assert!(!not_saved(&mut page));
        // Act B unticked a scene of the last session, so it is still to come now.
        assert!(
            said(
                &lines,
                "Carried over from Session 1: the recap, 3 plan lines and 2 open threads."
            )
            .is_some()
        );
        undo_carry_line(&mut page, &lines);
        let _ = carry_frame(&mut page, &book, &fights);
        assert_eq!(read(), changed);

        // M-N1.3: the Undo acts by its line's ticket. A press left over on a result that a later
        // act of this session replaced reaches nothing: the later result stays.
        let refused = || Outcome::Refused {
            refusal: carry_refusal(&ActFault::Missing, "Session 1", "Session 2", false),
            seen: 0,
        };
        page.carries.record(tonight.id, refused());
        let stale = page
            .carries
            .marks
            .get(&CarryOwner {
                session: tonight.id,
            })
            .expect("the result is in the page's store")
            .ticket_for_caller_test();
        page.carries.record(tonight.id, refused());
        page.undo_carry(tonight.id, Some(stale));
        assert!(
            page.carries.results.contains_key(&tonight.id),
            "a press on the replaced result's line leaves the newer result alone"
        );
        page.carries.end(tonight.id);

        // A restart: the note holds what the act wrote, and every part is done.
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        with_plan(&fights, |plan| {
            let source = Source::read(&last, dir.path(), plan, &played(last.id)).unwrap();
            draft
                .apply_with_properties(tonight.id, |text| carry(text, &source).ok().map(|(t, _)| t))
                .unwrap();
        });
        let written = read();
        let mut restarted = open_page(tonight.id);
        let (view, _) = carry_frame(&mut restarted, &played(last.id), &fights);
        assert!(
            view.is_some_and(|view| view.carry.is_none()),
            "after a restart nothing is left to carry"
        );
        assert_eq!(read(), written);
    }
}
