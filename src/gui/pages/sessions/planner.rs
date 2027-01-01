//! The outline and the live reader are views of the session draft. Only an explicit
//! play action changes the session that receives notes and events.
use super::super::screen::{Paused, log_in_sight, placement, resume_part};
use super::plan::action;
use crate::gui::kit::{list::TreeRow, note_outline::HeadingOrder};
use crate::gui::{
    SplatRoot, icons,
    kit::{self, RowIds as _},
    theme::{self, Density, L, S, Type, XS, colors},
};
use crate::sessions::{
    self, Heading, HeadingKey, SharedHeadings,
    page::play::{OnScreen, PlayQuestion, Resume, Section},
};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div, px,
};
use splat_content_ui::note_editor::history::{self, BodyRevision, Snapshot};
use std::{cell::OnceCell, ops::Range, rc::Rc, sync::Arc};
use uuid::Uuid;

/// A section of a session's note: its name and its number among equal names.
#[derive(Clone, PartialEq)]
pub(crate) struct Scene {
    pub(crate) session: Uuid,
    name: HeadingKey,
    /// `None` holds the old name for the DM to resolve. Never infer its former number.
    occurrence: Option<usize>,
}

#[derive(Default)]
pub(crate) struct State {
    campaign: Option<Uuid>,
    chosen: Option<Scene>,
    /// The section in play. It stays after End play, for the next Play of its session.
    live: Option<Scene>,
    /// The section that the DM took on the DM screen before play. Play starts with it.
    preview: Option<Scene>,
    prep: Option<Uuid>,
    outline: kit::KeyList,
    /// The outline drawn last is at the end. The others hold the sections above, so that these
    /// follow what happens to their note while the outline of another session is open.
    models: Vec<Rc<Outline>>,
    error: Option<String>,
}

impl State {
    fn outline(&mut self, session: Uuid, note: &Snapshot) -> Rc<Outline> {
        let of = |model: &Rc<Outline>| model.session == session;
        if self.models.last().is_some_and(|last| !of(last)) {
            self.outline.reset();
            self.error = None;
        }
        let old = self.models.iter().position(of);
        let old = old.map(|at| self.models.remove(at));
        if let Some(kept) = old
            .as_ref()
            .filter(|old| old.note.revision == note.revision)
        {
            self.models.push(kept.clone());
            return kept.clone();
        }
        self.error = None;
        let model = Rc::new(Outline::new(session, note));
        let mut scenes = [&mut self.chosen, &mut self.live, &mut self.preview];
        // The sections follow a rename through the editor's log.
        if let Some(old) = old {
            let steps = history::path(note, old.note.revision, None);
            for scene in scenes.iter_mut().filter_map(|scene| scene.as_mut()) {
                let Some(at) = old.find(Some(scene)) else {
                    continue;
                };
                let changes = steps
                    .as_ref()
                    .map(|steps| steps.iter().map(|(change, _)| change));
                match model.followed(&old, at, changes) {
                    Some(now) => *scene = model.scene(now),
                    // Another program can bring back a section that has its own name.
                    None if steps.is_none() && old.twins(at).len() == 1 => {}
                    None => scene.occurrence = None,
                }
            }
        }
        let held = |model: &Rc<Outline>| {
            let mut held = scenes.iter().filter_map(|scene| scene.as_ref());
            held.any(|scene| scene.session == model.session)
        };
        self.models.retain(held);
        self.models.push(model.clone());
        model
    }

    /// The section that the DM screen shows: the one that the DM took there, else the place of the
    /// last play, else the section open in Prep, else the first one outside a visible log.
    fn shown_section(&self, root: &SplatRoot, model: &Outline) -> Option<Scene> {
        let sessions = &root.app.sessions;
        let of = |scene: &&Scene| scene.session == model.session;
        let playing = sessions.live_place();
        let place = playing.or(sessions.resume_offer());
        let place = place.filter(|place| place.session == model.session);
        let section = place.and_then(|place| place.section.as_ref());
        // Play that came back to its own section (Undo of End play) does not take a later look.
        let begun = playing.is_some() && section.is_some();
        let preview = self.preview.as_ref().filter(|_| !begun);
        let taken = preview.filter(of).or(self.live.as_ref().filter(of));
        if let Some(taken) = taken {
            return Some(taken.clone());
        }
        if let Some(section) = section {
            return Some(model.resumed_scene(section));
        }
        let first = model.beside.first()?;
        let at = model.find(self.chosen.as_ref()).unwrap_or_else(|| {
            first
                .after
                .filter(|_| model.log_in_tile(root) == Some(0))
                .unwrap_or(0)
        });
        Some(model.scene(at))
    }
}

enum Line {
    Heading(usize),
    Link(String),
}

const HEADING_ROW: &str = "heading";

/// The outline belongs to the editor revision. Only visible links need a lookup.
pub(crate) struct Outline {
    session: Uuid,
    note: Snapshot,
    headings: SharedHeadings,
    order: HeadingOrder,
    beside: Vec<Beside>,
    tasks: OnceCell<Vec<usize>>,
    rows: Vec<Line>,
    index: Rc<kit::RowIndex>,
}

/// The nearest sections before and after a whole one, of the same or a higher level.
#[derive(Clone, Copy, Default)]
struct Beside {
    before: Option<usize>,
    after: Option<usize>,
}

fn beside(headings: &[Heading]) -> Vec<Beside> {
    let mut beside = vec![Beside::default(); headings.len()];
    // The sections that hold this place, the outermost first.
    let mut open: Vec<usize> = Vec::new();
    for (at, heading) in headings.iter().enumerate() {
        while let Some(ended) = open.pop_if(|open| headings[*open].level > heading.level) {
            beside[ended].after = Some(at);
        }
        beside[at].before = open.last().copied();
        if let Some(ended) = open.pop_if(|open| headings[*open].level == heading.level) {
            beside[ended].after = Some(at);
        }
        open.push(at);
    }
    beside
}

