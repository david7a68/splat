//! Carry-over: what the last session left, added to this session's note in one act with its Undo.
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
            && self
                .live
                .as_ref()
                .is_none_or(|live| live.session != session)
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
            let (text, words) = carry(text, &source).map_err(|why| said = Err(why)).ok()?;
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
    fights: design::memo::Revision,
    beside: bool,
    events: usize,
    playing: bool,
}

impl Sessions {
    pub(super) fn note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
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
        let scenes = super::plan::scene_lines(&found, &plan.targets);
        let compact = super::compact_plan(&found, &plan.targets, &scenes, events, beside)
            .filter(|(range, _)| range.start >= start);
        let written = |range| super::has_written_text(&found, range);
        let rest = compact
            .as_ref()
            .map_or(start..start, |(range, _)| range.clone());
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
    ) -> Option<PreviewContent> {
        use crate::{lookup::NoteFile, world::Go};
        let gone = |heading: &str| {
            PreviewContent::Warning(format!(
                "The recap’s source is gone: {name} › {heading}. Link the session again."
            ))
        };
        let fault = |fault: EmbedFault| PreviewContent::Warning(fault.words(name));
        let part = |path: &Path| {
            let text = fs::read_to_string(path).ok()?;
            Some(crate::lookup::embed::part(body_of(&text), heading))
        };
        let root = self.campaign_root()?;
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
                } else if !item.is_campaign_note() {
                    return None;
                }
                let is_session = item.note_role() == Some(crate::world::Role::Session);
                let session = self
                    .notes
                    .iter()
                    .find(|note| is_session && note.path == path);
                if is_session && session.is_none() {
                    return None;
                }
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

    const FORD_RUN: Uuid = Uuid::from_u128(7);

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

    #[test]
    fn read_draws_a_session_embed_by_its_target() {
        let root = tempfile::tempdir().unwrap();
        let campaign = crate::persistence::Campaign::local(Uuid::new_v4(), "Sample", root.path());
        let dir = root.path().join(crate::sessions::DEFAULT_FOLDER);
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        fs::create_dir_all(&dir).unwrap();
        let last = note(&dir, 1, "The Road", LAST);
        for (number, folder) in [(5, "Archive"), (6, "Recent")] {
            let body = format!("## What happened\n\nThe {folder} session.\n");
            let one = note(&dir, number, folder, &body);
            fs::create_dir_all(dir.join(folder)).unwrap();
            fs::rename(&one.path, dir.join(folder).join("Same.md")).unwrap();
        }
        write(
            "Gate.md",
            "The gate is iron.\n\n## Guards\n\nTwo guards stand watch.\n",
        );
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
            selected: Some(tonight.id),
            notes: crate::design::memo::Revised::new(crate::sessions::list_notes(&dir)),
            folder: Some(dir.clone()),
            draft: Some(Draft::open(&tonight.path, tonight.id).unwrap()),
            campaign: Some(campaign.clone()),
            ..Sessions::default()
        };
        let read = |page: &mut Sessions, index: &crate::lookup::ContentIndex| {
            with_plan(&[], |plan| {
                let previews = page.gv_note_previews(Some(index), plan, true, 0).unwrap();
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
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let shown = read(&mut page, &index);
        for words in [
            "Rune \u{E000}0\u{E000} here.",
            "Wolves at the ford.",
            "The Archive session.",
            "Gate\nThe gate is iron.",
            "After the comment.",
            "The recap’s source is gone: Recent/Same › No such part.",
            "![[Archive/Same#What happened]]",
            "Gate has no heading “Nobody”, so its embed shows nothing.",
            "2 notes are named Twin, so its embed shows nothing.",
            "No note is named Nowhere, so its embed shows nothing.",
            "This note embeds itself (",
        ] {
            assert!(shown.contains(words), "{words}: {shown}");
        }
        for words in [
            "A twin.",
            "The Recent session.",
            "Secret",
            "%%",
            "hidden line",
        ] {
            assert!(!shown.contains(words), "{words}: {shown}");
        }
        assert_eq!(shown.matches("Two guards stand watch.").count(), 2);
        let gone = "The recap’s source is gone: Sessions/Deleted/Same › What happened.";
        assert_eq!(
            shown.matches(gone).count(),
            1,
            "a code block stays: {shown}"
        );
        // The files change: the embed reads them now, also with an old index.
        write("Gate.md", "The gate is bronze.\n");
        fs::rename(&last.path, dir.join("Session 1 - The Old Road.md")).unwrap();
        let rescan = |page: &mut Sessions| {
            page.notes = crate::design::memo::Revised::new(crate::sessions::list_notes(&dir));
        };
        rescan(&mut page);
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let shown = read(&mut page, &index);
        assert!(shown.contains("Gate\nThe gate is bronze."), "{shown}");
        assert!(
            shown.contains(&format!("source is gone: {} ›", last.link())),
            "{shown}"
        );
        fs::remove_file(root.path().join("Gate.md")).unwrap();
        rescan(&mut page);
        let shown = read(&mut page, &index);
        assert!(shown.contains("Gate cannot be read now, so its embed shows nothing."));
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), text);
        // A plan that stands beside the note is hidden in it. A place to write stays.
        page.gv_note_set("## Plan for tonight\n\n- [ ] Find the ferryman.\n\n## What happened\n\n");
        assert_eq!(read(&mut page, &index), "## What happened\n\n");
    }

    #[test]
    fn carry_over_adds_each_part_once_and_its_undo_is_the_exact_inverse() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [
            "Bridge Ambush",
            "Ford Ambush",
            "Shrine of Cinders",
            "Ashfall",
        ]
        .map(fight);
        // The played fight stays out. The paused one comes over.
        let source = with_runs(&fights, &[paused()], |plan| {
            Source::read(&last, dir.path(), plan, &played(last.id)).unwrap()
        });
        let before = fs::read_to_string(&tonight.path).unwrap();
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        let mut words = String::new();
        let undo = draft
            .apply_with_properties(tonight.id, |text| {
                let (text, done) = carry(text, &source).ok()?;
                words = done;
                Some(text)
            })
            .unwrap();
        let after = fs::read_to_string(&tonight.path).unwrap();
        let link = last.link();
        assert!(after.contains(&format!(
            "## Recap of last time\n\n![[{link}#What happened]]\n\n## Plan for tonight\n\n\
             - [[Ashfall]]\n- [[Ford Ambush]]\n- [ ] [[Shrine of Cinders]]\n- [ ] Talk to [[Hobb]] about the ropes\n\n\
             ## What happened\n\n## Open threads\n\n- [ ] Who burned the ropes?\nThe ferry is gone.\n"
        )), "{after}");
        assert!(after.contains(&format!("carried_from: {}\n", last.id)));
        assert_eq!(
            words,
            "Carried over from Session 1: recap, 3 plan lines and 2 open threads."
        );
        // Nothing is offered twice, also when the DM deletes a carried line.
        for text in [&after, &after.replace("- [ ] Who burned the ropes?\n", "")] {
            assert_eq!(Offer::of(text, &source), None);
        }
        undo.undo(&mut draft).unwrap();
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), before);

        // The write fails: the lines and their marks wait together, also through a move, a
        // reload with its Undo, and a crash.
        splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
        let failed = draft.apply_with_properties(tonight.id, |text| {
            carry(text, &source).ok().map(|(text, _)| text)
        });
        assert!(matches!(failed, Err(ActFault::NotSaved(..))));
        splat_content_ui::note_draft::FAILING_WRITES.set(None);
        let mut moved = draft.clone();
        let renamed = dir.path().join("Renamed.md");
        fs::rename(&tonight.path, &renamed).unwrap();
        moved.save();
        moved.discard();
        moved.undo_dropped();
        moved.save();
        assert_eq!(fs::read_to_string(&renamed).unwrap(), after);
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
            &tonight.path,
            crate::sessions::SessionNote,
            Some(tonight.id),
            serde_json::from_value(saved).unwrap(),
        );
        assert!(resumed.save().is_some());
        assert_eq!(fs::read_to_string(&tonight.path).unwrap(), after);

        // The DM's own recap stays, and a line that is here already is not added.
        let own = before
            .replace("last time\n\n", "last time\n\nMy own words.\n\n")
            .replace(
                "- [[Ashfall]]\n",
                "- [x] Talk to [[Hobb]] about the ropes\n",
            );
        let (text, words) = carry(&own, &source).unwrap();
        assert!(text.contains("## Recap of last time\n\nMy own words.\n\n## Plan"));
        assert_eq!(text.matches("about the ropes").count(), 1);
        assert!(words.ends_with("2 plan lines and 2 open threads. Your recap was kept."));
        // A plan heading of another level takes the lines too.
        let lower = before.replace("## Plan for tonight\n", "### Plan for tonight\n");
        let (written, _) = carry(&lower, &source).unwrap();
        let in_plan = units(&headings(body_of(&written)), PLAN);
        assert!(source.plan.iter().all(|line| in_plan.contains(line)));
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
        let read = |book: &Book| {
            with_plan(&[], |plan| {
                Source::read(&last, dir.path(), plan, book).unwrap()
            })
        };
        let source = read(&Book::default());
        assert_eq!(
            source.processed.as_deref(),
            Some("The wolves came at dusk.")
        );
        let mut draft = Draft::open(&tonight.path, tonight.id).unwrap();
        let mut words = String::new();
        draft
            .apply_with_properties(tonight.id, |text| {
                let (text, done) = carry(text, &source).ok()?;
                words = done;
                Some(text)
            })
            .unwrap();
        assert!(words.starts_with("Carried over from Session 1: recap, 1 plan line"));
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
                let (text, done) = carry(text, &source).ok()?;
                words = done;
                Some(text)
            })
            .unwrap();
        assert_eq!(words, "Carried over from Session 1: recap link.");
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

    #[test]
    fn carry_over_from_the_last_time_line_keeps_its_undo_by_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [fight("Bridge Ambush"), fight("Shrine of Cinders")];
        let read = || fs::read_to_string(&tonight.path).unwrap();
        let before = read();
        let open_page = || {
            let mut page = Sessions {
                folder: Some(dir.path().to_owned()),
                ..Sessions::default()
            };
            page.refresh();
            page.select(Some(tonight.id));
            page
        };
        let carry_over = |page: &mut Sessions, book: &Book| {
            with_plan(&fights, |plan| page.gv_carry_over(last.id, plan, book));
        };
        let offers = |page: &mut Sessions, book: &Book| {
            page.follow_left();
            with_plan(&fights, |plan| {
                let view = page.gv_last_time(book, plan).expect("the Last time line");
                view.carry.is_some()
            })
        };
        let said = |page: &Sessions, words: &str| {
            let mut acts = page.acts.newest_first();
            acts.any(|act| act.words.contains(words))
        };
        let undo = |page: &mut Sessions| {
            let mut acts = page.acts.newest_first();
            let label = Some("Undo carry over from Session 1");
            let act = acts.find(|act| act.undo.as_deref() == label);
            let id = act.expect("its Undo").id;
            drop(acts);
            design::acts::undo(page, |page| &mut page.acts, id);
        };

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
        assert!(said(&page, "The last session changed."));
        fs::write(&last.path, &last_text).unwrap();
        page.refresh();
        assert!(offers(&mut page, &book));

        // An edit on disk a moment before is in the words that the act changes.
        let outside = before.replace(
            "## What happened\n\n",
            "## What happened\n\nFrom Obsidian.\n\n",
        );
        fs::write(&tonight.path, &outside).unwrap();
        carry_over(&mut page, &book);
        let carried = read();
        assert!(carried.contains("From Obsidian.") && carried.contains("Who burned the ropes?"));
        assert!(said(
            &page,
            "Carried over from Session 1: recap, 2 plan lines and 2 open threads."
        ));
        assert!(!offers(&mut page, &book), "nothing is left to carry");
        assert!(!offers(&mut open_page(), &book), "nor after a restart");

        // An act on another session, then back: the Undo is this session's.
        page.select(Some(last.id));
        typed(&mut page, "More.\n");
        page.flush();
        page.follow_left();
        page.select(Some(tonight.id));
        page.follow_left();
        undo(&mut page);
        assert_eq!(read(), outside);
        assert!(!said(&page, "Carried over from"));

        // Unsaved words meet a changed file: nothing is written, and the line says why.
        assert!(offers(&mut page, &book));
        typed(&mut page, "Typed.\n");
        let changed = outside.replace("From Obsidian.", "Changed in Obsidian.");
        fs::write(&tonight.path, &changed).unwrap();
        carry_over(&mut page, &book);
        assert_eq!(read(), changed);
        assert!(said(&page, "Nothing was carried over."));

        // A save that failed: the lines wait in the draft, and Undo takes them out of it.
        let mut page = open_page();
        let fail = |code| splat_content_ui::note_draft::FAILING_WRITES.set(code);
        assert!(offers(&mut page, &book));
        fail(Some(28));
        carry_over(&mut page, &book);
        assert_eq!(read(), changed);
        let words = |page: &Sessions| page.draft.as_ref().unwrap().text();
        assert!(words(&page).contains("Who burned the ropes?"));
        undo(&mut page);
        assert_eq!(words(&page), changed);
        carry_over(&mut page, &book);
        fail(None);
        page.draft.as_mut().unwrap().save();
        assert!(read().contains("Who burned the ropes?"));
        page.follow_left();
        undo(&mut page);
        assert_eq!(read(), changed, "a later save keeps the Undo");
    }

    fn typed(page: &mut Sessions, words: &str) {
        let draft = page.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str(words));
        draft.edited();
    }

    #[test]
    fn carry_over_reads_scenes_paths_and_code_blocks() {
        let fights = ["Bridge Ambush", "Ford Ambush"].map(fight);
        let id = Uuid::from_u128(72);
        let group = RunGroup::empty(id, "Groups/Ash Pack.md".into(), "Ash Pack".into());
        let targets = super::super::plan::targets(&fights, &[Arc::new(group)]);
        let pending = |plan: &str, played: usize| {
            let played = (played > 0).then_some((fights[1].id, played));
            let plan = format!("## Plan for tonight\n\n{plan}\n");
            to_come(&headings(&plan), &targets, played.into_iter().collect())
        };
        let ford = "- [[Ford Ambush]]";
        let done = format!("- [x] Cross the ford\n  {ford}");
        let open = format!("- [ ] Cross the ford\n  {ford}");
        let later = "- [[Ford Ambush]] after dark";
        let paths =
            "- [ ] [[Encounters/Bridge Ambush|the bridge]]\n- [[Groups/Ash Pack.md|wolves]]";
        assert_eq!(pending(paths, 0), paths.lines().collect::<Vec<_>>());
        assert_eq!(
            pending(&done, 0),
            [ford],
            "a fight outlives its finished scene"
        );
        assert_eq!(pending(&format!("{done}\n{later}"), 1), [later]);
        assert_eq!(
            pending(&format!("{open}\n{later}"), 1),
            [open.as_str(), later]
        );

        let dir = tempfile::tempdir().unwrap();
        let read = |from: &Note| {
            with_plan(&[], |plan| {
                Source::read(from, dir.path(), plan, &Book::default()).unwrap()
            })
        };
        let template = crate::sessions::BUILT_IN_TEMPLATES[0].1;
        // A closed code block is one thread and comes over whole. Lines in code or in a comment
        // are no plan lines, and a line in tonight's code is not one that tonight has.
        let example = "```\n- [ ] Bell tower\n\n- [x] Bell checked\n```";
        let lake = format!("{template}- [x] Ferry found\n\n{example}\n\n%%\n- [ ] Pay the spy\n%%\n").replace(
            "## Plan for tonight\n",
            "## Plan for tonight\n\n~~~\n- [ ] Meet Wren\n~~~\n- [ ] Ring the bell\n\n%%\n- [ ] Bribe the guard\n%%\n",
        );
        let lake = note(dir.path(), 1, "Lake", &lake);
        let shore = note(dir.path(), 2, "Shore", template);
        let shore = fs::read_to_string(&shore.path).unwrap().replace(
            "## What happened\n",
            "## What happened\n\n```\nTide table\n- [ ] Ring the bell\n```\n",
        );
        let expected = body_of(&shore).replace(
            "## Plan for tonight\n\n",
            "## Plan for tonight\n\n- [ ] Ring the bell\n\n",
        );
        for ending in ["\n", "\r\n"] {
            let text = fs::read_to_string(&lake.path).unwrap();
            fs::write(&lake.path, text.replace('\n', ending)).unwrap();
            let (written, _) = carry(&shore, &read(&lake)).unwrap();
            assert_eq!(body_of(&written), format!("{expected}{example}\n"));
        }
        // An open code block in either note stops the act.
        let marsh = note(
            dir.path(),
            12,
            "Marsh",
            &format!("{template}```\nWest gate\n"),
        );
        assert_eq!(
            carry(&shore, &read(&marsh)).unwrap_err(),
            "A code block in Session 12 is not closed. Close it, then try again."
        );
        let mark = "## Recap of last time\n";
        let open = shore.replace(mark, &format!("{mark}\n```\nNorth signal\n"));
        assert!(carry(&open, &read(&lake)).is_err());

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
            let (written, _) = carry(&into, &read(&from)).unwrap();
            assert!(written.contains(&thread) && !written.contains("The thief"));
        }
    }
}
