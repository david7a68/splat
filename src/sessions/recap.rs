//! What a session's words say in short: the recap of the session before the open one, and the
//! words that a search reads.
use super::*;
use splat_campaign::file_batch::Print;
use std::ops::Range;

pub(super) struct LastTime {
    body: Arc<str>,
    print: Print,
    id: Uuid,
    label: String,
    what_happened: Option<String>,
    /// The fights, their saved runs and the events that `source` was read with.
    with: [design::memo::Revision; 3],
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
    range: Range<usize>,
) -> impl Iterator<Item = &'a str> + 'a {
    found.blocks(range).filter_map(|block| match block.kind {
        crate::sessions::Kind::Words(line) => Some(line),
        crate::sessions::Kind::Heading | crate::sessions::Kind::Code { .. } => None,
    })
}

pub(in crate::sessions) fn written_prose(found: &crate::sessions::Headings<'_>) -> Option<String> {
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
    let prose = recap_prose(body, processed)?;
    let shown = plain_words(&prose, 0..prose.len(), false).shown;
    (!shown.is_empty()).then_some(shown)
}

/// The words that a reader of some Markdown sees, and the bytes that each piece of them is from.
#[derive(Default)]
pub(in crate::sessions) struct PlainWords {
    pub shown: String,
    pieces: Vec<(Range<usize>, Range<usize>)>,
}

impl PlainWords {
    /// `words` go in at `at`. The Markdown has them in `from`, as they are or in another form.
    fn insert(&mut self, at: usize, words: &str, markdown: &str, from: Range<usize>) {
        let found = markdown[from.clone()].find(words);
        let from = found.map_or(from.clone(), |place| {
            from.start + place..from.start + place + words.len()
        });
        let place = self.pieces.partition_point(|(shown, _)| shown.start < at);
        for (shown, _) in &mut self.pieces[place..] {
            *shown = shown.start + words.len()..shown.end + words.len();
        }
        self.shown.insert_str(at, words);
        self.pieces.insert(place, (at..at + words.len(), from));
    }

    /// The bytes of the Markdown that show the words `at`.
    pub fn source(&self, at: &Range<usize>) -> Range<usize> {
        let of = self.pieces.iter();
        let touched = of.filter(|(shown, _)| shown.start < at.end && at.start < shown.end);
        let places = touched.map(|(shown, from)| {
            if shown.len() != from.len() {
                return from.clone();
            }
            let place = |at: usize| from.start + at.clamp(shown.start, shown.end) - shown.start;
            place(at.start)..place(at.end)
        });
        let whole = places.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end));
        whole.unwrap_or_default()
    }
}

/// The words that a reader of the Markdown sees in the bytes `within`. With `targets`, a link that
/// hides its target names it too: `Reeds (ferryman)`.
pub(in crate::sessions) fn plain_words(
    markdown: &str,
    within: Range<usize>,
    targets: bool,
) -> PlainWords {
    use pulldown_cmark::{Event, Tag, TagEnd};

    const CELL: &str = " · ";
    let (mut words, mut link) = (PlainWords::default(), None);
    let events = splat::content::note_events(markdown);
    for (event, from) in events.filter(|(_, at)| within.contains(&at.start)) {
        let end = words.shown.len();
        match event {
            Event::Text(text) | Event::Code(text) => {
                let text = if end == 0 { text.trim_start() } else { &text };
                words.insert(end, text, markdown, from);
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) if targets => {
                link = Some((end, dest_url));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                // In a table a link has `\|` between its target and its words.
                if let Some((start, target)) = link.take()
                    && let target = target.trim_end_matches('\\')
                    && words.shown[start..] != *target
                {
                    words.insert(start, " (", markdown, from.clone());
                    words.insert(start, target, markdown, from);
                    words.shown.push(')');
                }
            }
            Event::End(TagEnd::TableCell) if end > 0 && !words.shown.ends_with(CELL) => {
                words.shown.push_str(CELL)
            }
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Item)
                if end > 0 && !words.shown.ends_with('\n') =>
            {
                words.shown.push('\n')
            }
            _ => {}
        }
    }
    let end = words.shown.trim_end_matches(CELL).trim_end().len();
    words.shown.truncate(end);
    words
}

