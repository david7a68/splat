//! The outline and the live reader are views of the session draft. Only an explicit
//! play action changes the session that receives notes and events.
use crate::gui::kit::RowIds;
use crate::gui::kit::list::TreeRow;
use crate::gui::{
    SplatRoot, icons, kit,
    theme::{self, Density, L, S, Type, XS, colors},
};
use crate::sessions::{
    self, HeadingKey, Headings, SharedHeadings,
    page::play::{Resume, Section},
};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use std::{collections::HashMap, rc::Rc, sync::Arc};
use uuid::Uuid;

#[derive(Clone, PartialEq)]
pub(crate) struct Scene {
    pub(crate) session: Uuid,
    name: HeadingKey,
    /// None holds the old name for the DM to resolve. Never infer its former ordinal.
    occurrence: Option<usize>,
}

#[derive(Default)]
pub(crate) struct State {
    campaign: Option<Uuid>,
    chosen: Option<Scene>,
    live: Option<Scene>,
    prep: Option<Uuid>,
    outline: kit::KeyList,
    model: Option<Rc<Outline>>,
    pub(crate) notes_origin: Option<gpui::FocusHandle>,
    error: Option<String>,
}

impl State {
    fn outline(&mut self, id: Uuid, s: &Snapshot) -> Rc<Outline> {
        if self.model.as_ref().is_none_or(|m| m.revision != s.revision) {
            self.error = None;
            let model = Outline::new(id, s);
            let before = self
                .model
                .as_ref()
                .and_then(|old| old.find(self.chosen.as_ref()));
            // Follow a rename through the editor's log. A deleted heading has no
            // place to follow. Moving a section keeps its name and subtree.
            if let Some(old) = &self.model
                && let Some(steps) = s.since(old.revision)
            {
                for scene in [&mut self.chosen, &mut self.live] {
                    let Some(at) = old.find(scene.as_ref()) else {
                        continue;
                    };
                    let heading = &old.headings.as_slice()[at];
                    if let Some(matches) = model.order.places.get(&heading.key) {
                        if matches.len() == 1 && old.order.places[&heading.key].len() == 1 {
                            continue;
                        }
                        // A move or Undo can change the order of repeated headings.
                        let before = old.section(at);
                        let mut kept = matches
                            .iter()
                            .copied()
                            .filter(|&i| model.section(i) == before);
                        if let Some(moved) = kept.next()
                            && kept.next().is_none()
                        {
                            *scene = Some(model.scene(moved));
                            continue;
                        }
                    }
                    // On a rename another heading can take the old name and position.
                    // Follow the original heading mark before falling back to its ordinal.
                    let start = heading.lines.start;
                    let mut mark = start..start + 1;
                    for change in steps.iter().flat_map(|step| step.changes.iter()) {
                        mark = change.covering(mark);
                    }
                    if !mark.is_empty()
                        && let Some(at) = model.headings.starting_at(mark.start)
                    {
                        *scene = Some(model.scene(at));
                    }
                }
            }
            // Position keys belong to this note. Undo can also move a heading
            // without going through the outline buttons.
            if self.model.as_ref().is_some_and(|old| old.session != id)
                || before != model.find(self.chosen.as_ref())
            {
                self.outline.reset();
            }
            self.model = Some(Rc::new(model));
        }
        self.model.as_ref().unwrap().clone()
    }
}

enum Line {
    Heading(usize),
    Link(String),
}

/// The outline and both heading menus number the same names in note order.
pub(super) struct HeadingOrder {
    places: HashMap<HeadingKey, Vec<usize>>,
    occurrences: Vec<usize>,
}

impl HeadingOrder {
    pub(super) fn new(headings: &Headings<'_>) -> Self {
        let mut places = HashMap::<HeadingKey, Vec<usize>>::new();
        let mut occurrences = Vec::with_capacity(headings.as_slice().len());
        for (at, heading) in headings.iter().enumerate() {
            let same = places.entry(heading.key.clone()).or_default();
            occurrences.push(same.len());
            same.push(at);
        }
        Self {
            places,
            occurrences,
        }
    }