impl Outline {
    fn new(session: Uuid, note: &Snapshot) -> Self {
        let headings = note.headings();
        let links = crate::world::visible_links(&note.words);
        let links = links.filter(|(_, _, name)| !name.starts_with("Timeline#"));
        let mut rows: Vec<_> = links.map(|(at, _, name)| (at, Line::Link(name))).collect();
        let starts = headings.iter().enumerate();
        rows.extend(starts.map(|(at, heading)| (heading.lines.start, Line::Heading(at))));
        // A link in a heading comes after its row.
        rows.sort_by_key(|(at, line)| (*at, matches!(line, Line::Link(_))));
        let rows: Vec<_> = rows.into_iter().map(|(_, line)| line).collect();
        // A row is its words, and which one it is among the rows with equal words.
        let mut seen = std::collections::HashMap::new();
        let keys = rows.iter().map(|line| {
            let (kind, words) = match line {
                Line::Heading(at) => (HEADING_ROW, &headings.as_slice()[*at].words),
                Line::Link(name) => ("link", name),
            };
            let nth = seen.entry((kind, words)).or_insert(0usize);
            *nth += 1;
            Some(SharedString::from(format!("{kind}:{nth}:{words}")))
        });
        let index = Rc::new(kit::RowIndex::new(keys));
        Self {
            session,
            note: note.clone(),
            order: HeadingOrder::new(&headings),
            beside: beside(headings.as_slice()),
            tasks: OnceCell::new(),
            index,
            headings,
            rows,
        }
    }

    fn row_id(&self, at: usize) -> Option<SharedString> {
        let row = |line: &Line| matches!(line, Line::Heading(heading) if *heading == at);
        self.index.id(self.rows.iter().position(row)?)
    }

    fn section(&self, at: usize) -> &str {
        let start = self.headings.as_slice()[at].lines.start;
        self.note.words[start..self.body(at).end].trim_end()
    }

    fn twins(&self, at: usize) -> &[usize] {
        &self.order.places[&self.headings.as_slice()[at].key]
    }

    fn scene(&self, at: usize) -> Scene {
        Scene {
            session: self.session,
            name: self.headings.as_slice()[at].key.clone(),
            occurrence: Some(self.order.occurrences[at]),
        }
    }

    fn resumed_scene(&self, section: &Section) -> Scene {
        let name = HeadingKey::of(&section.words);
        let places = self.order.places.get(&name);
        let unique = !section.repeated && places.is_some_and(|places| places.len() == 1);
        Scene {
            session: self.session,
            name,
            occurrence: unique.then_some(0),
        }
    }

    /// The other tile owns this heading even before the DM writes the first line.
    fn log_in_tile(&self, root: &SplatRoot) -> Option<usize> {
        let log = HeadingKey::of(sessions::WHAT_HAPPENED);
        let [one] = self.order.places.get(&log)?[..] else {
            return None;
        };
        log_in_sight(root).then_some(one)
    }

    /// The log words of this section that a separate tile already shows.
    pub(crate) fn separate_log(&self, root: &SplatRoot, at: usize) -> Option<Range<usize>> {
        let one = self.log_in_tile(root)?;
        let (section, part) = (self.body(at), self.body(one));
        (section.start <= part.start
            && part.end <= section.end
            && !self.note.words[part.clone()].trim().is_empty())
        .then_some(part)
    }

    /// Only a locked Current section needs these offsets. The log can be in its own tile.
    pub(crate) fn has_task(&self, body: &Range<usize>, log: Option<&Range<usize>>) -> bool {
        let tasks = self.tasks.get_or_init(|| {
            let words = &self.note.words;
            let comments = splat_content::content::comments::Commented::of(words);
            splat_content_ui::note_editor::parse(words)
                .filter_map(|(event, range)| {
                    matches!(event, pulldown_cmark::Event::TaskListMarker(_)).then_some(range.start)
                })
                .filter(|&at| !comments.holds(at))
                .collect()
        });
        let count = |part: &Range<usize>| {
            tasks.partition_point(|&at| at < part.end)
                - tasks.partition_point(|&at| at < part.start)
        };
        count(body) > log.map_or(0, count)
    }

    pub(crate) fn label(&self, at: usize) -> String {
        self.order.label(at, &self.headings.as_slice()[at])
    }

    pub(crate) fn labels(&self) -> impl Iterator<Item = String> {
        (0..self.headings.as_slice().len()).map(|at| self.label(at))
    }

    pub(crate) fn revision(&self) -> BodyRevision {
        self.note.revision
    }

    /// The words under the heading at `at`, with the sections in it.
    fn body(&self, at: usize) -> Range<usize> {
        let headings = self.headings.as_slice();
        let after = self.beside[at].after;
        let end = after.map_or(self.note.words.len(), |next| headings[next].lines.start);
        headings[at].lines.end..end
    }

    fn find(&self, scene: Option<&Scene>) -> Option<usize> {
        let scene = scene.filter(|scene| scene.session == self.session)?;
        let places = self.order.places.get(&scene.name)?;
        places.get(scene.occurrence?).copied()
    }

