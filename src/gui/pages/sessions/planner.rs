//! The outline and the live reader are views of the session draft. Only an explicit
//! play action changes the session that receives notes and events.
use crate::gui::{
    SplatRoot, icons, kit,
    theme::{self, Density, L, S, Type, XS, colors},
};
use crate::sessions::{self, HeadingKey, Headings};
use gpui::{AnyElement, Context, IntoElement, ParentElement, ScrollHandle, Styled, Window, div};
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use std::{collections::HashMap, rc::Rc};
use uuid::Uuid;

#[derive(Clone, PartialEq)]
struct Scene {
    session: Uuid,
    name: HeadingKey,
    occurrence: usize,
}
impl Scene {
    fn of(session: Uuid, h: &Headings, at: usize) -> Self {
        let name = h.as_slice()[at].key.clone();
        let occurrence = h.as_slice()[..at]
            .iter()
            .filter(|item| item.key == name)
            .count();
        Self {
            session,
            name,
            occurrence,
        }
    }
    fn find(&self, id: Uuid, h: &Headings) -> Option<usize> {
        if self.session != id {
            return None;
        }
        h.iter()
            .enumerate()
            .filter(|(_, item)| item.key == self.name)
            .nth(self.occurrence)
            .map(|(at, _)| at)
    }
}

#[derive(Default, Clone)]
pub(super) enum Pane {
    #[default]
    Plan,
    Outline,
    Previous(Uuid),
}

#[derive(Default)]
pub(crate) struct State {
    chosen: Option<Scene>,
    live: Option<Scene>,
    prep: Option<Uuid>,
    outline: kit::KeyList,
    live_scroll: ScrollHandle,
    model: Option<Rc<Outline>>,
    pub(super) pane: Pane,
    pub(super) collapsed: bool,
    pub(crate) notes_origin: Option<gpui::FocusHandle>,
    error: Option<String>,
}