    pub(super) fn label(&self, at: usize, heading: &sessions::Heading) -> String {
        let count = self.places[&heading.key].len();
        if count == 1 {
            return heading.words.clone();
        }
        format!(
            "{} · {} of {count}",
            heading.words,
            self.occurrences[at] + 1
        )
    }
}

/// The outline belongs to the editor revision. Only visible links need a lookup.
struct Outline {
    session: Uuid,
    revision: BodyRevision,
    rows: Vec<Line>,
    index: Rc<kit::RowIndex>,
    order: HeadingOrder,
    earlier: Vec<Option<usize>>,
    words: Arc<str>,
    headings: SharedHeadings,
}
impl Outline {
    fn new(session: Uuid, s: &Snapshot) -> Self {
        let h = s.headings();
        let mut rows = Vec::new();
        let mut earlier = Vec::with_capacity(h.as_slice().len());
        let mut stack: Vec<usize> = Vec::new();
        let mut links = crate::world::visible_links(&s.words)
            .filter(|(_, _, name)| !name.starts_with("Timeline#"))
            .peekable();
        for (at, item) in h.as_slice().iter().enumerate() {
            while let Some((_, _, name)) = links.next_if(|(start, _, _)| *start < item.lines.start)
            {
                rows.push(Line::Link(name));
            }
            // Only the latest heading at each enclosing level can be a sibling.
            while stack
                .last()
                .is_some_and(|&i| h.as_slice()[i].level > item.level)
            {
                stack.pop();
            }
            earlier.push(stack.pop_if(|i| h.as_slice()[*i].level == item.level));
            stack.push(at);
            rows.push(Line::Heading(at));
        }
        rows.extend(links.map(|(_, _, name)| Line::Link(name)));
        let index = Rc::new(kit::RowIndex::new(rows.iter().enumerate().map(
            |(i, line)| {
                Some(match line {
                    Line::Heading(j) => format!("heading-{j}").into(),
                    Line::Link(_) => format!("link-{i}").into(),
                })
            },
        )));
        Self {
            session,
            revision: s.revision,
            rows,
            index,
            order: HeadingOrder::new(&h),
            earlier,
            words: s.words.clone(),
            headings: h,
        }
    }
    fn section(&self, i: usize) -> &str {
        self.words[self.headings.as_slice()[i].lines.start..self.headings.section_end(i)].trim_end()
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
        let unique = !section.repeated
            && self
                .order
                .places
                .get(&name)
                .is_some_and(|places| places.len() == 1);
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
        let scene = scene.filter(|s| s.session == self.session)?;
        self.order
            .places
            .get(&scene.name)?
            .get(scene.occurrence?)
            .copied()
    }
}

#[derive(Clone, Copy)]
enum Change {
    Insert(Option<usize>),
    Move { from: usize, to: usize },
}

/// Whole sibling subtrees move together. Keep an unterminated final line at the end.
fn changed(s: &Snapshot, how: Change) -> Option<(String, usize)> {
    let mut words = s.words.to_string();
    let h = s.headings();
    let headings = h.as_slice();
    let start = match how {
        Change::Insert(at) => {
            let level = at.map_or(2, |at| headings[at].level);
            let end = at.map_or(words.len(), |at| h.section_end(at));
            let break_line = if end > 0 && !words[..end].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            let marks = "#".repeat(level.into());
            words.insert_str(end, &format!("{break_line}{marks} New section\n\n"));
            end + break_line.len()
        }
        Change::Move { from, to } => {
            let (a, b) = (from.min(to), from.max(to));
            let (left, mid, end) = (
                headings[a].lines.start,
                headings[b].lines.start,
                h.section_end(b),
            );
            let first = &s.words[left..mid];
            let second = &s.words[mid..end];
            let replacement = if second.ends_with('\n') {
                format!("{second}{first}")
            } else {
                format!("{second}\n{}", first.strip_suffix('\n')?)
            };
            words.replace_range(left..end, &replacement);
            if a == from {
                left + second.len() + usize::from(!second.ends_with('\n'))
            } else {
                left
            }
        }
    };
    // A fence or a setext underline may absorb a heading at the join.
    let after = sessions::headings(&words);
    let wanted = headings.len() + usize::from(matches!(how, Change::Insert(_)));
    (after.as_slice().len() == wanted && after.starting_at(start).is_some())
        .then_some((words, start))
}

