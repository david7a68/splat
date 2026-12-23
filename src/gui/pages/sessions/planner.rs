//! The outline and the live reader are views of the session draft. Only an explicit
//! play action changes the session that receives notes and events.
use super::plan::action;
use crate::gui::kit::list::TreeRow;
use crate::gui::kit::{RowIds, note_outline::HeadingOrder};
use crate::gui::{
    SplatRoot, icons, kit,
    theme::{self, Density, L, S, Type, XS, colors},
};
use crate::sessions::{
    self, HeadingKey, SharedHeadings,
    page::play::{PlayQuestion, Resume, Section},
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use splat_content_ui::note_editor::history::{self, BodyRevision, Snapshot};
use std::{ops::Range, rc::Rc, sync::Arc};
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
    prep: Option<Uuid>,
    outline: kit::KeyList,
    model: Option<Rc<Outline>>,
    pub(crate) notes_origin: Option<gpui::FocusHandle>,
    /// The session whose `Play session` on the DM screen has a question. Its page opens it.
    asks_to_play: Option<Uuid>,
    error: Option<String>,
}

impl State {
    fn outline(&mut self, session: Uuid, note: &Snapshot) -> Rc<Outline> {
        let old = self.model.take();
        if let Some(kept) = old
            .as_ref()
            .filter(|old| old.note.revision == note.revision)
        {
            self.model = old.clone();
            return kept.clone();
        }
        self.error = None;
        let model = Rc::new(Outline::new(session, note));
        let row = |of: &Outline, state: &Self| of.find(state.chosen.as_ref());
        let before = old.as_ref().and_then(|old| row(old, self));
        // The sections follow a rename through the editor's log.
        if let Some(old) = &old
            && let Some(steps) = history::path(note, old.note.revision, None)
        {
            for scene in [&mut self.chosen, &mut self.live].into_iter().flatten() {
                let Some(at) = old.find(Some(scene)) else {
                    continue;
                };
                match model.followed(old, at, steps.iter().map(|(change, _)| change)) {
                    Some(now) => *scene = model.scene(now),
                    None => scene.occurrence = None,
                }
            }
        }
        // The keys of the rows are places in this note.
        if old.is_some_and(|old| old.session != session) || before != row(&model, self) {
            self.outline.reset();
        }
        self.model.insert(model).clone()
    }
}

enum Line {
    Heading(usize),
    Link(String),
}

