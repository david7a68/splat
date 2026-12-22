//! What a session's words say in short: the recap of the session before the open one, the plan
//! in one line, and the words that a search reads.
use super::*;
use splat_campaign::file_batch::Print;

/// The session before the open one, read once after each scan.
pub(super) struct LastTime {
    body: Arc<str>,
    print: Print,
    id: Uuid,
    label: String,
    what_happened: Option<String>,
    pub(super) source: Option<Result<carry::Source, String>>,
    pub(super) offer: Option<(u64, Option<carry::Offer>)>,
}

pub struct LastTimeView {
    pub id: Uuid,
    pub label: String,
    /// The first line of what happened.
    pub preview: String,
    pub full: String,
    /// The label and the hover of the carry-over button, or why there is none.
    pub carry: Option<Result<(String, String), String>>,
}

/// The words of a session beside the open one, for one print of its file.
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
            Some(Ok(source)) if source.id == note.id => source.processed().map(str::to_owned),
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
            offer: None,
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

    /// The words of `note` for the comparison. A file that cannot be read is tried again at the
    /// next scan.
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