fn change(
    root: &mut SplatRoot,
    base: BodyRevision,
    how: Change,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(s) = root.app.sessions.gv_note_snapshot() else {
        return;
    };
    let Some(id) = root.app.sessions.gv_selected() else {
        return;
    };
    if s.revision != base || root.app.sessions.gv_conflict() {
        return;
    }
    let state = &mut root.pages.sessions.planner;
    let Some((words, start)) = changed(&s, how) else {
        state.error =
            Some("Cannot move or insert the section here. Check the surrounding Markdown.".into());
        cx.notify();
        return;
    };
    let sessions = &mut root.app.sessions;
    sessions.gv_note_own(words, start);
    let (s, h) = sessions.gv_note_headings().unwrap();
    let at = h.starting_at(start).unwrap();
    let model = state.outline(id, &s);
    state.chosen = Some(model.scene(at));
    state.outline.reset();
    state.error = None;
    let range = h.as_slice()[at].text.clone();
    if let Some(editor) = super::note::page_editor(root) {
        editor.follow(&s, window, cx);
        editor.select(range, window, cx);
        editor.focus(window, cx);
    } else {
        root.app.sessions.gv_show_in_note(range.start);
    }
    cx.notify();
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
    let Some((s, headings)) = root.app.sessions.gv_note_headings() else {
        return;
    };
    if s.revision != base {
        return;
    }
    let Some(editor) = super::note::handle(root, view) else {
        return;
    };
    if view != super::NoteView::Panel
        && let Some(id) = root.app.sessions.gv_selected()
    {
        let state = &mut root.pages.sessions.planner;
        state.chosen = Some(state.outline(id, &s).scene(at));
        state.error = None;
    }
    root.app.sessions.gv_cancel_note_jump();
    editor.follow(&s, window, cx);
    let heading = &headings.as_slice()[at];
    if let Some(empty) = sessions::empty_sections(&headings)
        .into_iter()
        .find(|range| range.start == heading.lines.start)
    {
        editor.open_line(sessions::fresh_line_at(&s.words, empty.end), window, cx);
    } else {
        editor.set_caret(heading.text.start, window, cx);
    }
    editor.focus(window, cx);
    cx.notify();
}

fn choose(
    root: &mut SplatRoot,
    model: &Outline,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !root.pages.lookup.keep_open {
        root.app.lookup.close();
    }
    jump_to_heading(root, super::NoteView::Page, model.revision, at, window, cx);
}

/// The empty DM screen names a prepared session. Never follow a later change of destination.
pub(crate) fn play_prepared(root: &mut SplatRoot, id: Uuid, cx: &mut Context<SplatRoot>) {
    if root.app.sessions.gv_list_playing() != Some(id) {
        return;
    }
    root.app.sessions.select(Some(id));
    go(root, id, true, cx);
    if root.app.sessions.gv_explicit_play() != Some(id) {
        root.show_page(crate::Page::Sessions, cx);
    }
}

