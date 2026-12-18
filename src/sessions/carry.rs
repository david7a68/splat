//! Carry-over (F5 of `docs/design/session-cycle.md`): what the last session left, added to this
//! session's note in one act with its exact Undo; and an embed of a session note's heading,
//! which the note editor draws by its target.
use super::gpui_facade::{NotePreview, NotePreviews, PreviewContent};
use super::{Plan, Sessions, written_prose};
use crate::note_editor::comments::Commented;
use crate::{
    content_workspace::patch_fields,
    design::{self},
    sessions::{
        ActFault, Headings, Kind, Note, NoteUndo, PlanLine, body_of, headings, list_recordings,
        properties_yaml, section_text, split_note, task_parts, ticked,
    },
    timeline::Book,
};
#[cfg(test)]
use crate::{encounter_run::RunGroup, encounters::PlanFight};
use design::results::{Cause, FailedAct, Fallback, File, Name, Recovery, Refusal, Step};
use serde::Deserialize;
use serde_yaml_ng::Value;
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};
use uuid::Uuid;

/// The line above a recap that a recording's processing wrote, as Carry over copies it.
const DRAFT_LINE: &str = "> This draft was written automatically. Check it against your memory.";
const RECAP: &str = "Recap of last time";
const PLAN: &str = "Plan for tonight";

/// The note's threads heading: the first of `THREAD_HEADINGS` that it holds outside a comment,
/// else the first.
pub(super) fn threads_heading(found: &Headings<'_>) -> &'static str {
    let body = found.body();
    let headings = crate::sessions::THREAD_HEADINGS;
    let comments = Commented::of(body);
    headings
        .into_iter()
        .find(|heading| {
            found
                .section(heading)
                .is_some_and(|section| !comments.holds(section.heading.start))
        })
        .unwrap_or(headings[0])
}
const WHAT_HAPPENED: &str = "What happened";

/// One part that a note carried, as `carried_parts` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    Recap,
    Plan,
    Threads,
    /// A word Splat does not write. It is kept out of what Splat writes back.
    #[serde(other)]
    Other,
}

impl Part {
    fn word(self) -> &'static str {
        match self {
            Self::Recap => "recap",
            Self::Plan => "plan",
            Self::Threads => "threads",
            Self::Other => "",
        }
    }
}

/// What a note's properties say it carried: the one owner of "is it done?".
#[derive(Debug, Default, Deserialize)]
struct Carried {
    carried_from: Option<Uuid>,
    #[serde(default)]
    carried_parts: Vec<Part>,
}

/// The carry-over properties of a note's whole text. Properties that cannot be read carry
/// nothing.
fn carried(text: &str) -> Carried {
    properties_yaml(text)
        .and_then(|inner| serde_yaml_ng::from_str(inner).ok())
        .unwrap_or_default()
}

/// The units of `body` that start in `range`, as Carry over copies and compares them
/// (`Headings::blocks`): each line of words and each heading line that is not blank, as the
/// note holds it; and each code block whole, with its fences and its blank lines, without the
/// line ending of its last line. A line in a code block is never a unit of its own. Line
/// endings read as `\n`, so a block from a `\r\n` note is the same block.
fn units<'a>(
    found: &'a Headings<'_>,
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = Unit<'a>> + 'a {
    // A line inside a comment is hidden in the formatted note. No section carries it
    // or counts it as held, just as the plan skips it (`plan_entries_in`).
    let body = found.body();
    let comments = Commented::of(body);
    let source: Vec<_> = body.lines().collect();
    let mut next = 0;
    found
        .blocks(range)
        .filter(move |block| !comments.holds(block.lines.start))
        .filter_map(move |block| {
            if block.number < next {
                return None;
            }
            if let Kind::Words(line) = block.kind
                && task_parts(line).is_some()
            {
                next = crate::sessions::item_end(&source, block.number);
                return Some(vec![Unit::Line(
                    source[block.number..next].join("\n").into(),
                )]);
            }
            let lines: Vec<Unit<'a>> = match block.kind {
                Kind::Words(line) => vec![Unit::Line(line.into())],
                Kind::Heading => body[block.lines]
                    .lines()
                    .map(|line| Unit::Line(line.into()))
                    .collect(),
                Kind::Code { .. } => {
                    let text = &body[block.lines];
                    let text = text.strip_suffix('\n').unwrap_or(text);
                    let text = text.strip_suffix('\r').unwrap_or(text);
                    vec![Unit::Code(splat_content::normalise_line_endings(text))]
                }
            };
            Some(lines)
        })
        .flatten()
        .filter(|unit| !unit.text().trim().is_empty())
}

/// One unit of a section that Carry over copies (`units`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Unit<'a> {
    /// A line of words or of a heading.
    Line(std::borrow::Cow<'a, str>),
    /// A whole code block.
    Code(std::borrow::Cow<'a, str>),
}

impl Unit<'_> {
    fn text(&self) -> &str {
        match self {
            Self::Line(text) | Self::Code(text) => text,
        }
    }
}

/// The units under the heading `heading` (`units`, `Headings::section`).
fn section_units<'a>(
    found: &'a Headings<'_>,
    heading: &str,
) -> impl Iterator<Item = Unit<'a>> + 'a {
    let words = found.section(heading).map_or(0..0, |section| section.words);
    units(found, words)
}

/// Whether a part's words hold a code block that they do not close (`Kind::Code`): copied, it
/// would turn what follows it in this note into code. Such a part is not carried.
fn holds_open_code(words: &str) -> bool {
    let found = headings(words);
    found
        .blocks(0..words.len())
        .any(|block| block.kind == Kind::Code { closed: false })
}

/// What the last session left, as its note and its recordings hold it when read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub(super) id: Uuid,
    /// `Session 1`, as the result and a refusal name it.
    pub(super) name: String,
    /// The name an Obsidian link uses: the note's file name.
    link: String,
    /// The note has prose under `What happened`.
    written: bool,
    /// The newest processed recording's recap. It is the recap while `What happened` has no
    /// prose, and it tells a draft that is still that recap from one the DM changed.
    processed: Option<String>,
    /// The plan's lines still to come, as this note gets them: links kept, boxes empty.
    plan: Vec<String>,
    /// The open threads that are not ticked.
    threads: Vec<String>,
}