    /// The section that the one at `at` of `old` is now. `None` when it is gone or not sure.
    fn followed<'a>(
        &self,
        old: &Self,
        at: usize,
        steps: Option<impl Iterator<Item = &'a history::Change>>,
    ) -> Option<usize> {
        let (heading, twins) = (&old.headings.as_slice()[at], old.twins(at));
        if let Some(now) = self.order.places.get(&heading.key) {
            if let ([only], [_]) = (now.as_slice(), twins) {
                return Some(*only);
            }
            // A move or Undo can change the order of repeated headings.
            let mut same = now
                .iter()
                .filter(|now| self.section(**now) == old.section(at));
            if let (Some(moved), None) = (same.next(), same.next()) {
                return Some(*moved);
            }
        }
        // On a rename another heading can take the old name and place. The editor may keep the
        // first of two equal heading lines when its passage goes: play never moves to the other.
        let start = heading.lines.start;
        let mark = steps?.try_fold(start..start + 1, |mark, change| {
            let mark = change.covering(mark);
            (!mark.is_empty()).then_some(mark)
        })?;
        let now = self.headings.starting_at(mark.start)?;
        let taken = |twin: &usize| *twin != at && old.section(*twin) == self.section(now);
        (!twins.iter().any(taken)).then_some(now)
    }

    /// The section beside the one at `at`, on the same level and under the same heading.
    fn sibling(&self, at: usize, up: bool) -> Option<usize> {
        let headings = self.headings.as_slice();
        let same = |other: &usize| headings[*other].level == headings[at].level;
        let Beside { before, after } = self.beside[at];
        if up { before } else { after }.filter(same)
    }

    /// Where a step on the DM screen goes from the section at `at`, or why it goes nowhere.
    pub(crate) fn step(&self, at: usize, step: Step) -> Result<usize, &'static str> {
        let Beside { before, after } = self.beside[at];
        match step {
            Step::Previous => before.ok_or("This is the first section."),
            // The title of the note comes before its sections, so the way on is into it.
            Step::Next => {
                let headings = self.headings.as_slice();
                let into = at == 0 && headings[at].level == 1 && headings.len() > 1;
                let next = into.then_some(1).or(after);
                next.ok_or("This is the last section.")
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Change {
    Insert(Option<usize>),
    Move { from: usize, to: usize },
}

/// Whole sibling subtrees move together. Keep an unterminated final line at the end.
fn changed(headings: &sessions::Headings<'_>, how: Change) -> Option<(String, usize)> {
    let (mut words, list) = (headings.body().to_owned(), headings.as_slice());
    let start = match how {
        Change::Insert(at) => {
            let level = at.map_or(2, |at| list[at].level);
            let end = at.map_or(words.len(), |at| headings.section_end(at));
            let joined = end > 0 && !words[..end].ends_with('\n');
            let line = if joined { "\n" } else { "" };
            let marks = "#".repeat(level.into());
            words.insert_str(end, &format!("{line}{marks} New section\n\n"));
            end + line.len()
        }
        Change::Move { from, to } => {
            let (a, b) = (from.min(to), from.max(to));
            let (left, mid) = (list[a].lines.start, list[b].lines.start);
            let end = headings.section_end(b);
            let (first, second) = (&headings.body()[left..mid], &headings.body()[mid..end]);
            let ends = second.ends_with('\n');
            let swapped = match ends {
                true => format!("{second}{first}"),
                false => format!("{second}\n{}", first.strip_suffix('\n')?),
            };
            words.replace_range(left..end, &swapped);
            match a == from {
                true => left + second.len() + usize::from(!ends),
                false => left,
            }
        }
    };
    // A fence or a setext underline may absorb a heading at the join.
    let after = sessions::headings(&words);
    let wanted = list.len() + usize::from(matches!(how, Change::Insert(_)));
    (after.as_slice().len() == wanted && after.starting_at(start).is_some())
        .then_some((words, start))
}

/// The open note, while it still is what the outline was drawn from.
fn drawn_note(root: &SplatRoot, base: BodyRevision) -> Option<(Snapshot, SharedHeadings)> {
    let note = root.app.sessions.gv_note_headings();
    note.filter(|(note, _)| note.revision == base)
}

fn change(
    root: &mut SplatRoot,
    base: BodyRevision,
    how: Change,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let note = drawn_note(root, base);
    let Some(((_, headings), id)) = note.zip(root.app.sessions.gv_selected()) else {
        return;
    };
    cx.notify();
    let sessions = &mut root.app.sessions;
    let state = &mut root.pages.sessions.planner;
    let moved = changed(&headings, how).and_then(|(words, start)| {
        sessions.gv_note_own(words, start);
        let (note, headings) = sessions.gv_note_headings()?;
        Some((note, headings.starting_at(start)?, headings))
    });
    let Some((note, at, headings)) = moved else {
        let why = "Cannot move or insert the section here. Check the surrounding Markdown.";
        state.error = Some(why.to_owned());
        return;
    };
    state.chosen = Some(state.outline(id, &note).scene(at));
    state.outline.reset();
    root.pages.sessions.note.letters_first();
    let range = headings.as_slice()[at].text.clone();
    if let Some(editor) = super::note::page_editor(root) {
        editor.follow(&note, window, cx);
        editor.select(range, window, cx);
        editor.focus(window, cx);
    } else {
        root.app.sessions.gv_show_in_note(range.start);
    }
}

/// The outline and the Headings menu give an empty prompt the same spacing
/// as Ctrl+J. The first words add any missing line breaks.
pub(super) fn jump_to_heading(
    root: &mut SplatRoot,
    view: super::NoteView,
    base: BodyRevision,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let editor = super::note::handle(root, view);
    let Some(((note, headings), editor)) = drawn_note(root, base).zip(editor) else {
        return;
    };
    if view != super::NoteView::Panel
        && let Some(id) = root.app.sessions.gv_selected()
    {
        let state = &mut root.pages.sessions.planner;
        state.chosen = Some(state.outline(id, &note).scene(at));
        state.error = None;
    }
    root.app.sessions.gv_cancel_note_jump();
    editor.follow(&note, window, cx);
    let heading = &headings.as_slice()[at];
    let mut empty = sessions::empty_sections(&headings).into_iter();
    match empty.find(|range| range.start == heading.lines.start) {
        Some(empty) => {
            editor.open_line(sessions::fresh_line_at(&note.words, empty.end), window, cx);
        }
        None => editor.set_caret(heading.text.start, window, cx),
    }
    editor.focus(window, cx);
    cx.notify();
}

fn go(root: &mut SplatRoot, id: Uuid, show: bool, cx: &mut Context<SplatRoot>) {
    if root.app.page == crate::Page::Screen {
        let played = root.app.sessions.play_shown(id, &root.app.timeline);
        return started(root, id, played, cx);
    }
    let sessions = &mut root.app.sessions;
    if sessions.gv_selected() != Some(id) {
        return;
    }
    let starts = show || sessions.gv_explicit_play().is_none();
    if starts && !plays(root, id, cx) {
        return;
    }
    if show {
        // Show in play explicitly replaces even this session's last section.
        let state = &mut root.pages.sessions.planner;
        (state.live, state.preview) = (None, None);
    }
    enter_screen(root, id, cx);
}

/// The way to play from a message of the DM screen. None when play asks a question first: that one
/// stands at `Play session` in the bar.
pub(crate) fn play_here(
    app: &mut crate::Splat,
    id: Uuid,
    cx: &Context<SplatRoot>,
) -> Option<kit::Button> {
    let sessions = &mut app.sessions;
    let asks = sessions.play_question(id, &app.timeline);
    let play = kit::Button::quiet("play-here", "Play session").density(Density::Read);
    let play = play.blocked(sessions.resume_blocked(id));
    asks.is_none()
        .then(|| play.on_click(cx.listener(move |root, _, _, cx| go(root, id, false, cx))))
}

/// Play of the open session starts, or the page says why not.
fn plays(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) -> bool {
    let played = root.app.sessions.play_shown(id, &root.app.timeline);
    let plays = played.is_ok();
    if !plays {
        started(root, id, played, cx);
    }
    plays
}

/// A row that plays the session to come, for a menu that needs a session in play. There is none
/// when play has a question first.
pub(crate) fn play_item(root: &mut SplatRoot, cx: &Context<SplatRoot>) -> Option<kit::MenuItem> {
    let sessions = &mut root.app.sessions;
    let OnScreen::Next(id) = sessions.on_screen() else {
        return None;
    };
    if sessions.resume_blocked(id).is_some()
        || sessions.play_question(id, &root.app.timeline).is_some()
    {
        return None;
    }
    let words = format!("Play {}", sessions.added_to_name(Some(id))?);
    let item = kit::MenuItem::new(words).icon(icons::RUN);
    Some(item.on_click(cx.listener(move |root, _, _, cx| {
        if root.app.page == crate::Page::Screen {
            go(root, id, false, cx);
        } else if plays(root, id, cx) {
            enter_screen(root, id, cx);
        }
    })))
}

/// Play goes from another session to the open one.
pub(super) fn switch_play(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) {
    if plays(root, id, cx) {
        enter_screen(root, id, cx);
    }
}

/// Play started where the DM is. A refusal shows with the session that it names: on its page, or
/// in the Notes panel.
fn started(
    root: &mut SplatRoot,
    id: Uuid,
    played: Result<(), String>,
    cx: &mut Context<SplatRoot>,
) {
    cx.notify();
    match played {
        Ok(()) => {
            root.pages.sessions.planner.prep = Some(id);
            began(root, id);
        }
        Err(why) => {
            root.app.sessions.acts.refuse(why);
            if !root.app.sessions.notes_open {
                root.show_page(crate::Page::Sessions, cx);
            }
        }
    }
}

pub(super) fn enter_screen(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) {
    root.pages.sessions.planner.prep = Some(id);
    root.app.lookup.close();
    root.show_page(crate::Page::Screen, cx);
}

const PLAY_POPUP: &str = "play-question";
const RESUME: &str = "Resume session";

/// Play of the open session: start it, return to it or resume it. `End play` stands where the
/// session in play is open.
pub(super) fn play_controls(
    root: &mut SplatRoot,
    id: Uuid,
    words_only: bool,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    // Of these acts, the one that the DM came to do has the frame.
    let main = |words: &'static str| {
        let button = kit::Button::secondary("session-play", words).density(Density::Read);
        match words_only {
            true => button,
            false => button.icon(icons::RUN),
        }
    };
    let sessions = &mut root.app.sessions;
    let playing = sessions.gv_explicit_play();
    if let Some(offer) = sessions.resume_offer().filter(|offer| offer.session == id) {
        let offer = offer.clone();
        let blocked = sessions.resume_blocked(id);
        let resume = resume_button(main(RESUME).blocked(blocked), offer, true, cx);
        return vec![
            end_button("session-end-play", root, cx).into_any_element(),
            resume.into_any_element(),
        ];
    }
    let press = cx.listener(move |root, _: &gpui::ClickEvent, _, cx| go(root, id, false, cx));
    if playing.is_some() {
        let back = match words_only {
            true => main("Return").name("Return to play").hint("Return to play"),
            false => main("Return to play"),
        };
        let back = back.on_click(press).into_any_element();
        let end = playing == Some(id);
        let end = end.then(|| end_button("session-end-play", root, cx).into_any_element());
        return end.into_iter().chain([back]).collect();
    }
    let play = main("Play session").hint("Start play on the DM screen");
    let play = play.blocked(sessions.resume_blocked(id));
    let asks = root.app.sessions.play_question(id, &root.app.timeline);
    let Some(asks) = asks else {
        return vec![play.on_click(press).into_any_element()];
    };
    let question = question(root, id, asks, cx);
    vec![kit::MenuButton::popover(PLAY_POPUP, play, question).into_any_element()]
}

/// `Play session` starts at once, but for a session that was played and while the play of
/// another session waits.
fn question(
    root: &mut SplatRoot,
    id: Uuid,
    asks: PlayQuestion,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let close = |act: fn(&mut SplatRoot, Uuid, &mut Context<SplatRoot>)| {
        cx.listener(
            move |root: &mut SplatRoot, _: &gpui::ClickEvent, window, cx| {
                kit::menu::close_open_popup(window, cx);
                act(root, id, cx);
                cx.notify();
            },
        )
    };
    let (words, other, play) = match asks {
        PlayQuestion::Waits(offer) => {
            let (_, label) = last_played(root, &offer);
            let words = format!("“{label}” is still in play. Play this session instead?");
            let blocked = root.app.sessions.resume_blocked(offer.session);
            let other = kit::Button::secondary("play-question-resume", RESUME).blocked(blocked);
            let other = resume_button(other, offer, true, cx);
            (words, other, "Play this session")
        }
        PlayQuestion::PlayedOn(date) => {
            let words = format!("This session was played. Its date is {date}.");
            let new = kit::Button::secondary("play-question-new", "New session")
                .opens_form()
                .blocked(super::locked(root));
            let new = new.on_click(close(|root, _, _| start_new_session(root)));
            (words, new, "Play again")
        }
    };
    let play = kit::Button::primary("play-question-play", play)
        .density(Density::Read)
        .blocked(root.app.sessions.session_use_blocked(id));
    let play = play.on_click(close(|root, id, cx| go(root, id, false, cx)));
    let message = kit::Message::new(kit::Tone::Info, words)
        .action(other.density(Density::Read))
        .action(play);
    div().w(theme::FORM_WIDTH).max_w_full().p(S).child(message)
}

/// The number of sections, New section, and the arrows of the selected section.
fn outline_tools(model: &Outline, at: Option<usize>, cx: &Context<SplatRoot>) -> gpui::Div {
    let base = model.note.revision;
    let press = |how: Change| {
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            change(root, base, how, window, cx)
        })
    };
    let count = crate::design::count(model.headings.as_slice().len(), "section", "sections");
    let add = action("outline-add", "New section")
        .hint("Insert a new section after this one")
        .icon(icons::ADD)
        .on_click(press(Change::Insert(at)));
    let arrows = at.map(|from| {
        let arrows = [true, false].map(|up| {
            let (button, end) = match up {
                true => (
                    kit::IconButton::new("outline-up", icons::MOVE_UP, "Move section up"),
                    "This is the first section at this level.",
                ),
                false => (
                    kit::IconButton::new("outline-down", icons::MOVE_DOWN, "Move section down"),
                    "This is the last section at this level.",
                ),
            };
            match model.sibling(from, up) {
                Some(to) => button.on_click(press(Change::Move { from, to })),
                None => button.blocked(Some(end)),
            }
        });
        kit::h_flex().gap(XS).flex_none().children(arrows)
    });
    kit::wrapping_row()
        .gap(XS)
        .child(kit::secondary_text(count))
        .child(div().flex_1())
        .child(add)
        .children(arrows)
}

