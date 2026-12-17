//! The note editor's link picker: one for every editor (`NoteEditor::new` takes the campaign's
//! `LinkSource`, so no host can leave it out).
//!
//! - `[[` typed in the note opens the picker at the `[[`. The words typed after it find notes
//!   (`LinkSource::find`, an index read: the best few and a count); Up and Down choose, Enter
//!   writes the link in place of `[[` and the words, and `Create “words”` makes the note and
//!   links it.
//! - `/` typed where a word starts opens the commands: `Link a note` turns the `/` into `[[`,
//!   `Create` asks for the new World entry’s name,
//!   `Generate NPC` resumes this note’s draft or rolls one, and `Image from a file…` embeds the chosen files.
//! - Ctrl+K with words selected on one line opens the picker with a search field: the search
//!   words start as the selected words and the DM may change them; the link shows the selected
//!   words exactly (white space stays outside it). Over part of a link, the link is taken whole.
//!
//! No picker opens where a link cannot go (`NoteModel::link_context`: code, a comment, the front
//! matter); in a table its `|` is written `\|`.
//!
//! The picker holds the RANGE it writes over (`Open::range`): the `[[` or `/` and the words typed
//! after it, kept by both ends. Only letters typed or deleted at its end move the end
//! (`NoteModel::typed_range`); a caret moved away, a new line, or any other change closes it, and
//! the words stay as they are. A pick writes `Exact::Pick`: the draft makes it only on the words
//! the list was drawn for (`history::Exact`), and a note is made only after the draft took the
//! link (else the step is taken back). One Ctrl+Z takes a written link back. While an input
//! method composes, keys are the composition's.
use super::super::link_source::{
    BEST, Made, MadeFile, MadeKind, NamePlace, NewImage, NoteKey, NoteLink, NoteLinks, NpcAction,
    NpcCard,
};
use super::{BodyRevision, Key, NoteState, Snapshot, field};
use crate::gui::kit::picker::{Detail, Hosted, Pick, PickerRow, PickerSource};
use crate::gui::kit::{self, tooltip};
use crate::gui::theme::{self, S, Type, XS, colors};
use crate::world::{BUILTINS, UnmakeError, WorldDefinition, WorldType};
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::FocusTrapElement as _;
use splat_content_ui::note_editor::history::LinkEdit;
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::table::Size;
use splat_content_ui::note_editor::{
    InsertPlace, LinkContext, NoteByte, NoteModel, Selection, Stamped, Toward, slice,
};
use splat_content_ui::npc_generator::{Generated, Reroll};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

mod suffix;

/// The layer's width.
const WIDTH: gpui::Pixels = px(320.0);
/// More letters after `[[` than a name needs: the DM is writing, not choosing.
const LONGEST_TYPED: usize = 64;
/// Bound the variable part of a table command. Named commands match their full labels.
const LONGEST_TABLE_COMMAND: usize = 24;

/// A link inserted at the end of prose starts a new word. The separator
/// belongs to the same edit so a single Undo also takes the space back.
fn space_before_link(source: &str, at: usize) -> bool {
    let (before, after) = source.split_at(at);
    before.ends_with(|c: char| {
        c.is_alphanumeric() || matches!(c, '.' | '?' | '!' | ',' | ':' | ';' | ']' | ')')
    }) && (after.is_empty()
        || after.starts_with(|c: char| {
            c.is_whitespace() || matches!(c, '.' | '?' | '!' | ',' | ':' | ';' | ')' | ']')
        }))
}

/// Selected words as a link takes them (Ctrl+K, `insert_link`).
struct Chosen {
    /// The bytes the link goes over.
    range: Range<usize>,
    /// The words the link shows.
    shown: String,
    /// The DM's selection.
    selected: Range<usize>,
}

/// The words selected on one line, as a link takes them: white space at either end stays
/// outside the link; over part of a link, that link whole, with the words it shows. `None` with
/// no selection, one over lines, or words a link cannot show.
fn chosen(model: &NoteModel) -> Option<Chosen> {
    let selection = model.selection()?;
    let words = model.source();
    let range = selection.range();
    let selected = range.clone();
    let chosen = slice(words, range.clone());
    let start = range.start + (chosen.len() - chosen.trim_start().len());
    let end = range.end - (chosen.len() - chosen.trim_end().len());
    if start >= end || slice(words, start..end).contains('\n') {
        return None;
    }
    let (range, shown) = match model.link_around(start..end) {
        Some((link, label)) => (link, slice(words, label).to_owned()),
        None => (start..end, slice(words, start..end).to_owned()),
    };
    if shown.contains("[[") || shown.contains("]]") {
        return None;
    }
    Some(Chosen {
        range,
        shown,
        selected,
    })
}

/// Both Ctrl+K and the menu ask once, against the same selection and context.
fn link_choice(model: &NoteModel, at_caret: bool) -> Option<(Chosen, LinkContext)> {
    let words = chosen(model).or_else(|| {
        let range = model.selection()?.range();
        (at_caret && range.is_empty() && model.link_around(range.clone()).is_none()).then(|| {
            Chosen {
                selected: range.clone(),
                range,
                shown: String::new(),
            }
        })
    })?;
    let context = model.link_context_for(&words.range)?;
    Some((words, context))
}

pub(super) fn can_link(model: &NoteModel) -> bool {
    link_choice(model, false).is_some()
}

pub(super) const LINK_SELECTION: &str = "Select words on one line that can take a link.";

/// A `/` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Link,
    Create(&'static WorldDefinition),
    GenerateNpc,
    Image,
    Table(Result<Size, &'static str>),
}

impl Command {
    fn word(self) -> &'static str {
        match self {
            Self::Link => "Link a note",
            Self::Create(definition) => definition.command,
            Self::GenerateNpc => "Generate NPC",
            Self::Image => "Image from a file…",
            Self::Table(_) => "Insert table",
        }
    }

    fn hint(self) -> gpui::SharedString {
        match self {
            Self::Link => "Find a note and link it",
            Self::Create(definition) => definition.description,
            Self::GenerateNpc => "Roll a new NPC and link it",
            Self::Image => "PNG, JPEG or WebP",
            Self::Table(Err(reason)) => reason,
            Self::Table(Ok(size)) if table_preview(size) => "First row is the header",
            Self::Table(Ok(size)) => {
                return format!(
                    "{} × {} · First row is the header",
                    size.rows(),
                    size.columns()
                )
                .into();
            }
        }
        .into()
    }

    /// The letters typed after the `/` begin the command (`generate n`), or one of its words.
    fn matches(self, typed: &str) -> bool {
        let typed = typed.to_lowercase();
        let word = self.word().to_lowercase();
        word.starts_with(&typed) || word.split(' ').any(|part| part.starts_with(&typed))
    }
}

/// A larger table keeps its dimensions in the command's hint.
fn table_preview(size: Size) -> bool {
    size.rows() <= 6 && size.columns() <= 6
}

/// Keep partial dimensions in the picker without making them actionable.
fn table_command(typed: &str) -> Option<Command> {
    let typed = typed.to_lowercase();
    if "table".starts_with(&typed) || "insert table".starts_with(&typed) {
        return Some(Command::Table(Ok(Size::DEFAULT)));
    }
    let size = typed
        .strip_prefix("table ")
        .or_else(|| typed.strip_prefix("insert table "))
        .unwrap_or(&typed);
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    let Some((r, c)) = size.split_once(['x', '×']) else {
        return digits(size).then_some(Command::Table(Err("Type rows × columns, such as /4x3.")));
    };
    if !digits(r) || !digits(c) || r.is_empty() {
        return None;
    }
    Some(Command::Table(if c.is_empty() {
        Err("Type the number of columns.")
    } else if r.trim_matches('0').is_empty() || c.trim_matches('0').is_empty() {
        Err("Use at least 1 row and 1 column.")
    } else {
        r.parse()
            .ok()
            .zip(c.parse().ok())
            .and_then(|(rows, cols)| Size::checked(rows, cols))
            .ok_or("Use positive sizes up to 10,000 cells.")
    }))
}

fn commands(typed: &str, block: bool) -> Vec<Command> {
    if typed.contains('\n') {
        return Vec::new();
    }
    std::iter::once(Command::Link)
        .chain(BUILTINS.iter().map(Command::Create))
        .chain([Command::GenerateNpc, Command::Image])
        .filter(|command| command.matches(typed))
        .chain(
            (block && typed.len() <= LONGEST_TABLE_COMMAND)
                .then(|| table_command(typed))
                .flatten(),
        )
        .collect()
}

/// The `/` before byte `caret` starts a line or a word. In `and/or` or `1/2` it is only a slash.
fn starts_command(words: &str, caret: usize) -> bool {
    let mut before = slice(words, 0..caret).chars().rev();
    before.next() == Some('/') && before.next().is_none_or(char::is_whitespace)
}

/// The pending slash command immediately before this point.
fn name_command(before: &str) -> Option<(usize, &str)> {
    let (_, typed) = before.rsplit('\n').next()?.rsplit_once('/')?;
    let start = before.len() - typed.len() - 1;
    starts_command(before, start + 1).then_some((start, typed))
}

/// Bind a draft to the command and the words before it on this line.
fn command_owner(before: &str) -> String {
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    format!("/{line} {}", before.rsplit('\n').next().unwrap_or_default())
}

fn saved_command(
    words: &str,
    definition: &'static WorldDefinition,
    owner: &str,
) -> Option<Range<usize>> {
    if !owner.is_empty() {
        let (number, prefix) = owner.strip_prefix('/')?.split_once(' ')?;
        let line = number.parse::<usize>().ok()?.checked_sub(1)?;
        let start: usize = words.split_inclusive('\n').take(line).map(str::len).sum();
        let end = start + prefix.len();
        let before = words.get(..end)?;
        let (slash, typed) = name_command(before)?;
        return (command_owner(before) == owner
            && words[end..].chars().next().is_none_or(char::is_whitespace)
            && Command::Create(definition).matches(typed))
        .then_some(slash..end);
    }
    // Older drafts did not identify a line. Accept only one unambiguous command.
    let mut end = 0;
    let mut found = None;
    for line in words.split_inclusive('\n') {
        end += line.len();
        let to = end - (line.len() - line.trim_end().len());
        if let Some((start, typed)) = name_command(&words[..to])
            && !typed.is_empty()
            && Command::Create(definition).matches(typed)
        {
            if found.is_some() {
                return None;
            }
            found = Some(start..to);
        }
    }
    found
}

/// A partial link may already have a heading, a block id or a label.
fn link_words(typed: &str) -> Option<&str> {
    (!typed.contains(['\n', '\r'])
        && !typed.contains("]]")
        && !typed.contains("[[")
        && typed.chars().count() <= LONGEST_TYPED)
        .then_some(typed)
}

/// What the picker lists now: notes, or commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Create(&'static WorldDefinition),
    Types,
    Notes,
    Commands(bool),
}

/// What the picker's rows read (the picker's view): the editor's link source, as its host gave
/// it in the last frame, and the mode; and how many notes the last search shows and found.
pub(crate) struct LinkView {
    links: Option<NoteLinks>,
    local: Option<Vec<String>>,
    mode: Mode,
    found: Cell<(usize, usize)>,
    /// The original spelling, kept while the second search filters types.
    title: String,
    command_owner: String,
}

impl LinkView {
    fn held_npc(&self) -> Option<NpcCard> {
        self.links.as_ref()?.held_npc()
    }
}

/// A row: a note by its file, or a command.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum LinkKey {
    ChooseType,
    Section(suffix::Section),
    Type(WorldType),
    Note(NoteKey),
    Command(Command),
}