fn recap_prose(body: &str, processed: impl FnOnce() -> Option<String>) -> Option<String> {
    let shared = crate::sessions::shareable_words(body);
    if let Some(words) = written_prose(&crate::sessions::headings(&shared)) {
        return Some(words);
    }
    if let Some(words) = processed() {
        return Some(words);
    }
    let found = crate::sessions::headings(body);
    let skipped: Vec<_> = [crate::sessions::RECAP, crate::sessions::SECRETS]
        .into_iter()
        .flat_map(|name| found.sections(name))
        .chain(crate::sessions::plan_section(&found))
        .collect();
    let is_skipped = |at| skipped.iter().any(|section| section.words.contains(&at));
    found
        .blocks(0..body.len())
        .filter(|block| !is_skipped(block.lines.start))
        .find_map(|block| {
            let crate::sessions::Kind::Words(line) = block.kind else {
                return None;
            };
            let line = crate::sessions::task_parts(line.trim()).map_or(line, |(_, words)| words);
            prose([line])
        })
}

impl Sessions {
    fn see_last_time(&mut self, book: &Book, plan: &Plan<'_>) -> Option<Uuid> {
        let selected = self.selected?;
        let with = [
            plan.fights_revision,
            plan.saved_runs_revision,
            book.shape_revision(),
        ];
        let holds = self.last_time.as_ref().is_some_and(|(id, last)| {
            let same = last.as_ref().is_none_or(|last| last.with == with);
            *id == selected && (same || !self.preparing(selected, book))
        });
        if !holds {
            let at = self.place_of(selected);
            let previous = at.and_then(|at| self.notes.get(at + 1));
            let found = previous.map(|note| self.read_last_time(note, with, book, plan));
            self.last_time = Some((selected, found));
        }
        Some(selected)
    }

    fn read_last_time(
        &self,
        note: &Note,
        with: [design::memo::Revision; 3],
        book: &Book,
        plan: &Plan<'_>,
    ) -> LastTime {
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
            with,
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
        // Until the fights are read, a played fight looks like a task that waits.
        let carry = match plan.group_blocked {
            Some(reading) => carry.map(|_| Err(reading.to_owned())),
            None => carry,
        };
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
    use super::super::tests::bridge_fight;
    use super::*;
    use crate::timeline::Kind;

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
        let summary = recap_preview("", || Some(marked.to_owned()));
        assert_eq!(summary.as_deref(), Some(plain));
        let secret = "## Secrets and clues\n\nThe miller hid the key.\n\n## What happened\n\n";
        // `@`: the heading What happened. `^`: Recap of last time.
        for (body, shown) in [
            ("^\n@\n- [[Timeline#^t-1|Rest]]\n\nWe rode.\n", "We rode."),
            ("@\n- [[Bridge]]\n", ""),
            // A secret is only the DM's.
            (secret, ""),
            ("@ \nThe heron slept.\n\n@\nA kite.\n", "The heron slept."),
            ("What happened\n---\nThe heron slept.\n", "The heron slept."),
            ("@\n\n```\nNorth signal\n```\n", ""),
            ("```\nNorth signal\n```\n\nWe rode.\n", "We rode."),
            // No plan and no older recap is the last session's line.
            (
                "## Plan for tonight\n- [ ] A\n\n@\n\n^\nB.\n\n## Open threads\n\nC.\n",
                "C.",
            ),
            // The plan is one section: not the title, and not a second name beside it.
            (
                "# Prep\n## History\n- [ ] We met.\n## Prep\n- [ ] A\n",
                "We met.",
            ),
            (
                "## Secrets and clues\n### Plan for tonight\nA.\n## Prep\nWe met.\n",
                "We met.",
            ),
            ("## Prep\n- [ ] A\n### Open threads\nWe met.\n", "We met."),
            ("^\nWe won.\n\n@\nWe ran.", "We ran."),
            ("^\nWe won.\n\n@\n", ""),
        ] {
            let body = body.replace("[[Timeline#^", "[[Timeline#%");
            let body = body
                .replace('@', "## What happened")
                .replace('^', "## Recap of last time");
            let body = &body.replace('%', "^");
            let found = recap_preview(body, || None);
            assert_eq!(found.unwrap_or_default(), shown, "{body:?}");
            assert!(recap_preview(body, || Some("The wolves came.".into())).is_some());
        }
        let context = recording_context("Session 1", secret, &["- Bridge Ambush".into()]);
        assert!(!context.contains("miller") && context.contains("- Bridge Ambush"));
    }

