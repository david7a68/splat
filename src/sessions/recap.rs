//! What a session's words say in short: the recap of the session before the open one, the plan
//! in one line, and the words that a search reads.
use super::*;
use splat_campaign::file_batch::Print;

pub(super) struct LastTime {
    body: Arc<str>,
    print: Print,
    id: Uuid,
    label: String,
    what_happened: Option<String>,
    pub(super) source: Option<Result<carry::Source, String>>,
    pub(super) offer: Option<(u64, Option<String>)>,
}

pub struct LastTimeView {
    pub id: Uuid,
    pub label: String,
    pub preview: String,
    pub full: String,
    pub carry: Option<Result<String, String>>,
}

#[derive(Default)]
pub enum Comparison {
    #[default]
    Empty,
    Read(Print, Arc<str>),
    Failed(Print, u64),
}

pub(super) fn words_to_read(body: &str) -> String {
    crate::sessions::without_empty_sections(&crate::timeline::checks::without_marks(body))
}

pub(super) fn excerpt_source(
    body: &str,
    excerpt: &crate::lookup::panel_view::Excerpt,
) -> Option<usize> {
    let words = timeline::checks::without_marks(body);
    let mut selected = None;
    let shown = crate::sessions::read_sections(&words, |number, range| {
        if range.contains(&excerpt.at) {
            selected = Some((number, range.start));
        }
    });
    if shown != excerpt.text.as_ref() {
        return None;
    }
    let (number, start) = selected?;
    let mut lines = body.split_inclusive('\n');
    let before: usize = lines.by_ref().take(number).map(str::len).sum();
    let line = lines.next()?;
    let visible = shown.get(start..)?.lines().next()?;
    line.starts_with(visible)
        .then_some(before + (excerpt.at - start))
}

fn prose<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let lines: Vec<_> = lines
        .into_iter()
        .filter(|line| {
            let mut prose = line.trim().trim_start_matches(['-', '*', ' ']).to_owned();
            while let Some(start) = prose.find("[[") {
                let Some(end) = prose[start..].find("]]") else {
                    break;
                };
                prose.replace_range(start..start + end + 2, "");
            }
            !prose.trim().is_empty()
        })
        .collect();
    (!lines.is_empty()).then(|| plain_links(lines.join("\n").trim()))
}

fn words_in<'a>(
    found: &'a crate::sessions::Headings<'_>,
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = &'a str> + 'a {
    found.blocks(range).filter_map(|block| match block.kind {
        crate::sessions::Kind::Words(line) => Some(line),
        crate::sessions::Kind::Heading | crate::sessions::Kind::Code { .. } => None,
    })
}

pub(super) fn written_prose(found: &crate::sessions::Headings<'_>) -> Option<String> {
    let section = found.section("What happened")?;
    prose(words_in(found, section.words))
}

pub(super) fn recorded_events(book: &Book, session: Uuid) -> Vec<String> {
    let days = timeline::day_numbers(book.events());
    book.events()
        .iter()
        .zip(&days)
        .filter(|(event, _)| event.is_in(Some(session)))
        .map(|(event, day)| format!("- {}", event.label(*day)))
        .collect()
}

fn recap_preview(body: &str, processed: impl FnOnce() -> Option<String>) -> Option<String> {
    use pulldown_cmark::{Event, TagEnd};

    let words = recap_prose(body, processed)?;
    let mut shown = String::new();
    for (event, _) in splat::content::note_events(&words) {
        match event {
            Event::Text(text) | Event::Code(text) => shown.push_str(&text),
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Item)
                if !shown.ends_with('\n') =>
            {
                shown.push('\n')
            }
            _ => {}
        }
    }
    let shown = shown.trim();
    (!shown.is_empty()).then(|| shown.to_owned())
}