impl Source {
    /// Read the last session's note and its recordings now. `Err` holds the words of a note
    /// that cannot be read.
    pub(super) fn read(
        note: &Note,
        folder: &Path,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Result<Self, String> {
        let name = format!("Session {}", note.number);
        let text = fs::read_to_string(&note.path)
            .map_err(|_| format!("Splat cannot read {name}’s note."))?;
        let body = body_of(&text);
        let played = super::plan::played_in(book.events(), Some(note.id), plan.saved_runs, true);
        // The note's headings, read once for every section below.
        let found = headings(body);
        Ok(Self {
            id: note.id,
            name,
            link: note.link(),
            processed: processed_recap(folder, note.id),
            written: written_prose(&found).is_some(),
            plan: to_come(&found, &plan.targets, played),
            // A code block is one thread, copied whole; a ticked line stays behind.
            threads: section_units(&found, threads_heading(&found))
                .filter(|unit| match unit {
                    Unit::Line(line) => !task_parts(line).is_some_and(|(done, _)| done),
                    Unit::Code(_) => true,
                })
                .map(|unit| unit.text().to_owned())
                .collect(),
        })
    }

    /// The processed recap, which the Last time line reads when `What happened` has none.
    pub(super) fn processed(&self) -> Option<&str> {
        self.processed.as_deref()
    }
}

/// The recap of the newest recording of a session that was processed.
pub(super) fn processed_recap(folder: &Path, session: Uuid) -> Option<String> {
    list_recordings(folder, session)
        .into_iter()
        .filter(|recording| recording.summary)
        .find_map(|recording| {
            let text = fs::read_to_string(crate::processing::summary_path(&recording.path)).ok()?;
            section_text(body_of(&text), "Recap")
        })
}

/// The lines of a plan that are still to come, as the plan pane counts them: a scene that is
/// not done, a line that links a fight that was not played (also one with a paused run), and a
/// line that links a group. Copied as the note holds them, links kept and boxes empty. The
/// plan's lines and links are the one list every plan reader takes (`plan_entries_in`), and a
/// play takes the plan's links by the plan's one rule (`plan::take_played`).
fn to_come(
    found: &Headings<'_>,
    targets: &super::plan::Targets,
    mut played: BTreeMap<Uuid, usize>,
) -> Vec<String> {
    let mut lines = Vec::new();
    let source: Vec<_> = found.body().lines().collect();
    let mut copied_until = 0;
    for entry in crate::sessions::plan_entries_in(found) {
        // Count every fight in plan order, even inside a scene copied whole.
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
            // A link without its parent must not join the preceding scene.
            PlanLine::Links(_) => {
                lines.push(source[entry.at].trim_start_matches([' ', '\t']).to_owned())
            }
        }
    }
    lines
}

/// What the act does with the recap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recap {
    /// Carried before, or the DM's words in this note were kept then.
    Done,
    /// This note has the DM's own words under the heading. They stay, and the part is done.
    Kept,
    /// The last session has no recap yet.
    Later,
    /// The embed line of the last session's `What happened`.
    Embed,
    /// The processed recap, copied under its warning line.
    Draft,
    /// The embed takes the place of a draft that is still the processed recap.
    Swap,
    /// The processed recap holds a code block it does not close: not carried (`holds_open_code`).
    Unclosed,
}

/// What `Carry over` adds to this note now.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    recap: Recap,
    plan: Vec<String>,
    threads: Vec<String>,
    /// The parts not carried because their words hold a code block they do not close
    /// (`holds_open_code`): the act carries the others, and says which and why.
    unclosed: Vec<Part>,
}

/// A line without its list mark or task box, as two lines compare.
fn bare(line: &str) -> &str {
    let line = line.trim();
    task_parts(line).map_or_else(
        || {
            line.strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("+ "))
                .unwrap_or(line)
                .trim()
        },
        |(_, words)| words,
    )
}

/// The draft as a copied processed recap stands in a note.
fn draft_block(recap: &str) -> String {
    format!("{DRAFT_LINE}\n\n{}", recap.trim())
}

fn embed_line(source: &Source) -> String {
    format!("![[{}#{WHAT_HAPPENED}]]", source.link)
}

impl Offer {
    /// What the act would add to a note's whole text, or `None` when nothing is left to carry
    /// from `source`.
    pub(super) fn of(text: &str, source: &Source) -> Option<Self> {
        let carried = carried(text);
        if carried.carried_from.is_some_and(|from| from != source.id) {
            return None;
        }
        let body = body_of(text);
        let done = |part| carried.carried_parts.contains(&part);
        let own = section_text(body, RECAP);
        let recap = if done(Part::Recap) {
            let draft = source.processed.as_deref().map(draft_block);
            if source.written && own.is_some() && own == draft {
                Recap::Swap
            } else {
                Recap::Done
            }
        } else if own.is_some() {
            Recap::Kept
        } else if source.written {
            Recap::Embed
        } else if source.processed.is_some() {
            Recap::Draft
        } else {
            Recap::Later
        };
        // A scene and an open thread can have the same words. Only the
        // destination section can already hold the item, including its children.
        let found = headings(body);
        let fresh = |part, heading, lines: &[String]| -> Vec<String> {
            if done(part) {
                return Vec::new();
            }
            let held: Vec<_> = section_units(&found, heading).collect();
            let has: std::collections::HashSet<_> =
                held.iter().map(|unit| bare(unit.text())).collect();
            lines
                .iter()
                .filter(|line| !has.contains(&bare(line)))
                .cloned()
                .collect()
        };
        let mut offer = Self {
            recap,
            plan: fresh(Part::Plan, PLAN, &source.plan),
            threads: fresh(Part::Threads, threads_heading(&found), &source.threads),
            unclosed: Vec::new(),
        };
        // A part whose words hold a code block they do not close is not carried: copied, it
        // would turn what follows it in this note into code.
        if offer.recap == Recap::Draft
            && holds_open_code(&draft_block(
                source.processed.as_deref().unwrap_or_default(),
            ))
        {
            offer.recap = Recap::Unclosed;
            offer.unclosed.push(Part::Recap);
        }
        for (part, lines) in [
            (Part::Plan, &mut offer.plan),
            (Part::Threads, &mut offer.threads),
        ] {
            if !lines.is_empty() && holds_open_code(&lines.join("\n")) {
                lines.clear();
                offer.unclosed.push(part);
            }
        }
        (offer.count() > 0 || !offer.unclosed.is_empty()).then_some(offer)
    }