/// These edits use the caret in the draft, even when another heading is selected.
fn cursor_actions(base: BodyRevision, cx: &Context<SplatRoot>) -> gpui::Div {
    let insert = "Insert link";
    let link = action("outline-link", insert)
        .compact()
        .name(format!("{insert} at the cursor"))
        .hint("Link a note at the cursor or over selected words")
        .on_click(cx.listener(move |root, _, window, cx| {
            let note = drawn_note(root, base).and_then(|_| super::note::page_editor(root));
            if let Some(note) = note {
                let opened = note.pick_link(window, cx);
                let why = "Choose a place for the link in the note.";
                root.pages.sessions.planner.error = (!opened).then(|| why.to_owned());
                cx.notify();
            }
        }));
    let story = action("outline-story", "Make storyline…")
        .compact()
        .hint("Turn the unfinished scene at the cursor into a linked World note")
        .on_click(cx.listener(move |root, _, window, cx| {
            let mut open = || {
                let missing = sessions::StoryTask::NO_TASK;
                let editor = super::note::page_editor(root).ok_or(missing)?;
                let (note, headings) = drawn_note(root, base).ok_or(missing)?;
                let task = sessions::StoryTask::at(&headings, editor.caret(cx))?;
                let opened = editor.story_title(&note.words, task, window, cx);
                opened.then_some(()).ok_or(missing)
            };
            root.pages.sessions.planner.error = open().err().map(str::to_owned);
            cx.notify();
        }));
    kit::v_flex()
        .relative()
        .flex_none()
        .child(kit::results::keep_clear())
        .child(kit::group_heading("At the cursor", 0, true))
        .child(kit::button::flush_line([link, story]))
}