fn recap_prose(body: &str, processed: impl FnOnce() -> Option<String>) -> Option<String> {
    let shared = crate::sessions::shareable_words(body);
    let body = shared.as_ref();
    let found = crate::sessions::headings(body);
    if let Some(words) = written_prose(&found) {
        return Some(words);
    }
    if let Some(words) = processed() {
        return Some(words);
    }
    let mut skipped: Vec<_> = ["Recap of last time", crate::sessions::PLAN]
        .into_iter()
        .flat_map(|name| found.sections(name))
        .map(|section| section.words)
        .collect();
    skipped.sort_by_key(|range| range.start);
    let mut skipped = skipped.into_iter().peekable();
    found
        .blocks(0..body.len())
        .filter(|block| {
            let at = block.lines.start;
            while skipped.peek().is_some_and(|range| range.end <= at) {
                skipped.next();
            }
            !skipped.peek().is_some_and(|range| range.contains(&at))
        })
        .find_map(|block| {
            let crate::sessions::Kind::Words(line) = block.kind else {
                return None;
            };
            let line = crate::sessions::task_parts(line.trim()).map_or(line, |(_, words)| words);
            prose([line])
        })
}

#[cfg(test)]
pub fn compact_plan_for_reading(
    body: &str,
    fights: &[PlanFight],
    groups: &[std::sync::Arc<crate::encounter_run::RunGroup>],
    scenes: &[&str],
    beside: bool,
) -> String {
    let mut text = body.to_owned();
    if let Some((range, summary)) = compact_plan(
        &crate::sessions::headings(body),
        &plan::targets(fights, groups),
        scenes,
        0,
        beside,
    ) {
        text.replace_range(range, summary.as_deref().unwrap_or_default());
    }
    text
}

pub(super) fn compact_plan(
    headings: &crate::sessions::Headings<'_>,
    targets: &plan::Targets,
    scenes: &[&str],
    events: usize,
    beside: bool,
) -> Option<(std::ops::Range<usize>, Option<String>)> {
    let found = headings.section(crate::sessions::PLAN)?;
    let mut own = false;
    let lines: Vec<_> = headings
        .blocks(found.words.clone())
        .filter_map(|block| match block.kind {
            crate::sessions::Kind::Words(line) => Some(line),
            crate::sessions::Kind::Heading | crate::sessions::Kind::Code { .. } => {
                own = true;
                None
            }
        })
        .filter(|line| !line.trim().is_empty())
        .map(|line| crate::timeline::checks::marked(line).0)
        .collect();
    let mut fight_count = 0;
    let mut group_rows = std::collections::HashSet::new();
    let scene_lines: std::collections::HashSet<_> = scenes.iter().copied().collect();
    let only_planned_links = !own
        && !lines.is_empty()
        && lines.iter().all(|line| {
            if scene_lines.contains(line.trim_end()) {
                return true;
            }
            let Some(link) = line
                .trim()
                .strip_prefix("- ")
                .or_else(|| line.trim().strip_prefix("* "))
            else {
                return false;
            };
            let links = crate::sessions::each_link(link);
            let [(target, span)] = links.as_slice() else {
                return false;
            };
            if *span != (0..link.len()) {
                return false;
            }
            match targets.resolve(target).one() {
                Some(plan::Target::Fight(_)) => fight_count += 1,
                Some(plan::Target::Group(at)) => {
                    group_rows.insert(*at);
                }
                None => return false,
            }
            true
        });
    if !only_planned_links {
        return None;
    }
    let group_count = group_rows.len();
    let counts = [
        (fight_count, "fight", "fights"),
        (group_count, "group", "groups"),
        (scenes.len(), "scene", "scenes"),
        (events, "event", "events"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, one, many)| design::count(count, one, many))
    .collect::<Vec<_>>();
    let words = format!("{}, in the plan", splat_campaign::and_list(&counts));
    Some(if beside {
        (found.heading.start..found.words.end, None)
    } else {
        (found.words, Some(words))
    })
}

pub(super) fn has_written_text(
    found: &crate::sessions::Headings<'_>,
    range: std::ops::Range<usize>,
) -> bool {
    found.blocks(range).any(|block| match block.kind {
        crate::sessions::Kind::Words(line) => {
            let line = line.trim();
            !line.is_empty() && !matches!(line, "-" | "*" | "---")
        }
        crate::sessions::Kind::Code { .. } => true,
        crate::sessions::Kind::Heading => false,
    })
}