/// The rows the words found.
pub(crate) enum Found {
    Sections(Vec<suffix::Section>),
    Types {
        builtin: Vec<WorldType>,
        custom: crate::matching::choices::Found,
        choices: Box<crate::matching::choices::ChoiceList<WorldType>>,
    },
    Notes {
        hits: Vec<usize>,
        query: String,
    },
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
        view.found.set((0, 0));
        match view.mode {
            Mode::Types => {
                let builtin = BUILTINS
                    .iter()
                    .filter(|definition| definition.key.contains(words))
                    .map(WorldDefinition::kind)
                    .collect();
                let choices = Box::new(
                    view.links
                        .as_ref()
                        .map(|links| links.custom_types())
                        .unwrap_or_default(),
                );
                let custom = choices.find(words, &[]);
                Found::Types {
                    builtin,
                    custom,
                    choices,
                }
            }
            Mode::Create(_) => Found::Notes {
                hits: Vec::new(),
                query: words.to_owned(),
            },
            Mode::Commands(block) => Found::Commands(
                commands(words, block)
                    .into_iter()
                    .filter(|cmd| !matches!(cmd, Command::Table(Err(_))))
                    .collect(),
            ),
            Mode::Notes => {
                let query = suffix::query(words, view.links.as_ref());
                if let Some(found) = suffix::sections(view, query) {
                    return found;
                }
                let words = query.name;
                let (found, all) = match &view.links {
                    Some(links) if !words.is_empty() => {
                        let (mut hits, total) = links.find(words, BEST);
                        // Hosts can combine several indexes. Keep their order within each tier.
                        hits.sort_by_cached_key(|&at| {
                            links.completion_rank(at, words).unwrap_or((u8::MAX, false))
                        });
                        (hits, total)
                    }
                    _ => (Vec::new(), 0),
                };
                view.found.set((found.len(), all));
                Found::Notes {
                    hits: found,
                    query: words.to_owned(),
                }
            }
        }
    }

    fn count(&self, found: &Found) -> usize {
        match found {
            Found::Sections(matches) => matches.len(),
            Found::Types {
                builtin, custom, ..
            } => builtin.len() + custom.len(),
            Found::Notes { hits, .. } => hits.len(),
            Found::Commands(found) => found.len(),
        }
    }

    fn allow_create(&self, _: &LinkView, found: &Found, _: &str) -> bool {
        match found {
            Found::Sections(_) => false,
            Found::Notes { query, .. } => {
                !query.is_empty() && !crate::lookup::filters::Query::parse(query).filtered()
            }
            _ => true,
        }
    }

    fn create_detail(&self, view: &LinkView, words: &str) -> Option<Detail> {
        let (name, kind) = match view.mode {
            Mode::Notes => (
                suffix::query(words, view.links.as_ref()).name,
                WorldType::NONE,
            ),
            Mode::Create(definition) => (words, definition.kind()),
            _ => return None,
        };
        let detail = view
            .links
            .as_ref()?
            .destination(name, &kind)
            .unwrap_or_else(|reason| reason);
        Some(Detail::Words(detail.into()))
    }

    fn ranked(&self, found: &Found) -> bool {
        matches!(found, Found::Notes { .. })
    }

    fn preselect(&self, view: &LinkView, found: &Found, _: &str, opened: bool) -> Option<usize> {
        let Found::Notes { hits, query } = found else {
            return Some(0);
        };
        let links = view.links.as_ref()?;
        let rank = |&at: &usize| links.completion_rank(at, query);
        let Some(first) = hits.first().and_then(rank) else {
            // A prefilled label may be unrelated to the destination. Keep the
            // suggestions open. Typed names can create even with prose hits.
            return (!opened || hits.is_empty()).then_some(hits.len());
        };
        // Never decide between two equally good names, even across aliases.
        (hits.get(1).and_then(rank) != Some(first)).then_some(0)
    }

    fn rows(&self, view: &LinkView, found: &Found, range: Range<usize>) -> Vec<PickerRow<LinkKey>> {
        let range = range.start.min(self.count(found))..range.end.min(self.count(found));
        match found {
            Found::Sections(matches) => matches[range].iter().map(suffix::Section::row).collect(),
            Found::Types {
                builtin,
                custom,
                choices,
            } => {
                let Some(links) = &view.links else {
                    return Vec::new();
                };
                let start = range.start.saturating_sub(builtin.len());
                let end = range.end.saturating_sub(builtin.len());
                let extra = choices
                    .rows(custom, start..end)
                    .into_iter()
                    .map(|row| row.key);
                builtin[range.start.min(builtin.len())..range.end.min(builtin.len())]
                    .iter()
                    .cloned()
                    .chain(extra)
                    .map(|kind| {
                        let detail = links
                            .destination(&view.title, &kind)
                            .unwrap_or_else(|why| why);
                        PickerRow {
                            words: crate::world::type_label(&kind).into(),
                            detail: Some(Detail::Words(detail.into())),
                            key: LinkKey::Type(kind),
                        }
                    })
                    .collect()
            }
            Found::Commands(found) => found[range]
                .iter()
                .map(|&command| PickerRow {
                    key: LinkKey::Command(command),
                    words: command.word().into(),
                    detail: Some(Detail::Words(
                        if let Command::Create(definition) = command
                            && let Some(name) = view.links.as_ref().and_then(|links| {
                                links.entry_name(definition.kind(), &view.command_owner)
                            })
                        {
                            format!("Continue “{}”", name.words).into()
                        } else if command == Command::GenerateNpc && view.held_npc().is_some() {
                            "Continue the NPC draft".into()
                        } else if matches!(command, Command::Table(_)) && found.len() > 1 {
                            "3 × 3 · Set size with /4x3".into()
                        } else {
                            command.hint()
                        },
                    )),
                })
                .collect(),
            Found::Notes { hits, query } => {
                let Some(links) = &view.links else {
                    return Vec::new();
                };
                let rank = |&at: &usize| links.completion_rank(at, query);
                let tie = hits
                    .first()
                    .and_then(rank)
                    .filter(|first| hits.get(1).and_then(rank) == Some(*first));
                hits[range]
                    .iter()
                    .filter_map(|&at| {
                        #[cfg(test)]
                        ROWS_ASKED.with(|asked| asked.set(asked.get() + 1));
                        let row = links.row(at)?;
                        let mut words = match links.matched_alias(at, query) {
                            Some(alias) => format!("{} · {alias}", row.words).into(),
                            None => row.words,
                        };
                        if tie.is_some()
                            && rank(&at) == tie
                            && let Some(kind) = links.note_type(at)
                        {
                            words = format!("{words} · {kind}").into();
                        }
                        Some(PickerRow {
                            key: LinkKey::Note(row.key),
                            words,
                            detail: row.detail,
                        })
                    })
                    .collect()
            }
        }
    }

    fn position(&self, view: &LinkView, found: &Found, key: &LinkKey) -> Option<usize> {
        match (found, key) {
            (Found::Sections(matches), LinkKey::Section(section)) => {
                matches.iter().position(|other| other == section)
            }
            (
                Found::Types {
                    builtin,
                    custom,
                    choices,
                },
                LinkKey::Type(kind),
            ) => builtin
                .iter()
                .position(|k| k == kind)
                .or_else(|| Some(builtin.len() + choices.position(custom, kind)?)),
            (Found::Commands(found), LinkKey::Command(command)) => {
                found.iter().position(|other| other == command)
            }
            (Found::Notes { hits, .. }, LinkKey::Note(key)) => {
                let at = view.links.as_ref()?.place(key)?;
                hits.iter().position(|&other| other == at)
            }
            _ => None,
        }
    }
}

/// Where the picker is.
enum Stage {
    /// A name from the note or the selection's search. Typing now filters types.
    Types { shown: Option<String> },
    /// A new title over a slash command or a session task. Only a task becomes the summary.
    Create {
        definition: &'static WorldDefinition,
        summary: String,
        task: String,
    },
    /// `[[` and the words typed after it (`Open::range`): they find notes.
    Link,
    /// `/` and the letters typed after it: they find commands.
    Command(bool),
    /// Ctrl+K on the selected words (`selected`, as the DM selected them): the link shows
    /// `shown` over `Open::range` (white space left out, a link taken whole); the search field
    /// finds notes. Any change of the words or the selection closes it.
    Selection {
        shown: String,
        selected: Range<usize>,
        changing: bool,
    },
    /// `Generate NPC`: the NPC rolled (or why none was), to save and link at the range's start.
    Npc(Result<NpcCard, String>),
}

/// A control belongs to one opening of one picker. Its focus handle is fresh even
/// when the same draft reopens at another caret. Deferred picks use the same check.
#[derive(Clone)]
struct Picker {
    editor: gpui::WeakEntity<NoteState>,
    focus: gpui::FocusHandle,
}

impl Picker {
    fn update(&self, cx: &mut App, act: impl FnOnce(&mut NoteState, &mut Context<NoteState>)) {
        let _ = self.editor.update(cx, |state, cx| {
            if let Some(open) = &state.links_state.open
                && open.picker.focus == self.focus
            {
                state.links_check(cx);
                if state.links_state.is_open() {
                    act(state, cx);
                }
            }
        });
    }
}

/// An open picker.
struct Open {
    stage: Stage,
    /// This creation owns its chosen place, including an explicit Clear.
    place: Option<Rc<Cell<Option<uuid::Uuid>>>>,
    /// Keep the heading or block id when changing a link or choosing a note type.
    heading: Option<String>,
    /// The bytes a pick writes over, kept for the words now (`links_check` keeps it current).
    range: Stamped<Range<NoteByte>>,
    /// What a link there is part of (a table writes `\|`).
    context: LinkContext,
    /// The rows, while the stage lists any.
    list: Option<Hosted<LinkView, Rows>>,
    /// Why the last act did not work (a create that found the file there).
    error: Option<String>,
    /// The search field takes the keyboard on its first draw (Ctrl+K).
    focus_field: bool,
    picker: Picker,
}

fn name_changed(error: &mut Option<String>) {
    error.take_if(|reason| crate::world::entry_name_error(reason));
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Stage::Npc(Ok(card)) = &self.stage {
            card.draft.borrow_mut().close();
        }
    }
}

/// The note editor's link picker (`NoteState::links`).
#[derive(Default)]
pub(in crate::gui::kit::note_editor) struct Links {
    view: Option<Entity<LinkView>>,
    open: Option<Open>,
    /// The caret is outside the link for typing. Only Follow may step back into it.
    just_written: Option<Stamped<NoteByte>>,
    /// The notes this editor's picker made, each with its Undo (`links_unmake`), shown under
    /// the note. Each is the result of its own note's make: it ends at its Undo, and the next
    /// make clears only the lines whose Undo ended. They go with the editor (the session).
    made: Vec<MadeLink>,
    earlier: bool,
    /// Dismissing a reminder in one editor never discards the shared draft or Undo.
    hidden_npc: Option<NpcReminder>,
    /// The comment scan for a paused NPC only runs when the caret or text changes.
    resume_at: Cell<Option<Stamped<(NoteByte, bool)>>>,
    /// The last `MadeLink::serial` given.
    serial: u64,
    /// Why the last pasted or dropped image went in as no embed (`attach`), or a dropped entry as
    /// no link (`drop_entry`), under the note. It ends at its Dismiss or at the next paste or
    /// drop.
    pub(super) refused: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NpcReminder {
    Held(uuid::Uuid),
    Discarded(uuid::Uuid),
}

/// What the draft accepted, before the picker tries to create a file.
struct WrittenLink {
    base: BodyRevision,
    range: Range<usize>,
    replaced: String,
    before: Selection,
}

/// The target receipt and the entire inverse edit travel together. Positions
/// belong to the draft's history, including edits made in other views.
struct LinkUndo {
    target: MadeFile,
    section: Option<String>,
    base: BodyRevision,
    range: Range<usize>,
    link: String,
    replaced: String,
}

impl LinkUndo {
    fn follow(&mut self, now: &Snapshot) -> bool {
        let Some(writes) = now.since(self.base) else {
            return false;
        };
        for change in writes.iter().flat_map(|write| write.changes.iter()) {
            self.range = change.covering(self.range.clone());
        }
        self.base = now.revision;
        now.words.get(self.range.clone()) == Some(self.link.as_str())
    }