    /// Each changed recap, plan line and open thread counts once.
    fn count(&self) -> usize {
        usize::from(matches!(
            self.recap,
            Recap::Embed | Recap::Draft | Recap::Swap
        )) + self.plan.len()
            + self.threads.len()
    }

    /// `Not carried: the open threads. A code block there is not closed.`, for the parts not
    /// carried (`Offer::unclosed`); empty when every part carries.
    fn unclosed_words(&self) -> String {
        let parts: Vec<&str> = self
            .unclosed
            .iter()
            .map(|part| match part {
                Part::Recap => "the recap",
                Part::Plan => "the plan lines",
                Part::Threads | Part::Other => "the open threads",
            })
            .collect();
        if parts.is_empty() {
            String::new()
        } else {
            format!(
                "Not carried: {}. A code block there is not closed.",
                splat_campaign::and_list(&parts)
            )
        }
    }

    /// `the recap, 2 plan lines and 2 open threads`: only what the act adds.
    fn listed(&self, recap: &str) -> String {
        let count = |count: usize, one: &str, more: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            count => Some(format!("{count} {more}")),
        };
        let parts: Vec<String> = [
            matches!(self.recap, Recap::Embed | Recap::Draft).then(|| recap.to_owned()),
            count(self.plan.len(), "plan line", "plan lines"),
            count(self.threads.len(), "open thread", "open threads"),
        ]
        .into_iter()
        .flatten()
        .collect();
        splat_campaign::and_list(&parts)
    }

    /// The action's hover: what it will add.
    pub(super) fn hover(&self) -> String {
        let listed = self.listed("recap");
        let mut words = if listed.is_empty() {
            String::new()
        } else {
            format!("Add the last session’s {listed} to this note.")
        };
        if self.recap == Recap::Swap {
            if !words.is_empty() {
                words.push(' ');
            }
            words.push_str("Put a link to the last session’s notes in place of the draft recap.");
        }
        let unclosed = self.unclosed_words();
        if !unclosed.is_empty() {
            if !words.is_empty() {
                words.push(' ');
            }
            words.push_str(&unclosed);
        }
        words
    }

    /// The act's result: it names only what it added.
    fn result(&self, source: &Source) -> String {
        let listed = self.listed("the recap");
        let mut words = if listed.is_empty() {
            String::new()
        } else {
            format!("Carried over from {}: {listed}.", source.name)
        };
        let after = match self.recap {
            Recap::Kept => "Your recap was kept.",
            Recap::Later => "The recap is still to come.",
            Recap::Swap => "The recap now follows your notes.",
            Recap::Done | Recap::Embed | Recap::Draft | Recap::Unclosed => "",
        };
        for after in [after.to_owned(), self.unclosed_words()] {
            if !after.is_empty() {
                if !words.is_empty() {
                    words.push(' ');
                }
                words.push_str(&after);
            }
        }
        words
    }
}

/// The byte range of the words under the heading `heading` (`crate::sessions::section`).
fn section_span(body: &str, heading: &str) -> Option<(usize, usize)> {
    crate::sessions::section(body, heading).map(|section| (section.words.start, section.words.end))
}

/// One write of a carry into the proposed words: the bytes it replaced, how long its words are,
/// and where the carried block is in them.
type Put = (std::ops::Range<usize>, usize, std::ops::Range<usize>);

/// Put `block` below what a heading holds, or add the heading at the end of the note. The
/// words go in at a block boundary (`Headings::blocks`): after the section's last block, or,
/// in a section with no words, before the heading that ends it. Nothing else changes: every
/// byte of the note before and after the inserted words stays as it was.
pub(super) fn add_below(body: &mut String, heading: &str, block: &str) -> Put {
    let found = headings(body);
    let (at, before, after) = match found.section(heading).map(|section| section.words) {
        Some(std::ops::Range { start, end }) => {
            // The section's last block that holds words.
            let last = found
                .blocks(start..end)
                .filter(|block| match block.kind {
                    Kind::Words(line) => !line.trim().is_empty(),
                    Kind::Heading | Kind::Code { .. } => true,
                })
                .last();
            match last {
                Some(last) => {
                    let at = last.lines.end;
                    // After a list line, the new lines go on with the list.
                    let list = matches!(last.kind, Kind::Words(line) if bare(line) != line.trim());
                    // The note's last line, with no line ending, ends first.
                    let ending = if body[..at].ends_with('\n') { "" } else { "\n" };
                    let gap = if list { "" } else { "\n" };
                    (at, format!("{ending}{gap}"), "\n".to_owned())
                }
                None => {
                    let ending = if body[..end].ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    };
                    // A blank line after the heading, and before the heading that follows.
                    let gap = if body[start..end].is_empty() {
                        "\n"
                    } else {
                        ""
                    };
                    let tail = if end < body.len() { "\n" } else { "" };
                    (end, format!("{ending}{gap}"), format!("\n{tail}"))
                }
            }
        }
        None => {
            let gap = if body.is_empty() || body.ends_with("\n\n") {
                ""
            } else if body.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            (
                body.len(),
                format!("{gap}## {heading}\n\n"),
                "\n".to_owned(),
            )
        }
    };
    let new = format!("{before}{block}{after}");
    let words = at + before.len();
    body.insert_str(at, &new);
    (at..at, new.len(), words..words + block.len())
}

