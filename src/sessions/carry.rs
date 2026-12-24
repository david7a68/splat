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

fn units(found: &Headings<'_>, section: Option<Section>) -> Vec<String> {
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
    /// Why Splat cannot tell which fights of `plan` were played.
    unread: Option<String>,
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
        let (lines, unread) = to_come(&found, &plan.targets, played, plan.group_blocked);
        let mut threads = units(&found, found.section(threads_heading(&found)));
        threads.retain(|unit| !task_parts(unit).is_some_and(|(done, _)| done));
        Ok(Self {
            id: note.id,
            name,
            link: note.link(),
            processed: processed_recap(folder, note.id),
            written: written_prose(&found).is_some(),
            plan: lines,
            unread,
            threads,
        })
    }
}

pub(super) fn processed_recap(folder: &Path, session: Uuid) -> Option<String> {
    let recordings = list_recordings(folder, session);
    recordings.into_iter().find_map(|recording| {
        let text = fs::read_to_string(crate::processing::summary_path(&recording.path)).ok()?;
        section_text(body_of(&text), "Recap")
    })
}

/// The plan lines still to come. A line that can name a fight waits until the fights are read:
/// `unread` says why they are not, and comes back when there is such a line.
fn to_come(
    found: &Headings<'_>,
    targets: &super::plan::Targets,
    mut played: BTreeMap<Uuid, usize>,
    unread: Option<&str>,
) -> (Vec<String>, Option<String>) {
    let (mut lines, mut waits) = (Vec::new(), None);
    let source: Vec<_> = found.body().lines().collect();
    let mut copied_until = 0;
    for entry in crate::sessions::plan_entries_in(found) {
        let unread = unread.filter(|_| entry.form().may_plan());
        waits = waits.or(unread);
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
        if !keep && unread.is_none() || entry.at < copied_until {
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
    (lines, waits.map(str::to_owned))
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
        let fresh = |part, section, lines: &[String]| -> Vec<String> {
            let held = units(&found, section);
            let has: std::collections::HashSet<_> = held.iter().map(|unit| bare(unit)).collect();
            let new = lines
                .iter()
                .filter(|line| !done(part) && !has.contains(bare(line)));
            new.cloned().collect()
        };
        let offer = Self {
            recap,
            plan: fresh("plan", plan_section(&found), &source.plan),
            threads: fresh(
                "threads",
                found.section(threads_heading(&found)),
                &source.threads,
            ),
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

fn carry(text: &str, source: &Source) -> Result<(String, String), ActFault> {
    let offer = Offer::of(text, source).ok_or(ActFault::LineChanged)?;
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
    let mut said = offer.result(source);
    if !offer.plan.is_empty() {
        said = said_of_plan(&body, said);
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
            inserted_in(&body, place, at)?;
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
    let text = patch_fields(&whole, &fields).map_err(|_| ActFault::LineChanged)?;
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
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let mut said = String::new();
        let result = draft.apply_with_properties(session, |text| {
            let (text, words) = carry(text, &source)?;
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
                } else if !item.is_private() {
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
    use super::super::tests::{note_in as note, says, typed, undo};
    use super::*;
    use crate::{sessions::Draft, timeline::Kind};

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
                let (text, done) = carry(text, &source)?;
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
        drop(draft.apply_with_properties(tonight.id, |text| Ok(carry(text, &source)?.0)));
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
        let (text, words) = carry(&own, &source).unwrap();
        assert!(text.contains("## Recap of last time\n\nMy own words.\n\n## Plan"));
        assert_eq!(text.matches("about the ropes").count(), 1);
        assert!(words.ends_with("2 plan lines and 2 open threads. Your recap was kept."));
        // So it is under a plan heading of another level, or with the DM's own name, also below a
        // story heading and a plan inside the secrets, and above secrets inside the plan.
        let secret = "## Secrets and clues\n\n### The plan\n\n- [ ] Betray them\n\n## Prep";
        for (heading, next) in [
            ("### Plan for tonight", "## What happened"),
            ("## Prep", "### Secrets and clues"),
            (
                "## The duke’s plan\n\nA story.\n\n## Prep",
                "## What happened",
            ),
            (secret, "## What happened"),
        ] {
            let own = own.replace("## Plan for tonight", heading);
            let own = own.replace("## What happened", next);
            let (written, said) = carry(&own, &source).unwrap();
            let plan = format!(
                "\n\n{heading}\n\n{here}- [[Ford Ambush]]\n- [ ] [[Shrine of Cinders]]\n\n{next}"
            );
            assert!(written.contains(&plan), "{heading:?} in {written:?}");
            assert!(said.ends_with("Your recap was kept."), "{said}");
        }
        // With no plan section the lines get one, and the result says so.
        let road = own.replace("## Plan for tonight", "## On the road");
        let (written, said) = carry(&road, &source).unwrap();
        assert!(written.contains("## Plan for tonight\n\n- [[Ford Ambush]]\n"));
        assert!(
            said.ends_with("Splat added the section “Plan for tonight”."),
            "{said}"
        );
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
                let (text, done) = carry(text, &source)?;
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

    #[test]
    fn carry_over_from_the_last_time_line_keeps_its_undo_by_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let last = note(dir.path(), 1, "The Road", LAST);
        let tonight = note(dir.path(), 2, "The Crossing", TONIGHT);
        let fights = [fight("Bridge Ambush"), fight("Shrine of Cinders")];
        let read = || fs::read_to_string(&tonight.path).unwrap();
        let before = read();
        let label = "Undo carry over from Session 1";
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
            let played = played.into_iter().collect();
            let (lines, _) = to_come(&headings(&plan), &targets, played, None);
            lines.join("\n")
        };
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
        assert_eq!(pending(&both, 1), both);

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
            let (written, _) = carry(&shore, &read(&lake)).unwrap();
            assert_eq!(body_of(&written), format!("{expected}{example}\n"));
        }
        // An open code block in either note stops the act.
        let marsh = format!("{template}```\nWest gate\n");
        let marsh = note(dir.path(), 12, "Marsh", &marsh);
        let why = "A code block in Session 12 is not closed. Close it, then try again.";
        assert_eq!(carry(&shore, &read(&marsh)).unwrap_err().words(), why);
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