fn go(root: &mut SplatRoot, id: Uuid, show: bool, cx: &mut Context<SplatRoot>) {
    if root.app.sessions.gv_selected() != Some(id) {
        return;
    }
    let target = root.app.sessions.gv_explicit_play();
    if (show || target.is_none()) && !root.app.sessions.gv_start_play(id) {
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

pub(super) fn play_action(returning: bool, words_only: bool) -> kit::Button {
    let button = if words_only && returning {
        kit::Button::quiet("session-play", "Return")
            .name("Return to play")
            .hint("Return to play")
    } else if returning {
        kit::Button::quiet("session-play", "Return to play")
    } else {
        kit::Button::quiet("session-play", "Play session").hint("Start play on the DM screen")
    };
    let button = if words_only {
        button
    } else {
        button.icon(icons::RUN)
    };
    button.density(Density::Read)
}

pub(super) fn play_button(
    root: &mut SplatRoot,
    id: Uuid,
    words_only: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    let sessions = &mut root.app.sessions;
    let returning = sessions.gv_explicit_play().is_some();
    play_action(returning, words_only)
        .blocked(if sessions.gv_locked() {
            Some("Choose what to keep before playing.")
        } else if returning {
            None
        } else {
            sessions.play_blocked(Some(id))
        })
        .on_click(cx.listener(move |root, _, _, cx| go(root, id, false, cx)))
}

pub(super) fn outline(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let Some((s, h)) = root.app.sessions.gv_note_headings() else {
        return div().into_any_element();
    };
    let Some(id) = root.app.sessions.gv_selected() else {
        return div().into_any_element();
    };
    let base = s.revision;
    let state = &mut root.pages.sessions.planner;
    let model = state.outline(id, &s);
    let at = model.find(state.chosen.as_ref());
    let playing = root.app.sessions.gv_explicit_play() == Some(id);
    let live = model.find(state.live.as_ref().filter(|_| playing));
    let mut tools = kit::wrapping_row()
        .gap(XS)
        .child(kit::secondary_text(crate::design::count(
            h.as_slice().len(),
            "section",
            "sections",
        )))
        .child(div().flex_1())
        .child(
            kit::Button::quiet("outline-add", "New section")
                .hint("Insert a new section after this one")
                .icon(icons::ADD)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, window, cx| {
                    change(root, base, Change::Insert(at), window, cx)
                })),
        );
    if let Some(at) = at {
        let later = h
            .starting_at(h.section_end(at))
            .filter(|&i| model.earlier[i] == Some(at));
        let mut arrows = kit::h_flex().gap(XS).flex_none();
        for (key, icon, name, sibling) in [
            (
                "outline-up",
                icons::MOVE_UP,
                "Move section up",
                model.earlier[at],
            ),
            ("outline-down", icons::MOVE_DOWN, "Move section down", later),
        ] {
            arrows = arrows.child(
                kit::IconButton::new(key, icon, name)
                    .blocked(sibling.is_none().then_some(if key == "outline-up" {
                        "This is the first section at this level."
                    } else {
                        "This is the last section at this level."
                    }))
                    .on_click(cx.listener(move |root, _, window, cx| {
                        if let Some(to) = sibling {
                            change(root, base, Change::Move { from: at, to }, window, cx)
                        }
                    })),
            );
        }
        tools = tools.child(arrows);
    }
    let mut bottom = Vec::new();
    bottom.push(
        kit::Button::quiet("outline-link", "Link")
            .name("Link a note at the cursor")
            .hint("Link a note at the cursor or over selected words")
            .icon(icons::LINK)
            .density(Density::Read)
            .on_click(cx.listener(move |root, _, window, cx| {
                if root
                    .app
                    .sessions
                    .gv_note_snapshot()
                    .is_some_and(|s| s.revision == base)
                    && let Some(note) = super::note::page_editor(root)
                {
                    let opened = note.pick_link(window, cx);
                    root.pages.sessions.planner.error =
                        (!opened).then(|| "Choose a place for the link in the note.".to_owned());
                    cx.notify();
                }
            })),
    );
    bottom.push(
        kit::Button::quiet("outline-story", "Make storyline…")
            .density(Density::Read)
            .hint("Turn the unfinished scene at the cursor into a linked World note")
            .on_click(cx.listener(move |root, _, window, cx| {
                let mut open = || {
                    let missing = sessions::StoryTask::NO_TASK;
                    let note = super::note::page_editor(root).ok_or(missing)?;
                    let (s, h) = root
                        .app
                        .sessions
                        .gv_note_headings()
                        .filter(|(s, _)| s.revision == base)
                        .ok_or(missing)?;
                    let task = sessions::StoryTask::at(&h, note.caret(cx))?;
                    note.story_title(&s.words, task, window, cx)
                        .then_some(())
                        .ok_or(missing)
                };
                root.pages.sessions.planner.error = open().err().map(str::to_owned);
                cx.notify();
            })),
    );
    let error = state.error.clone();
    if let Some(at) = at {
        let name = h.as_slice()[at].words.clone();
        if let Some(active) = root.app.campaigns.active_campaign()
            && let Some(note) = root.app.sessions.gv_note_of(id)
        {
            let path = crate::world::indexed_path(&active.path, &note.path);
            bottom.push(
                kit::Button::quiet("outline-pin", "Pin")
                    .icon(icons::PIN)
                    .density(Density::Read)
                    .blocked(if root.app.screen.screen().is_err() {
                        Some("Fix DM screen.json before pinning.")
                    } else {
                        (model.order.places[&h.as_slice()[at].key].len() != 1)
                            .then_some("Give this section a unique name before pinning.")
                    })
                    .on_click(cx.listener(move |root, _, window, cx| {
                        super::super::screen::placement::open(
                            root,
                            crate::screen::Kind::Section(crate::screen::Section {
                                target: crate::screen::Target::Note(path.clone()),
                                heading: name.clone(),
                            }),
                            window,
                            cx,
                        )
                    })),
            );
        }
        if playing && live != Some(at) {
            bottom.push(
                kit::Button::secondary("outline-show", "Show in play")
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| go(root, id, true, cx))),
            );
        }
    }
    let from = root
        .app
        .sessions
        .gv_note_of(id)
        .and_then(|note| super::note::document(&root.app.campaigns, &note.path));
    let source = from.clone();
    let acted = model.clone();
    let index = model.index.clone();
    let keys = kit::Keys::new(
        model.rows.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.sessions.planner.outline,
        move |root, row, window, cx| {
            if root
                .app
                .sessions
                .gv_note_snapshot()
                .is_none_or(|s| s.revision != base)
            {
                return;
            }
            match &acted.rows[row] {
                Line::Heading(j) => choose(root, &acted, *j, window, cx),
                Line::Link(name) => {
                    let index = root.app.lookup.index();
                    root.app
                        .sessions
                        .gv_open_link(index.as_deref(), name, source.as_ref());
                    cx.notify();
                }
            }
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
    let list = keys.fill(
        "outline-scroll",
        "Session outline",
        root,
        cx.processor(
            move |root: &mut SplatRoot, range: std::ops::Range<usize>, window, cx| {
                let index = root.app.lookup.index();
                range
                    .map(|row| {
                        let (name, indent, selected, is_live, to) = match &model.rows[row] {
                            Line::Heading(j) => {
                                let item = &h.as_slice()[*j];
                                (
                                    model.label(*j),
                                    TreeRow::Plain.inset(usize::from(item.level.saturating_sub(1))),
                                    at == Some(*j),
                                    live == Some(*j),
                                    None,
                                )
                            }
                            Line::Link(name) => (
                                name.clone(),
                                L * 2.,
                                false,
                                false,
                                Some(crate::lookup::card::Destination::from_note(
                                    index.as_deref(),
                                    name,
                                    from.as_ref(),
                                )),
                            ),
                        };
                        let color = if to.is_some() {
                            colors().accent
                        } else {
                            colors().text
                        };
                        kit::Row::new(("outline-row", row), name.clone())
                            .bind(&row_keys, row, cx.weak_entity())
                            .height(Density::Read.row())
                            .selected(selected)
                            .object(to, &root.pages.sessions.planner.outline, Some(row), window)
                            .child(
                                kit::h_flex()
                                    .pl(indent)
                                    .gap(S)
                                    .min_w_0()
                                    .child(
                                        kit::text::one_line(
                                            if selected { Type::Strong } else { Type::Body },
                                            color,
                                            name,
                                        )
                                        .min_w_0(),
                                    )
                                    .children(is_live.then(|| kit::secondary_text("Live"))),
                            )
                    })
                    .collect::<Vec<_>>()
            },
        ),
        cx,
    );
    kit::v_flex()
        .size_full()
        .child(tools)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().max_h(rows_height).child(list))
        .child(div().pl(L).child(kit::button::line(bottom)))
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
        // Keep the last section in this window. Its session id guards the next Play.
        return;
    };
    if state.live.as_ref().is_some_and(|live| live.session != id) {
        state.live = None;
    }
    if sessions.gv_selected() != Some(id) {
        return;
    }
    let Some(s) = sessions.gv_played_snapshot(id) else {
        return;
    };
    let model = state.outline(id, &s);
    follow_section(state, sessions, &model);
}