/// The carried blocks placed so far, by section, after one more write `put` of a block into
/// `section`: a block after the bytes it replaced moves with them.
fn placed_after(
    placed: &mut Vec<(&'static str, std::ops::Range<usize>)>,
    section: &'static str,
    put: Put,
) {
    let (replaced, len, at) = put;
    for (_, range) in placed.iter_mut() {
        if range.start >= replaced.end {
            let shift = |at: usize| at + len - replaced.len();
            *range = shift(range.start)..shift(range.end);
        }
    }
    placed.push((section, at));
}

/// Why `carry` gives no words.
#[derive(Debug, PartialEq)]
pub(super) enum Uncarried {
    /// Nothing is left to carry, or the note's properties cannot be written.
    Nothing,
    /// Read back, a carried line would not show in its section (`inserted_in`).
    NotShown(crate::sessions::NotShown),
    /// Every part left to carry holds a code block it does not close (`Offer::unclosed`).
    Unclosed,
}

/// This note's whole text with what is left to carry from `source`, and what the act added.
/// The one maker of a carry's write. Its last step reads the new words back as the app will
/// (`inserted_in`): each carried line must stand in the section it was meant for, or nothing is
/// written and no part is marked carried.
pub(super) fn carry(text: &str, source: &Source) -> Result<(String, Offer), Uncarried> {
    let offer = Offer::of(text, source).ok_or(Uncarried::Nothing)?;
    if offer.count() == 0 {
        return Err(Uncarried::Unclosed);
    }
    let (prefix, body) = split_note(text).unwrap_or(("", text));
    let mut body = body.to_owned();
    let mut placed = Vec::new();
    match offer.recap {
        Recap::Embed => {
            let put = add_below(&mut body, RECAP, &embed_line(source));
            placed_after(&mut placed, RECAP, put);
        }
        Recap::Draft => {
            let block = draft_block(source.processed.as_deref().unwrap_or_default());
            let put = add_below(&mut body, RECAP, &block);
            placed_after(&mut placed, RECAP, put);
        }
        Recap::Swap => {
            let (start, end) = section_span(&body, RECAP).ok_or(Uncarried::Nothing)?;
            let tail = if end < body.len() { "\n\n" } else { "\n" };
            let embed = embed_line(source);
            let new = format!("\n{embed}{tail}");
            body.replace_range(start..end, &new);
            placed_after(
                &mut placed,
                RECAP,
                (start..end, new.len(), start + 1..start + 1 + embed.len()),
            );
        }
        Recap::Done | Recap::Kept | Recap::Later | Recap::Unclosed => {}
    }
    if !offer.plan.is_empty() {
        let put = add_below(&mut body, PLAN, &offer.plan.join("\n"));
        placed_after(&mut placed, PLAN, put);
    }
    if !offer.threads.is_empty() {
        let threads = threads_heading(&headings(&body));
        let put = add_below(&mut body, threads, &offer.threads.join("\n"));
        placed_after(&mut placed, threads, put);
    }
    // Read back: each carried block's span stands in its section (`inserted_in`).
    for (section, range) in placed {
        crate::sessions::inserted_in(&body, section, range).map_err(Uncarried::NotShown)?;
    }
    let mut parts = carried(text).carried_parts;
    parts.retain(|part| *part != Part::Other);
    for (part, now) in [
        (
            Part::Recap,
            !matches!(offer.recap, Recap::Later | Recap::Done | Recap::Unclosed),
        ),
        (Part::Plan, !offer.plan.is_empty()),
        (Part::Threads, !offer.threads.is_empty()),
    ] {
        if now && !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts.sort_by_key(|part| *part as u8);
    // The one join of a session note's head and words (`NoteFile::join`).
    let text = patch_fields(
        &splat_content_ui::note_draft::NoteFile::join(&crate::sessions::SessionNote, prefix, &body),
        &[
            ("carried_from", Some(Value::String(source.id.to_string()))),
            (
                "carried_parts",
                Some(Value::Sequence(
                    parts
                        .iter()
                        .map(|part| Value::String(part.word().to_owned()))
                        .collect(),
                )),
            ),
        ],
    )
    .map_err(|_| Uncarried::Nothing)?;
    Ok((text, offer))
}

/// The result of the last note act of this feature on one session, kept by that session's ID:
/// another session, another page or an act elsewhere leaves it.
enum Outcome {
    /// What the act did, and its Undo, while the note's text is what the act left.
    Done {
        words: String,
        undo: NoteUndo,
        /// The draft's revision when the Undo was last checked.
        seen: u64,
        /// The session it carried from (`Session 1`), which its Undo names.
        from: String,
    },
    /// Why the act (or its Undo) wrote nothing, until the note's text changes.
    Refused { refusal: Refusal, seen: u64 },
    /// Its Undo took the carried words out of the draft, and the note could not be saved: the
    /// failed save, until the note saves or its text changes again (review of PR 631, P2).
    UndoNotSaved { seen: u64 },
}

/// Whose carry-over result it is: the session note the act changed. A session's ID is its own
/// in every campaign.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CarryOwner {
    session: Uuid,
}

design::results::result_scope!(CarryOwner, ());

/// A session's carry-over result in the page's store: its owner only, for the footer's order
/// (issued at the act) and its press's ticket. Its words and Undo come from `Carries::results`,
/// which holds the Undo (it follows the note to a moved file, `Carries::moved`) and ends it.
struct CarryMark(CarryOwner);

impl design::results::Kept for CarryMark {
    type Owner = CarryOwner;
    // Its result ended (the note's text changed, its Undo was done): `Carries::end`.
    // A folder scan keeps it; the note's own words end it.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> CarryOwner {
        self.0.clone()
    }
}

