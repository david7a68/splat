//! The note editor's link picker: one for every editor (`NoteEditor::new` takes the campaign's
//! `LinkSource`, so no host can leave it out).
//!
//! - `[[` typed in the note opens the picker at the `[[`. The words typed after it find notes
//!   (`LinkSource::find`, an index read); Up and Down choose, Enter writes the link in place of
//!   `[[` and the words, and `Create “words”` makes the note and links it.
//! - `/` typed where a word starts opens the commands: `Link a note` turns the `/` into `[[`,
//!   `Generate NPC` rolls one, saves it to the World on `Save to World` and links it.
//! - Ctrl+K with words selected on one line opens the picker for those words; the link shows them.
//!
//! Escape, a press outside, a caret moved away, a new line, or any change the DM did not type
//! closes it and leaves the words as they are. The written link is one step of its own
//! (`NoteModel::replace`): one Ctrl+Z takes it back. While an input method composes, keys are
//! the composition's.
//!
//! One state (`Stage`), one place it starts (`Open::start`, a byte kept through each change the
//! DM types, `NoteModel::carry`), and one check after every input and every frame (`check`).
use super::super::link_source::{LinkSource, NoteLinks};
use super::{Key, NoteState};
use crate::gui::kit::picker::{Detail, Hosted, Pick, PickerRow, PickerSource};
use crate::gui::theme::{self, S, Type, XS, colors};
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::{NoteByte, Stamped, Toward, slice};
use splat_content_ui::npc_generator::Generated;
use std::ops::Range;
use uuid::Uuid;

/// The layer's width.
const WIDTH: gpui::Pixels = px(320.0);
/// More letters after `[[` or `/` than a name or a command needs: the DM is writing, not
/// choosing.
const LONGEST_TYPED: usize = 64;

/// A `/` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Link,
    GenerateNpc,
}

const COMMANDS: [Command; 2] = [Command::Link, Command::GenerateNpc];

impl Command {
    fn word(self) -> &'static str {
        match self {
            Self::Link => "Link a note",
            Self::GenerateNpc => "Generate NPC",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Link => "Find a note and link it",
            Self::GenerateNpc => "Roll a new NPC and link it",
        }
    }

    /// The letters typed after the `/` begin the command, or one of its words.
    fn matches(self, typed: &str) -> bool {
        let typed = typed.to_lowercase();
        let word = self.word().to_lowercase();
        word.starts_with(&typed) || word.split(' ').any(|part| part.starts_with(&typed))
    }
}

/// The commands the letters after a `/` match; none (the menu closes) for a space, a new line,
/// too many letters, or no match.
fn commands(typed: &str) -> Vec<Command> {
    if typed.contains(char::is_whitespace) || typed.chars().count() > LONGEST_TYPED {
        return Vec::new();
    }
    COMMANDS
        .into_iter()
        .filter(|command| command.matches(typed))
        .collect()
}

/// The `/` before byte `caret` starts a line or a word. In `and/or` or `1/2` it is only a slash.
fn starts_command(words: &str, caret: usize) -> bool {
    let mut before = slice(words, 0..caret).chars().rev();
    before.next() == Some('/') && before.next().is_none_or(char::is_whitespace)
}

/// The words after `[[` while they can still be a name: one line, no `]]` or `[[`, not too
/// long.
fn link_words(typed: &str) -> Option<&str> {
    (!typed.contains(['\n', '|'])
        && !typed.contains("]]")
        && !typed.contains("[[")
        && typed.chars().count() <= LONGEST_TYPED)
        .then_some(typed)
}

/// What the picker lists now: notes, or commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Notes,
    Commands,
}

/// What the picker's rows read (the picker's view): the editor's link source, as its host gave
/// it in the last frame, and the mode.
pub(crate) struct LinkView {
    links: Option<NoteLinks>,
    mode: Mode,
}

/// A row: a note by its id, or a command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LinkKey {
    Note(Uuid),
    Command(Command),
}

/// The rows the words found.
pub(crate) enum Found {
    Notes(Vec<usize>),
    Commands(Vec<Command>),
}

/// The picker's source: the link source's index for notes, the fixed list for commands.
pub(crate) struct Rows;