fn section_actions(
    root: &mut SplatRoot,
    model: &Outline,
    at: Option<usize>,
    show: bool,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    let id = model.session;
    let mut actions = Vec::new();
    if let Some((section, blocked)) = at.and_then(|at| section_pin(root, id, model, at)) {
        let pin = action("outline-pin", "Pin selected section")
            .icon(icons::PIN)
            .blocked(blocked);
        actions.push(pin.on_click(cx.listener(move |root, _, window, cx| {
            let kind = crate::screen::Kind::Section(section.clone());
            placement::open(root, kind, window, cx)
        })));
    }
    if show {
        let show = kit::Button::secondary("outline-show", "Show in play").density(Density::Read);
        actions.push(show.on_click(cx.listener(move |root, _, window, cx| {
            go(root, id, true, cx);
            super::super::screen::show_section(root, window, cx);
        })));
    }
    (!actions.is_empty()).then(|| {
        div()
            .relative()
            .flex_none()
            .child(kit::results::keep_clear())
            .child(kit::button::flush_line(actions))
    })
}

/// The section of a heading to pin, and why it cannot be pinned.
fn section_pin(
    root: &mut SplatRoot,
    session: Uuid,
    model: &Outline,
    at: usize,
) -> Option<(crate::screen::Section, Option<&'static str>)> {
    let active = root.app.campaigns.active_campaign()?;
    let note = root.app.sessions.gv_note_of(session)?;
    let path = crate::world::indexed_path(&active.path, &note.path);
    let section = crate::screen::Section {
        target: crate::screen::Target::Note(path),
        heading: model.headings.as_slice()[at].words.clone(),
    };
    let blocked = if root.app.screen.screen().is_err() {
        Some("Fix DM screen.json before pinning.")
    } else {
        let unique = model.twins(at).len() == 1;
        (!unique).then_some("Give this section a unique name before pinning.")
    };
    Some((section, blocked))
}

pub(super) fn outline(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let sessions = &mut root.app.sessions;
    let Some((note, id)) = sessions.gv_note_snapshot().zip(sessions.gv_selected()) else {
        return div().into_any_element();
    };
    let state = &mut root.pages.sessions.planner;
    let model = state.outline(id, &note);
    let at = model.find(state.chosen.as_ref());
    let error = state.error.clone();
    let playing = sessions.gv_explicit_play() == Some(id);
    let live = model.find(state.live.as_ref().filter(|_| playing));
    let from = sessions
        .gv_note_of(id)
        .and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let tools = outline_tools(&model, at, cx);
    let show = playing && at.is_some() && live != at;
    let actions = section_actions(root, &model, at, show, cx);

    let (acted, source, index) = (model.clone(), from.clone(), model.index.clone());
    let pinned = model.clone();
    let keys = kit::Keys::new(
        model.rows.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.sessions.planner.outline,
        move |_| index.clone(),
        move |root, row, window, cx| {
            let base = acted.note.revision;
            if drawn_note(root, base).is_none() {
                return false;
            }
            match &acted.rows[row] {
                Line::Heading(at) => {
                    jump_to_heading(root, super::NoteView::Page, base, *at, window, cx);
                }
                Line::Link(name) => {
                    let index = root.app.lookup.index();
                    let sessions = &mut root.app.sessions;
                    sessions.gv_open_link(index.as_deref(), name, source.as_ref());
                    cx.notify();
                }
            }
            true
        },
    )
    .start_at(at.and_then(|at| model.row_id(at)))
    .commands(move |root, row| {
        let row = pinned.index.row_of(row);
        let Some(&Line::Heading(at)) = row.and_then(|row| pinned.rows.get(row)) else {
            return Vec::new();
        };
        let pin = section_pin(root, id, &pinned, at);
        let pin = pin.map(|(section, blocked)| placement::section_command(section, blocked));
        pin.into_iter().collect()
    })
    .menus_on(|row| row.starts_with(HEADING_ROW));
    // Keep Pin near a short outline. A longer list scrolls above the actions.
    let rows_height = kit::KeyList::height_for_rows(Density::Read.row(), model.rows.len().max(1));
    let row_keys = keys.clone();
    let row = move |root: &mut SplatRoot,
                    row: usize,
                    index: Option<&crate::lookup::ContentIndex>,
                    window: &mut Window,
                    cx: &mut Context<SplatRoot>| {
        let (name, indent, heading, to) = match &model.rows[row] {
            Line::Heading(at) => {
                let level = model.headings.as_slice()[*at].level;
                let indent = TreeRow::Plain.inset(usize::from(level.saturating_sub(1)));
                (model.label(*at), indent, Some(*at), None)
            }
            Line::Link(name) => {
                let to = crate::lookup::card::Destination::from_note(index, name, from.as_ref());
                (name.clone(), L * 2., None, Some(to))
            }
        };
        let selected = heading.is_some() && heading == at;
        let color = [colors().text, colors().muted][usize::from(to.is_some())];
        let ty = if selected { Type::Strong } else { Type::Body };
        let is_live = heading.is_some() && heading == live;
        let words = kit::h_flex()
            .pl(indent)
            .gap(S)
            .min_w_0()
            .child(kit::text::one_line(ty, color, name.clone()).min_w_0())
            .children(is_live.then(|| kit::secondary_text("Live")));
        let list = &root.pages.sessions.planner.outline;
        kit::Row::new(("outline-row", row), name)
            .bind(&row_keys, row, cx.weak_entity())
            .height(Density::Read.row())
            .selected(selected)
            .object(to, list, Some(row), window)
            .child(words)
    };
    let rows = cx.processor(
        move |root: &mut SplatRoot, range: Range<usize>, window, cx| {
            let index = root.app.lookup.index();
            let rows = range.map(|at| row(root, at, index.as_deref(), window, cx));
            rows.collect::<Vec<_>>()
        },
    );
    let list = keys.fill("outline-scroll", "Session outline", root, rows, cx);
    kit::v_flex()
        .size_full()
        .child(cursor_actions(note.revision, cx))
        .child(kit::rule())
        .child(tools)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().max_h(rows_height).child(list))
        .children(actions)
        .children(error.map(|words| kit::Message::new(kit::Tone::Warning, words).small()))
        .into_any_element()
}