/// Why a carry-over act (`undo`: its Undo) could not change the session note: the cause from
/// the note act's fault, and the step that lets the DM try again.
fn carry_refusal(fault: &ActFault, from: &str, into: &str, undo: bool) -> Refusal {
    let name = |name: &str, fallback| Name::new(name).unwrap_or(Name::fallback(fallback));
    let (from, into) = (
        name(from, Fallback::ThatSession),
        name(into, Fallback::ThatSession),
    );
    let (cause, step) = super::kept::note_cause(fault, undo);
    let act = if undo {
        FailedAct::CarryNotUndone { from, into }
    } else {
        FailedAct::NotCarried { from, into }
    };
    Refusal::new(act, cause, Recovery::First(step))
}

/// The results of carry-over acts, by the session note each act changed; the prepared previews
/// of the open note; and whether the selected session is prepared, as last worked out.
#[derive(Default)]
pub(super) struct Carries {
    results: BTreeMap<Uuid, Outcome>,
    /// Each result of `results` in the page's store, for its footer order and ticket.
    marks: design::Results<CarryOwner, CarryMark>,
    /// The session's previews and their inputs. A folder scan prepares them again, as the
    /// notes that embeds show can change.
    read: Option<(ReadKey, NotePreviews)>,
    /// Reuse unchanged embed targets between keystrokes. An outside change
    /// invalidates them at the folder scan or a new link index.
    embeds: Option<(EmbedKey, Embeds)>,
    /// How often a frame asked for previews, and how often they were made.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) read_counts: crate::test_support::Counts,
    /// `preparing`'s answer, for the session, the current session, the open run's and the live
    /// recording's sessions, and the Timeline's revision it was worked out for.
    preparing: Option<(PreparingKey, bool)>,
}

type PreparingKey = (
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
    crate::design::memo::Revision,
);

impl Carries {
    /// The act on `session` made `outcome`: it replaces that session's earlier result, and the
    /// page's store issues its order now. Other sessions' results keep theirs.
    fn record(&mut self, session: Uuid, outcome: Outcome) {
        self.results.insert(session, outcome);
        self.marks.record(CarryMark(CarryOwner { session }));
    }

    /// `session`'s result ended: its entry in the store ends with it.
    fn end(&mut self, session: Uuid) {
        self.results.remove(&session);
        self.marks.owner_changed(&CarryOwner { session });
    }

    /// The folder was scanned: an embed's note can have changed or gone, and an event can have
    /// moved to another session.
    pub(super) fn scanned(&mut self) {
        self.read = None;
        self.embeds = None;
        self.preparing = None;
    }

    /// The note moved to a new file, and its Undo follows it.
    pub(super) fn moved(&mut self, from: &Path, to: &Path) {
        self.read = None;
        self.embeds = None;
        for outcome in self.results.values_mut() {
            if let Outcome::Done { undo, .. } = outcome {
                undo.moved(from, to);
            }
        }
    }

    /// A result ends at another change of its note's text. Checked only when the draft's
    /// revision changed, so a quiet frame compares nothing.
    fn end_what_changed(&mut self, session: Uuid, draft: Option<&crate::sessions::Draft>) {
        let Some(draft) = draft else {
            return;
        };
        let revision = draft.revision();
        let ended = match self.results.get_mut(&session) {
            Some(Outcome::Done { undo, seen, .. }) if *seen != revision => {
                *seen = revision;
                !undo.live(draft)
            }
            Some(Outcome::Refused { seen, .. }) => *seen != revision,
            Some(Outcome::UndoNotSaved { seen }) => *seen != revision || !draft.unsaved(),
            _ => false,
        };
        if ended {
            self.end(session);
        }
    }
}

impl Sessions {
    /// Whether this session is being prepared: it is the session that new events go to, and it
    /// has no played fight, no open run and no live recording. Carry-over is a prep act, and so
    /// is a Day, Travel or rest that the DM plans: those do not end it.
    /// The events are looked through only when the Timeline changes (its revision: an edit, a
    /// read of the file, a fight moved into this session), or when another of these inputs
    /// changes; not on a quiet frame.
    pub(super) fn preparing(&mut self, session: Uuid, book: &Book) -> bool {
        let key = (
            session,
            self.current(),
            self.open_run.as_ref().map(|(_, run)| *run),
            self.live.as_ref().map(|live| live.session),
            book.revision(),
        );
        if let Some((seen, answer)) = self.carries.preparing
            && seen == key
        {
            return answer;
        }
        let answer = key.1 == Some(session)
            && key.2 != Some(session)
            && key.3 != Some(session)
            && !book
                .events()
                .iter()
                .any(|event| event.run.is_some() && event.is_in(Some(session)));
        self.carries.preparing = Some((key, answer));
        answer
    }

    /// The session `Carry over` reads: the one this note carried from, once it did, or else
    /// the one before it.
    pub(super) fn carry_source(
        &self,
        previous: &Note,
        plan: &Plan<'_>,
        book: &Book,
    ) -> Option<Result<Source, String>> {
        let from = self
            .draft
            .as_ref()
            .and_then(|draft| carried(&draft.text()).carried_from);
        let note = match from {
            Some(id) => self.notes.iter().find(|note| note.id == id)?,
            None => previous,
        };
        let folder = self.folder.as_deref()?;
        Some(Source::read(note, folder, plan, book))
    }

    /// What `Carry over` would add now, as its hover says it, or why it is blocked. Read again
    /// only when the note's words change.
    pub(super) fn carry_offer(&mut self) -> Option<Result<(String, String), String>> {
        let revision = self.draft.as_ref().map(crate::sessions::Draft::revision)?;
        let (_, Some(last)) = self.last_time.as_mut()? else {
            return None;
        };
        let source = last.source.as_ref()?;
        if last.offer.as_ref().map(|(seen, _)| *seen) != Some(revision) {
            let offer = match source {
                Ok(source) => self
                    .draft
                    .as_ref()
                    .and_then(|draft| Offer::of(&draft.text(), source)),
                Err(_) => None,
            };
            last.offer = Some((revision, offer));
        }
        match (source, last.offer.as_ref()) {
            (Err(words), _) => Some(Err(words.clone())),
            (Ok(_), Some((_, Some(offer)))) => {
                let mut summary = offer.listed("recap");
                if offer.recap == Recap::Swap {
                    summary = if summary.is_empty() {
                        "recap link".into()
                    } else {
                        format!("recap link, {summary}")
                    };
                }
                Some(Ok((summary, offer.hover())))
            }
            _ => None,
        }
    }