    fn remove(&self, state: &NoteState, cx: &mut App) -> Result<Option<String>, UnmakeError> {
        let model = state.note.read();
        let links = state
            .links_source(cx)
            .filter(|_| {
                state.cache == Some(self.base)
                    && model.source().get(self.range.clone()) == Some(self.link.as_str())
                    && model.can_pick(&self.range)
            })
            .ok_or_else(|| UnmakeError::Ended(self.target.kind.words_changed(&self.target.name)))?;
        links.check_host(self.base, self.link.trim_start(), cx)?;
        (self.target.unmake)(cx)
    }
}

struct MadeLink {
    serial: u64,
    stage: MadeStage,
}

enum MadeStage {
    Linked {
        undo: LinkUndo,
        warning: Option<String>,
    },
    Ended(String),
    Retained {
        reason: String,
        path: std::path::PathBuf,
    },
}

impl Links {
    pub(super) fn just_written(&self, model: &NoteModel) -> Option<usize> {
        let end = *model.read(self.just_written.as_ref()?)?;
        let selection = model.selection()?;
        (selection.head == end && selection.range().is_empty()).then_some(end.get())
    }

    /// A change inside the link collapses its range. Never search for another
    /// occurrence of the same link, even after Undo or a reload.
    pub(super) fn follow(&mut self, now: &Snapshot) {
        for line in &mut self.made {
            if let MadeStage::Linked { undo, .. } = &mut line.stage
                && !undo.follow(now)
            {
                let name = &undo.target.name;
                line.stage = match &undo.target.kind {
                    MadeKind::Note => MadeStage::Ended(undo.target.kind.words_changed(name)),
                    MadeKind::Image { folder, path } => MadeStage::Retained {
                        reason: format!(
                            "The embed changed or was removed. “{name}” stays in {folder}."
                        ),
                        path: path.clone(),
                    },
                };
            }
        }
    }

    fn can_resume(&self, model: &NoteModel) -> bool {
        let at = model
            .selection()
            .map_or_else(|| model.window().start(), |selection| selection.head);
        if let Some(kept) = self.resume_at.get()
            && let Some((byte, allowed)) = model.read(&kept)
            && *byte == at
        {
            return *allowed;
        }
        let allowed = model.link_context_for(&(at.get()..at.get())).is_some();
        self.resume_at.set(Some(model.stamp((at, allowed))));
        allowed
    }

    fn discarded_npc(&self, cx: &App) -> Option<(uuid::Uuid, Rc<Generated>)> {
        self.view.as_ref()?.read(cx).links.as_ref()?.discarded_npc()
    }