/// Follow the live heading before the window takes its UI-state snapshot, including
/// edits made in Prep. Reading a different draft never moves the live position.
pub(crate) fn follow_play(root: &mut SplatRoot) {
    let state = &mut root.pages.sessions.planner;
    let campaign = root.app.campaigns.active_id();
    if state.campaign != campaign {
        *state = State {
            campaign,
            ..State::default()
        };
    }
    let sessions = &mut root.app.sessions;
    let Some(id) = sessions.live_place().map(|place| place.session) else {
        return;
    };
    if state.live.as_ref().is_some_and(|live| live.session != id) {
        state.live = None;
    }
    if sessions.gv_selected() == Some(id)
        && let Some(note) = sessions.gv_shown_snapshot(id)
    {
        follow_section(root, &note, id);
    }
}

/// The outline of the note in play, with its section kept for a later visit.
fn follow_section(root: &mut SplatRoot, note: &Snapshot, id: Uuid) -> (Rc<Outline>, Option<usize>) {
    let model = root.pages.sessions.planner.outline(id, note);
    let live = root.pages.sessions.planner.shown_section(root, &model);
    let state = &mut root.pages.sessions.planner;
    state.live = live;
    state.preview = None;
    let at = model.find(state.live.as_ref());
    if let Some(at) = at {
        let section = Section {
            words: model.headings.as_slice()[at].words.clone(),
            repeated: model.twins(at).len() > 1,
        };
        root.app.sessions.keep_section(id, section);
    }
    (model, at)
}

/// The DM started play from the DM screen, so it starts at the section that the screen shows. The
/// place is saved here: a fight can close Splat before that screen draws again.
pub(crate) fn began(root: &mut SplatRoot, session: Uuid) {
    let (state, sessions) = (&mut root.pages.sessions.planner, &mut root.app.sessions);
    let look = state.preview.take_if(|look| look.session == session);
    state.live = look.or(state.live.take());
    if let Some(note) = sessions.gv_shown_snapshot(session) {
        follow_section(root, &note, session);
    }
}

fn resume(root: &mut SplatRoot, offer: &Resume, cx: &mut Context<SplatRoot>) {
    let played = root.app.sessions.resume_play(offer);
    let resumed = played.is_ok();
    started(root, offer.session, played, cx);
    if resumed && root.app.page != crate::Page::Screen {
        root.app.lookup.close();
    }
}

/// The words of an offer to resume, and the name of its session as it is now.
fn last_played(root: &mut SplatRoot, offer: &Resume) -> (String, String) {
    let name = root.app.sessions.gv_name_of(offer.session);
    let label = name.unwrap_or_else(|| offer.label.clone());
    // The title of the note is its first section. A heading can have no words.
    let section = offer
        .section
        .as_ref()
        .filter(|section| !section.words.is_empty() && section.words != label);
    let at = section.map(|section| format!(" at “{}”", section.words));
    let words = format!("Last played “{label}”{}.", at.unwrap_or_default());
    (words, label)
}

/// `opens` shows the DM screen, as `Play session` does. On the DM screen and in the Notes panel
/// the page stays.
fn resume_button(
    button: kit::Button,
    offer: Resume,
    opens: bool,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    button.on_click(cx.listener(move |root, _, window, cx| {
        kit::menu::close_open_popup(window, cx);
        resume(root, &offer, cx);
        let opens = opens && root.app.page != crate::Page::Screen;
        if opens && root.app.sessions.gv_explicit_play() == Some(offer.session) {
            enter_screen(root, offer.session, cx);
        }
    }))
}

fn end_button(id: &'static str, root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::Button {
    action(id, "End play")
        .hint("End play of the session and open its note")
        .blocked(root.app.sessions.play_lock())
        .on_click(cx.listener(|root, _, window, cx| end_play(root, window, cx)))
}

/// `Prep` and `End play` lead to the note of `meant`, or to the form that is open. Until the first
/// edit, Ctrl+Z takes back an act and not the words. Another note can stay open, while it waits for a
/// choice. It does not get the keyboard: the next letters are not for it.
fn to_note(
    root: &mut SplatRoot,
    meant: Option<Uuid>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.sessions.gv_selected() == meant {
        root.keyboard.opens_by_act();
        window.focus(&root.focus, cx);
    }
    root.show_page(crate::Page::Sessions, cx);
}

fn end_play(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let app = &mut root.app;
    let ended = app.sessions.in_play();
    if app.sessions.gv_end_play() {
        if let Some(ended) = ended {
            let index = app.lookup.index();
            app.sessions
                .offer_evening(ended, &app.timeline, index.as_deref());
        }
        if let Some(run) = app.encounters.run() {
            app.sessions.say_open_fight(&run.name);
        }
        to_note(root, ended, window, cx);
    }
}