    /// The act. It reads the last session again at the click, and writes nothing when what the
    /// line offered changed; otherwise one save of this note through `Draft::apply`.
    pub(super) fn carry_over(
        &mut self,
        session: Uuid,
        previous: Uuid,
        plan: &Plan<'_>,
        book: &Book,
    ) {
        // The line can be a frame old: a fight that came into this session since ends prep, and
        // the press writes nothing (the line no longer offers it).
        if !self.preparing(session, book) {
            return;
        }
        let Some(previous) = self.notes.iter().find(|note| note.id == previous) else {
            return;
        };
        let shown = self
            .last_time
            .as_ref()
            .and_then(|(_, last)| last.as_ref()?.source.clone());
        let now = self.carry_source(previous, plan, book);
        // The two sessions as a refusal names them.
        let into_label = self
            .notes
            .iter()
            .find(|note| note.id == session)
            .map_or_else(String::new, Note::label);
        let from_label = match &now {
            Some(Ok(source)) => self
                .notes
                .iter()
                .find(|note| note.id == source.id)
                .map_or_else(|| source.name.clone(), Note::label),
            _ => previous.label(),
        };
        let name = |label: &str| Name::new(label).unwrap_or(Name::fallback(Fallback::ThatSession));
        let (from, into) = (name(&from_label), name(&into_label));
        let seen = self
            .draft
            .as_ref()
            .map_or(0, crate::sessions::Draft::revision);
        let source = match (&now, &shown) {
            (Some(Ok(now)), Some(Ok(shown))) if now == shown => now.clone(),
            (Some(Err(_)), _) => {
                // The last session's note cannot be read now.
                let refusal = Refusal::new(
                    FailedAct::NotCarried { from, into },
                    Cause::Unreadable(File::LastSessionNote),
                    Recovery::First(Step::Check(File::LastSessionNote)),
                );
                self.carries
                    .record(session, Outcome::Refused { refusal, seen });
                return;
            }
            (Some(Ok(_)), _) => {
                // What the line offered is not what the last note holds now: read it again.
                let refusal = Refusal::new(
                    FailedAct::NotCarried { from, into },
                    Cause::OfferChanged,
                    Recovery::First(Step::CheckOffer),
                );
                self.last_time = None;
                self.carries
                    .record(session, Outcome::Refused { refusal, seen });
                return;
            }
            (None, _) => return,
        };
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let mut offer = None;
        let mut not_shown = None;
        let mut unclosed = false;
        let result = draft.apply_with_properties(session, |text| match carry(text, &source) {
            Ok((text, done)) => {
                offer = Some(done);
                Some(text)
            }
            Err(Uncarried::NotShown(why)) => {
                not_shown = Some(why);
                None
            }
            Err(Uncarried::Unclosed) => {
                unclosed = true;
                None
            }
            Err(Uncarried::Nothing) => None,
        });
        if unclosed {
            // Every part left holds a code block it does not close: nothing is written.
            let refusal = Refusal::new(
                FailedAct::NotCarried { from, into },
                Cause::CodeNotClosed(File::LastSessionNote),
                Recovery::First(Step::CloseCode(File::LastSessionNote)),
            );
            let seen = draft.revision();
            self.carries
                .record(session, Outcome::Refused { refusal, seen });
            return;
        }
        let result = crate::sessions::with_shown(result, not_shown);
        let seen = draft.revision();
        let outcome = match result {
            Ok(undo) | Err(ActFault::NotSaved(_, undo)) => Outcome::Done {
                words: offer.map(|offer| offer.result(&source)).unwrap_or_default(),
                undo,
                seen,
                from: source.name.clone(),
            },
            Err(fault) => Outcome::Refused {
                refusal: carry_refusal(&fault, &from_label, &into_label, false),
                seen,
            },
        };
        self.carries.record(session, outcome);
    }