    pub(super) fn has_results(&self, cx: &App) -> bool {
        !self.made.is_empty() || self.refused.is_some() || self.discarded_npc(cx).is_some()
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

impl NoteState {
    /// Tooltip hit boxes only. The text area and the note keep their normal
    /// pointer gestures. A wrapped link has one box per visible line.
    pub(in crate::gui::kit::note_editor) fn link_hints(&self, cx: &App) -> Vec<AnyElement> {
        let mut hints = Vec::new();
        let links = &self.note.links;
        if links.is_empty() {
            return hints;
        }
        let Some(view) = self.note.read().display() else {
            return hints;
        };
        let input = self.note.input().read(cx);
        let Some(lines) = field::AreaLines::visible(input, self.scroll.bounds(), view.text.len())
        else {
            return hints;
        };
        let first = links.partition_point(|(range, _)| range.end <= lines.shown.start);
        for (range, target) in &links[first..] {
            if range.start >= lines.shown.end {
                break;
            }
            let visible = range.start.max(lines.shown.start)..range.end.min(lines.shown.end);
            lines.each(input, &visible, |bounds| {
                let at = bounds.origin - self.place.origin;
                let target = target.clone();
                let links = self.links.clone();
                hints.push(
                    div()
                        .id(("note-link-hint", hints.len()))
                        .absolute()
                        .left(at.x)
                        .top(at.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .tooltip(move |window, cx| {
                            let target = kit::markdown_source::resolve(
                                target.clone(),
                                links.from.as_ref(),
                                cx,
                            );
                            let hint = if target
                                .as_ref()
                                .is_some_and(|t| field::missing_link(t, &links, cx))
                            {
                                "Ctrl+click or Ctrl+Enter to choose a destination."
                            } else {
                                "Click to edit. Ctrl+click or Ctrl+Enter to open."
                            };
                            tooltip::line_tip(hint.into(), bounds)(window, cx)
                        })
                        .into_any_element(),
                );
            });
        }
        hints
    }

    /// The host's link source for this frame (`NoteEditor::new`), then the check.
    pub(super) fn links_given(&mut self, links: NoteLinks, cx: &mut Context<Self>) {
        match &self.links_state.view {
            Some(view) => view.update(cx, |view, _| view.links = Some(links)),
            None => {
                self.links_state.view = Some(cx.new(|_| LinkView {
                    links: Some(links),
                    local: None,
                    mode: Mode::Notes,
                    found: Cell::new((0, 0)),
                    title: String::new(),
                    command_owner: String::new(),
                }));
            }
        }
        self.links_check(cx);
    }

    /// The DM typed `typed` (the last edit the draft took): `[[`, or `/` where a word starts,
    /// opens the picker there, where a link can go.
    pub(super) fn links_typed(&mut self, typed: Option<&str>, cx: &mut Context<Self>) {
        if self.links_state.open.is_some() || typed.is_none_or(|typed| typed.chars().count() != 1) {
            return;
        }
        let model = self.note.read();
        let Some(selection) = model
            .selection()
            .filter(|selection| selection.range().is_empty())
        else {
            return;
        };
        let caret = selection.head.get();
        let words = model.source();
        let before = slice(words, 0..caret);
        let (stage, start) = if before.ends_with("[[") && !before.ends_with("[[[") {
            (Stage::Link, caret - 2)
        } else if starts_command(words, caret) {
            (
                Stage::Command(
                    (caret == 1 || words[..caret - 1].ends_with('\n'))
                        && (caret == words.len() || words[caret..].starts_with('\n'))
                        && model.link_context(caret - 1) == Some(LinkContext::Prose),
                ),
                caret - 1,
            )
        } else {
            return;
        };
        let Some(context) = model.link_context(start) else {
            return;
        };
        let range = model.stamp(model.byte(start)..model.byte(caret));
        self.links_open(stage, range, context, cx);
    }

    pub(super) fn resume_name(
        &mut self,
        words: &str,
        place: NamePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.note.composing(window, cx) || self.note.read().source() != words {
            return false;
        }
        match place {
            NamePlace::Storyline(task) => {
                self.note
                    .program(window, cx, |model| model.jump_to(task.range.start));
                self.note.reveal_caret(cx);
                self.story_title(words, task, cx)
            }
            NamePlace::Command(definition, task) => {
                let Some(range) = saved_command(words, definition, &task) else {
                    return false;
                };
                let model = self.note.read();
                let Some(context) = model.link_context_for(&range) else {
                    return false;
                };
                if model.link_around(range.clone()).is_some() {
                    return false;
                }
                self.note
                    .program(window, cx, |model| model.jump_to(range.end));
                self.note.reveal_caret(cx);
                let model = self.note.read();
                if model.source() != words || !model.window().holds(range.start) {
                    return false;
                }
                let range = model.stamp(model.byte(range.start)..model.byte(range.end));
                self.links_open(
                    Stage::Create {
                        definition,
                        summary: String::new(),
                        task,
                    },
                    range,
                    context,
                    cx,
                );
                true
            }
        }
    }

    /// Promote exactly the task words the planner saw. The editor keeps the range
    /// stamped while the title field is open, just like a new note made via Ctrl+K.
    pub(super) fn story_title(
        &mut self,
        words: &str,
        task: crate::sessions::StoryTask,
        cx: &mut Context<Self>,
    ) -> bool {
        let model = self.note.read();
        let crate::sessions::StoryTask { range: task, owner } = task;
        if model.source() != words || model.link_context(task.start) != Some(LinkContext::Prose) {
            return false;
        }
        let range = model.stamp(model.byte(task.start)..model.byte(task.end));
        self.links_open(
            Stage::Create {
                definition: &WorldDefinition::STORYLINE,
                summary: slice(words, task).to_owned(),
                task: owner,
            },
            range,
            LinkContext::Prose,
            cx,
        );
        true
    }

    /// An explicit Link or Ctrl+K can resume a dismissed picker. Only the text up
    /// to this caret belongs to it. Never resume inside an existing link.
    fn resume_picker(&mut self, caret: usize, cx: &mut Context<Self>) -> Option<()> {
        let model = self.note.read();
        let before = &model.source()[..caret];
        let line = before.rsplit('\n').next()?;
        let (stage, start) = if let Some((_, typed)) = line.rsplit_once("[[")
            && link_words(typed).is_some()
            && !typed.contains(['[', ']'])
        {
            (Stage::Link, before.len() - typed.len() - 2)
        } else {
            let (start, typed) = name_command(before)?;
            let links = self.links_source(cx)?;
            let task = command_owner(before);
            let mut drafts = BUILTINS.iter().filter(|definition| {
                Command::Create(definition).matches(typed)
                    && links.entry_name(definition.kind(), &task).is_some()
            });
            let definition = drafts.next()?;
            let stage = if drafts.next().is_some() {
                Stage::Command(false)
            } else {
                Stage::Create {
                    definition,
                    summary: String::new(),
                    task,
                }
            };
            (stage, start)
        };
        let context = model.link_context_for(&(start..caret))?;
        let range = model.stamp(model.byte(start)..model.byte(caret));
        self.links_open(stage, range, context, cx);
        Some(())
    }

    /// A click on a warning and Change link start from the same link. Bring
    /// this block into the editor before anchoring the picker to it.
    pub(crate) fn change_link(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.note.composing(window, cx) {
            return false;
        }
        let found = self.dm(window, cx, |model, _, _| {
            let (link, label) = model.link_around(at..at)?;
            let caret = model.caret(label.start);
            model.set_selection(caret);
            model.resume_cell();
            Some(link.start)
        });
        let Some(at) = found else { return false };
        self.keyboard_to_note(window, cx);
        self.choose_destination(at, cx)
    }

    fn choose_destination(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        let model = self.note.read();
        let Some((range, label)) = model.link_around(at..at) else {
            return false;
        };
        let Some(context) = model.link_context_for(&range) else {
            return false;
        };
        let Some(selection) = model.selection() else {
            return false;
        };
        let shown = slice(model.source(), label).to_owned();
        self.start_selection(
            Chosen {
                range,
                shown,
                selected: selection.range(),
            },
            context,
            cx,
        )
    }

    pub(super) fn remove_link(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.note.read();
        if let Some((link, label)) = model.link_around(at..at) {
            let words = slice(model.source(), label).to_owned();
            self.write_exact(link, &words, LinkEdit::Insert, window, cx);
            self.keyboard_to_note(window, cx);
        }
    }

    /// Ctrl+K changes an existing link, resumes an unfinished link or command,
    /// or links a selection. At an ordinary caret it opens Lookup.
    /// The explicit Link button also accepts a caret. Its field holds the query
    /// until a choice, so cancelling leaves the draft and its history intact.
    pub(super) fn links_selection(&mut self, at_caret: bool, cx: &mut Context<Self>) -> bool {
        let model = self.note.read();
        if let Some(selection) = model.selection()
            && selection.range().is_empty()
        {
            if model.link_around(selection.range()).is_some() {
                return self.choose_destination(selection.head.get(), cx);
            }
            if self.resume_picker(selection.head.get(), cx).is_some() {
                return true;
            }
        }
        let model = self.note.read();
        let Some((chosen, context)) = link_choice(model, at_caret) else {
            if !at_caret && model.selection().is_some_and(|s| !s.range().is_empty()) {
                self.links_state.refused = Some(LINK_SELECTION.to_owned());
                cx.notify();
                return true;
            }
            return false;
        };
        self.start_selection(chosen, context, cx)
    }

    fn start_selection(
        &mut self,
        chosen: Chosen,
        context: LinkContext,
        cx: &mut Context<Self>,
    ) -> bool {
        let Chosen {
            range,
            shown,
            selected,
        } = chosen;
        let model = self.note.read();
        if self.links_state.refused.as_deref() == Some(LINK_SELECTION) {
            self.links_state.refused = None;
        }
        let destination = suffix::destination(
            model.source(),
            range.start,
            self.links.from.as_ref(),
            self.links_source(cx).as_ref(),
        );
        let changing = destination.is_some();
        let (words, heading) = destination.unwrap_or_else(|| (shown.clone(), None));
        let range = model.stamp(model.byte(range.start)..model.byte(range.end));
        self.links_open(
            Stage::Selection {
                shown,
                selected,
                changing,
            },
            range,
            context,
            cx,
        );
        if let Some(open) = self.links_state.open.as_mut() {
            open.heading = heading;
            if let Some(list) = &open.list {
                list.set_words(&words, cx);
            }
        }
        true
    }

    fn links_open(
        &mut self,
        stage: Stage,
        range: Stamped<Range<NoteByte>>,
        context: LinkContext,
        cx: &mut Context<Self>,
    ) {
        if matches!(stage, Stage::Command(_) | Stage::Npc(_)) {
            self.links_state.hidden_npc = None;
        }
        let picker = Picker {
            editor: cx.weak_entity(),
            focus: cx.focus_handle(),
        };
        let list = self.links_list(&stage, picker.clone(), cx);
        let mut restored = None;
        if let Stage::Create {
            definition, task, ..
        } = &stage
            && let Some(list) = &list
            && let Some(name) = self
                .links_source(cx)
                .and_then(|links| links.entry_name(definition.kind(), task))
        {
            list.set_words(&name.words, cx);
            restored = Some(name.place);
        }
        let place = matches!(stage, Stage::Create { .. } | Stage::Types { .. }).then(|| {
            let repair =
                self.links_state.open.as_ref().is_some_and(|open| {
                    matches!(open.stage, Stage::Selection { changing: true, .. })
                });
            Rc::new(Cell::new(restored.unwrap_or_else(|| {
                self.links_source(cx)
                    .and_then(|links| links.proposed_place(repair, cx))
            })))
        });
        let focus_field = matches!(
            stage,
            Stage::Selection { .. } | Stage::Create { .. } | Stage::Types { .. }
        );
        self.links_state.open = Some(Open {
            stage,
            place,
            heading: None,
            range,
            context,
            list,
            error: None,
            focus_field,
            picker,
        });
        self.links_check(cx);
        cx.notify();
    }

    /// The rows of `stage`: notes for `[[` and Ctrl+K, with `Create`; commands for `/`.
    fn links_list(
        &mut self,
        stage: &Stage,
        picker: Picker,
        cx: &mut Context<Self>,
    ) -> Option<Hosted<LinkView, Rows>> {
        let mode = match stage {
            Stage::Types { .. } => Mode::Types,
            Stage::Link | Stage::Selection { .. } => Mode::Notes,
            Stage::Create { definition, .. } => Mode::Create(definition),
            Stage::Command(block) => Mode::Commands(*block),
            Stage::Npc(_) => return None,
        };
        let view = self.links_state.view.clone()?;
        view.update(cx, |view, _| {
            view.mode = mode;
            view.command_owner.clear();
            view.local = matches!(stage, Stage::Selection { .. })
                .then(|| crate::gui::links::anchors(self.note.read().source()));
            view.found.set((0, 0));
        });
        let (id, name) = match mode {
            Mode::Notes => ("note-links", "Notes to link"),
            Mode::Types => ("note-types", "Note types"),
            Mode::Create(definition) => ("note-entry", definition.prompt),
            Mode::Commands(_) => ("note-commands", "Commands"),
        };
        let types = picker.clone();
        let list = Hosted::with_search_words(
            id,
            name,
            (Rows, view),
            match mode {
                Mode::Notes => Some("Create".into()),
                Mode::Create(definition) => Some(definition.command.into()),
                Mode::Commands(_) | Mode::Types => None,
            },
            // The pick acts once the list's own update ends: it reads the list's view.
            move |_, pick, words, window, cx| {
                let picker = picker.clone();
                let words = words.trim().to_owned();
                window.defer(cx, move |window, cx| {
                    picker.update(cx, |state, cx| state.links_pick(pick, words, window, cx));
                });
                super::super::super::picker::Answer::Deferred
            },
            cx,
        );
        Some(match mode {
            Mode::Commands(_) => list.compact().wrap_arrows(cx),
            Mode::Notes => {
                list.create_alternate("Create by type…", move |_, words, window, cx| {
                    let picker = types.clone();
                    let words = words.trim().to_owned();
                    window.defer(cx, move |window, cx| {
                        picker.update(cx, |state, cx| {
                            state.links_pick(Pick::Row(LinkKey::ChooseType), words, window, cx)
                        });
                    });
                })
            }
            Mode::Types | Mode::Create(_) => list.stacked(),
        })
    }

    pub(super) fn links_close(&mut self, cx: &mut Context<Self>) {
        if self.links_state.open.take().is_some() {
            cx.notify();
        }
    }

    /// After every input and every frame: the picker stays open only while its range holds.
    /// `[[` and `/`: the range is as the DM typed it, and only letters typed or deleted at its
    /// end move its end (`NoteModel::typed_range`), with the caret there. Ctrl+K and the NPC
    /// card: the words did not change (and for Ctrl+K the selection is the range). The rows
    /// follow the typed words.
    pub(super) fn links_check(&mut self, cx: &mut Context<Self>) {
        if self.links_state.just_written(self.note.read()).is_none() {
            self.links_state.just_written = None;
        }
        if self.links_state.refused.as_deref() == Some(LINK_SELECTION)
            && self
                .note
                .read()
                .selection()
                .is_none_or(|s| s.range().is_empty())
        {
            self.links_state.refused = None;
        }
        let Some(open) = &mut self.links_state.open else {
            return;
        };
        let model = self.note.read();
        let words = model.source();
        let kept = match &mut open.stage {
            Stage::Selection { selected, .. } => model
                .read(&open.range)
                .filter(|_| {
                    model
                        .selection()
                        .is_some_and(|selection| selection.range() == *selected)
                })
                .cloned(),
            // The same note can have another editor. A saved or discarded card there can no
            // longer be edited, submitted or discarded here.
            Stage::Npc(Ok(card)) => self
                .links_state
                .view
                .as_ref()
                .and_then(|view| view.read(cx).held_npc())
                .filter(|current| current.id == card.id)
                .and_then(|_| model.read(&open.range).cloned()),
            Stage::Create { .. } | Stage::Types { .. } | Stage::Npc(Err(_)) => {
                model.read(&open.range).cloned()
            }
            Stage::Link | Stage::Command(_) => model.typed_range(&open.range).filter(|range| {
                model.selection().is_some_and(|selection| {
                    selection.range() == (range.end.get()..range.end.get())
                })
            }),
        };
        let Some(range) = kept else {
            self.links_close(cx);
            return;
        };
        let held = words.get(range.start.get()..range.end.get()).unwrap_or("");
        let typed: Option<String> = match &open.stage {
            Stage::Link => held.strip_prefix("[[").and_then(link_words),
            Stage::Command(block) => held
                .strip_prefix('/')
                .filter(|typed| !commands(typed, *block).is_empty()),
            Stage::Create { .. }
            | Stage::Types { .. }
            | Stage::Selection { .. }
            | Stage::Npc(_) => Some(""),
        }
        .map(str::to_owned);
        let Some(typed) = typed else {
            self.links_close(cx);
            return;
        };
        open.range = model.stamp(range.clone());
        if typed.starts_with('#')
            && let Some(view) = &self.links_state.view
            && view.read(cx).local.is_none()
        {
            let anchors = crate::gui::links::anchors(words);
            view.update(cx, |view, _| view.local = Some(anchors));
        }
        if matches!(open.stage, Stage::Link | Stage::Command(_))
            && let Some(list) = &open.list
        {
            if matches!(open.stage, Stage::Command(_))
                && let Some(view) = &self.links_state.view
                && (view.read(cx).command_owner.is_empty() || list.words(cx) != typed)
            {
                view.update(cx, |view, _| {
                    view.command_owner = command_owner(&words[..range.end.get()])
                });
            }
            if open.error.is_some() && list.words(cx) != typed {
                name_changed(&mut open.error);
            }
            list.set_words(&typed, cx);
        }
        // A picker that lists notes asks for the indexes it reads, after this update (a check
        // runs in a draw too); a closed picker never does.
        if matches!(open.stage, Stage::Link | Stage::Selection { .. })
            && let Some(links) = self.links_source(cx)
            && !links.prepared()
        {
            cx.defer(move |cx| links.prepare(cx));
        }
    }

    /// The DM chose a row, or `Create`. Nothing is written when the range no longer holds (a
    /// press on a row drawn before a change).
    fn links_pick(
        &mut self,
        pick: Pick<LinkKey>,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(links) = self.links_source(cx) else {
            return;
        };
        let Some(range) = self.links_range() else {
            self.links_close(cx);
            return;
        };
        let Some(open) = &mut self.links_state.open else {
            return;
        };
        let query = links.link_text(&words);
        if matches!(
            open.stage,
            Stage::Link
                | Stage::Selection {
                    changing: false,
                    ..
                }
        ) || matches!(open.stage, Stage::Selection { .. }) && query.heading.is_some()
        {
            open.heading = query.heading.map(str::to_owned);
        }
        let context = open.context;
        let shown = match &open.stage {
            Stage::Selection { shown, .. } if !shown.is_empty() => Some(shown.clone()),
            Stage::Link if words.contains('|') => splat::content::links::Inside::of(&words)
                .label
                .map(str::to_owned),
            Stage::Link => match &pick {
                Pick::Row(
                    LinkKey::Note(key)
                    | LinkKey::Section(suffix::Section {
                        file: Some(key), ..
                    }),
                ) if links
                    .place(key)
                    .and_then(|at| links.name_match(at, &query.name.to_lowercase()))
                    == Some((0, true)) =>
                {
                    Some(query.name.to_owned())
                }
                _ => None,
            },
            _ => None,
        };
        match pick {
            Pick::Row(LinkKey::ChooseType) => {
                if let Some(view) = &self.links_state.view {
                    view.update(cx, |view, _| query.name.clone_into(&mut view.title));
                    self.links_restage(Stage::Types { shown }, range, cx);
                }
            }
            Pick::Row(LinkKey::Type(kind)) => {
                let (Stage::Types { shown }, Some(view)) = (&open.stage, &self.links_state.view)
                else {
                    return;
                };
                let made = Made::Entry {
                    kind,
                    name: view.read(cx).title.trim().to_owned(),
                    shown: shown.clone(),
                    place: open.place.as_ref().and_then(|place| place.get()),
                    summary: String::new(),
                };
                self.links_make(made, window, cx);
            }
            Pick::Row(LinkKey::Note(key)) => {
                let result = match open.heading.as_deref() {
                    Some(heading) if !links.has_section(&key, heading) => Err(format!(
                        "This note has no #{heading}. Clear it or choose another heading or block."
                    )),
                    Some(heading) => links.section_link(&key, heading, shown.as_deref(), context),
                    None => links
                        .link(&key, shown.as_deref(), context)
                        .map(|link| link.text().to_owned()),
                };
                match result {
                    Ok(link) => self.links_write(&link, window, cx),
                    Err(why) => self.links_error(why, cx),
                }
            }
            Pick::Row(LinkKey::Section(section)) => {
                let result = match section.file {
                    Some(key) => {
                        links.section_link(&key, &section.anchor, shown.as_deref(), context)
                    }
                    None => {
                        let base = shown
                            .map_or_else(|| "[[]]".to_owned(), |label| format!("[[|{label}]]"));
                        crate::gui::links::with_section(&base, &section.anchor, context)
                    }
                };
                match result {
                    Ok(link) => self.links_write(&link, window, cx),
                    Err(why) => self.links_error(why, cx),
                }
            }
            Pick::Create(name) => {
                let made = match &open.stage {
                    Stage::Create {
                        definition,
                        summary,
                        ..
                    } => Made::Entry {
                        kind: definition.kind(),
                        name,
                        shown: None,
                        place: open.place.as_ref().and_then(|place| place.get()),
                        summary: summary.clone(),
                    },
                    _ => Made::Note {
                        name: query.name.to_owned(),
                        shown,
                    },
                };
                self.links_make(made, window, cx);
            }
            Pick::Row(LinkKey::Command(Command::Create(definition))) => {
                self.links_restage(
                    Stage::Create {
                        definition,
                        summary: String::new(),
                        task: command_owner(&self.note.read().source()[..range.end]),
                    },
                    range,
                    cx,
                );
            }
            Pick::Row(LinkKey::Command(Command::Link)) => {
                // The `/` and its letters become `[[`: the picker lists notes from there.
                if let Some(written) = self.links_write_keep("[[", window, cx) {
                    self.links_restage(Stage::Link, written.range, cx);
                }
            }
            Pick::Row(LinkKey::Command(Command::GenerateNpc)) => {
                if let Some(written) = self.links_write_keep("", window, cx) {
                    let card = match links.held_npc() {
                        Some(card) => Ok(card),
                        None => links
                            .npc_tables()
                            .and_then(|tables| splat_content_ui::npc_generator::roll(&tables))
                            .map(|npc| {
                                let card = NpcCard::new(npc);
                                links.npc_action(NpcAction::Rolled(card.clone()));
                                card
                            }),
                    };
                    self.links_restage(Stage::Npc(card), written.range, cx);
                }
            }
            Pick::Row(LinkKey::Command(Command::Image)) => {
                self.dm(window, cx, |_, _, _| ());
                let range = self.links_range();
                self.links_close(cx);
                if let Some(range) = range
                    && self.note.read().source()[range.clone()]
                        .strip_prefix('/')
                        .is_some_and(|typed| Command::Image.matches(typed))
                    && let Some(files) = crate::hermetic::pick_images()
                {
                    // Replace the command in the same edit as the embeds. Cancel or a
                    // refusal leaves the typed words intact.
                    let place = InsertPlace {
                        range,
                        before: "",
                        then: "",
                    };
                    self.attach_at(
                        place,
                        files.into_iter().map(NewImage::File).collect(),
                        window,
                        cx,
                    );
                }
                self.keyboard_to_note(window, cx);
            }
            Pick::Row(LinkKey::Command(Command::Table(size))) => {
                let Ok(size) = size else { return };
                self.dm(window, cx, |_, _, _| ());
                let Some(range) = self.links_range() else {
                    return;
                };
                let edit = self.dm(window, cx, |model, _, _| {
                    let typed = model.source().get(range.clone())?.strip_prefix('/')?;
                    if table_command(typed) != Some(Command::Table(Ok(size))) {
                        return None;
                    }
                    model.create_table(range, size)
                });
                if let Some(edit) = edit {
                    self.note.edited(edit);
                    self.flush(window, cx);
                    self.keyboard_to_note(window, cx);
                }
                self.links_close(cx);
            }
            Pick::Clear => {}
        }
        cx.notify();
    }

    fn links_source(&self, cx: &App) -> Option<NoteLinks> {
        self.links_state
            .view
            .as_ref()
            .and_then(|view| view.read(cx).links.clone())
    }

    fn links_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.links_state.open {
            open.error = Some(error);
        }
        cx.notify();
    }

    /// `Create` or `Save NPC`: the note is planned (its file free, its link known); the link
    /// goes in; only when the draft took it is the note made. A note that could not be made
    /// takes its link back (one step), and the picker says why.
    fn links_make(&mut self, made: Made, window: &mut Window, cx: &mut Context<Self>) {
        let Some(links) = self.links_source(cx) else {
            return;
        };
        let Some(open) = self.links_state.open.as_ref() else {
            return;
        };
        let title = match &open.stage {
            Stage::Create {
                definition, task, ..
            } => Some((definition.kind(), task.clone())),
            _ => None,
        };
        let saved = match (&made, &open.stage) {
            (Made::Npc(_), Stage::Npc(Ok(card))) => Some(card.id),
            _ => None,
        };
        let mut new = match links.plan(made, open.context, cx) {
            Ok(new) => new,
            Err(error) => return self.links_error(error, cx),
        };
        let section = open.heading.clone();
        if let Some(heading) = &section {
            new.link = match crate::gui::links::with_section(&new.link, heading, open.context) {
                Ok(link) => link,
                Err(error) => return self.links_error(error, cx),
            };
        }
        // When Create keeps the path and heading of an existing link, its original
        // spelling is already correct. A bare replacement for ../Gate could
        // point to another Gate. Keep Markdown escapes and the label too.
        if matches!(
            open.stage,
            Stage::Selection { changing: true, .. } | Stage::Types { .. }
        ) && let Made::Note { name, .. } | Made::Entry { name, .. } = &new.made
            && name.contains('/')
            && let Some(range) = self.links_range()
            && let Some((original, original_heading)) = suffix::destination(
                self.note.read().source(),
                range.start,
                self.links.from.as_ref(),
                Some(&links),
            )
            && original == *name
            && original_heading == open.heading
        {
            new.link = slice(self.note.read().source(), range).to_owned();
        }
        // A storyline supplements the task. Keep its original links, and let
        // the same stamped edit undo both the link and its separator.
        if let Stage::Create { summary, .. } = &open.stage
            && !summary.is_empty()
        {
            new.link = format!("{summary} {}", new.link);
        }
        // Resume needs no typed /gen prefix. At the end of a word or sentence,
        // save its separator in the same edit as the link so Undo takes back both.
        if saved.is_some()
            && open.context == LinkContext::Prose
            && let Some(range) = self.links_range()
            && range.is_empty()
            && space_before_link(self.note.read().source(), range.start)
        {
            new.link.insert(0, ' ');
        }
        let Some(WrittenLink {
            base,
            range,
            replaced,
            before,
        }) = self.links_write_keep(&new.link, window, cx)
        else {
            self.links_close(cx);
            return;
        };
        match links.make(&new, cx) {
            Ok(made) => {
                if let Some((kind, task)) = title {
                    links.set_entry_name(kind, &task, "", None);
                }
                self.remember_link(range.end);
                if let Some(id) = saved {
                    links.npc_action(NpcAction::Saved(id));
                }
                self.links_made(LinkUndo {
                    target: made,
                    section,
                    base,
                    range,
                    link: new.link,
                    replaced,
                });
                self.links_close(cx);
            }
            Err(error) => {
                let written = range.start;
                if self
                    .write_exact(range, &replaced, LinkEdit::Cancel(before), window, cx)
                    .is_none()
                {
                    self.links_close(cx);
                    return;
                }
                let model = self.note.read();
                // A retry replaces the same words, including a promoted task's whole text.
                let end = written + replaced.len();
                if model.source().get(written..end) != Some(replaced.as_str()) {
                    self.links_close(cx);
                    return;
                }
                let back = model.stamp(model.byte(written)..model.byte(end));
                if let Some(open) = &mut self.links_state.open {
                    open.range = back;
                    // The provisional write gave the note focus. Return it to the field
                    // so correcting the name cannot overwrite the original selection.
                    open.focus_field = true;
                }
                self.links_error(error, cx);
            }
        }
    }

    /// The open picker moves to `stage` over `range` (bytes of the words now).
    fn links_restage(&mut self, stage: Stage, range: Range<usize>, cx: &mut Context<Self>) {
        let model = self.note.read();
        let range = model.stamp(model.byte(range.start)..model.byte(range.end));
        if let Some(open) = &self.links_state.open {
            let heading = open.heading.clone();
            self.links_open(stage, range, open.context, cx);
            if let Some(next) = &mut self.links_state.open {
                next.heading = heading;
            }
        }
    }

    /// The range the picker writes over, in the words now; `None` when it no longer holds.
    fn links_range(&self) -> Option<Range<usize>> {
        let open = self.links_state.open.as_ref()?;
        let range = self.note.read().read(&open.range)?;
        Some(range.start.get()..range.end.get())
    }

    /// The link goes in place of the picker's range, as one step of its own, and the picker
    /// closes; the note keeps the keyboard.
    fn links_write(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(written) = self.links_write_keep(link, window, cx) {
            self.remember_link(written.range.end);
        }
        self.links_close(cx);
    }

    fn remember_link(&mut self, end: usize) {
        let model = self.note.read();
        self.links_state.just_written = Some(model.stamp(model.byte(end)));
    }

    /// `text` in place of the picker's range, as one step of its own (`Exact::Pick`): where it
    /// starts, the words it replaced and the previous selection. `None` when the range no longer
    /// holds or the draft's words moved on (the step is not made): the picker closes, and the
    /// words follow the draft.
    fn links_write_keep(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<WrittenLink> {
        // The model takes the text area before the range is read (no composition: keys that
        // pick wait for it).
        self.dm(window, cx, |_, _, _| ());
        let Some(range) = self.links_range() else {
            self.links_close(cx);
            return None;
        };
        let start = range.start;
        let model = self.note.read();
        let replaced = slice(model.source(), range.clone()).to_owned();
        let before = model.selection().unwrap_or_else(|| model.caret(start));
        let made = self.write_exact(range, text, LinkEdit::Insert, window, cx);
        self.keyboard_to_note(window, cx);
        let Some(base) = made else {
            self.links_close(cx);
            return None;
        };
        Some(WrittenLink {
            base,
            range: start..start + text.len(),
            replaced,
            before,
        })
    }

    /// One path for insertion, Undo add and cancellation. The draft decides which enter the
    /// typing history. It takes none on newer words.
    fn write_exact(
        &mut self,
        range: Range<usize>,
        text: &str,
        action: LinkEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BodyRevision> {
        let edit = self.dm(window, cx, |model, _, _| model.pick(range, text, action))?;
        self.note.edited(edit);
        if self.flush(window, cx) {
            self.cache
        } else {
            None
        }
    }

    /// The note `key`'s link, where `insert_place` puts words from outside (over the
    /// selection, else at the caret, else at the end of a note at rest). Selected words on one
    /// line are the words the link shows (over part of a link, that link is replaced whole);
    /// written for its place (`\|` in a table). The one "insert this link here" of the editor
    /// (`NoteHandle::insert_link`). Why it wrote none, in the DM's words.
    pub(super) fn insert_link(
        &mut self,
        key: &NoteKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.dm(window, cx, |_, _, _| ());
        let model = self.note.read();
        let (place, shown) = if let Some(Chosen { range, shown, .. }) = chosen(model) {
            (
                InsertPlace {
                    range,
                    before: "",
                    then: "",
                },
                Some(shown),
            )
        } else if model.selection().is_some_and(|s| !s.range().is_empty()) {
            // insert_place replaces the selection. Keep words a link cannot show.
            return Err(LINK_SELECTION.to_owned());
        } else {
            let mut place = model.insert_place();
            if place.before.is_empty()
                && place.then.is_empty()
                && model.link_context_for(&place.range) == Some(LinkContext::Prose)
                && space_before_link(model.source(), place.range.start)
            {
                place.before = " ";
            }
            (place, None)
        };
        self.insert_with(place, window, cx, |links, context| {
            links.link(key, shown.as_deref(), context)
        })
    }

    /// Insert the link `write` gives for the place the DM chose.
    fn insert_with(
        &mut self,
        place: InsertPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
        write: impl FnOnce(&NoteLinks, LinkContext) -> Result<NoteLink, String>,
    ) -> Result<(), String> {
        let links = self
            .links_source(cx)
            .ok_or_else(|| "The campaign’s notes are still loading.".to_owned())?;
        let model = self.note.read();
        let InsertPlace {
            range,
            before,
            then,
        } = place;
        let context = model.link_context_for(&range).ok_or_else(|| {
            "No link can go here: it is code, a comment or the front matter.".to_owned()
        })?;
        let link = write(&links, context)?;
        let written = format!("{before}{}{then}", link.text());
        let end = range.start + written.len();
        if self
            .write_exact(range, &written, LinkEdit::Insert, window, cx)
            .is_some()
        {
            if then.is_empty() {
                self.remember_link(end);
            }
            Ok(())
        } else {
            Err("The note changed as the link went in, so nothing was written.".to_owned())
        }
    }

    /// An entry dragged from a list (Library, Lookup) and dropped on the note
    /// (`kit::drag::Entry`): the link to that file (`LinkSource::entry_link`), placed
    /// at the pointer, as one step that Ctrl+Z takes back; the note takes the
    /// keyboard, so the next key is the note's. Why no link went in goes on the notice line
    /// (`refused`).
    pub(super) fn drop_entry(
        &mut self,
        entry: &crate::lookup::EntryFile,
        place: InsertPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.links_state.refused = None;
        let written = self.insert_with(place, window, cx, |links, context| {
            links.entry_link(entry, None, context)
        });
        match written {
            Ok(()) => self.keyboard_to_note(window, cx),
            Err(why) => self.links_state.refused = Some(why),
        }
        cx.notify();
    }

    fn links_made(&mut self, undo: LinkUndo) {
        let state = &mut self.links_state;
        state
            .made
            .retain(|line| matches!(line.stage, MadeStage::Linked { .. }));
        state.earlier = false;
        state.serial += 1;
        state.made.push(MadeLink {
            serial: state.serial,
            stage: MadeStage::Linked {
                undo,
                warning: None,
            },
        });
    }

    /// Settle the host first. The same state that supplies the button must
    /// still hold this inverse. Only a completed removal changes text history.
    fn links_unmake(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.dm(window, cx, |_, _, _| ());
        let Some(at) = self
            .links_state
            .made
            .iter()
            .position(|line| line.serial == serial)
        else {
            return;
        };
        // Take it out before the inverse edit moves the other ranges.
        let line = self.links_state.made.remove(at);
        let MadeStage::Linked { undo, .. } = line.stage else {
            self.links_state.made.insert(at, line);
            return;
        };
        let stage = match undo.remove(self, cx) {
            Err(UnmakeError::Retry(reason)) => MadeStage::Linked {
                undo,
                warning: Some(reason),
            },
            Err(UnmakeError::Ended(reason)) => MadeStage::Ended(reason),
            Ok(warning) => {
                let ended = if self
                    .write_exact(undo.range, &undo.replaced, LinkEdit::UndoFile, window, cx)
                    .is_none()
                {
                    Some(undo.target.kind.words_stay(&undo.target.name))
                } else {
                    warning
                };
                let Some(reason) = ended else {
                    cx.notify();
                    return;
                };
                MadeStage::Ended(reason)
            }
        };
        self.links_state.made.insert(at, MadeLink { serial, stage });
        cx.notify();
    }

    /// Images the DM pasted: each saved for this note (`LinkSource::attach`), then
    /// all embedded over the selected words, else at the caret, else at the end of what this
    /// view shows (`NoteModel::insert_place`), parted by the block's joiner
    /// (`NoteModel::joiner`), as ONE edit of the model: one step of Ctrl+Z, and each saved
    /// image's range stamped from that one edit, with its result line and Undo (`links_made`).
    /// A dropped file already in the campaign is embedded as it is, with no file and no line.
    /// Saved images whose embeds the draft did not take go again. Why one went in as nothing
    /// goes on the notice line (`refused`).
    pub(super) fn attach(
        &mut self,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The model takes the text area before the place is read.
        self.dm(window, cx, |_, _, _| ());
        self.attach_at(self.note.read().insert_place(), images, window, cx);
    }

    pub(super) fn attach_at(
        &mut self,
        place: InsertPlace,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.links_state.refused = self.attach_all(place, images, window, cx).err();
        cx.notify();
    }

    /// Keep each skipped file's reason, even after a later image succeeds.
    fn attach_all(
        &mut self,
        place: InsertPlace,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let source = self
            .links_source(cx)
            .ok_or_else(|| "The campaign is still loading. Try again in a moment.".to_owned())?;
        let file = self
            .file
            .clone()
            .ok_or_else(|| "Images go into a note’s file, and this text has none.".to_owned())?;
        let model = self.note.read();
        model.link_context_for(&place.range).ok_or_else(|| {
            "No image can go here: it is code, a comment or the front matter.".to_owned()
        })?;
        let joiner = model.joiner(place.range.start);
        let replaced = model.source()[place.range.clone()].to_owned();
        let total = images.len();
        let mut skipped = Vec::new();
        let mut formats_shown = false;
        let mut attached = Vec::new();
        for image in images {
            let name = match &image {
                NewImage::File(path) => path.file_name().map(|s| s.to_string_lossy().into_owned()),
                NewImage::Pasted { .. } => None,
            };
            match source.attach(&file, image, cx) {
                Ok(done) => attached.push(done),
                Err(mut why) => {
                    if total > 1 {
                        if let Some(detail) = why.strip_prefix(crate::world::attach::SHOWN_FORMATS)
                        {
                            if formats_shown {
                                why = detail.trim_start().to_owned();
                            }
                            formats_shown = true;
                        }
                        why = why.replace(", so nothing was added.", ".");
                        if let Some(name) = name
                            && !why.contains(&name)
                        {
                            why = format!("“{name}” — {why}");
                        }
                    }
                    skipped.push(why);
                }
            }
        }
        let refused = match (total, skipped.is_empty()) {
            (_, true) => None,
            (1, false) => skipped.pop(),
            _ => Some(format!(
                "Added {} of {total} images. {}",
                attached.len(),
                skipped.join(" ")
            )),
        };
        // The words of the one edit, and each embed's bytes in them: the first takes the
        // words before it, the last the words after it, so its Undo leaves no stray break.
        let mut written = place.before.to_owned();
        let mut spans = Vec::new();
        for (count, done) in attached.iter().enumerate() {
            let start = if count == 0 { 0 } else { written.len() };
            if count > 0 {
                written.push_str(&joiner);
            }
            written.push_str(&done.embed);
            spans.push(start..written.len());
        }
        if attached.is_empty() {
            return refused.map_or(Ok(()), Err);
        }
        written.push_str(place.then);
        if let Some(last) = spans.last_mut() {
            last.end = written.len();
        }
        let Some(base) =
            self.write_exact(place.range.clone(), &written, LinkEdit::Insert, window, cx)
        else {
            let kept: Vec<String> = attached
                .iter()
                .filter_map(|done| done.made.as_ref())
                .filter_map(|made| (made.unmake)(cx).unwrap_or_else(|error| Some(error.reason())))
                .collect();
            return Err(if kept.is_empty() {
                "The note changed as the images went in, so nothing was added.".to_owned()
            } else {
                format!(
                    "The note changed as the images went in, so no embed was added. {}",
                    kept.join(" ")
                )
            });
        };
        let at = place.range.start;
        for (count, (done, span)) in attached.into_iter().zip(spans).enumerate() {
            if let Some(made) = done.made {
                // The replaced words go back with the first embed's Undo.
                let replaced = if count == 0 {
                    replaced.clone()
                } else {
                    String::new()
                };
                self.links_made(LinkUndo {
                    target: made,
                    section: None,
                    base,
                    range: at + span.start..at + span.end,
                    link: written[span].to_owned(),
                    replaced,
                });
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// The notice line goes (its Dismiss).
    fn links_dismiss_refused(&mut self, cx: &mut Context<Self>) {
        self.links_state.refused = None;
        cx.notify();
    }

    /// The line of `serial` goes (its Dismiss).
    fn links_dismiss_made(&mut self, serial: u64, cx: &mut Context<Self>) {
        self.links_state.made.retain(|line| line.serial != serial);
        cx.notify();
    }

    /// Save and Discard both require the card that is still open in this note.
    fn links_card(&mut self, cx: &mut Context<Self>) -> Option<NpcCard> {
        self.links_check(cx);
        match &self.links_state.open.as_ref()?.stage {
            Stage::Npc(Ok(card)) => Some(card.clone()),
            _ => None,
        }
    }

    /// `Save NPC`: the rolled NPC becomes a World note, and its link goes in.
    fn links_save_npc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.links_card(cx) {
            let npc = card.draft.borrow().current().clone();
            self.links_make(Made::Npc(npc), window, cx);
        }
    }

    /// Restore only the card this button named. A future Save uses the current
    /// caret. Undo never writes a note or replaces a selection.
    fn links_undo_discard(&mut self, id: uuid::Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self
            .links_source(cx)
            .and_then(|links| links.npc_action(NpcAction::UndoDiscard(id)))
        else {
            return;
        };
        self.links_resume(card, window, cx);
    }

    fn links_resume(&mut self, card: NpcCard, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.dm(window, cx, |model, _, _| {
            model.open();
            let at = model.selection()?.head;
            let context = model.link_context_for(&(at.get()..at.get()))?;
            Some((model.stamp(at..at), context))
        });
        self.keyboard_to_note(window, cx);
        if let Some((range, context)) = place {
            self.links_open(Stage::Npc(Ok(card)), range, context, cx);
        }
        // The draft stays available through /gen if the caret is in code.
        cx.notify();
    }

    fn links_reroll(&mut self, action: Reroll, cx: &mut Context<Self>) {
        let Some(links) = self.links_source(cx) else {
            return;
        };
        if let Some(open) = &mut self.links_state.open
            && let Stage::Npc(Ok(npc)) = &open.stage
        {
            open.error = links
                .npc_tables()
                .and_then(|tables| npc.draft.borrow_mut().reroll(action, tables))
                .err();
            cx.notify();
        }
    }

    fn links_attribute(&mut self, index: usize, words: &str, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.links_state.open
            && let Stage::Npc(Ok(npc)) = &mut open.stage
        {
            npc.draft.borrow_mut().edit().edit_attribute(index, words);
            cx.notify();
        }
    }

    /// The DM's own name for the card's NPC.
    fn links_rename(&mut self, words: &str, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.links_state.open
            && let Stage::Npc(Ok(npc)) = &mut open.stage
        {
            npc.draft.borrow_mut().edit().rename(words);
            name_changed(&mut open.error);
            cx.notify();
        }
    }

    /// `Undo reroll`: the NPC from before the last roll. The button goes with its
    /// Undo, so the note takes the keyboard back first: a focused control that goes takes the
    /// keyboard out of the note, and that closes the card. Enter there then saves.
    fn links_undo_reroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.links_state.open
            && let Stage::Npc(Ok(npc)) = &open.stage
        {
            if !npc.draft.borrow_mut().undo() {
                return;
            }
            open.error = None;
            self.keyboard_to_note(window, cx);
            cx.notify();
        }
    }

    /// The picker closes and the note takes the keyboard back (Escape in the layer, Discard).
    fn links_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links_close(cx);
        self.keyboard_to_note(window, cx);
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
    let open = state
        .read(cx)
        .links_state
        .open
        .as_ref()
        .map(|open| (open.list.clone(), matches!(open.stage, Stage::Npc(Ok(_)))));
    match open {
        Some((Some(list), _)) => {
            let Ok(stroke) = gpui::Keystroke::parse(stroke) else {
                return false;
            };
            list.key(&stroke, window, cx)
                || (stroke.key == "enter"
                    && !list.words(cx).trim().is_empty()
                    && list.count(cx) > 0)
        }
        Some((None, true)) if stroke == "enter" => {
            state.update(cx, |state, cx| state.links_save_npc(window, cx));
            true
        }
        _ => false,
    }
}

/// Tab (`forward`) or Shift+Tab in the note while the NPC card is open: the keyboard goes into
/// the card, to its first control (the name field) or its last (`Discard`), and then stays inside
/// the layer (`layer`'s trap) until it closes, so the card and the NPC it rolled stay. Any other
/// picker lets the key go on: under `[[` and `/` the DM types in the note, and Tab leaves it. While
/// an input method composes, the key is the composition's. True when it took the key.
pub(super) fn tab_in(
    state: &Entity<NoteState>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(layer) = state
        .read(cx)
        .links_state
        .open
        .as_ref()
        .filter(|open| matches!(open.stage, Stage::Npc(Ok(_))))
        .map(|open| open.picker.focus.clone())
    else {
        return false;
    };
    if state.update(cx, |state, cx| state.note.composing(window, cx)) {
        return false;
    }
    crate::gui::kit::menu::step_in(&layer, forward, window, cx)
}

/// Escape in the note while the picker is open: it closes, and the words stay as the DM typed
/// them. While an input method composes, Escape is the composition's. True when it took the key.
pub(super) fn escape(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) -> bool {
    state.update(cx, |state, cx| {
        if state.links_state.open.is_none() || state.note.composing(window, cx) {
            return false;
        }
        state.links_close(cx);
        true
    })
}

/// What the layer shows under its list.
struct Shown {
    list: Option<Hosted<LinkView, Rows>>,
    error: Option<String>,
    npc: Option<Result<Generated, String>>,
    /// The NPC card offers `Undo reroll`.
    can_undo_reroll: bool,
    picker: Picker,
    /// The search field (Ctrl+K), and whether it takes the keyboard now.
    field: Option<bool>,
    loading: bool,
    /// The words are empty: nothing searched yet.
    empty: bool,
}

/// The result lines of the notes this editor's picker made (`Links::made`), each with its Undo
/// while it is offered; `None` with none.
pub(super) fn made_lines(
    state: &Entity<NoteState>,
    id: &ElementId,
    cx: &App,
) -> Option<AnyElement> {
    use crate::design::outcome::{UndoStep, Verb};
    use crate::gui::kit;
    let links = &state.read(cx).links_state;
    let lines = &links.made;
    let resume = links
        .view
        .as_ref()
        .and_then(|view| view.read(cx).held_npc())
        .filter(|card| !links.is_open() && links.hidden_npc != Some(NpcReminder::Held(card.id)));
    let discarded = links
        .discarded_npc(cx)
        .filter(|(id, _)| links.hidden_npc != Some(NpcReminder::Discarded(*id)));
    if lines.is_empty() && links.refused.is_none() && resume.is_none() && discarded.is_none() {
        return None;
    }
    let scope = kit::UndoScope::new(id.clone());
    let child = |part: String| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    let mut column = crate::gui::kit::v_flex().gap(S);
    let hide = |reminder| {
        let editor = state.clone();
        kit::IconButton::new(
            child("npc-hide".into()),
            crate::gui::icons::CLOSE,
            "Hide NPC reminder",
        )
        .hint("Hide this reminder. Type / to show it again.")
        .on_click(move |_, _, cx| {
            editor.update(cx, |state, cx| {
                state.links_state.hidden_npc = Some(reminder);
                cx.notify();
            });
        })
    };
    if let Some((draft_id, card)) = discarded {
        let name = card.name.trim();
        let name = if name.is_empty() { "NPC" } else { name };
        let label = UndoStep::of(Verb::Discard, name).label();
        let state = state.clone();
        let button = kit::Button::quiet(child("npc-undo-discard".into()), label)
            .density(theme::Density::Read);
        column = column.child(
            kit::Message::new(
                kit::Tone::Info,
                crate::design::outcome::discarded_draft(name).to_string(),
            )
            .dismiss(hide(NpcReminder::Discarded(draft_id)))
            .action(kit::Undo::new(&scope, None, button, move |window, cx| {
                state.update(cx, |state, cx| {
                    state.links_undo_discard(draft_id, window, cx)
                });
            })),
        );
    }
    if let Some(card) = resume {
        let model = state.read(cx).note.read();
        let blocked =
            (!links.can_resume(model)).then_some("Move the caret to a place that can hold a link.");
        let editor = state.clone();
        let held = card.id;
        column = column.child(
            kit::h_flex()
                .gap(S)
                .child(
                    kit::Button::quiet(child("npc-resume".into()), "Resume NPC")
                        .key("/gen then Enter")
                        .blocked(blocked)
                        .on_click(move |_, window, cx| {
                            editor.update(cx, |state, cx| {
                                if !state.links_state.is_open()
                                    && let Some(card) =
                                        state.links_source(cx).and_then(|links| links.held_npc())
                                    && card.id == held
                                {
                                    state.links_resume(card, window, cx);
                                }
                            });
                        }),
                )
                .child(hide(NpcReminder::Held(card.id))),
        );
    }
    if let Some(refused) = &links.refused {
        let dismisses = state.clone();
        column = column.child(
            kit::Message::new(kit::Tone::Warning, refused.clone())
                .small()
                .dismiss(
                    kit::IconButton::new(
                        child("attach-dismiss".to_owned()),
                        crate::gui::icons::CLOSE,
                        "Dismiss",
                    )
                    .on_click(move |_, _, cx| {
                        dismisses.update(cx, |state, cx| state.links_dismiss_refused(cx));
                    }),
                ),
        );
    }
    let expanded = lines.len() > 1 && links.earlier;
    if lines.len() > 1 {
        let editor = state.clone();
        let label = format!("Earlier additions ({})", lines.len() - 1);
        column = column.child(kit::button::line([kit::Button::quiet(
            child("earlier".into()),
            label,
        )
        .expanded(expanded)
        .on_click(move |_, _, cx| {
            editor.update(cx, |state, cx| {
                state.links_state.earlier = !expanded;
                cx.notify();
            })
        })]));
    }
    let message = |line: &MadeLink| {
        let serial = line.serial;
        let (undo, warning) = match &line.stage {
            MadeStage::Linked { undo, warning } => (undo, warning),
            MadeStage::Ended(reason) | MadeStage::Retained { reason, .. } => {
                let dismisses = state.clone();
                let mut message = kit::Message::new(kit::Tone::Warning, reason.clone());
                if let MadeStage::Retained { path, .. } = &line.stage
                    && let Some(url) = path.parent().and_then(crate::design::outcome::file_url)
                {
                    message = message.action(
                        kit::Button::quiet(child(format!("made-files-{serial}")), "Show files")
                            .density(theme::Density::Read)
                            .hint(path.display().to_string())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    );
                }
                return message.small().dismiss(
                    kit::IconButton::new(
                        child(format!("made-dismiss-{serial}")),
                        crate::gui::icons::CLOSE,
                        "Dismiss",
                    )
                    .on_click(move |_, _, cx| {
                        dismisses.update(cx, |state, cx| state.links_dismiss_made(serial, cx));
                    }),
                );
            }
        };
        let name = &undo.target.name;
        let message = match warning {
            Some(reason) => kit::Message::new(kit::Tone::Warning, reason.clone()),
            None => kit::Message::new(kit::Tone::Success, undo.target.kind.done(name)),
        }
        .small();
        // Creating a note does not create the passage named in a broken link.
        let message = if let Some(section) = &undo.section {
            let editor = state.clone();
            message.action(
                kit::Button::quiet(
                    child(format!("check-section-{serial}")),
                    format!("Open to check #{section}"),
                )
                .density(theme::Density::Read)
                .on_click(move |_, window, cx| {
                    let editor = editor.read(cx);
                    if let Some(MadeLink {
                        stage: MadeStage::Linked { undo, .. },
                        ..
                    }) = editor
                        .links_state
                        .made
                        .iter()
                        .find(|line| line.serial == serial)
                        && let Some(target) =
                            editor.source_link(undo.range.end.saturating_sub(1), cx)
                    {
                        let links = editor.links.clone();
                        field::follow_link(target, &links, window, cx);
                    }
                }),
            )
        } else {
            message
        };
        let undoes = state.clone();
        let label = UndoStep::of(Verb::Add, format!("“{name}”")).label();
        // It may start a line (under the words): its words start at the text edge, and
        // beside the words the gap takes its hang back (the message reads the hang from
        // its first action).
        let button = kit::undo_key::look(
            kit::Button::quiet(child(format!("made-undo-{serial}")), label)
                .density(theme::Density::Read),
        );
        message.action(kit::Undo::new(&scope, None, button, move |window, cx| {
            undoes.update(cx, |state, cx| state.links_unmake(serial, window, cx));
        }))
    };
    // Paint the latest Undo last so it keeps Ctrl+Z even with the history open.
    // Keep that line outside the scroll column and visible at all times.
    if let Some((latest, previous)) = lines.split_last() {
        if expanded {
            // Leave room for the leading Undo icon and for the first control's
            // overhang when the message wraps inside the scroll mask.
            let results = kit::v_flex()
                .pl(theme::XS)
                .pt(S)
                .gap(S)
                .children(previous.iter().map(&message));
            column = column.child(
                div()
                    .max_h(theme::Density::Read.control() * 4.0)
                    .flex()
                    .flex_col()
                    .child(kit::scroll_column(child("additions".into()), results).fit()),
            );
        }
        column = column.child(div().pl(theme::XS).child(message(latest)));
    }
    Some(column.into_any_element())
}

/// The open picker's layer, under the place it opened at.
pub(super) fn layer(
    state: &Entity<NoteState>,
    id: &ElementId,
    short: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let c = colors();
    let (anchor, shown, commands) = {
        let state_ref = state.read(cx);
        let open = state_ref.links_state.open.as_ref()?;
        let model = state_ref.note.read();
        let start = model.read(&open.range).map(|range| range.start);
        let anchor = start.and_then(|start| {
            let seat = model.shown(model.seat()?.seat(start)?);
            state_ref
                .note
                .input()
                .read(cx)
                .range_to_bounds(&(seat..seat))
        });
        let loading = state_ref
            .links_state
            .view
            .as_ref()
            .and_then(|view| view.read(cx).links.as_ref().map(|links| links.loading()))
            .unwrap_or(true);
        let shown = Shown {
            list: open.list.clone(),
            error: open.error.clone(),
            npc: match &open.stage {
                Stage::Npc(npc) => {
                    Some(npc.clone().map(|npc| npc.draft.borrow().current().clone()))
                }
                _ => None,
            },
            can_undo_reroll: matches!(&open.stage, Stage::Npc(Ok(npc)) if npc.draft.borrow().can_undo()),
            picker: open.picker.clone(),
            field: matches!(
                open.stage,
                Stage::Selection { .. } | Stage::Create { .. } | Stage::Types { .. }
            )
            .then_some(open.focus_field),
            loading,
            empty: false,
        };
        (anchor, shown, matches!(open.stage, Stage::Command(_)))
    };
    if shown.field == Some(true) {
        state.update(cx, |state, _| {
            if let Some(open) = &mut state.links_state.open {
                open.focus_field = false;
            }
        });
    }
    let child = |part: &str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), part.into());
    let mut column = crate::gui::kit::v_flex().gap(XS);
    if let (Some(focus), Some(list)) = (shown.field, &shown.list) {
        let editor = state.read(cx);
        let open = editor.links_state.open.as_ref()?;
        let (prompt, search) = match &open.stage {
            Stage::Create { definition, .. } => (definition.prompt, false),
            Stage::Types { .. } => ("Find a type", true),
            Stage::Selection { changing: true, .. } => ("Choose existing", true),
            _ => ("Find a note", true),
        };
        if matches!(open.stage, Stage::Types { .. }) {
            let view = editor.links_state.view.clone()?;
            let title = view.read(cx).title.clone();
            let picker = shown.picker.clone();
            column = column.child(
                kit::TextField::new(child("name"), title)
                    .name("New note name")
                    .placeholder("Note name…")
                    .on_change(move |words, _, cx| {
                        picker.update(cx, |state, cx| {
                            view.update(cx, |view, cx| {
                                words.clone_into(&mut view.title);
                                cx.notify();
                            });
                            if let Some(open) = &mut state.links_state.open {
                                open.error = None;
                            }
                            cx.notify();
                        });
                    }),
            );
        }
        if let Some(heading) = &open.heading {
            let picker = shown.picker.clone();
            column = column.child(kit::button::line([kit::Button::quiet(
                child("clear-heading"),
                format!("Clear #{heading}"),
            )
            .on_click(move |_, _, cx| {
                picker.update(cx, |state, cx| {
                    if let Some(open) = &mut state.links_state.open {
                        open.heading = None;
                        open.error = None;
                        open.focus_field = true;
                    }
                    cx.notify();
                })
            })]));
        }
        let picker = shown.picker.clone();
        column = column.child(list.hosted_field(
            prompt,
            focus,
            search,
            move |words, cx| {
                picker.update(cx, |state, cx| {
                    let links = state.links_source(cx);
                    if let Some(open) = &mut state.links_state.open {
                        if let Stage::Create {
                            definition, task, ..
                        } = &open.stage
                            && let Some(links) = links
                        {
                            links.set_entry_name(
                                definition.kind(),
                                task,
                                words,
                                open.place.as_ref().and_then(|place| place.get()),
                            );
                        }
                        name_changed(&mut open.error);
                        cx.notify();
                    }
                });
            },
            cx,
        ));
    }
    let open = state.read(cx).links_state.open.as_ref()?;
    let place = open.place.clone();
    let entry = match &open.stage {
        Stage::Create {
            definition, task, ..
        } => Some((definition.kind(), task.clone())),
        _ => None,
    };
    let naming = matches!(open.stage, Stage::Types { .. });
    let creating = place.is_some();
    if let Some(place) = place
        && let Some(links) = state.read(cx).links_source(cx)
        && let Some(menu) = links.place_picker(child("place"), place, entry, cx)
    {
        column = column.child(
            crate::gui::kit::h_flex()
                .gap(S)
                .child(crate::gui::kit::secondary_text("Place"))
                .child(div().flex_1().min_w_0().child(menu)),
        );
    }
    let words_empty = shown
        .list
        .as_ref()
        .is_some_and(|list| list.words(cx).trim().is_empty());
    let mut shown = Shown {
        empty: words_empty,
        ..shown
    };
    match (
        shown.list.as_ref().and_then(|list| list.list(cx)),
        &shown.npc,
    ) {
        (Some(rows), _) => {
            column = column.child(rows);
            if !commands
                && !words_empty
                && shown.list.as_ref().is_some_and(|list| !list.has_active(cx))
            {
                column = column.child(crate::gui::kit::text(
                    Type::Small,
                    c.muted,
                    "Use the arrow keys to choose a row.",
                ));
            }
            if let Some(list) = &shown.list
                && !words_empty
                && state
                    .read(cx)
                    .links_state
                    .open
                    .as_ref()
                    .is_some_and(|o| matches!(o.stage, Stage::Command(true)))
                && let Some(Command::Table(Ok(size))) = table_command(&list.words(cx))
                && table_preview(size)
            {
                let grid = crate::gui::kit::v_flex()
                    .gap(theme::HAIRLINE_WIDTH)
                    .children((0..size.rows()).map(|r| {
                        crate::gui::kit::flex_row()
                            .gap(theme::HAIRLINE_WIDTH)
                            .children((0..size.columns()).map(|_| {
                                div().w(theme::M).h(S).bg(if r == 0 {
                                    c.accent
                                } else {
                                    c.field_border
                                })
                            }))
                    }));
                column = column.child(crate::gui::kit::flex_row().gap(S).child(grid).child(
                    crate::gui::kit::text(
                        Type::Small,
                        c.muted,
                        format!("{} rows × {} columns", size.rows(), size.columns()),
                    ),
                ));
            }
            let all = state
                .read(cx)
                .links_state
                .view
                .as_ref()
                .map_or((0, 0), |view| view.read(cx).found.get());
            let (notes, all) = all;
            if all > notes && notes > 0 {
                column = column.child(crate::gui::kit::text(
                    Type::Small,
                    c.muted,
                    format!("The best {notes} of {all}. Type more words to narrow them."),
                ));
            }
        }
        (None, Some(npc)) => match npc {
            Ok(npc) => {
                let destination = if let Some(error) = shown
                    .error
                    .take_if(|error| crate::world::entry_name_error(error))
                {
                    Err(error)
                } else {
                    state
                        .read(cx)
                        .links_source(cx)
                        .ok_or_else(|| "Open a campaign first.".to_owned())
                        .and_then(|links| links.npc_destination(&npc.name))
                };
                let picker = &shown.picker;
                let (saves, again, undo, discards) = (
                    picker.clone(),
                    picker.clone(),
                    picker.clone(),
                    picker.clone(),
                );
                let (names, enters, parts) = (picker.clone(), picker.clone(), picker.clone());
                column = column
                    .children(crate::gui::kit::npc_card::npc_parts(
                        (child("npc-name"), child("npc-reroll")),
                        npc,
                        &destination,
                        move |words: &str, _: &mut Window, cx: &mut App| {
                            names.update(cx, |state, cx| state.links_rename(words, cx));
                        },
                        // Enter in any field saves, as Enter in the note does.
                        Box::new(move |window: &mut Window, cx: &mut App| {
                            enters.update(cx, |state, cx| state.links_save_npc(window, cx));
                        }),
                        |index| {
                            let attrs = picker.clone();
                            Box::new(move |words, _, cx| {
                                attrs.update(cx, |state, cx| {
                                    state.links_attribute(index, words, cx)
                                });
                            })
                        },
                        |part| {
                            let parts = parts.clone();
                            Box::new(move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                                parts.update(cx, |state, cx| {
                                    state.links_reroll(Reroll::Part(part), cx)
                                });
                            })
                        },
                    ))
                    // The card's actions stay put while its fields scroll.
                    .map(|fields| {
                        kit::v_flex()
                            .gap(theme::M)
                            .child(kit::scroll_column(child("npc-fields"), fields).fit())
                    })
                    .child(crate::gui::kit::npc_card::controls(
                        &destination,
                        crate::gui::kit::npc_card::actions(
                            ["npc-save", "npc-again", "npc-discard", "npc-undo-reroll"].map(child),
                            &destination,
                            shown.picker.focus.contains_focused(window, cx),
                            move |_, window, cx| {
                                saves.update(cx, |state, cx| state.links_save_npc(window, cx));
                            },
                            move |_, _, cx| {
                                again.update(cx, |state, cx| state.links_reroll(Reroll::All, cx));
                            },
                            move |_, window, cx| {
                                discards.update(cx, |state, cx| {
                                    if let Some(card) = state.links_card(cx)
                                        && let Some(links) = state.links_source(cx)
                                    {
                                        links.npc_action(NpcAction::Discard(card.id));
                                    }
                                    state.links_dismiss(window, cx);
                                });
                            },
                            shown.can_undo_reroll.then_some(
                                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                                    undo.update(cx, |state, cx| {
                                        state.links_undo_reroll(window, cx)
                                    });
                                },
                            ),
                        ),
                        None,
                    ));
            }
            Err(problem) => {
                column = column.child(crate::gui::kit::Message::new(
                    crate::gui::kit::Tone::Error,
                    problem.clone(),
                ));
            }
        },
        (None, None) => {
            let words = if commands
                && let Some(Command::Table(Err(hint))) = shown
                    .list
                    .as_ref()
                    .and_then(|list| table_command(&list.words(cx)))
            {
                Some(hint.to_owned())
            } else if matches!(
                state.read(cx).links_state.open.as_ref().map(|o| &o.stage),
                Some(Stage::Create { .. })
            ) {
                None
            } else if shown.loading {
                Some("Reading the campaign’s notes…".to_owned())
            } else if shown.empty {
                Some("Type a name, a heading or words from a note.".to_owned())
            } else if state
                .read(cx)
                .links_state
                .open
                .as_ref()
                .is_some_and(|open| matches!(open.stage, Stage::Types { .. }))
            {
                Some(crate::design::no_matches("types"))
            } else if shown.list.is_some() {
                Some(crate::design::no_matches("notes"))
            } else {
                None
            };
            column = column
                .children(words.map(|words| crate::gui::kit::text(Type::Small, c.muted, words)));
        }
    }
    if let Some(error) = shown.error {
        column = column
            .child(crate::gui::kit::Message::new(crate::gui::kit::Tone::Error, error).small());
    }
    let (closes, escapes) = (shown.picker.clone(), shown.picker.clone());
    let width = if creating || matches!(shown.npc, Some(Ok(_))) {
        theme::FORM_WIDTH
    } else {
        WIDTH
    };
    let padding = if commands { theme::FOCUS_WIDTH } else { S };
    let layer = kit::raised()
        .id(child("links"))
        .when(matches!(shown.npc, Some(Ok(_))), |layer| {
            let saves = shown.picker.clone();
            layer.on_action(move |_: &crate::gui::Save, window, cx| {
                saves.update(cx, |state, cx| state.links_save_npc(window, cx));
            })
        })
        .relative()
        // The note under the layer takes no press meant for it.
        .occlude()
        // A press on no control of the layer leaves the keyboard where it was: the layer's own
        // focus (its trap's) takes none.
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .flex()
        .flex_col()
        .px(S)
        .py(padding)
        // Escape in the Place picker belongs to that picker first. Otherwise close
        // this layer and give the note the keyboard back.
        .capture_key_down(move |event, window, cx| {
            if event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && !crate::gui::kit::menu::any_open(window, cx)
            {
                escapes.update(cx, |state, cx| state.links_dismiss(window, cx));
                cx.stop_propagation();
            }
        })
        .child(column.min_h_0())
        // A press outside closes it and does nothing else (the kit's one path for every layer);
        // what was typed stays as it is.
        .child(crate::gui::kit::menu::dismiss_outside(move |_, cx| {
            closes.update(cx, |state, cx| state.links_close(cx));
        }))
        // Tab and Shift+Tab stay inside the layer while it is open, as in every layer
        // (`menu::frame`): the keyboard never leaves the note from the NPC card, so the card stays
        // until Save NPC, Discard, Escape or a press outside.
        .focus_trap(child("links-trap"), &shown.picker.focus);
    let viewport = state.read(cx).scroll.clone();
    // Keep a page of commands under the slash when it fits. The extra
    // compact row can scroll instead of moving the menu above the line.
    let below = anchor.map(|at| viewport.bounds().bottom() - at.bottom() - XS);
    Some(kit::layer::at_line(
        &child("links"),
        anchor,
        viewport,
        short,
        move |widest, tallest| {
            let frame = (padding + theme::HAIRLINE_WIDTH + theme::FOCUS_WIDTH) * 2.;
            let tallest = if commands {
                let page = frame + theme::MIN_TARGET * kit::picker::PAGE as f32;
                let limit = below.filter(|space| *space >= page).unwrap_or(tallest);
                whole_rows(limit.min(tallest), frame, theme::MIN_TARGET)
            } else if creating {
                let fields = theme::CONTROL_HEIGHT
                    + theme::Density::Read.control()
                    + XS * 2.
                    + if naming {
                        theme::CONTROL_HEIGHT + XS
                    } else {
                        px(0.)
                    };
                whole_rows(tallest, frame + fields, theme::Density::Glance.row())
            } else {
                tallest
            };
            let layer = layer.w(width.min(widest)).max_h(tallest);
            let layer = kit::target(layer, "Link picker");
            kit::surface::raised(layer).into_any_element()
        },
    ))
}

fn whole_rows(limit: gpui::Pixels, fixed: gpui::Pixels, row: gpui::Pixels) -> gpui::Pixels {
    let rows = ((limit - fixed) / row).floor().max(1.);
    limit.min(fixed + row * rows)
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
        assert!(!starts_command("3/", 2));
        assert!(!starts_command("https:/", 7));
        assert!(!starts_command("Met ", 4));
        assert!(Command::GenerateNpc.matches(""));
        assert!(Command::GenerateNpc.matches("npc"));
        assert!(
            Command::GenerateNpc.matches("Generate NPC"),
            "the whole command"
        );
        assert!(Command::Link.matches("LIN"));
        assert!(
            commands(" ", true).is_empty(),
            "a space alone is no command"
        );
        assert!(commands("x", true).is_empty());
        assert!(commands("4x3", false).is_empty());
        for input in ["4x3", "4X3", "4×3", "table 4x3"] {
            assert_eq!(
                commands(input, true),
                [Command::Table(Ok(Size::checked(4, 3).unwrap()))]
            );
        }
        for input in ["4", "table 4x", "0x1", "1x0", "200x200"] {
            assert!(
                matches!(&commands(input, true)[..], [Command::Table(Err(_))]),
                "{input}"
            );
        }
        assert_eq!(commands("table", true), [Command::Table(Ok(Size::DEFAULT))]);
        assert_eq!(link_words("Bran"), Some("Bran"));
        assert_eq!(link_words("Bran\n"), None, "a new line ends the link");
        assert_eq!(link_words("Bran]]"), None, "a closed link ends it");
    }
}