/// The offer to go on with the session that was in play, in a place that would show its note.
pub(super) fn resume_message(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Message> {
    let offer = root.app.sessions.resume_offer()?.clone();
    let blocked = root.app.sessions.resume_blocked(offer.session);
    let (words, _) = last_played(root, &offer);
    let words = [Some(&*words), blocked.as_deref()].into_iter().flatten();
    let words = words.collect::<Vec<_>>().join(" ");
    let resume = kit::Button::secondary("resume-session", RESUME).blocked(blocked);
    let resume = resume_button(resume, offer, false, cx).density(Density::Read);
    let message = kit::Message::new(kit::Tone::Info, words).action(resume);
    Some(message.action(end_button("play-end", root, cx)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Previous,
    Next,
}

/// What the DM does with the section on the DM screen.
#[derive(Clone, Copy)]
pub(crate) enum SectionAct {
    Step(Step),
    /// A heading of the list, by its place in the note.
    Take(usize),
    /// The Session page, at the section. With no section it has the note, or what repairs it.
    Open,
}

/// Why the DM screen shows no section. A problem of the file needs the Session page.
pub(crate) enum LiveIssue {
    Note(&'static str),
    /// The section went, or its name is repeated. The note has others.
    Lost(Rc<Outline>),
}

impl LiveIssue {
    pub(crate) fn words(&self) -> &'static str {
        match self {
            Self::Note(words) => words,
            Self::Lost(_) => {
                "The last section is missing or its name is repeated. Choose a section."
            }
        }
    }
}

/// The section on the DM screen. The tile, its name, the keys and each act read this one answer.
fn live_at(root: &mut SplatRoot) -> Result<(Rc<Outline>, usize), LiveIssue> {
    let sessions = &mut root.app.sessions;
    let on = sessions.on_screen();
    let Some(id) = on.session() else {
        return Err(LiveIssue::Note(no_session(root)));
    };
    let open = sessions.gv_selected() == Some(id);
    let Some(note) = sessions.gv_shown_snapshot(id) else {
        return Err(LiveIssue::Note(match sessions.gv_note_of(id) {
            None => NO_NOTE,
            Some(_) => "The session note could not be opened",
        }));
    };
    let (model, at) = if on == OnScreen::Playing(id) && !open {
        follow_section(root, &note, id)
    } else {
        let model = root.pages.sessions.planner.outline(id, &note);
        let scene = root.pages.sessions.planner.shown_section(root, &model);
        let at = model.find(scene.as_ref());
        (model, at)
    };
    match at {
        Some(at) => Ok((model, at)),
        None if model.headings.as_slice().is_empty() => {
            Err(LiveIssue::Note("Add a section to the session note"))
        }
        None => Err(LiveIssue::Lost(model)),
    }
}

/// The name of the section on the DM screen.
pub(crate) fn section_name(root: &mut SplatRoot) -> Option<String> {
    let (model, at) = live_at(root).ok()?;
    Some(model.label(at))
}

/// The one way from the section on the DM screen to another one, or to its note. A refusal moves
/// nothing and says why. `list`: the words that the open list of the act was drawn from.
pub(crate) fn section_act(
    root: &mut SplatRoot,
    act: SectionAct,
    list: Option<BodyRevision>,
    cx: &mut Context<SplatRoot>,
) -> Result<(), &'static str> {
    let live = live_at(root);
    if let (Ok((model, _)) | Err(LiveIssue::Lost(model)), Some(drawn)) = (&live, list)
        && model.note.revision != drawn
    {
        return Err("The note changed. Open the list again.");
    }
    let (model, to) = match (live, act) {
        (Ok((model, at)), SectionAct::Open) => {
            let sessions = &mut root.app.sessions;
            sessions.gv_go_to_note(model.session)?;
            sessions.gv_write_under(model.body(at).start);
            root.show_page(crate::Page::Sessions, cx);
            return Ok(());
        }
        (Err(_), SectionAct::Open) => {
            show_session(root, cx);
            return Ok(());
        }
        (Ok((model, _)) | Err(LiveIssue::Lost(model)), SectionAct::Take(to)) => (model, to),
        (Ok((model, at)), SectionAct::Step(step)) => {
            let to = model.step(at, step)?;
            (model, to)
        }
        (Err(issue), _) => return Err(issue.words()),
    };
    let took = Some(model.scene(to));
    let playing = root.app.sessions.live_place().is_some();
    let state = &mut root.pages.sessions.planner;
    match playing {
        true => state.live = took,
        false => state.preview = took,
    }
    Ok(())
}

/// The reader keeps the whole source so Markdown references outside the section resolve.
pub(crate) struct LiveSection {
    pub(crate) outline: Rc<Outline>,
    pub(crate) at: usize,
    pub(crate) revision: BodyRevision,
    pub(crate) scene: Scene,
    pub(crate) words: Arc<str>,
    pub(crate) body: Range<usize>,
    pub(crate) reminder: Option<AnyElement>,
}

pub(crate) fn live_section(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Result<LiveSection, LiveIssue> {
    let (model, at) = live_at(root)?;
    let revision = model.note.revision;
    let note = root.app.sessions.gv_note_of(model.session);
    let from = note.and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let reminder = root.app.lookup.index().and_then(|index| {
        let (scene, words) = (model.scene(at), model.section(at));
        let reminders = &mut root.pages.world.scene;
        reminders.live(&index, revision, scene, from, words, cx)
    });
    Ok(LiveSection {
        revision,
        scene: model.scene(at),
        words: model.note.words.clone(),
        body: model.body(at),
        reminder,
        outline: model,
        at,
    })
}

/// The page width at which the bar has room for each of its acts.
const WIDE_BAR: Pixels = px(1000.);
/// Under this width, give the session name the space of the date and button icons.
const DATED_BAR: Pixels = px(640.);

/// The bar over the grid: the session that the DM screen shows, and how to start, resume or end
/// its play. It is one line in each state, so no tile moves when play starts: the names give way,
/// and a narrow bar has the lesser acts in its menu.
pub(crate) fn play_bar(
    root: &mut SplatRoot,
    on: OnScreen,
    page: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let compact = page < WIDE_BAR;
    let Some(id) = on.session() else {
        let words = kit::text::one_line(Type::Strong, colors().text, no_session(root));
        let actions = resume_part(root, on, window, cx).into_iter();
        let actions = actions
            .chain([new_session(root, cx).into_any_element()])
            .collect();
        let bar = kit::h_flex().min_h(Density::Read.control()).child(words);
        return play_line(bar.child(at_end(actions)), None, cx);
    };
    let playing = on == OnScreen::Playing(id);
    let sessions = &mut root.app.sessions;
    let date = sessions.gv_note_of(id).map(|note| note.date.clone());
    let mut label = sessions
        .gv_name_of(id)
        .unwrap_or_else(|| "Session".to_owned());
    if date.is_none() {
        label.push_str(" · Note missing");
    }
    let tight = page < DATED_BAR;
    let prep = action("play-prep", "Prep");
    let prep = if tight {
        prep.compact()
    } else {
        prep.icon(icons::HISTORY_BACK)
    };
    let prep = prep.on_click(cx.listener(move |root, _, window, cx| {
        let sessions = &mut root.app.sessions;
        let prep = root.pages.sessions.planner.prep.filter(|_| playing);
        let prep = prep.or((!playing).then_some(id));
        if let Some(prep) = prep.filter(|prep| sessions.gv_note_of(*prep).is_some()) {
            sessions.select(Some(prep));
            sessions.gv_show_notes();
        }
        let meant = prep.or(root.app.sessions.gv_selected());
        to_note(root, meant, window, cx);
    }));
    let mut bar = kit::button::flush_toolbar(prep).gap(if tight { XS } else { S });
    let words = kit::text::one_line(Type::Strong, colors().text, label);
    bar = bar.child(words.min_w_0());
    let mut actions = Vec::new();
    if !compact {
        actions.extend(resume_part(root, on, window, cx));
    }
    let mut blocked = None;
    if playing {
        if !root.app.sessions.notes_open && root.app.sessions.missing_play_note() {
            blocked = Some("Restore the note to write here.".to_owned());
        }
        let stop = root.app.sessions.recording().then(|| {
            kit::Button::secondary("play-stop", "Stop recording")
                .icon(icons::STOP_RECORDING)
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.stop_recording(&root.ctx)
                }))
        });
        actions.extend(stop.map(IntoElement::into_any_element));
        actions.push(end_button("play-end", root, cx).into_any_element());
    } else {
        let waits = root.app.sessions.resume_offer().is_some();
        let stage = root.app.sessions.stage(id, &root.app.timeline);
        let date = date.filter(|date| !date.is_empty());
        let stands = match (waits, stage, date) {
            (true, _, _) => Some("Last played".to_owned()),
            (false, Some(stage), Some(date)) if !tight => {
                Some(format!("{} · {date}", stage.word()))
            }
            (false, Some(stage), _) => Some(stage.word().to_owned()),
            (false, None, date) => date,
        };
        bar = bar.children(stands.map(|words| kit::secondary_text(words).flex_none()));
        blocked = root.app.sessions.resume_blocked(id);
        // The act that starts play is the last one.
        let mut controls = play_controls(root, id, tight, cx);
        let first = controls.len() - 1;
        actions.extend(controls.drain(if compact { first.. } else { 0.. }));
    }
    if compact || !playing {
        actions.extend(more_menu(root, on, compact, window, cx).map(IntoElement::into_any_element));
    }
    play_line(bar.child(at_end(actions)), blocked, cx)
}