#[cfg(test)]
thread_local! {
    /// Rows the link picker asked its source for (`LinkSource::row`): one per row in view.
    pub(crate) static ROWS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl PickerSource<LinkView> for Rows {
    type Key = LinkKey;
    type Matches = Found;
    type Revision = (Mode, u64);

    fn revision(&self, view: &LinkView) -> (Mode, u64) {
        (
            view.mode,
            view.links.as_ref().map_or(0, |links| links.revision()),
        )
    }

    fn find(&self, view: &LinkView, words: &str) -> Found {
        match view.mode {
            Mode::Commands => Found::Commands(commands(words)),
            Mode::Notes => Found::Notes(match &view.links {
                Some(links) if !words.is_empty() => links.find(words),
                _ => Vec::new(),
            }),
        }
    }

    fn count(&self, found: &Found) -> usize {
        match found {
            Found::Notes(found) => found.len(),
            Found::Commands(found) => found.len(),
        }
    }

    fn rows(&self, view: &LinkView, found: &Found, range: Range<usize>) -> Vec<PickerRow<LinkKey>> {
        let range = range.start.min(self.count(found))..range.end.min(self.count(found));
        match found {
            Found::Commands(found) => found[range]
                .iter()
                .map(|&command| PickerRow {
                    key: LinkKey::Command(command),
                    words: command.word().into(),
                    detail: Some(Detail::Words(command.hint().into())),
                })
                .collect(),
            Found::Notes(found) => {
                let Some(links) = &view.links else {
                    return Vec::new();
                };
                found[range]
                    .iter()
                    .filter_map(|&at| {
                        #[cfg(test)]
                        ROWS_ASKED.with(|asked| asked.set(asked.get() + 1));
                        let row = links.row(at)?;
                        Some(PickerRow {
                            key: LinkKey::Note(row.key),
                            words: row.words,
                            detail: row.detail,
                        })
                    })
                    .collect()
            }
        }
    }

    fn position(&self, view: &LinkView, found: &Found, key: &LinkKey) -> Option<usize> {
        match (found, key) {
            (Found::Commands(found), LinkKey::Command(command)) => {
                found.iter().position(|other| other == command)
            }
            (Found::Notes(found), LinkKey::Note(id)) => {
                let at = view.links.as_ref()?.place(*id)?;
                found.iter().position(|&other| other == at)
            }
            _ => None,
        }
    }
}

/// Where the picker is.
enum Stage {
    /// `[[` at `start`: the words from after it to the caret find notes.
    Link,
    /// `/` at `start`: the letters from after it to the caret find commands.
    Command,
    /// Ctrl+K on the selected `words` from `start`: they find notes, and the link shows them.
    /// Any change of the words or the selection closes it.
    Selection { words: String, end: usize },
    /// `Generate NPC`: the NPC rolled (or why none was), to save and link at `start`.
    Npc(Result<Generated, String>),
}

/// An open picker.
struct Open {
    stage: Stage,
    /// Where `[[`, `/` or the selection starts: a byte of the words, carried through each change
    /// the DM types.
    start: Stamped<NoteByte>,
    /// The rows, while the stage lists any.
    list: Option<Hosted<LinkView, Rows>>,
    /// Why the last act did not work (a create that found the file there).
    error: Option<String>,
}

/// The note editor's link picker (`NoteState::links`).
#[derive(Default)]
pub(in crate::gui::kit::note_editor) struct Links {
    view: Option<Entity<LinkView>>,
    open: Option<Open>,
}

impl Links {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

impl NoteState {
    /// The host's link source for this frame (`NoteEditor::new`), then the check.
    pub(super) fn links_given(&mut self, links: NoteLinks, cx: &mut Context<Self>) {
        match &self.links_state.view {
            Some(view) => view.update(cx, |view, _| view.links = Some(links)),
            None => {
                self.links_state.view = Some(cx.new(|_| LinkView {
                    links: Some(links),
                    mode: Mode::Notes,
                }));
            }
        }
        self.links_check(cx);
    }

    /// The DM typed `typed` (the last edit the draft took): `[[`, or `/` where a word starts,
    /// opens the picker there.
    pub(super) fn links_typed(&mut self, typed: Option<&str>, cx: &mut Context<Self>) {
        if self.links_state.open.is_some() || typed.is_none_or(|typed| typed.chars().count() != 1)
        {
            return;
        }
        let model = self.note.read();
        let Some(selection) = model.selection().filter(|selection| selection.range().is_empty())
        else {
            return;
        };
        let caret = selection.head.get();
        let words = model.source();
        let before = slice(words, 0..caret);
        let (stage, start) = if before.ends_with("[[") && !before.ends_with("[[[") {
            (Stage::Link, caret - 2)
        } else if starts_command(words, caret) {
            (Stage::Command, caret - 1)
        } else {
            return;
        };
        let start = model.stamp(model.byte(start));
        self.links_open(stage, start, cx);
    }

    /// Ctrl+K: with words selected on one line, the picker opens for them. False (Ctrl+K opens
    /// Lookup) with no selection, or one over lines.
    pub(super) fn links_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let model = self.note.read();
        let Some(selection) = model.selection() else {
            return false;
        };
        let range = selection.range();
        let words = slice(model.source(), range.clone()).to_owned();
        if words.trim().is_empty() || words.contains('\n') || words.chars().count() > LONGEST_TYPED
        {
            return false;
        }
        let start = model.stamp(model.byte(range.start));
        self.links_open(
            Stage::Selection {
                words,
                end: range.end,
            },
            start,
            cx,
        );
        true
    }

    fn links_open(&mut self, stage: Stage, start: Stamped<NoteByte>, cx: &mut Context<Self>) {
        let list = self.links_list(&stage, cx);
        self.links_state.open = Some(Open {
            stage,
            start,
            list,
            error: None,
        });
        self.links_check(cx);
        cx.notify();
    }

    /// The rows of `stage`: notes for `[[` and Ctrl+K, with `Create`; commands for `/`.
    fn links_list(
        &mut self,
        stage: &Stage,
        cx: &mut Context<Self>,
    ) -> Option<Hosted<LinkView, Rows>> {
        let mode = match stage {
            Stage::Link | Stage::Selection { .. } => Mode::Notes,
            Stage::Command => Mode::Commands,
            Stage::Npc(_) => return None,
        };
        let view = self.links_state.view.clone()?;
        view.update(cx, |view, _| view.mode = mode);
        let state = cx.weak_entity();
        let (id, name) = match mode {
            Mode::Notes => ("note-links", "Notes to link"),
            Mode::Commands => ("note-commands", "Commands"),
        };
        Some(Hosted::new(
            id,
            name,
            (Rows, view),
            (mode == Mode::Notes).then(|| "Create".into()),
            // The pick acts once the list's own update ends: it reads the list's view.
            move |_, pick, window, cx| {
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    let _ = state.update(cx, |state, cx| state.links_pick(pick, window, cx));
                });
            },
            cx,
        ))
    }

    pub(super) fn links_close(&mut self, cx: &mut Context<Self>) {
        if self.links_state.open.take().is_some() {
            cx.notify();
        }
    }

    /// After every input and every frame: the picker stays open only while its words are as the
    /// DM typed them, at the caret; the start moves with the change the DM typed. Its rows
    /// follow the words.
    pub(super) fn links_check(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &mut self.links_state.open else {
            return;
        };
        let model = self.note.read();
        let words = model.source();
        let kept = match &open.stage {
            // Ctrl+K: no change at all, and the same selection.
            Stage::Selection { end, .. } => model
                .read(&open.start)
                .copied()
                .filter(|start| {
                    model
                        .selection()
                        .is_some_and(|selection| selection.range() == (start.get()..*end))
                })
                .map(|_| String::new()),
            stage => model.carry(&open.start).and_then(|start| {
                open.start = model.stamp(start);
                let start = start.get();
                let caret = model
                    .selection()
                    .filter(|selection| selection.range().is_empty())?
                    .head
                    .get();
                match stage {
                    Stage::Link => {
                        let typed = words.get(start..caret)?.strip_prefix("[[")?;
                        link_words(typed).map(str::to_owned)
                    }
                    Stage::Command => {
                        let typed = words.get(start..caret)?.strip_prefix('/')?;
                        (!commands(typed).is_empty()).then(|| typed.to_owned())
                    }
                    Stage::Npc(_) => (caret == start).then(String::new),
                    Stage::Selection { .. } => None,
                }
            }),
        };
        match kept {
            Some(typed) => {
                let words = match &open.stage {
                    Stage::Selection { words, .. } => words.as_str(),
                    _ => typed.as_str(),
                };
                if let Some(list) = &open.list {
                    list.set_words(words, cx);
                }
            }
            None => self.links_close(cx),
        }
    }

    /// The DM chose a row, or `Create`.
    fn links_pick(&mut self, pick: Pick<LinkKey>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(links) = self
            .links_state
            .view
            .as_ref()
            .and_then(|view| view.read(cx).links.clone())
        else {
            return;
        };
        let shown = match self.links_state.open.as_ref().map(|open| &open.stage) {
            Some(Stage::Selection { words, .. }) => Some(words.clone()),
            _ => None,
        };
        match pick {
            Pick::Row(LinkKey::Note(id)) => {
                if let Some(link) = links.link(id, shown.as_deref()) {
                    self.links_write(&link, window, cx);
                }
            }
            Pick::Create(name) => {
                let name = shown.unwrap_or(name);
                match links.create(&name, cx) {
                    Ok(link) => self.links_write(&link, window, cx),
                    Err(error) => {
                        if let Some(open) = &mut self.links_state.open {
                            open.error = Some(error);
                        }
                    }
                }
            }
            Pick::Row(LinkKey::Command(Command::Link)) => {
                // The `/` and its letters become `[[`: the picker lists notes from there.
                if self.links_write_keep("[[", window, cx) {
                    self.links_restage(Stage::Link, cx);
                }
            }
            Pick::Row(LinkKey::Command(Command::GenerateNpc)) => {
                if self.links_write_keep("", window, cx) {
                    self.links_restage(Stage::Npc(links.roll_npc()), cx);
                }
            }
            Pick::Clear => {}
        }
        cx.notify();
    }

    /// The open picker moves to `stage` at the same start.
    fn links_restage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        let list = self.links_list(&stage, cx);
        if let Some(open) = &mut self.links_state.open {
            open.stage = stage;
            open.list = list;
            open.error = None;
        }
        self.links_check(cx);
    }

    /// The range the picker writes over: the mark and the words typed after it, or the
    /// selected words; `None` when it no longer holds (the check closes it).
    fn links_range(&self) -> Option<Range<usize>> {
        let open = self.links_state.open.as_ref()?;
        let model = self.note.read();
        let start = model.read(&open.start)?.get();
        match &open.stage {
            Stage::Selection { end, .. } => Some(start..*end),
            Stage::Npc(_) => Some(start..start),
            Stage::Link | Stage::Command => {
                let caret = model.selection()?.head.get();
                (caret >= start).then_some(start..caret)
            }
        }
    }

    /// The link goes in place of the picker's range, as one step of its own, and the picker
    /// closes; the note keeps the keyboard.
    fn links_write(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.links_write_keep(link, window, cx);
        self.links_close(cx);
    }

    /// `text` in place of the picker's range, as one step of its own; the picker stays open,
    /// kept at the same start. False when the range no longer holds: the picker closes.
    fn links_write_keep(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A composition ends, and the model takes the text area, before the range is read.
        self.dm(window, cx, |_, _, _| ());
        let Some(range) = self.links_range() else {
            self.links_close(cx);
            return false;
        };
        let start = range.start;
        let edit = self.dm(window, cx, |model, _, _| model.replace(range, text));
        let Some(edit) = edit else {
            self.links_close(cx);
            return false;
        };
        self.note.edited(edit);
        let model = self.note.read();
        let kept = model.stamp(model.byte(start));
        if let Some(open) = &mut self.links_state.open {
            open.start = kept;
        }
        self.flush(window, cx);
        self.keyboard_to_note(window, cx);
        true
    }

    /// `Save to World`: the rolled NPC becomes a World note, and its link goes in.
    fn links_save_npc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Open {
            stage: Stage::Npc(Ok(npc)),
            ..
        }) = &self.links_state.open
        else {
            return;
        };
        let npc = npc.clone();
        let Some(links) = self
            .links_state
            .view
            .as_ref()
            .and_then(|view| view.read(cx).links.clone())
        else {
            return;
        };
        // The place the link goes is read before anything is saved: gone, nothing is saved.
        if self.links_range().is_none() {
            self.links_close(cx);
            return;
        }
        match links.save_npc(&npc, cx) {
            Ok(link) => self.links_write(&link, window, cx),
            Err(error) => {
                if let Some(open) = &mut self.links_state.open {
                    open.error = Some(error);
                }
                cx.notify();
            }
        }
    }

    /// `Roll again`.
    fn links_reroll(&mut self, cx: &mut Context<Self>) {
        let Some(links) = self
            .links_state
            .view
            .as_ref()
            .and_then(|view| view.read(cx).links.clone())
        else {
            return;
        };
        if let Some(open) = &mut self.links_state.open
            && let Stage::Npc(npc) = &mut open.stage
        {
            *npc = links.roll_npc();
            cx.notify();
        }
    }

    /// The open picker's rows, while it lists any (tests).
    #[cfg(test)]
    pub(crate) fn links_rows(&self) -> Option<Hosted<LinkView, Rows>> {
        self.links_state.open.as_ref()?.list.clone()
    }

    /// Whether a picker is open (tests).
    #[cfg(test)]
    pub(crate) fn links_open_now(&self) -> bool {
        self.links_state.open.is_some()
    }
}