impl Sessions {
    fn see_last_time(&mut self, book: &Book, plan: &Plan<'_>) -> Option<Uuid> {
        let selected = self.selected?;
        if self.last_time.as_ref().map(|(id, _)| *id) != Some(selected) {
            let at = self.place_of(selected);
            let previous = at.and_then(|at| self.notes.get(at + 1));
            let found = previous.map(|note| self.read_last_time(note, book, plan));
            self.last_time = Some((selected, found));
        }
        Some(selected)
    }

    fn read_last_time(&self, note: &Note, book: &Book, plan: &Plan<'_>) -> LastTime {
        let text = fs::read_to_string(&note.path).unwrap_or_default();
        let body = body_of(&text);
        let mut label = note.label();
        let mut notes = self.notes.iter();
        if notes.any(|other| other.id != note.id && other.label() == label) {
            let file = note.path.file_name().unwrap_or_default();
            label = format!("{label} ({})", file.to_string_lossy());
        }
        let source = self.carry_source(note, plan, book);
        let processed = || match &source {
            Some(Ok(source)) if source.id == note.id => source.processed.clone(),
            _ => carry::processed_recap(self.folder.as_deref()?, note.id),
        };
        let own = without_own_heading(body, note, self.campaign_name());
        LastTime {
            body: splat_content_ui::note_editor::normalise_line_endings(body).into(),
            print: Print::of(text.as_bytes()),
            id: note.id,
            label,
            what_happened: recap_preview(own, processed),
            source,
            offer: Default::default(),
        }
    }

    pub fn gv_last_time(&mut self, book: &Book, plan: &Plan<'_>) -> Option<LastTimeView> {
        if self.gv_editing_group_here(plan.group_open) {
            return None;
        }
        let session = self.see_last_time(book, plan)?;
        let preparing = self.preparing(session, book);
        let carry = preparing.then(|| self.carry_offer()).flatten();
        let last = self.last_time.as_ref()?.1.as_ref()?;
        let words = last.what_happened.as_deref();
        let first = words.and_then(|words| words.lines().find(|line| !line.trim().is_empty()));
        let words = words.unwrap_or("Nothing written yet.");
        Some(LastTimeView {
            id: last.id,
            label: last.label.clone(),
            preview: first.unwrap_or_default().to_owned(),
            full: format!("Last time: {} — {words}", last.label),
            carry,
        })
    }

    pub fn gv_compare(&self, note: &Note, cache: &mut Comparison) -> Option<Arc<str>> {
        let print = self.folder_read.note_print(&note.path)?;
        if let Some((owner, Some(last))) = &self.last_time
            && Some(*owner) == self.selected
            && (last.id, last.print) == (note.id, print)
        {
            return Some(last.body.clone());
        }
        let scan = self.folder_read.scans();
        match cache {
            Comparison::Read(seen, words) if *seen == print => return Some(words.clone()),
            Comparison::Failed(seen, at) if (*seen, *at) == (print, scan) => return None,
            _ => {}
        }
        *cache = Comparison::Failed(print, scan);
        let text = fs::read_to_string(&note.path).ok()?;
        if Print::of(text.as_bytes()) != print {
            return None;
        }
        let body = body_of(&text);
        let body: Arc<str> = splat_content_ui::note_editor::normalise_line_endings(body).into();
        *cache = Comparison::Read(print, body.clone());
        Some(body)
    }