pub(crate) fn no_session(root: &SplatRoot) -> &'static str {
    let sessions = &root.app.sessions;
    sessions.folder_read_warning().unwrap_or("No session yet")
}

pub(crate) const NO_NOTE: &str = "The session note is missing";

fn at_end(actions: Vec<AnyElement>) -> gpui::Div {
    kit::title::action_group(actions).gap(S).ml_auto()
}

/// Under the bar: why play cannot start, with the way to the page that repairs it.
fn play_line(bar: gpui::Div, blocked: Option<String>, cx: &Context<SplatRoot>) -> AnyElement {
    let blocked = blocked.map(|why| {
        let open = kit::Link::new("play-repair", "Open Session")
            .on_click(cx.listener(|root, _, _, cx| show_session(root, cx)));
        let line = kit::wrapping_row().gap_x(S);
        line.child(kit::secondary_text(why)).child(open.small())
    });
    kit::v_flex()
        .flex_none()
        .pb(S)
        .child(bar)
        .children(blocked)
        .child(kit::rule())
        .into_any_element()
}

/// The Session page, at the note of the session on the DM screen.
pub(crate) fn show_session(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    // While another note waits for a choice, that page has the choice.
    let _ = root.app.sessions.gv_go_to_shown();
    root.show_page(crate::Page::Sessions, cx);
}

fn new_session(root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::Button {
    let label = super::new_label(&root.app.sessions);
    kit::Button::secondary("screen-new-session", label)
        .opens_form()
        .icon(icons::ADD)
        .hint(kit::new_key::hint(label))
        .density(Density::Read)
        .blocked(super::locked(root))
        .on_click(kit::clicked(cx, start_new_session))
}

/// The form is on the Session page, and the way out of it comes back.
/// Only the key of the DM screen gets here while a note waits: the buttons are blocked.
pub(crate) fn start_new_session(root: &mut SplatRoot) {
    if let Err(why) = root.app.sessions.gv_start_new_session() {
        root.app.screen.acts.refuse(why);
    }
}

/// What the bar has no room for, or what the DM needs less.
fn more_menu(
    root: &mut SplatRoot,
    on: OnScreen,
    compact: bool,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<kit::MenuButton> {
    let mut items = Vec::new();
    if matches!(on, OnScreen::Next(_)) {
        let new = kit::MenuItem::new("New session…").blocked(super::locked(root));
        let new = new.icon(icons::ADD).key(kit::new_key::CHORD.words());
        items.push(new.on_click(kit::clicked(cx, start_new_session)));
    }
    let instead = root.app.sessions.gv_instead();
    if let Some((id, label)) =
        instead.and_then(|id| Some((id, root.app.sessions.distinct_name(id)?)))
    {
        let blocked = root.app.sessions.resume_blocked(id);
        let play = kit::MenuItem::new(format!("Play “{label}” instead")).blocked(blocked);
        items.push(play.on_click(cx.listener(move |root, _, _, cx| go(root, id, false, cx))));
    }
    let mut count = 0;
    if compact {
        if root.app.sessions.resume_offer().is_some() {
            let end = kit::MenuItem::new("End play").blocked(root.app.sessions.play_lock());
            items.push(end.on_click(cx.listener(|root, _, window, cx| end_play(root, window, cx))));
        }
        let mut fights = Paused::all(root, on);
        if kit::menu::is_open(&"play-more".into(), window, cx) {
            Paused::distinguish(root, on, &mut fights);
        }
        count = fights.len();
        for paused in fights {
            let words = paused.words();
            items.push(paused.item(words, cx));
        }
    }
    let menu = if count == 0 {
        kit::MenuButton::more("play-more", "play-more-button", "this session")
    } else {
        kit::MenuButton::more_labeled(
            "play-more",
            "play-more-button",
            "this session",
            format!("Paused {count}"),
        )
    };
    (!items.is_empty()).then(|| items.into_iter().fold(menu, kit::MenuButton::item))
}