fn follow_section(state: &mut State, sessions: &mut sessions::page::Sessions, model: &Outline) {
    let id = model.session;
    if state.live.as_ref().is_none_or(|live| live.session != id)
        && !model.headings.as_slice().is_empty()
    {
        let section = sessions
            .live_place()
            .and_then(|place| place.section.as_ref());
        state.live = Some(match section {
            Some(section) => model.resumed_scene(section),
            None => model.scene(model.find(state.chosen.as_ref()).unwrap_or(0)),
        });
    }
    if let Some(at) = model.find(state.live.as_ref()) {
        let heading = &model.headings.as_slice()[at];
        sessions.keep_section(
            id,
            Section {
                words: heading.words.clone(),
                repeated: model.order.places[&heading.key].len() > 1,
            },
        );
    }
}

fn resume(root: &mut SplatRoot, offer: &Resume, cx: &mut Context<SplatRoot>) {
    let sessions = &mut root.app.sessions;
    if !sessions.resume_play(offer) {
        cx.notify();
        return;
    }
    let state = &mut root.pages.sessions.planner;
    let id = offer.session;
    let scene = offer.section.as_ref().and_then(|section| {
        let model = state.outline(id, &sessions.gv_note_snapshot()?);
        Some(model.resumed_scene(section))
    });
    state.live = scene;
    state.prep = Some(id);
    root.app.lookup.close();
    cx.notify();
}