impl State {
    fn show(&mut self, scene: Option<Scene>) {
        if self.live != scene {
            self.live_scroll = Default::default();
        }
        self.live = scene;
    }
    fn selected(&self, id: Uuid, h: &Headings) -> Option<usize> {
        self.chosen.as_ref()?.find(id, h)
    }
    fn outline(&mut self, id: Uuid, s: &Snapshot, h: &Headings) -> Rc<Outline> {
        if self.model.as_ref().is_none_or(|m| m.revision != s.revision) {
            self.error = None;
            let model = Outline::new(s, h);
            // Follow a rename through the editor's log. A deleted heading has no
            // place to follow. Moving a section keeps its name and subtree.
            if let Some(old) = &self.model
                && let Some(steps) = s.since(old.revision)
            {
                for scene in [&mut self.chosen, &mut self.live] {
                    let Some(at) = old.find(id, scene.as_ref()) else {
                        continue;
                    };
                    let name = &scene.as_ref().unwrap().name;
                    // A move or Undo can change the order of repeated headings.
                    // Match a unique intact section before relying on its ordinal.
                    if let Some(matches) = model.places.get(name)
                        && (matches.len() > 1 || old.places[name].len() > 1)
                    {
                        let before = old.section(at);
                        let mut kept = matches
                            .iter()
                            .copied()
                            .filter(|&i| model.section(i) == before);
                        if let Some(moved) = kept.next()
                            && kept.next().is_none()
                        {
                            *scene = Some(Scene::of(id, h, moved));
                            continue;
                        }
                    }
                    if model.find(id, scene.as_ref()).is_none() {
                        let start = old.sections[at].start;
                        let mut mark = start..start + 1;
                        for change in steps.iter().flat_map(|step| step.changes.iter()) {
                            mark = change.covering(mark);
                        }
                        if !mark.is_empty()
                            && let Some(at) = h.starting_at(mark.start)
                        {
                            *scene = Some(Scene::of(id, h, at));
                        }
                    }
                }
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

/// The outline belongs to the editor revision. Only visible links need a lookup.
struct Outline {
    revision: BodyRevision,
    rows: Vec<Line>,
    index: Rc<kit::RowIndex>,
    places: HashMap<HeadingKey, Vec<usize>>,
    earlier: Vec<bool>,
    words: std::sync::Arc<str>,
    sections: Vec<std::ops::Range<usize>>,
}
impl Outline {
    fn new(s: &Snapshot, h: &Headings) -> Self {
        let mut rows = Vec::new();
        let mut places = HashMap::<HeadingKey, Vec<usize>>::new();
        let mut earlier = Vec::new();
        let mut stack = Vec::new();
        for block in h.blocks(&s.words, 0..s.words.len()) {
            match block.kind {
                sessions::Kind::Code { .. } => {}
                sessions::Kind::Heading => {
                    let at = earlier.len();
                    let item = &h.as_slice()[at];
                    places.entry(item.key.clone()).or_default().push(at);
                    while stack.last().is_some_and(|level| *level > item.level) {
                        stack.pop();
                    }
                    earlier.push(stack.last() == Some(&item.level));
                    if !earlier[at] {
                        stack.push(item.level);
                    }
                    rows.push(Line::Heading(at));
                    rows.extend(
                        sessions::each_linked_name(&s.words[block.lines])
                            .into_iter()
                            .map(Line::Link),
                    );
                }
                sessions::Kind::Words(line) => {
                    rows.extend(sessions::each_linked_name(line).into_iter().map(Line::Link))
                }
            }
        }
        let index = Rc::new(kit::RowIndex::new(rows.iter().enumerate().map(
            |(i, line)| {
                Some(match line {
                    Line::Heading(j) => format!("heading-{j}").into(),
                    Line::Link(_) => format!("link-{i}").into(),
                })
            },
        )));
        Self {
            revision: s.revision,
            rows,
            index,
            places,
            words: s.words.clone(),
            sections: h
                .iter()
                .enumerate()
                .map(|(i, item)| item.lines.start..h.section_end(i))
                .collect(),
            earlier,
        }
    }
    fn section(&self, i: usize) -> &str {
        self.words[self.sections[i].clone()].trim_end()
    }
    fn find(&self, id: Uuid, scene: Option<&Scene>) -> Option<usize> {
        let scene = scene.filter(|s| s.session == id)?;
        self.places.get(&scene.name)?.get(scene.occurrence).copied()
    }
}

#[derive(Clone, Copy)]
enum Change {
    Insert,
    Earlier,
    Later,
}

/// Whole sibling subtrees move together. Keep an unterminated final line at the end.
fn changed(s: &Snapshot, h: &Headings, at: Option<usize>, how: Change) -> Option<(String, usize)> {
    let mut words = s.words.to_string();
    let headings = h.as_slice();
    let start = match how {
        Change::Insert => {
            let level = at.map_or(2, |at| headings[at].level);
            let end = at.map_or(words.len(), |at| h.section_end(at));
            let break_line = if end > 0 && !words[..end].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            let marks = "#".repeat(level.into());
            words.insert_str(end, &format!("{break_line}{marks} New scene\n\n"));
            end + break_line.len()
        }
        Change::Earlier | Change::Later => {
            let at = at?;
            let level = headings[at].level;
            let (a, b) = match how {
                Change::Earlier => (headings[..at].iter().rposition(|x| x.level <= level)?, at),
                _ => (at, h.starting_at(h.section_end(at))?),
            };
            if headings[a].level != headings[b].level {
                return None;
            }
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
            if a == at {
                left + replacement.len() - first.len() + usize::from(!second.ends_with('\n'))
            } else {
                left
            }
        }
    };
    // A fence or a setext underline may absorb a heading at the join.
    let after = sessions::headings(&words);
    let wanted = headings.len() + usize::from(matches!(how, Change::Insert));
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
    let Some((s, h)) = root.app.sessions.gv_note_headings() else {
        return;
    };
    let Some(id) = root.app.sessions.gv_selected() else {
        return;
    };
    if s.revision != base || root.app.sessions.gv_conflict() {
        return;
    }
    let state = &mut root.pages.sessions.planner;
    let Some((words, start)) = changed(&s, &h, state.selected(id, &h), how) else {
        state.error =
            Some("Cannot move or insert the heading here. Check the surrounding Markdown.".into());
        cx.notify();
        return;
    };
    let sessions = &mut root.app.sessions;
    sessions.gv_note_own(words, start);
    let (s, h) = sessions.gv_note_headings().unwrap();
    let at = h.starting_at(start).unwrap();
    state.outline(id, &s, &h);
    state.chosen = Some(Scene::of(id, &h, at));
    state.error = None;
    let range = h.as_slice()[at].text.clone();
    if sessions.gv_reading_note() {
        sessions.gv_toggle_reading();
    }
    sessions.gv_set_tab(1);
    if let Some(editor) = super::note::page_editor(root) {
        editor.follow(&s, window, cx);
        editor.select(range, window, cx);
        editor.focus(window, cx);
    } else {
        root.app.sessions.gv_show_in_write(range.start);
    }
    cx.notify();
}

fn choose(root: &mut SplatRoot, base: BodyRevision, at: usize, cx: &mut Context<SplatRoot>) {
    let Some((s, h)) = root.app.sessions.gv_note_headings() else {
        return;
    };
    let Some(id) = root.app.sessions.gv_selected() else {
        return;
    };
    if s.revision != base {
        return;
    }
    root.pages.sessions.planner.chosen = Some(Scene::of(id, &h, at));
    root.pages.sessions.planner.error = None;
    if !root.pages.lookup.keep_open {
        root.app.lookup.close();
    }
    root.app.sessions.gv_set_tab(1);
    super::note::jump(root, h.as_slice()[at].text.start);
    cx.notify();
}

fn go(root: &mut SplatRoot, id: Uuid, show: bool, cx: &mut Context<SplatRoot>) {
    if root.app.sessions.gv_selected() != Some(id) {
        return;
    }
    let state = &mut root.pages.sessions.planner;
    let target = root.app.sessions.gv_explicit_play();
    if show || target.is_none() {
        if !root.app.sessions.gv_start_play(id) {
            return;
        }
        let scene = root.app.sessions.gv_note_headings().and_then(|(_, h)| {
            state
                .selected(id, &h)
                .or_else(|| (!h.as_slice().is_empty()).then_some(0))
                .map(|at| Scene::of(id, &h, at))
        });
        state.show(scene);
    }
    state.prep = Some(id);
    root.app.lookup.close();
    root.show_page(crate::Page::Screen, cx);
}

pub(super) fn play_button(
    root: &mut SplatRoot,
    id: Uuid,
    cx: &mut Context<SplatRoot>,
) -> kit::Button {
    let sessions = &mut root.app.sessions;
    let returning = sessions.gv_explicit_play().is_some();
    kit::Button::primary(
        "session-play",
        if returning {
            "Return to play"
        } else {
            "Play session"
        },
    )
    .icon(icons::RUN)
    .density(Density::Read)
    .blocked(if sessions.gv_locked() {
        Some("Choose what to keep before playing.")
    } else {
        (!returning
            && (sessions.gv_open_run() || sessions.recording())
            && sessions.gv_list_playing() != Some(id))
        .then_some("Finish the fight or recording before switching sessions.")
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
    let model = state.outline(id, &s, &h);
    let at = model.find(id, state.chosen.as_ref());
    let playing = root.app.sessions.gv_explicit_play() == Some(id);
    let live = model.find(id, state.live.as_ref().filter(|_| playing));
    let mut tools = kit::h_flex()
        .gap(XS)
        .child(kit::text(Type::Label, colors().muted, "Outline"))
        .child(div().flex_1())
        .child(
            kit::Button::quiet("outline-add", "Scene")
                .icon(icons::ADD)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, window, cx| {
                    change(root, base, Change::Insert, window, cx)
                })),
        );
    if let Some(at) = at {
        let item = &h.as_slice()[at];
        let earlier = model.earlier[at];
        let later = h
            .starting_at(h.section_end(at))
            .is_some_and(|i| h.as_slice()[i].level == item.level);
        for (key, icon, name, how, enabled) in [
            (
                "outline-up",
                icons::MOVE_UP,
                "Move section up",
                Change::Earlier,
                earlier,
            ),
            (
                "outline-down",
                icons::MOVE_DOWN,
                "Move section down",
                Change::Later,
                later,
            ),
        ] {
            tools = tools.child(
                kit::IconButton::new(key, icon, name)
                    .disabled(!enabled)
                    .on_click(
                        cx.listener(move |root, _, window, cx| change(root, base, how, window, cx)),
                    ),
            );
        }
    }
    let mut bottom = kit::wrapping_row().pl(L).gap(S);
    if !root.app.sessions.gv_reading_note() {
        bottom = bottom.child(
            kit::Button::quiet("outline-link", "Link")
                .name("Link a note at the caret")
                .hint("Link a note at the caret or over selected words")
                .icon(icons::LINK)
                .line_start()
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
                        root.pages.sessions.planner.error = (!opened)
                            .then(|| "Choose a place for the link in the note.".to_owned());
                        cx.notify();
                    }
                })),
        );
        bottom = bottom.child(
            kit::Button::quiet("outline-story", "Make storyline…")
                .density(Density::Read)
                .hint("Turn the unchecked task at the cursor into a linked World note")
                .on_click(cx.listener(move |root, _, window, cx| {
                    let opened = super::note::page_editor(root).is_some_and(|note| {
                        let Some((s, h)) = root.app.sessions.gv_note_headings() else {
                            return false;
                        };
                        s.revision == base
                            && sessions::thread_at(&s.words, &h, note.caret(cx))
                                .is_some_and(|range| note.story_title(&s.words, range, window, cx))
                    });
                    root.pages.sessions.planner.error =
                        (!opened).then(|| "Put the cursor on an unchecked task first.".to_owned());
                    cx.notify();
                })),
        );
    }
    let error = state.error.clone();
    if let Some(at) = at {
        let name = h.as_slice()[at].words.clone();
        if let Some(active) = root.app.campaigns.active_campaign()
            && let Some(path) = root
                .app
                .sessions
                .gv_note_of(id)
                .and_then(|n| n.path.strip_prefix(&active.path).ok())
                .map(|p| p.to_string_lossy().to_string())
        {
            bottom = bottom.child(
                kit::Button::quiet("outline-pin", "Pin")
                    .icon(icons::PIN)
                    .density(Density::Read)
                    .blocked(if root.app.screen.screen().is_err() {
                        Some("Fix DM screen.json before pinning.")
                    } else {
                        (model.places[&h.as_slice()[at].key].len() != 1)
                            .then_some("Give this heading a unique name before pinning.")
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
            bottom = bottom.child(
                kit::Button::secondary("outline-show", "Show in play")
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| go(root, id, true, cx))),
            );
        }
    }
    let acted = model.clone();
    let index = model.index.clone();
    let keys = kit::Keys::new(
        model.rows.len(),
        8,
        |root: &mut SplatRoot| &mut root.pages.sessions.planner.outline,
        move |root, row, _, cx| {
            if root
                .app
                .sessions
                .gv_note_snapshot()
                .is_none_or(|s| s.revision != base)
            {
                return;
            }
            match &acted.rows[row] {
                Line::Heading(j) => choose(root, base, *j, cx),
                Line::Link(name) => {
                    let index = root.app.lookup.index();
                    root.app.sessions.gv_open_link(index.as_deref(), name);
                    cx.notify();
                }
            }
        },
    )
    .start_at(at.map(|j| format!("heading-{j}")))
    .rows(move |_| index.clone(), |_, _| Vec::new());
    let row_keys = keys.clone();
    let list = keys.fill(
        "outline-scroll",
        "Session outline",
        root,
        cx.processor(
            move |root: &mut SplatRoot, range: std::ops::Range<usize>, _, cx| {
                let active = row_keys.active(root);
                let index = root.app.lookup.index();
                range
                    .map(|row| {
                        let (name, indent, selected, is_live, to) = match &model.rows[row] {
                            Line::Heading(j) => {
                                let item = &h.as_slice()[*j];
                                (
                                    item.words.clone(),
                                    S * f32::from(item.level.saturating_sub(1)),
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
                                Some(crate::lookup::card::Destination::of_link(
                                    index.as_deref(),
                                    name,
                                )),
                            ),
                        };
                        let color = if to.is_some() {
                            colors().accent
                        } else {
                            colors().text
                        };
                        let press = row_keys.clone();
                        kit::Row::new(("outline-row", row), name.clone())
                            .listed(row_keys.listed())
                            .height(Density::Read.row())
                            .selected(selected)
                            .object(to, active == Some(row))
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
                            .on_click(cx.listener(move |root, _, window, cx| {
                                press.act(root, row, window, cx)
                            }))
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
        .child(div().flex_1().min_h_0().child(list))
        .children(error.map(kit::secondary_text))
        .child(bottom)
        .into_any_element()
}

pub(crate) fn play_bar(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let id = root.app.sessions.gv_played()?;
    let label = root.app.sessions.gv_note_of(id)?.label();
    let mut bar = kit::wrapping_row()
        .pl(L)
        .gap(S)
        .child(
            kit::Button::quiet("play-prep", "Prep")
                .line_start()
                .icon(icons::HISTORY_BACK)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, _, cx| {
                    if let Some(prep) = root.pages.sessions.planner.prep
                        && root.app.sessions.gv_note_of(prep).is_some()
                    {
                        root.app.sessions.select(Some(prep));
                    }
                    root.show_page(crate::Page::Sessions, cx);
                })),
        )
        .child(kit::text::one_line(Type::Strong, colors().text, label).max_w(theme::LIST_MEASURE));
    let mut scene = None;
    if root.app.sessions.gv_explicit_play() == Some(id)
        && root.app.sessions.gv_open_played() == Some(id)
        && !root.app.sessions.gv_conflict()
        && let Some((s, h)) = root.app.sessions.gv_note_headings()
    {
        let state = &mut root.pages.sessions.planner;
        let model = state.outline(id, &s, &h);
        let at = model.find(id, state.live.as_ref());
        let title = at.map_or_else(
            || "Choose scene".to_string(),
            |i| h.as_slice()[i].words.clone(),
        );
        let mut menu = kit::MenuButton::new(
            "play-scenes",
            kit::Button::secondary("play-current", title)
                .icon(icons::DOWN)
                .density(Density::Read)
                .fit(),
        );
        let entity = cx.entity().downgrade();
        let rows = h.clone();
        menu = menu.items_when_open(move || {
            rows.iter()
                .enumerate()
                .map(|(i, item)| {
                    let entity = entity.clone();
                    let rows = rows.clone();
                    kit::MenuItem::keyed(format!("live-{i}"), item.words.clone()).on_click(
                        move |_, _, cx| {
                            let _ = entity.update(cx, |root, cx| {
                                root.pages
                                    .sessions
                                    .planner
                                    .show(Some(Scene::of(id, &rows, i)));
                                cx.notify();
                            });
                        },
                    )
                })
                .collect()
        });
        if !h.as_slice().is_empty() {
            bar = bar.child(div().max_w(theme::LIST_MEASURE).child(menu));
        }
        if let Some(at) = at {
            let folded = state.collapsed;
            bar = bar.child(
                kit::IconButton::new(
                    "live-fold",
                    if folded { icons::DOWN } else { icons::UP },
                    if folded { "Show scene" } else { "Hide scene" },
                )
                .on_click(kit::clicked(cx, move |root| {
                    root.pages.sessions.planner.collapsed = !folded
                })),
            );
            if !folded {
                let text = kit::markdown::Markdown::new(
                    ("live-section", id.as_u128() as u64),
                    s.words.clone(),
                )
                .wide_tables()
                .start(h.as_slice()[at].lines.end)
                .end(h.section_end(at))
                .jump_in(&state.live_scroll)
                .on_note(kit::on_edit(
                    cx,
                    |root, to: &crate::lookup::card::Destination| {
                        root.app.sessions.gv_open_destination(to)
                    },
                ));
                let reminder = root.app.lookup.index().and_then(|index| {
                    root.pages
                        .world
                        .scene
                        .live(&index, s.revision, at, model.section(at), cx)
                });
                scene = Some(
                    div()
                        .h((window.viewport_size().height * 0.22).min(Density::Read.row() * 8.0))
                        .py(S)
                        .child(kit::scroll::scroll_column_with(
                            "live-reader",
                            &state.live_scroll,
                            kit::v_flex()
                                .max_w(theme::READER_MEASURE)
                                .children(reminder)
                                .child(text),
                        )),
                );
            }
        }
    }
    if root.app.sessions.gv_explicit_play() == Some(id) {
        bar = bar.child(
            kit::Button::quiet("play-end", "End play")
                .density(Density::Read)
                .hint("Return to prep and let the next new session become current")
                .blocked(
                    (root.app.sessions.gv_open_run() || root.app.sessions.recording())
                        .then_some("Finish the fight or recording first."),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.sessions.gv_end_play();
                    root.pages.sessions.planner.show(None);
                    root.show_page(crate::Page::Sessions, cx);
                })),
        );
    }
    bar = bar.child(div().flex_1()).child(
        kit::Button::quiet("play-notes", "Notes")
            .key("Ctrl+J")
            .density(Density::Read)
            .selected(root.app.sessions.notes_open)
            .on_click(cx.listener(|root, _, window, cx| root.notes_key(window, cx))),
    );
    if let Some(run) = root.app.encounters.paused_run() {
        let path = run.path.clone();
        bar = bar.child(
            kit::Button::secondary("play-resume", "Resume")
                .icon(icons::RUN)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, _, cx| {
                    if root.app.encounters.paused_run_count() > 1 {
                        root.show_page(crate::Page::Encounters, cx);
                    } else if let Some(active) = root.app.campaigns.active_campaign() {
                        root.app.encounters.open_saved_run(&path, &active);
                        cx.notify();
                    }
                })),
        );
    }
    if root.app.sessions.recording() {
        bar = bar.child(
            kit::Button::secondary("play-stop", "Stop recording")
                .icon(icons::STOP_RECORDING)
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| {
                    root.app.sessions.gv_stop_recording(&root.ctx)
                })),
        );
    }
    Some(
        kit::v_flex()
            .flex_none()
            .pb(S)
            .child(bar)
            .children(scene)
            .child(kit::rule())
            .into_any_element(),
    )
}