/// The outline belongs to the editor revision. Only visible links need a lookup.
struct Outline {
    session: Uuid,
    note: Snapshot,
    headings: SharedHeadings,
    order: HeadingOrder,
    rows: Vec<Line>,
    index: Rc<kit::RowIndex>,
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
        let keys = rows.iter().enumerate().map(|(row, line)| {
            Some(SharedString::from(match line {
                Line::Heading(at) => format!("heading-{at}"),
                Line::Link(_) => format!("link-{row}"),
            }))
        });
        Self {
            session,
            note: note.clone(),
            order: HeadingOrder::new(&headings),
            index: Rc::new(kit::RowIndex::new(keys)),
            headings,
            rows,
        }
    }

    fn section(&self, at: usize) -> &str {
        let start = self.headings.as_slice()[at].lines.start;
        self.note.words[start..self.headings.section_end(at)].trim_end()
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

    fn label(&self, at: usize) -> String {
        self.order.label(at, &self.headings.as_slice()[at])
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
        mut steps: impl Iterator<Item = &'a history::Change>,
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
        let mark = steps.try_fold(start..start + 1, |mark, change| {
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
        let level = headings[at].level;
        let beside = match up {
            true => (0..at).rev().find(|other| headings[*other].level <= level),
            false => self.headings.starting_at(self.headings.section_end(at)),
        };
        beside.filter(|other| headings[*other].level == level)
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
    let note = drawn_note(root, base).filter(|_| !root.app.sessions.gv_conflict());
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

/// The empty DM screen names a prepared session. Never follow a later change of destination.
pub(crate) fn play_prepared(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) {
    if root.app.sessions.gv_opens_with() != Some(id) {
        return;
    }
    let sessions = &mut root.app.sessions;
    if sessions.play_question(id, &root.app.timeline).is_some() {
        sessions.open(id);
        root.pages.sessions.planner.asks_to_play = Some(id);
    } else {
        sessions.select(Some(id));
        go(root, id, true, cx);
    }
    if root.app.sessions.gv_explicit_play() != Some(id) {
        root.show_page(crate::Page::Sessions, cx);
    }
}

fn go(root: &mut SplatRoot, id: Uuid, show: bool, cx: &mut Context<SplatRoot>) {
    let sessions = &mut root.app.sessions;
    if sessions.gv_selected() != Some(id) {
        return;
    }
    let starts = show || sessions.gv_explicit_play().is_none();
    if starts && !sessions.gv_start_play(id) {
        return;
    }
    if show {
        // Show in play explicitly replaces even this session's last section.
        root.pages.sessions.planner.live = None;
    }
    enter_screen(root, id, cx);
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
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<kit::title::Action> {
    let icon = |button: kit::Button| match words_only {
        true => button.compact(),
        false => button.icon(icons::RUN),
    };
    let sessions = &mut root.app.sessions;
    let playing = sessions.gv_explicit_play();
    if let Some(offer) = sessions.resume_offer().filter(|offer| offer.session == id) {
        let offer = offer.clone();
        let blocked = sessions.resume_blocked(id);
        let resume = action("session-play", RESUME).blocked(blocked);
        let resume = resume_button(resume, offer, true, cx);
        return vec![
            end_button("session-end-play", root, cx).into(),
            icon(resume).into(),
        ];
    }
    let locked = sessions.gv_locked();
    let locked = locked.then_some("Choose what to keep before playing.");
    let press = cx.listener(move |root, _: &gpui::ClickEvent, _, cx| go(root, id, false, cx));
    if playing.is_some() {
        let back = match words_only {
            true => action("session-play", "Return")
                .name("Return to play")
                .hint("Return to play"),
            false => action("session-play", "Return to play"),
        };
        let back = icon(back).blocked(locked).on_click(press).into();
        let end = playing == Some(id);
        let end = end.then(|| end_button("session-end-play", root, cx).into());
        return end.into_iter().chain([back]).collect();
    }
    let blocked = locked.or_else(|| sessions.play_blocked(Some(id)));
    let play = action("session-play", "Play session").hint("Start play on the DM screen");
    let play = icon(play).blocked(blocked);
    let asks = root.app.sessions.play_question(id, &root.app.timeline);
    let opens = root.pages.sessions.planner.asks_to_play.take() == Some(id);
    let Some(asks) = asks else {
        return vec![play.on_click(press).into()];
    };
    if opens && blocked.is_none() {
        kit::menu::open_popup(PLAY_POPUP, window, cx);
    }
    let question = question(root, id, asks, cx);
    vec![kit::MenuButton::popover(PLAY_POPUP, play, question).into()]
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
            let new = kit::Button::secondary("play-question-new", "New session").opens_form();
            let new = new.on_click(close(|root, _, _| root.app.sessions.gv_start_new_session()));
            (words, new, "Play again")
        }
    };
    let play = kit::Button::primary("play-question-play", play).density(Density::Read);
    let play = play.on_click(close(|root, id, cx| go(root, id, false, cx)));
    let message = kit::Message::new(kit::Tone::Info, words)
        .action(other.density(Density::Read))
        .action(play);
    div().w(theme::FORM_WIDTH).max_w_full().p(S).child(message)
}

/// The number of sections, New section, and the arrows of the section at the cursor.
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

/// What the outline can do at the cursor and with the chosen section.
fn outline_actions(
    root: &mut SplatRoot,
    model: &Outline,
    at: Option<usize>,
    show: bool,
    cx: &Context<SplatRoot>,
) -> Vec<kit::Button> {
    let (id, base) = (model.session, model.note.revision);
    let link = action("outline-link", "Link")
        .name("Link a note at the cursor")
        .hint("Link a note at the cursor or over selected words")
        .icon(icons::LINK)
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
    let mut actions = vec![link, story];
    if let Some(at) = at
        && let Some(active) = root.app.campaigns.active_campaign()
        && let Some(note) = root.app.sessions.gv_note_of(id)
    {
        let path = crate::world::indexed_path(&active.path, &note.path);
        let name = model.headings.as_slice()[at].words.clone();
        let blocked = if root.app.screen.screen().is_err() {
            Some("Fix DM screen.json before pinning.")
        } else {
            let unique = model.twins(at).len() == 1;
            (!unique).then_some("Give this section a unique name before pinning.")
        };
        let pin = action("outline-pin", "Pin")
            .icon(icons::PIN)
            .blocked(blocked);
        actions.push(pin.on_click(cx.listener(move |root, _, window, cx| {
            let section = crate::screen::Section {
                target: crate::screen::Target::Note(path.clone()),
                heading: name.clone(),
            };
            let kind = crate::screen::Kind::Section(section);
            super::super::screen::placement::open(root, kind, window, cx)
        })));
    }
    if show {
        let show = kit::Button::secondary("outline-show", "Show in play").density(Density::Read);
        actions.push(show.on_click(cx.listener(move |root, _, _, cx| go(root, id, true, cx))));
    }
    actions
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
    let actions = outline_actions(root, &model, at, show, cx);

    let (acted, source, index) = (model.clone(), from.clone(), model.index.clone());
    let keys = kit::Keys::new(
        model.rows.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.sessions.planner.outline,
        move |root, row, window, cx| {
            let base = acted.note.revision;
            if drawn_note(root, base).is_none() {
                return false;
            }
            match &acted.rows[row] {
                Line::Heading(at) => {
                    if !root.pages.lookup.keep_open {
                        root.app.lookup.close();
                    }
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
    .indexed(move |_| index.clone());
    if keys.active(root).is_none()
        && let Some(at) = at
        && let Some(row) = model.index.row_of(&format!("heading-{at}"))
    {
        keys.set_active(root, row);
    }
    // Keep Link and the other actions near a short outline. A longer one
    // scrolls in the room left above the actions.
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
        let color = [colors().text, colors().accent][usize::from(to.is_some())];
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
        .child(tools)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().max_h(rows_height).child(list))
        .child(div().pl(L).child(kit::button::line(actions)))
        .children(error.map(|words| kit::Message::new(kit::Tone::Warning, words).small()))
        .into_any_element()
}

/// Follow the live heading before the window takes its UI-state snapshot, including
/// edits made in Prep. Reading a different draft never moves the live position.
pub(super) fn follow_play(root: &mut SplatRoot) {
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
        && let Some(note) = sessions.gv_played_snapshot(id)
    {
        follow_section(state, sessions, &note, id);
    }
}

/// The outline of the note in play, with its section kept for a later visit.
fn follow_section(
    state: &mut State,
    sessions: &mut sessions::page::Sessions,
    note: &Snapshot,
    id: Uuid,
) -> (Rc<Outline>, Option<usize>) {
    let model = state.outline(id, note);
    if state.live.as_ref().is_none_or(|live| live.session != id)
        && !model.headings.as_slice().is_empty()
    {
        let place = sessions.live_place();
        let section = place.and_then(|place| place.section.as_ref());
        let chosen = || model.scene(model.find(state.chosen.as_ref()).unwrap_or(0));
        state.live = Some(section.map_or_else(chosen, |section| model.resumed_scene(section)));
    }
    let at = model.find(state.live.as_ref());
    if let Some(at) = at {
        let section = Section {
            words: model.headings.as_slice()[at].words.clone(),
            repeated: model.twins(at).len() > 1,
        };
        sessions.keep_section(id, section);
    }
    (model, at)
}

fn resume(root: &mut SplatRoot, offer: &Resume, cx: &mut Context<SplatRoot>) {
    cx.notify();
    let sessions = &mut root.app.sessions;
    if let Err(why) = sessions.resume_play(offer) {
        sessions.acts.refuse(why);
        // The Session page and the Notes panel show the reason.
        if !sessions.notes_open {
            root.show_page(crate::Page::Sessions, cx);
        }
        return;
    }
    let state = &mut root.pages.sessions.planner;
    let section = offer.section.as_ref().zip(sessions.gv_note_snapshot());
    state.live =
        section.map(|(section, note)| state.outline(offer.session, &note).resumed_scene(section));
    state.prep = Some(offer.session);
    root.app.lookup.close();
}

/// The words of an offer to resume, and the name of its session as it is now.
fn last_played(root: &mut SplatRoot, offer: &Resume) -> (String, String) {
    let note = root.app.sessions.gv_note_of(offer.session);
    let label = note.map_or_else(|| offer.label.clone(), sessions::Note::label);
    // The title of the note is its first section.
    let section = offer
        .section
        .as_ref()
        .filter(|section| section.words != label);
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
        if opens && root.app.sessions.gv_explicit_play() == Some(offer.session) {
            enter_screen(root, offer.session, cx);
        }
    }))
}

fn end_button(id: &'static str, root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::Button {
    action(id, "End play")
        .hint("End play of the session and open its note")
        .blocked(root.app.sessions.play_lock())
        .on_click(cx.listener(|root, _, _, cx| {
            if root.app.sessions.gv_end_play() {
                root.show_page(crate::Page::Sessions, cx);
            }
        }))
}

/// The offer to go on with the session that was in play: its words, the reason that it must
/// wait, and its buttons. `main`: it is the main act of the page.
pub(crate) fn resume_offer(
    root: &mut SplatRoot,
    main: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<(String, Option<&'static str>, [kit::Button; 2])> {
    let offer = root.app.sessions.resume_offer()?.clone();
    let blocked = root.app.sessions.resume_blocked(offer.session);
    let (words, _) = last_played(root, &offer);
    let resume = kit::Button::primary_when(main, "resume-session", RESUME).blocked(blocked);
    let resume = resume_button(resume, offer, false, cx);
    let density = if main { Density::Scan } else { Density::Read };
    let buttons = [resume, end_button("play-end", root, cx)];
    Some((
        words,
        blocked,
        buttons.map(|button| button.density(density)),
    ))
}

/// The offer in a place that would show the note.
pub(super) fn resume_message(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Message> {
    let (words, blocked, buttons) = resume_offer(root, false, cx)?;
    let words = [Some(&*words), blocked].into_iter().flatten();
    let words = words.collect::<Vec<_>>().join(" ");
    let message = kit::Message::new(kit::Tone::Info, words);
    Some(buttons.into_iter().fold(message, kit::Message::action))
}

fn resume_prompt(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let (words, blocked, buttons) = resume_offer(root, false, cx)?;
    let prompt = kit::h_flex()
        .gap(S)
        .child(kit::text::one_line(Type::Body, colors().text, words).min_w_0())
        .children(buttons);
    Some(play_line(prompt, blocked))
}

/// The offer and the active play controls share one line above the grid.
fn play_line(bar: gpui::Div, blocked: Option<&'static str>) -> AnyElement {
    kit::v_flex()
        .flex_none()
        .pb(S)
        .child(bar)
        .children(blocked.map(kit::secondary_text))
        .child(kit::rule())
        .into_any_element()
}

/// The play bar owns the selection. File problems need the Session page.
pub(crate) enum LiveIssue {
    NoSession,
    Note(&'static str),
    Choice(&'static str),
}

/// The menu and every Current section tab read the same live choice. A suspended
/// or conflicted draft must never stand in for the session in play.
fn live_outline(root: &mut SplatRoot) -> Result<(Rc<Outline>, Option<usize>), LiveIssue> {
    let sessions = &mut root.app.sessions;
    let Some(id) = sessions.gv_explicit_play() else {
        return Err(if sessions.live_place().is_some() {
            LiveIssue::Note("The session note is missing")
        } else if sessions.resume_offer().is_some() {
            LiveIssue::Choice("Choose Resume session in the play bar")
        } else {
            LiveIssue::NoSession
        });
    };
    let open = sessions.gv_selected() == Some(id);
    let Some(note) = sessions.gv_played_snapshot(id) else {
        return Err(LiveIssue::Note(match open && sessions.gv_conflict() {
            true => "The session note changed on disk",
            false => "The session note could not be opened",
        }));
    };
    let state = &mut root.pages.sessions.planner;
    if !open {
        return Ok(follow_section(state, sessions, &note, id));
    }
    let model = state.outline(id, &note);
    let at = model.find(state.live.as_ref());
    Ok((model, at))
}

pub(crate) fn has_current_section(root: &mut SplatRoot) -> bool {
    matches!(live_outline(root), Ok((_, Some(_))))
}

/// The reader keeps the whole source so Markdown references outside the section resolve.
pub(crate) struct LiveSection {
    pub(crate) label: String,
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
    let (model, at) = live_outline(root)?;
    let at = at.ok_or(match model.headings.as_slice().is_empty() {
        true => LiveIssue::Note("Add a section to the session note"),
        false => LiveIssue::Choice("Choose a section in the play bar"),
    })?;
    let revision = model.note.revision;
    let note = root.app.sessions.gv_note_of(model.session);
    let from = note.and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let reminder = root.app.lookup.index().and_then(|index| {
        let (scene, words) = (model.scene(at), model.section(at));
        let reminders = &mut root.pages.world.scene;
        reminders.live(&index, revision, scene, from, words, cx)
    });
    Ok(LiveSection {
        label: model.label(at),
        revision,
        scene: model.scene(at),
        words: model.note.words.clone(),
        body: model.headings.as_slice()[at].lines.end..model.headings.section_end(at),
        reminder,
    })
}

/// The menu of the sections, which moves play to the one that the DM takes.
fn section_menu(
    model: Rc<Outline>,
    at: Option<usize>,
    (title, label): (String, &str),
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let trigger = kit::Button::secondary("play-current", title)
        .icon(icons::DOWN)
        .hint(format!("Choose a section in {label}"))
        .density(Density::Read)
        .fit();
    let host = cx.weak_entity();
    kit::MenuButton::new("play-scenes", trigger).items_when_open(move || {
        let take = |to: usize| {
            let (host, model) = (host.clone(), model.clone());
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let taken = host.update(cx, |root, cx| {
                    let now = root.app.sessions.gv_played_snapshot(model.session);
                    if now.is_some_and(|now| now.revision == model.note.revision) {
                        root.pages.sessions.planner.live = Some(model.scene(to));
                        cx.notify();
                    }
                });
                taken.ok();
            }
        };
        let sections = 0..model.headings.as_slice().len();
        let item = |to| {
            kit::MenuItem::keyed(format!("live-{to}"), model.label(to))
                .checked(at == Some(to))
                .on_click(take(to))
        };
        sections.map(item).collect()
    })
}

pub(crate) fn play_bar(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let Some(place) = root.app.sessions.live_place().cloned() else {
        return resume_prompt(root, cx);
    };
    let missing = || format!("{} · Note missing", place.label);
    let note = root.app.sessions.gv_note_of(place.session);
    let label = note.map_or_else(missing, sessions::Note::label);
    let prep = action("play-prep", "Prep")
        .icon(icons::HISTORY_BACK)
        .on_click(cx.listener(|root, _, _, cx| {
            let sessions = &mut root.app.sessions;
            let prep = root.pages.sessions.planner.prep;
            if let Some(prep) = prep.filter(|prep| sessions.gv_note_of(*prep).is_some()) {
                sessions.select(Some(prep));
            }
            root.show_page(crate::Page::Sessions, cx);
        }));
    let mut bar = kit::button::inset_toolbar(prep).flex_wrap();
    let current = live_outline(root).ok();
    let title = current
        .as_ref()
        .and_then(|(model, at)| Some(model.label((*at)?)));
    if title.as_deref() != Some(label.as_str()) {
        let words = kit::text::one_line(Type::Strong, colors().text, label.clone());
        bar = bar.child(words.max_w(theme::LIST_MEASURE));
    }
    if let Some((model, at)) = current {
        if root.pages.sessions.planner.live.is_some() && at.is_none() {
            let why = "The last section is missing or its name is repeated.";
            bar = bar.child(kit::secondary_text(why));
        }
        if !model.headings.as_slice().is_empty() {
            let title = title.unwrap_or_else(|| "Choose section".to_owned());
            let menu = section_menu(model, at, (title, &label), cx);
            bar = bar.child(div().max_w(theme::LIST_MEASURE).child(menu));
        }
    }
    let notes = action("play-notes", "Notes")
        .key("Ctrl+J")
        .selected(root.app.sessions.notes_open)
        .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx)));
    let resume = super::super::screen::resume_button(root, false, cx);
    let resume = resume.map(|button| button.density(Density::Read));
    let stop = root.app.sessions.recording().then(|| {
        kit::Button::secondary("play-stop", "Stop recording")
            .icon(icons::STOP_RECORDING)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.stop_recording(&root.ctx)
            }))
    });
    // End play stays with the other live controls when a long section warning wraps.
    let end = end_button("play-end", root, cx);
    let actions = [Some(notes), resume, stop, Some(end)];
    let actions = kit::button::inline_line(actions.into_iter().flatten())
        .ml_auto()
        .max_w_full()
        .justify_end();
    Some(play_line(bar.child(actions), None))
}