    /// The result of the open session's act, in the Session page's message footer, so that the
    /// Last time line, the tabs and the plan never move when it comes or goes: its words and
    /// `Undo carry over from <session>`, or why it wrote nothing. It is that note's, so it shows
    /// also when the last session can no longer be found. A save that failed says so, and the Undo still works.
    /// The result keeps the order its act issued in the page's store (`Carries::record`); its
    /// Undo stays in `Carries::results`, which follows the note to a moved file.
    pub(super) fn carry_in_messages<'f>(
        &self,
        frame: &'f crate::design::outcome::PaneFrame,
        messages: &mut crate::design::outcome::Messages<'f, super::SessionAct>,
    ) {
        use crate::design::outcome::{FaultMessage, KeptOutcome, Said, UndoStep, Verb};
        let Some(session) = self.selected else {
            return;
        };
        let Some(shown) = self.carries.marks.get(&CarryOwner { session }) else {
            return;
        };
        match self.carries.results.get(&session) {
            Some(Outcome::UndoNotSaved { .. }) => {
                messages.outcome(FaultMessage::new(&super::PageFault::Failed(
                    crate::sentence!("Notes not saved."),
                )));
            }
            Some(Outcome::Refused { refusal, .. }) => {
                messages.outcome(FaultMessage::new(&super::kept::RefusalFault(refusal)));
            }
            Some(Outcome::Done {
                words, undo, from, ..
            }) => {
                let step = UndoStep::of(Verb::CarryOver, format!("from {from}"))
                    .pressed_as(super::SessionAct::UndoCarry(session));
                messages.kept(shown.outcome(frame, |_| {
                    if undo.written() {
                        Said::new(super::notice_sentence(words)).undo(step).into()
                    } else {
                        KeptOutcome::Fault(
                            FaultMessage::new(&super::PageFault::Failed(crate::sentence!(
                                "Notes not saved."
                            ))),
                            step,
                        )
                    }
                }));
            }
            None => {}
        }
    }

    /// A result ends at another change of its note's text; checked once a frame, before the
    /// footer draws it.
    pub(super) fn end_carry_results(&mut self) {
        if let Some(session) = self.selected {
            self.carries.end_what_changed(session, self.draft.as_ref());
        }
    }

    /// `Undo carry over from <session>`: the act's own Undo, on this session's note, by its
    /// line's `ticket`: a result replaced or ended since is gone, and nothing changes. When it
    /// cannot apply, the footer says why.
    pub(super) fn undo_carry(&mut self, session: Uuid, ticket: Option<design::results::Ticket>) {
        let Some(ticket) = ticket else {
            return;
        };
        if self.carries.marks.undo(&ticket, &()).take().is_none() {
            return;
        }
        let into = self
            .notes
            .iter()
            .find(|note| note.id == session)
            .map_or_else(String::new, Note::label);
        let (Some(Outcome::Done { undo, from, .. }), Some(draft)) =
            (self.carries.results.remove(&session), self.draft.as_mut())
        else {
            return;
        };
        match undo.undo(draft) {
            Ok(()) => {}
            // The Undo is in the draft; only its save failed, and the note saves it later.
            Err(ActFault::NotSaved(..)) => {
                let seen = draft.revision();
                self.carries.record(session, Outcome::UndoNotSaved { seen });
            }
            Err(fault) => {
                let seen = draft.revision();
                // A refused Undo is an act of its own: its result takes a new order.
                self.carries.record(
                    session,
                    Outcome::Refused {
                        refusal: carry_refusal(&fault, &from, &into, true),
                        seen,
                    },
                );
            }
        }
    }
}

/// Why an embed of a note shows nothing (`lookup::embed::Fault`, the one rule every reader
/// asks).
pub(super) use crate::lookup::embed::Fault as EmbedFault;

/// An embed whose session note or heading is gone. The editor shows the link's
/// note name and heading, a warning, and the step (link the session again).
#[derive(Clone, Debug)]
pub(super) struct EmbedGone {
    name: String,
    heading: String,
}

impl design::outcome::Fault for EmbedGone {
    fn severity(&self) -> design::outcome::Severity {
        design::outcome::Severity::NeedsFixing
    }
    fn cause(&self) -> design::outcome::Sentence {
        crate::sentence!(
            "The recap’s source is gone: {} › {}. Link the session again.",
            self.name,
            self.heading
        )
    }
}

/// The words after a change of the note may hold the same embeds. Keep only
/// those still used by this session in this scan of the campaign.
type Embeds = std::collections::HashMap<String, Option<PreviewContent>>;
type EmbedKey = (Option<Uuid>, Option<u64>, design::memo::Revision);

#[derive(PartialEq)]
struct ReadKey {
    revision: splat_content_ui::note_editor::history::BodyRevision,
    embeds: EmbedKey,
    fights: design::memo::Revision,
    beside: bool,
    events: usize,
    playing: bool,
}

/// The session notes by every end of their paths that a link can name (as Obsidian reads a link): whole
/// folder names, lower case, without `.md`. Made once for each preparation, in O(notes × the
/// depth of their paths).
struct SessionPaths(std::collections::HashMap<String, Vec<usize>>);

impl SessionPaths {
    fn of(notes: &[Note]) -> Self {
        let mut ends: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        for (at, note) in notes.iter().enumerate() {
            let file = note
                .path
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/")
                .to_lowercase();
            let mut end = file.as_str();
            loop {
                ends.entry(end.to_owned()).or_default().push(at);
                match end.split_once('/') {
                    Some((_, rest)) if !rest.is_empty() => end = rest,
                    _ => break,
                }
            }
        }
        Self(ends)
    }

    /// The notes a link names: the whole path, or its end at a folder, in any case.
    fn named(&self, link: &str) -> &[usize] {
        let link = link.to_lowercase();
        let link = link.trim_start_matches('/').trim_end_matches(".md");
        self.0.get(link).map_or(&[], Vec::as_slice)
    }
}