/// The note's key `key` while the picker is open: Up, Down, Page Up, Page Down and Enter move
/// in its list and choose; Enter saves a rolled NPC. True when the picker took it. Called before
/// the note's own key acts, outside the note's update (the list's pick writes to the note).
pub(super) fn key(state: &Entity<NoteState>, key: Key, window: &mut Window, cx: &mut App) -> bool {
    use super::Key::{Markdown, Page, Vertical};
    let stroke = match key {
        Vertical(Toward::Start, false) => "up",
        Vertical(Toward::End, false) => "down",
        Page(Toward::Start) => "pageup",
        Page(Toward::End) => "pagedown",
        Markdown(MarkdownKey::Enter) => "enter",
        _ => return false,
    };
    // While an input method composes, its keys are the composition's.
    if state.update(cx, |state, cx| state.note.composing(window, cx)) {
        return false;
    }
    let open = state.read(cx).links_state.open.as_ref().map(|open| {
        (
            open.list.clone(),
            matches!(open.stage, Stage::Npc(Ok(_))),
        )
    });
    match open {
        Some((Some(list), _)) => {
            let Ok(stroke) = gpui::Keystroke::parse(stroke) else {
                return false;
            };
            list.key(&stroke, window, cx)
        }
        Some((None, true)) if stroke == "enter" => {
            state.update(cx, |state, cx| state.links_save_npc(window, cx));
            true
        }
        _ => false,
    }
}

