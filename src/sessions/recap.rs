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
    beside: bool,
) -> String {
    let mut text = body.to_owned();
    let (found, targets) = (
        crate::sessions::headings(body),
        plan::targets(fights, groups),
    );
    let scenes = plan::scene_lines(&found, &targets);
    if let Some((range, summary)) = compact_plan(&found, &targets, &scenes, 0, beside) {
        text.replace_range(range, summary.as_deref().unwrap_or_default());
    }
    text
}

pub(super) fn compact_plan(
    headings: &crate::sessions::Headings<'_>,
    targets: &plan::Targets,
    scenes: &[String],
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
    let scene_lines: std::collections::HashSet<_> = scenes.iter().map(String::as_str).collect();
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
}

#[cfg(test)]
mod tests {
    use super::super::recordings::recording_context;
    use super::*;
    use crate::timeline::Kind;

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
        let (first, later) = (Uuid::new_v4(), Uuid::new_v4());
        let mut book = Book::default();
        let id = book.add(Kind::Encounter, Some(first));
        let run = Uuid::new_v4();
        book.edit_event(&id, |fight| {
            fight.title = "Bridge Ambush".to_owned();
            fight.run = Some(run);
            fight.record_play(Some(later), 1);
        });
        // A fight that went on belongs to both sessions: in the recap, and while it is open
        // neither session is deleted.
        book.open_fight = Some(bridge_fight(run));
        let sessions = Sessions::default();
        for session in [first, later] {
            assert_eq!(recorded_events(&book, session), ["- Bridge Ambush"]);
            assert!(sessions.delete_blocked(&book, session).is_some());
        }
        assert_eq!(sessions.delete_blocked(&book, Uuid::new_v4()), None);

        let marked = "**The last boat** left [port](gate.md) with [[Mara Vale|Mara]] and a *key*.";
        let plain = "The last boat left port with Mara and a key.";
        let summary = |words: &str| recap_preview("", || Some(words.to_owned()));
        assert_eq!(summary(marked).as_deref(), Some(plain));
        for (body, shown) in [
            (
                "## Recap of last time\n\n## What happened\n\n- [[Timeline#^t-1|Rest]]\n\nWe rode.\n",
                Some("We rode."),
            ),
            ("## What happened\n- [[Bridge]]\n", None),
            // A secret is only the DM's.
            (
                "## Secrets and clues\n\nThe miller hid the key.\n\n## What happened\n\n",
                None,
            ),
            (
                "## What happened \nThe heron slept.\n\n## What happened\nThe kite flew.\n",
                Some("The heron slept."),
            ),
            (
                "What happened\n---\nThe heron slept.\n",
                Some("The heron slept."),
            ),
            ("## What happened\n\n```\nNorth signal\n```\n", None),
            ("```\nNorth signal\n```\n\nWe rode.\n", Some("We rode.")),
            // No plan and no older recap is the last session's line.
            (
                "## Plan for tonight\n\n- [ ] Meet Wren\n\n## What happened\n\n## Plan for tonight\n\n- [ ] Ring\n\n## Recap of last time\n\nWe lost.\n\n## Open threads\n\nThe ferry is gone.\n",
                Some("The ferry is gone."),
            ),
            (
                "## Recap of last time\nWe won.\n\n## What happened\nWe ran.",
                Some("We ran."),
            ),
            ("## Recap of last time\nWe won.\n\n## What happened\n", None),
        ] {
            assert_eq!(recap_preview(body, || None).as_deref(), shown, "{body:?}");
            let processed = recap_preview(body, || Some("The wolves came.".into()));
            assert!(processed.is_some(), "{body:?}");
        }
        let secret = "## Secrets and clues\n\nThe miller hid the key.\n\n## What happened\n\n";
        let context = recording_context("Session 1", secret, &["- Bridge Ambush".into()]);
        assert!(!context.contains("miller") && context.contains("- Bridge Ambush"));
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
        compact_plan_for_reading(body, fights, groups, beside)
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

    #[test]
    fn read_plan_compacts_what_the_plan_shows_and_keeps_other_words() {
        let id = Uuid::new_v4();
        let mut group =
            crate::encounter_run::RunGroup::empty(id, "Group.md".into(), "Ash Pack".into());
        group.side = "enemies".into();
        let groups = [std::sync::Arc::new(group)];
        let fights = [bridge_ambush()];
        for (links, count) in [
            ("- [[Bridge Ambush]]\n- [[Bridge Ambush]]", "2 fights"),
            ("- [[ash pack|The wolves]]", "1 group"),
            (
                "- [[Bridge Ambush]]\n- [ ] [[Captain Varra]]\n- [x] The miller is the informer\n- [[Ash Pack]]",
                "1 fight, 1 group and 2 scenes",
            ),
        ] {
            let after = "## What happened\n\nWe reached the mill.\n";
            let recap = format!("## Recap of last time\n\n{links}\n\n");
            let source = format!("{recap}## Plan for tonight\n\n{links}\n\n{after}");
            assert_eq!(
                read_plan(&source, &fights, &groups, true),
                format!("{recap}{after}")
            );
            let summary = read_plan(&source, &fights, &groups, false);
            assert!(
                summary.contains(&format!("{count}, in the plan")),
                "{summary}"
            );
        }
        for lines in [
            "- [[Ash Pack]]\nAsk the ferryman.",
            "- [[Unknown group]]",
            "- [[Ash Pack]] extra words",
            "- [ ] Meet Hobb\n  - [ ] Bring the coin",
            "- [ ] [[Bridge Ambush]]",
        ] {
            let source = format!("## Plan for tonight\n\n{lines}\n");
            assert_eq!(read_plan(&source, &fights, &groups, true), source);
        }
    }
}