    #[test]
    fn an_excerpt_shows_the_match_in_whole_words_without_marks() {
        let table = "| Who | Where |\n| --- | --- |\n| @ | North |\n";
        let excerpt = crate::sessions::folder_read::excerpt;
        for (body, needle, shown) in [
            (
                "The night guard horse bolts.",
                "horse",
                "…guard horse bolts.",
            ),
            ("The lighthousekeeper.", "keeper", "…lighthousekeeper."),
            (
                &table.replace('@', "The ferryman"),
                "ferryman",
                "The ferryman · North",
            ),
            (
                &table.replace('@', "[[Reeds\\|ferryman]]"),
                "reeds",
                "Reeds (ferryman) · North",
            ),
            ("> - [ ] **Feed** the horse", "horse", "…the horse"),
            ("# The _horse_", "horse", "The horse"),
            (
                "See [[Mill]] and [[Reeds|him]].",
                "reeds",
                "…and Reeds (him).",
            ),
            (
                "Ask [him](World/Reeds.md) and [[Reeds]].",
                "reeds",
                "…and Reeds.",
            ),
            (
                "Ask [him](World/Reeds.md).",
                "reeds",
                "…World/Reeds.md (him).",
            ),
            ("Oats. <!-- a horse --> Hay.", "horse", "a horse"),
            ("One &amp; `the horse`.", "horse", "…& the horse."),
        ] {
            let (at, words) = excerpt(body, needle).unwrap();
            assert_eq!(words, shown, "{body}");
            assert_eq!(body[at].to_lowercase(), needle, "{body}");
        }
        // Each match opens the words that the excerpt shows, not the hidden target before them.
        let hidden = "Ask [him](World/Reeds.md) and [[Reeds]].";
        assert_eq!(excerpt(hidden, "reeds").unwrap().0, 32..37);
        let (at, shown) = excerpt(&"Bell ".repeat(40), "bell").unwrap();
        assert!(at == (0..4) && shown.ends_with("Bell…"), "{shown}");
        // A text without spaces keeps few characters before the match, also in a narrow row.
        let (rain, mill) = ("雨".repeat(300), "水車");
        let (at, shown) = excerpt(&format!("{rain}{mill}{rain}"), mill).unwrap();
        assert!(at.start == rain.len() && shown.starts_with("…雨雨雨水車雨"));
        assert!(
            shown.chars().count() < 125 && shown.ends_with("雨…"),
            "{shown}"
        );
    }

    #[test]
    fn read_view_keeps_inline_note_and_event_links() {
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        let source =
            format!("A [[Bridge Ambush]] before [[Timeline#^{id}|Old name]].\n\n![[map.png]]");
        let raw = words_to_read(&source);
        assert_eq!(raw.trim(), source, "the reader resolves the links");
        let rendered =
            crate::world::with_named_links(&raw, &Default::default(), &Default::default(), false);
        assert!(rendered.contains("[Bridge Ambush](<splat-note:Bridge Ambush>)"));
        assert!(rendered.contains(&format!("[Old name](<splat-note:Timeline#^{id}>)")));

        let body = "## Ambush\n\n## Ambush\n\nWait at the ford.\n";
        let excerpt = crate::lookup::panel_view::Excerpt {
            text: words_to_read(body).into(),
            at: "## ".len(),
        };
        // The jump skips an empty heading of the same name, and a changed passage has no place.
        assert_eq!(excerpt_source(body, &excerpt), body.rfind("Ambush"));
        let changed = "## Ambush\n\nA new plan.\n";
        assert_eq!(excerpt_source(changed, &excerpt), None);
    }
}