/// The last played session is an offer, including when a fight reopened.
fn resume_prompt(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let sessions = &mut root.app.sessions;
    let offer = sessions.resume_offer()?.clone();
    let campaign = root.app.campaigns.active_id();
    let label = sessions
        .gv_note_of(offer.session)
        .map_or_else(|| offer.label.clone(), sessions::Note::label);
    let words = match &offer.section {
        Some(section) => format!("Last played “{label}” at “{}”.", section.words),
        None => format!("Last played “{label}”."),
    };
    let blocked = sessions.resume_blocked(offer.session);
    let shown = offer.clone();
    let prompt = kit::h_flex()
        .gap(S)
        .child(kit::text::one_line(Type::Body, colors().text, words).min_w_0())
        .child(
            kit::Button::secondary("resume-session", "Resume session")
                .density(Density::Read)
                .blocked(blocked)
                .on_click(cx.listener(move |root, _, _, cx| {
                    if root.app.campaigns.active_id() == campaign {
                        resume(root, &shown, cx)
                    }
                })),
        )
        .child(
            kit::Button::quiet("dismiss-resume", "Dismiss")
                .density(Density::Read)
                .hint("Forget this place without changing the session note")
                .on_click(kit::clicked(cx, move |root| {
                    if root.app.campaigns.active_id() == campaign {
                        root.app.sessions.dismiss_resume(&offer)
                    }
                })),
        );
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
    if let Some(snapshot) = sessions.gv_played_snapshot(id) {
        let state = &mut root.pages.sessions.planner;
        let model = state.outline(id, &snapshot);
        if sessions.gv_selected() != Some(id) {
            follow_section(state, sessions, &model);
        }
        let at = model.find(state.live.as_ref());
        return Ok((model, at));
    }
    Err(LiveIssue::Note(
        if sessions.gv_selected() == Some(id) && sessions.gv_conflict() {
            "The session note changed on disk"
        } else {
            "The session note could not be opened"
        },
    ))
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
    pub(crate) body: std::ops::Range<usize>,
    pub(crate) reminder: Option<AnyElement>,
}