impl Sessions {
    /// Gather only previews. The document stays the draft's Markdown, including
    /// every line behind a preview. A changed preview can never change the note.
    pub(super) fn note_previews(
        &mut self,
        index: Option<&crate::lookup::ContentIndex>,
        model: &super::plan::PlanModel,
        plan: &Plan<'_>,
        beside: bool,
        events: usize,
    ) -> Option<NotePreviews> {
        let revision = self.draft.as_ref()?.body.revision();
        let embed_key = (
            self.selected,
            index.map(crate::lookup::ContentIndex::generation),
            self.notes.revision(),
        );
        let key = ReadKey {
            revision,
            embeds: embed_key,
            fights: plan.fights_revision,
            beside,
            events,
            playing: self.selected.is_some() && self.explicit_play() == self.selected,
        };
        #[cfg(any(test, feature = "test-support"))]
        {
            self.carries.read_counts.reached += 1;
        }
        if let Some((seen, items)) = &self.carries.read
            && *seen == key
        {
            return Some(items.clone());
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.carries.read_counts.work += 1;
        }
        let selected = self
            .selected
            .and_then(|id| self.note_places().get(&id).copied());
        let open = selected.and_then(|at| self.notes.get(at));
        let draft = &self.draft.as_ref()?.body;
        let found = draft.headings();
        let body = found.body();
        let comments = Commented::of(body);
        let mut items = Vec::new();
        let start = open.map_or(0, |note| {
            crate::sessions::editor_body_start(body, note, self.campaign_name())
        });
        if start > 0 && start < body.len() {
            items.push(NotePreview {
                range: 0..start,
                content: PreviewContent::Header,
            });
        }
        let compact =
            super::compact_plan(&found, &plan.targets, &model.scene_lines(), events, beside)
                .filter(|(range, _)| range.start >= start);
        // Keep every prompt in place during prep. In play, still leave a place
        // to write if the only words are in the plan beside the note.
        let written = |range| super::has_written_text(&found, range);
        let collapse = key.playing
            && match &compact {
                None => written(start..body.len()),
                Some((range, _)) => written(start..range.start) || written(range.end..body.len()),
            };
        if collapse {
            for range in crate::sessions::empty_sections(&found) {
                if range.start >= start {
                    items.push(NotePreview {
                        range,
                        content: PreviewContent::EmptySection,
                    });
                }
            }
        }
        if let Some((range, summary)) = compact {
            items.push(NotePreview {
                range,
                content: summary.map_or(PreviewContent::Hidden, PreviewContent::Summary),
            });
        }
        let previous = self
            .carries
            .embeds
            .as_ref()
            .filter(|(seen, _)| *seen == embed_key)
            .map(|(_, by_line)| by_line);
        let mut embeds = Embeds::default();
        let mut sessions = None;
        if let Some(index) = index
            && body.contains("![[")
        {
            for block in found.blocks(start..body.len()) {
                let Kind::Words(line) = block.kind else {
                    continue;
                };
                let Some((name, heading)) = crate::lookup::embed::target(line) else {
                    continue;
                };
                if comments.holds(block.lines.start) {
                    continue;
                }
                let line = line.trim_end();
                let content = embeds.entry(line.to_owned()).or_insert_with(|| {
                    if let Some(kept) = previous.and_then(|old| old.get(line)) {
                        return kept.clone();
                    }
                    let paths = sessions.get_or_insert_with(|| SessionPaths::of(&self.notes));
                    self.embed_preview(index, paths, open, name, heading)
                });
                if let Some(content) = content {
                    items.push(NotePreview {
                        range: block.lines,
                        content: content.clone(),
                    });
                }
            }
        }
        items.sort_by_key(|preview| preview.range.start);
        let items = NotePreviews::new(Arc::from(items));
        self.carries.embeds = Some((embed_key, embeds));
        self.carries.read = Some((key, items.clone()));
        Some(items)
    }

    /// Resolve an embed only when its target or the campaign changed. None
    /// means that the original link stays in the note, as for a Library entry.
    fn embed_preview(
        &self,
        index: &crate::lookup::ContentIndex,
        paths: &SessionPaths,
        open: Option<&Note>,
        name: &str,
        heading: Option<&str>,
    ) -> Option<PreviewContent> {
        use super::gpui_facade::EmbedFrom;
        let gone = |heading: &str| {
            let gone = EmbedGone {
                name: name.to_owned(),
                heading: heading.to_owned(),
            };
            PreviewContent::Warning(design::outcome::fault_words(&gone).as_str().to_owned())
        };
        let fault = |fault: EmbedFault| {
            PreviewContent::Warning(design::outcome::fault_words(&fault).as_str().to_owned())
        };
        let part = |text: String| crate::lookup::embed::part(body_of(&text), heading);
        let source = open.and_then(|note| {
            Some(crate::lookup::NoteFile::session(
                &self.campaign_root()?,
                &note.path,
            ))
        });
        Some(match index.resolve_link(name, source.as_ref()) {
            // The index may not have read a new session yet. Keep a link
            // that matches a session path unless the heading is missing.
            crate::world::Go::Missing(_) => match (paths.named(name), heading) {
                ([], Some(heading)) => gone(heading),
                ([], None) => fault(EmbedFault::Missing {
                    name: name.to_owned(),
                }),
                (&[note], Some(heading))
                    if fs::read_to_string(&self.notes[note].path)
                        .ok()
                        .and_then(part)
                        .is_none() =>
                {
                    gone(heading)
                }
                _ => return None,
            },
            crate::world::Go::Item(at, _) => {
                let item = &index.items[at];
                if open.is_some_and(|note| note.path.ends_with(&item.entry.path)) {
                    fault(EmbedFault::Itself {
                        name: name.to_owned(),
                    })
                } else if !item.is_campaign_note() {
                    return None;
                } else if item.note_role() == Some(crate::world::Role::Session) {
                    let note = &self.notes[*paths.named(&item.entry.path).first()?];
                    match fs::read_to_string(&note.path).ok().and_then(part) {
                        Some(words) => PreviewContent::Embed {
                            from: EmbedFrom::Session(note.id),
                            file: crate::lookup::NoteFile::of(&item.entry),
                            label: note.label(),
                            words: super::words_to_read(&words),
                        },
                        None => gone(heading.unwrap_or_default()),
                    }
                } else {
                    // Show the current file, even when the index read older words.
                    let text = self.campaign.as_ref().and_then(|campaign| {
                        fs::read_to_string(campaign.path.join(&item.entry.path)).ok()
                    });
                    match text.map(part) {
                        None => fault(EmbedFault::Unreadable {
                            name: name.to_owned(),
                        }),
                        Some(Some(words)) => PreviewContent::Embed {
                            from: EmbedFrom::Note(item.entry.id),
                            file: crate::lookup::NoteFile::of(&item.entry),
                            label: item.entry.name.clone(),
                            words: super::words_to_read(&words),
                        },
                        Some(None) => fault(EmbedFault::NoSection {
                            name: name.to_owned(),
                            heading: heading?.to_owned(),
                        }),
                    }
                }
            }
            crate::world::Go::Many(found, _) => fault(EmbedFault::Many {
                name: name.to_owned(),
                count: found.len(),
            }),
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
        draft.failing_write = Some(28);
        let failed = draft.apply_with_properties(tonight.id, |text| {
            carry(text, &source).ok().map(|(text, _)| text)
        });
        assert!(matches!(failed, Err(ActFault::NotSaved(..))));
        let mut moved = draft.clone();
        moved.failing_write = None;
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
        )
        .unwrap();
        assert!(
            resumed.save().published().is_some()
                && fs::read_to_string(&tonight.path).unwrap() == after,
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
        book.event_mut(&elsewhere)
            .unwrap()
            .set_own_session(Some(tonight.id));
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