/// Escape while the picker is open: it closes, and the words stay as the DM typed them. True
/// when it took the key.
pub(super) fn escape(state: &Entity<NoteState>, cx: &mut App) -> bool {
    state.update(cx, |state, cx| {
        let open = state.links_state.open.is_some();
        state.links_close(cx);
        open
    })
}

/// The open picker's layer, under the place it opened at.
pub(super) fn layer(
    state: &Entity<NoteState>,
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let _ = window;
    let c = colors();
    let (anchor, content) = {
        let state_ref = state.read(cx);
        let open = state_ref.links_state.open.as_ref()?;
        let model = state_ref.note.read();
        let start = model.read(&open.start).copied();
        let anchor = start.and_then(|start| {
            let seat = model.seat()?.seat(start)?;
            state_ref
                .note
                .input()
                .read(cx)
                .range_to_bounds(&(seat.get()..seat.get()))
        });
        let error = open.error.clone();
        let reading = state_ref
            .links_state
            .view
            .as_ref()
            .is_none_or(|view| view.read(cx).links.is_none());
        let empty = match &open.stage {
            Stage::Link if !reading => Some("Type a name to find a note."),
            _ => None,
        };
        let npc = match &open.stage {
            Stage::Npc(npc) => Some(npc.clone()),
            _ => None,
        };
        (anchor, (open.list.clone(), error, empty, npc, reading))
    };
    let (list, error, empty, npc, reading) = content;
    let child = |part: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    let mut column = div().flex().flex_col().gap(XS);
    match (list.and_then(|list| list.list(cx)), npc) {
        (Some(rows), _) => column = column.child(rows),
        (None, Some(npc)) => {
            match npc {
                Ok(npc) => {
                    let (saves, again, discards) = (state.clone(), state.clone(), state.clone());
                    column = column
                        .child(crate::gui::kit::text(Type::Section, c.text, npc.name.clone()))
                        .child(
                            crate::gui::kit::markdown(child("npc-details"), npc.details())
                                .compact(),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(S)
                                .child(
                                    crate::gui::kit::Button::primary(
                                        child("npc-save"),
                                        "Save to World",
                                    )
                                    .density(theme::Density::Read)
                                    .on_click(move |_, window, cx| {
                                        saves.update(cx, |state, cx| {
                                            state.links_save_npc(window, cx);
                                        });
                                    }),
                                )
                                .child(
                                    crate::gui::kit::Button::secondary(
                                        child("npc-again"),
                                        "Roll again",
                                    )
                                    .density(theme::Density::Read)
                                    .on_click(move |_, _, cx| {
                                        again.update(cx, |state, cx| state.links_reroll(cx));
                                    }),
                                )
                                .child(
                                    crate::gui::kit::Button::quiet(child("npc-discard"), "Discard")
                                        .density(theme::Density::Read)
                                        .on_click(move |_, window, cx| {
                                            discards.update(cx, |state, cx| {
                                                state.links_close(cx);
                                                state.keyboard_to_note(window, cx);
                                            });
                                        }),
                                ),
                        );
                }
                Err(problem) => {
                    column = column.child(crate::gui::kit::Message::new(
                        crate::gui::kit::Tone::Error,
                        problem,
                    ));
                }
            }
        }
        (None, None) => {
            let words = if reading {
                Some("Reading the campaign’s notes…")
            } else {
                empty
            };
            column = column.children(
                words.map(|words| crate::gui::kit::text(Type::Small, c.muted, words)),
            );
        }
    }
    if let Some(error) = error {
        column = column.child(crate::gui::kit::Message::new(crate::gui::kit::Tone::Error, error).small());
    }
    let closes = state.clone();
    let layer = crate::gui::kit::raised()
        .id(child("links"))
        .relative()
        // The note under the layer takes no press meant for it.
        .occlude()
        .w(WIDTH)
        .p(S)
        .child(column)
        // A press outside closes it and does nothing else (the kit's one path for every layer);
        // what was typed stays as it is.
        .child(crate::gui::kit::menu::dismiss_outside(move |_, cx| {
            closes.update(cx, |state, cx| state.links_close(cx));
        }));
    let layer = crate::gui::kit::target(layer, "Link picker");
    Some(match anchor {
        Some(place) => gpui::deferred(
            gpui::anchored()
                .attach(place, gpui::Anchor::BottomLeft)
                .anchor(gpui::Anchor::TopLeft)
                .offset(gpui::point(px(0.0), XS))
                // Ctrl+F finds only in the open layer (`kit::find`).
                .child(crate::gui::kit::find::layer_start())
                .child(layer),
        )
        .with_priority(1)
        .into_any_element(),
        None => layer.absolute().top(Type::Prose.line()).left(px(0.0)).into_any_element(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_opens_only_where_it_starts_a_name_or_a_word() {
        assert!(starts_command("/", 1));
        assert!(starts_command("Met /", 5));
        assert!(starts_command("Met\n/", 5));
        assert!(!starts_command("and/", 4));
        assert!(!starts_command("Met ", 4));
        assert!(Command::GenerateNpc.matches(""));
        assert!(Command::GenerateNpc.matches("npc"));
        assert!(Command::Link.matches("LIN"));
        assert!(commands("lin ").is_empty(), "a space ends the command");
        assert!(commands("x").is_empty());
        assert_eq!(link_words("Bran"), Some("Bran"));
        assert_eq!(link_words("Bran\n"), None, "a new line ends the link");
        assert_eq!(link_words("Bran]]"), None, "a closed link ends it");
    }
}