pub(crate) fn live_section(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Result<LiveSection, LiveIssue> {
    let (model, at) = live_outline(root)?;
    let at = at.ok_or(if model.headings.as_slice().is_empty() {
        LiveIssue::Note("Add a section to the session note")
    } else {
        LiveIssue::Choice("Choose a section in the play bar")
    })?;
    let body = model.headings.as_slice()[at].lines.end..model.headings.section_end(at);
    let reminder = root.app.lookup.index().and_then(|index| {
        root.pages.world.scene.live(
            &index,
            model.revision,
            model.scene(at),
            model.section(at),
            cx,
        )
    });
    Ok(LiveSection {
        label: model.label(at),
        revision: model.revision,
        scene: model.scene(at),
        words: model.words.clone(),
        body,
        reminder,
    })
}

pub(crate) fn play_bar(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let Some(place) = root.app.sessions.live_place().cloned() else {
        return resume_prompt(root, cx);
    };
    let label = root.app.sessions.gv_note_of(place.session).map_or_else(
        || format!("{} · Note missing", place.label),
        sessions::Note::label,
    );
    let prep = kit::Button::quiet("play-prep", "Prep")
        .icon(icons::HISTORY_BACK)
        .density(Density::Read)
        .on_click(cx.listener(move |root, _, _, cx| {
            if let Some(prep) = root.pages.sessions.planner.prep
                && root.app.sessions.gv_note_of(prep).is_some()
            {
                root.app.sessions.select(Some(prep));
            }
            root.show_page(crate::Page::Sessions, cx);
        }));
    let mut bar = kit::button::inset_toolbar(prep).flex_wrap();
    let current = live_outline(root).ok();
    let title = current
        .as_ref()
        .and_then(|(model, at)| at.map(|i| model.label(i)));
    if title.as_deref() != Some(label.as_str()) {
        bar = bar.child(
            kit::text::one_line(Type::Strong, colors().text, label.clone())
                .max_w(theme::LIST_MEASURE),
        );
    }
    if let Some((model, at)) = current {
        if root.pages.sessions.planner.live.is_some() && at.is_none() {
            bar = bar.child(kit::secondary_text(
                "The last section is missing or its name is repeated.",
            ));
        }
        let has_headings = !model.headings.as_slice().is_empty();
        let title = title.unwrap_or_else(|| "Choose section".to_owned());
        let mut menu = kit::MenuButton::new(
            "play-scenes",
            kit::Button::secondary("play-current", title)
                .icon(icons::DOWN)
                .hint(format!("Choose a section in {label}"))
                .density(Density::Read)
                .fit(),
        );
        let entity = cx.entity().downgrade();
        let scenes = model;
        menu = menu.items_when_open(move || {
            scenes
                .headings
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    let entity = entity.clone();
                    let scenes = scenes.clone();
                    kit::MenuItem::keyed(format!("live-{i}"), scenes.label(i))
                        .checked(at == Some(i))
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |root, cx| {
                                if root
                                    .app
                                    .sessions
                                    .gv_played_snapshot(scenes.session)
                                    .is_some_and(|s| s.revision == scenes.revision)
                                {
                                    root.pages.sessions.planner.live = Some(scenes.scene(i));
                                    cx.notify();
                                }
                            });
                        })
                })
                .collect()
        });
        if has_headings {
            bar = bar.child(div().max_w(theme::LIST_MEASURE).child(menu));
        }
    }
    // Keep End play with the other live controls when a long section warning wraps.
    let mut actions = vec![
        kit::Button::quiet("play-notes", "Notes")
            .key("Ctrl+J")
            .density(Density::Read)
            .selected(root.app.sessions.notes_open)
            .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx))),
    ];
    if let Some(resume) = super::super::screen::resume_button(root, false, cx) {
        actions.push(resume.density(Density::Read));
    }
    if root.app.sessions.recording() {
        actions.push(
            kit::Button::secondary("play-stop", "Stop recording")
                .icon(icons::STOP_RECORDING)
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_stop_recording(&root.ctx)
                })),
        );
    }
    actions.push(
        kit::Button::quiet("play-end", "End play")
            .density(Density::Read)
            .hint("Return to prep and clear the session in play")
            .blocked(root.app.sessions.play_lock())
            .on_click(cx.listener(move |root, _, _, cx| {
                if root.app.sessions.gv_end_play() {
                    root.show_page(crate::Page::Sessions, cx);
                }
            })),
    );
    let actions = kit::button::inline_line(actions)
        .ml_auto()
        .max_w_full()
        .justify_end();
    Some(play_line(bar.child(actions), None))
}