    pub fn gv_carry_over(&mut self, previous: Uuid, plan: &Plan<'_>, book: &Book) {
        if let Some(session) = self.selected {
            self.carry_over(session, previous, plan, book);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::recordings::recording_context;
    use super::*;
    use crate::sessions::plain_links;
    use crate::timeline::Kind;
    use std::path::PathBuf;

    fn bridge_fight(run: Uuid) -> timeline::RunFact {
        timeline::RunFact {
            id: run,
            copied_from: None,
            name: "Bridge Ambush".into(),
            round: 2,
            state: timeline::RunState::Running,
            steps: 1,
        }
    }

    #[test]
    fn recap_uses_prose_and_skips_link_only_lines() {
        // The recap's list of recorded events keeps a fight that went on in the session.
        let (first, later) = (Uuid::new_v4(), Uuid::new_v4());
        let mut book = Book::default();
        let id = book.add(Kind::Encounter, Some(first));
        let fight = book.events_mut().iter_mut().find(|e| e.id == id).unwrap();
        fight.title = "Bridge Ambush".to_owned();
        let run = Uuid::new_v4();
        fight.run = Some(run);
        fight.record_play(Some(later), 1);
        assert_eq!(recorded_events(&book, first), ["- Bridge Ambush"]);
        assert_eq!(
            recorded_events(&book, later),
            ["- Bridge Ambush"],
            "a fight that went on in the later session is in its recap input"
        );
        // While the fight is open, a delete refuses each session its event is in: the one it
        // started in and the one it went on in (the same `Event::is_in` as the recap's).
        let sessions = Sessions::default();
        book.open_fight = Some(bridge_fight(run));
        for session in [first, later] {
            assert!(
                sessions.delete_blocked(&book, session).is_some(),
                "an open fight's session is not deleted"
            );
        }
        assert_eq!(sessions.delete_blocked(&book, Uuid::new_v4()), None);
        let body = "## Recap of last time\n\n## What happened\n\n- [[Timeline#^t-rest|Long rest]]\n\nWe reached the mill.\n";
        let none = || None;
        assert_eq!(
            recap_preview(body, none).as_deref(),
            Some("We reached the mill.")
        );
        assert_eq!(
            recap_preview("## What happened\n- [[Bridge]]\n", none),
            None
        );
        let marked = "**The last boat** left [port](gate.md) with [[Mara Vale|Mara]] and a *key*.";
        let expected = Some("The last boat left port with Mara and a key.");
        assert_eq!(recap_preview(marked, none).as_deref(), expected);
        assert_eq!(
            recap_preview("", || Some(marked.to_owned())).as_deref(),
            expected
        );
        let notes = format!("## What happened\n{marked}");
        assert_eq!(recap_preview(&notes, none).as_deref(), expected);
        assert_eq!(
            written_prose(&crate::sessions::headings(&notes)),
            Some(plain_links(marked))
        );
        // A secret is the DM's: not the next session's `Last time`, not the outside service's.
        let secret = "## Secrets and clues\n\nThe miller hid the key.\n\n## What happened\n\n";
        assert_eq!(recap_preview(secret, none), None, "a secret is no recap");
        let context = recording_context("Session 1", secret, &["- Bridge Ambush".into()]);
        assert!(
            !context.contains("miller") && context.contains("- Bridge Ambush"),
            "a secret is not sent out: {context}"
        );
        // One rule for the heading: a blank after its text is the same heading, so the Notes
        // panel and the recap both take the first.
        let doubled = "## What happened \nThe heron slept.\n\n## What happened\nThe kite flew.\n";
        let start = crate::sessions::notes_part_start(doubled);
        assert_eq!(start, 0);
        assert_eq!(
            recap_preview(doubled, none).as_deref(),
            Some("The heron slept.")
        );
        let deeper =
            "Plan.\n\n### What happened ###\nThe heron slept.\n\n## What happened later\nNo.\n";
        assert_eq!(crate::sessions::notes_part_start(deeper), "Plan.\n\n".len());
        assert_eq!(
            recap_preview(deeper, none).as_deref(),
            Some("The heron slept."),
            "the recap finds the heading by the one rule"
        );
        // A `#` line in a code block is no heading, so the section goes on past it; a setext
        // heading is one.
        let fenced = "## What happened\n\nA puzzle read:\n\n```\n# Read the dial\n```\n\nThe dial broke.\n\n## Open threads\nWho?\n";
        let read = recap_preview(fenced, none).unwrap();
        assert!(
            read.contains("The dial broke.") && !read.contains("Who?"),
            "{read}"
        );
        assert_eq!(
            recap_preview("What happened\n---\nThe heron slept.\n", none).as_deref(),
            Some("The heron slept.")
        );
        // #990: the heading as the Reader shows it, inline marks or a no-break space and all.
        for heading in ["## **What happened**", "## What\u{a0}happened"] {
            let marked = format!("Plan.\n\n{heading}\nThe heron slept.\n\n## Open threads\nWho?\n");
            assert_eq!(
                recap_preview(&marked, none).as_deref(),
                Some("The heron slept."),
                "{heading:?}"
            );
        }
        // A line in a code block is never the line: not under `What happened`, not after it.
        assert_eq!(
            recap_preview("## What happened\n\n```\nNorth signal\n```\n", none),
            None
        );
        assert_eq!(
            recap_preview("```\nNorth signal\n```\n\nWe rode.\n", none).as_deref(),
            Some("We rode.")
        );
        // Every plan and every older recap is left out, not only the first.
        let twice = "## Plan for tonight\n\n- [ ] Meet Wren\n\n## What happened\n\n\
                     ## Plan for tonight\n\n- [ ] Ring the bell\n\n## Recap of last time\n\nWe won.\n\n\
                     ## Recap of last time\n\nWe lost.\n\n## Open threads\n\nThe ferry is gone.\n";
        assert_eq!(
            recap_preview(twice, none).as_deref(),
            Some("The ferry is gone."),
            "an unplayed plan is never the Last time line"
        );
        // Row 16: `What happened` first, as carry-over reads it, then the processed recap.
        let both = "## Recap of last time\nWe won.\n\n## What happened\nWe ran.";
        assert_eq!(recap_preview(both, none).as_deref(), Some("We ran."));
        let processed = || Some("The wolves came.".to_owned());
        assert_eq!(recap_preview(both, processed).as_deref(), Some("We ran."));
        let recap_only = "## Recap of last time\nWe won.\n\n## What happened\n";
        assert_eq!(
            recap_preview(recap_only, processed).as_deref(),
            Some("The wolves came.")
        );
        // With neither, the note's first written line, never its title, date, older recap or plan.
        let template = "# Session 1: The Road\n\n2026-01-01, Emberfall\n\n## Recap of last time\n\nWe won.\n\n\
                        ## Plan for tonight\n\n- [ ] Meet [[Hobb]]\n\n## What happened\n\n## Open threads\n\n\
                        - [ ] The miller Hobb told the party about the toll.\n";
        // The Last time line reads the note without its own title and date, as the editor does.
        let note = Note {
            id: uuid::Uuid::nil(),
            number: 1,
            title: "The Road".into(),
            date: "2026-01-01".into(),
            path: PathBuf::from("Session 1.md"),
            also: Vec::new(),
        };
        let preview = |text: &str, campaign: &str| {
            recap_preview(without_own_heading(text, &note, campaign), none)
        };
        assert_eq!(
            preview(template, "Emberfall").as_deref(),
            Some("The miller Hobb told the party about the toll.")
        );
        assert_eq!(recap_preview(recap_only, none), None);
        // Words before any section are written words too (review of PR 277, finding 4).
        assert_eq!(
            preview(
                "# Session 1: The Road\n\n2026-01-01, Marches\n\nWe found the missing ferry.\n",
                "Marches"
            )
            .as_deref(),
            Some("We found the missing ferry.")
        );
    }

    fn bridge_ambush() -> PlanFight {
        PlanFight::unprepared(uuid::Uuid::nil(), "Bridge Ambush".into(), String::new())
    }

    fn read_plan(
        body: &str,
        fights: &[PlanFight],
        groups: &[std::sync::Arc<crate::encounter_run::RunGroup>],
        beside: bool,
    ) -> String {
        let model = plan::PlanModel::build(body, fights, groups, None);
        compact_plan_for_reading(body, fights, groups, &model.scene_lines(), beside)
    }

    #[test]
    fn read_plan_summary_compacts_repeated_fights_and_keeps_surrounding_text() {
        let fights = [bridge_ambush()];
        let source = "## Plan for tonight\n\n- [[Bridge Ambush]]\n- [[Bridge Ambush]]\n\n## What happened\n\nWe crossed the bridge.\n";
        let compact = read_plan(source, &fights, &[], true);
        assert!(!compact.contains("Plan for tonight"));
        assert!(!compact.contains("[[Bridge Ambush]]"));
        assert!(compact.contains("We crossed the bridge."));
        let tab = read_plan(source, &fights, &[], false);
        assert!(tab.contains("2 fights, in the plan"));
        assert!(!tab.contains("at left"));
        let empty = source.replace("We crossed the bridge.", "");
        let read = read_plan(&empty, &fights, &[], true);
        assert!(!has_written_text(
            &crate::sessions::headings(&read),
            0..read.len()
        ));
        let repeated = format!(
            "## Recap of last time\n\n- [[Bridge Ambush]]\n- [[Bridge Ambush]]\n\n{source}"
        );
        let compact = read_plan(&repeated, &fights, &[], true);
        assert_eq!(compact.matches("[[Bridge Ambush]]").count(), 2);
        assert!(compact.starts_with("## Recap of last time\n\n- [[Bridge Ambush]]"));
        // Reading a repeated plan heading must keep the surrounding prose and find
        // the same section that provided the links.
        let headings = "Keep the ferry.\n\n### Plan for tonight\n- [[Bridge Ambush]]\n\n## Plan for tonight\nAsk the guard.\n";
        let reading = read_plan(headings, &fights, &[], true);
        assert!(reading.contains("Keep the ferry.") && reading.contains("Ask the guard."));
        let mixed = source.replace("- [[Bridge Ambush]]\n\n##", "- Ask the ferryman.\n\n##");
        assert_eq!(read_plan(&mixed, &fights, &[], true), mixed);
    }

    #[test]
    fn iter_2_c_read_plan_compacts_groups_and_keeps_prose_and_unknown_links() {
        let group = crate::encounter_run::RunGroup::empty(
            Uuid::new_v4(),
            "Group.md".into(),
            "Ash Pack".into(),
        );
        let groups = [std::sync::Arc::new(crate::encounter_run::RunGroup {
            side: "enemies".into(),
            ..group
        })];
        let fights = [bridge_ambush()];
        for (links, count) in [
            ("- [[ash pack|The wolves]]", "1 group"),
            ("- [[Ash Pack]]\n- [[Bridge Ambush]]", "1 fight and 1 group"),
            ("- [[Ash Pack]]\n- [[Ash Pack]]", "1 group"),
            // A scene is a row beside the note too (T12.10).
            (
                "- [[Bridge Ambush]]\n- [ ] [[Captain Varra]]\n- [x] The miller is the informer\n- [[Ash Pack]]",
                "1 fight, 1 group and 2 scenes",
            ),
            ("- [ ] Meet Hobb", "1 scene"),
        ] {
            let source = format!(
                "## Plan for tonight\n\n{links}\n\n## What happened\n\nWe reached the mill.\n"
            );
            let compact = read_plan(&source, &fights, &groups, true);
            assert!(!compact.contains("Plan for tonight"));
            assert!(compact.contains("We reached the mill."));
            assert!(
                read_plan(&source, &fights, &groups, false)
                    .contains(&format!("{count}, in the plan"))
            );
        }
        for lines in [
            "- [[Ash Pack]]\nAsk the ferryman.",
            "- [[Unknown group]]",
            "- [[Ash Pack]] extra words",
            // A nested task line is not a scene, and a task line with a fight is not hidden.
            "- [ ] Meet Hobb\n  - [ ] Bring the coin",
            "- [ ] Meet Hobb\n  - [ ] Meet Hobb",
            "- [ ] [[Bridge Ambush]]",
        ] {
            let source = format!("## Plan for tonight\n\n{lines}\n");
            assert_eq!(read_plan(&source, &fights, &groups, true), source);
        }
    }

    #[test]
    fn read_view_keeps_inline_note_and_event_links() {
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        let source =
            format!("A [[Bridge Ambush]] before [[Timeline#^{id}|Old name]].\n\n![[map.png]]");
        let raw = words_to_read(&source);
        assert_eq!(
            raw.trim(),
            source,
            "the reader resolves links in the source note"
        );
        let rendered =
            crate::world::with_named_links(&raw, &Default::default(), &Default::default());
        assert!(rendered.contains("[Bridge Ambush](<splat-note:Bridge Ambush>)"));
        assert!(rendered.contains(&format!("[Old name](<splat-note:Timeline#^{id}>)")));

        let body = "## Ambush\n\n## Ambush\n\nWait at the ford.\n";
        let excerpt = crate::lookup::panel_view::Excerpt {
            text: words_to_read(body).into(),
            at: "## ".len(),
        };
        assert_eq!(
            excerpt_source(body, &excerpt),
            body.rfind("Ambush"),
            "the jump skips the empty heading with the same name"
        );
        assert_eq!(
            excerpt_source("## Ambush\n\nA new plan.\n", &excerpt),
            None,
            "a changed passage cannot receive the old jump"
        );
    }
}
