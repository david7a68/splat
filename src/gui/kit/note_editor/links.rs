//! The link picker: `[[`, `/` and Ctrl+K at the caret, and what a pick writes into the note.
use super::choices::{FIRST_KINDS, LinkKey, LinkView, Mode, Rows};
use super::commands::{
    Command, command_owner, commands, link_words, name_command, saved_command, starts_command,
    table_command,
};
use super::keys::Key;
use super::link_source::{
    Made, NamePlace, NewImage, NoteKey, NoteLink, NoteLinks, NpcAction, NpcCard,
};
use super::state::{Ed, NoteState, edit, event, target};
use crate::gui::kit::picker::{Answer, Hosted, Pick};
use crate::gui::links::{self, anchors, with_section};
use crate::lookup::IndexRead;
use crate::sessions::StoryTask;
use crate::world::attach::SHOWN_FORMATS;
use crate::world::{BUILTINS, WorldDefinition};
use gpui::{App, AppContext as _, Entity, Window};
use splat_content_ui::note_editor::history::{BodyRevision, LinkEdit};
use splat_content_ui::npc_generator::OpenCard;
use splat_note_editor::markdown_keys::MarkdownKey;
use splat_note_editor::{
    InsertPlace, LinkContext, NoteByte, NoteModel, Selection, Stamped, Toward, slice,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

pub(super) const LINK_SELECTION: &str = "Select words on one line that can take a link.";

#[derive(Clone)]
pub(super) enum Stage {
    /// After `[[`.
    Link,
    /// After `/`: `true` when it is alone on its line.
    Command(bool),
    /// Ctrl+K: a link over words, or a new destination for the link there.
    Selection {
        shown: String,
        selected: Range<usize>,
        changing: bool,
    },
    Types(Option<String>),
    Create(NewEntry),
    Npc(Result<NpcCard, String>),
}

/// An entry that waits for its name. `summary`: the task's words, which stay before the link.
#[derive(Clone)]
pub(super) struct NewEntry {
    pub definition: &'static WorldDefinition,
    pub task: String,
    summary: String,
}

impl Stage {
    fn create(definition: &'static WorldDefinition, task: String, summary: String) -> Self {
        Self::Create(NewEntry {
            definition,
            task,
            summary,
        })
    }
}

#[derive(Clone)]
pub(super) struct Open {
    pub stage: Stage,
    pub place: Option<Rc<Cell<Option<uuid::Uuid>>>>,
    pub heading: Option<String>,
    pub range: Stamped<Range<NoteByte>>,
    context: LinkContext,
    pub view: Entity<LinkView>,
    pub list: Option<Hosted<LinkView, Rows>>,
    pub error: Option<String>,
    pub focus_field: bool,
    pub picker: Picker,
}

impl Open {
    pub(super) fn card(&self) -> Option<&NpcCard> {
        match &self.stage {
            Stage::Npc(Ok(card)) => Some(card),
            _ => None,
        }
    }

    /// The name changed. An error of another kind (a failed write) is still true.
    pub(super) fn renamed(error: &mut Option<String>) {
        error.take_if(|why| crate::world::entry_name_error(why));
    }
}

/// The open picker for its own controls: an act from a closed one does nothing.
#[derive(Clone)]
pub(super) struct Picker {
    editor: gpui::WeakEntity<NoteState>,
    pub focus: gpui::FocusHandle,
}

impl Picker {
    pub(super) fn update(&self, window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Ed)) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        edit(&editor, window, cx, |ed| {
            ed.links_check();
            let open = ed.picker.open.as_ref();
            if open.is_some_and(|open| open.picker.focus == self.focus) {
                act(ed);
                ed.cx.notify();
            }
        });
    }

    pub(super) fn renamed(&self, cx: &mut App) {
        let _ = self.editor.update(cx, |state, cx| {
            if let Some(open) = &mut state.picker.open {
                Open::renamed(&mut open.error);
                cx.notify();
            }
        });
    }

    pub(super) fn on<E: ?Sized>(
        &self,
        act: impl Fn(&mut Ed, &E) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let picker = self.clone();
        move |event, window, cx| picker.update(window, cx, |ed| act(ed, event))
    }
}

#[derive(Default)]
pub(super) struct Links {
    pub source: Option<NoteLinks>,
    importing: links::ImageImport<(Option<BodyRevision>, super::state::Target)>,
    pub open: Option<Open>,
    just_written: Option<Stamped<(NoteByte, bool)>>,
    pub added: Vec<super::results::Added>,
    pub refused: Option<String>,
    /// Whether an NPC's link can go at the caret.
    pub fits: Cell<Option<Stamped<(NoteByte, bool)>>>,
}

impl Links {
    /// The end of the link that Splat just wrote, while the caret is still there.
    pub(super) fn just_written(&self, model: &NoteModel) -> Option<usize> {
        self.last_link(model).map(|(end, _)| end.get())
    }

    /// A second press at the end of an inserted block continues the same list.
    fn last_link(&self, model: &NoteModel) -> Option<(NoteByte, bool)> {
        let last = *model.read(self.just_written.as_ref()?)?;
        let selection = model.selection()?;
        (selection.head == last.0 && selection.range().is_empty()).then_some(last)
    }

    fn end(&mut self) -> bool {
        let open = self.open.take();
        if let Some(card) = open.as_ref().and_then(Open::card) {
            card.draft.borrow_mut().close();
        }
        open.is_some()
    }
}

pub(super) struct Written {
    pub base: BodyRevision,
    pub range: Range<usize>,
    pub link: String,
    pub replaced: String,
}

/// Words that a link can go over: their range, and the label of the link.
type Chosen = (Range<usize>, String);

/// The selected words that a link can go over, without the spaces around them.
fn chosen(model: &NoteModel) -> Option<Chosen> {
    let (words, selected) = (model.source(), model.selection()?.range());
    let chosen = slice(words, selected.clone());
    let start = selected.start + chosen.len() - chosen.trim_start().len();
    let range = start..start + chosen.trim().len();
    if range.is_empty() || slice(words, range.clone()).contains('\n') {
        return None;
    }
    let around = model.link_around(range.clone());
    let (range, label) = around.unwrap_or((range.clone(), range));
    let shown = slice(words, label).to_owned();
    (!shown.contains("[[") && !shown.contains("]]")).then_some((range, shown))
}

fn link_choice(model: &NoteModel, at_caret: bool) -> Option<(Chosen, LinkContext)> {
    let words = chosen(model).or_else(|| {
        let range = model.selection()?.range();
        let free = range.is_empty() && model.link_around(range.clone()).is_none();
        (at_caret && free).then(|| (range, String::new()))
    })?;
    let context = model.link_context_for(&words.0)?;
    Some((words, context))
}

pub(super) fn can_link(model: &NoteModel) -> bool {
    link_choice(model, false).is_some()
}

/// The name and heading that the link at `at` was written with.
fn destination(
    source: &str,
    at: usize,
    from: Option<&crate::lookup::NoteFile>,
    links: &NoteLinks,
) -> Option<(String, Option<String>)> {
    use crate::markdown_view::LinkTarget;
    let target = match crate::gui::kit::markdown_source::written_target(source, at)? {
        LinkTarget::Note(target) => target,
        LinkTarget::Relative(path) => {
            use splat::content::links::RelativePath;
            let path = RelativePath::of(&path).or_else(|| RelativePath::canvas(&path))?;
            format!("{}{}", path.path, path.section)
        }
        _ => return None,
    };
    let link = links.link_text(&target);
    if link.name.is_empty() && link.heading.is_some() {
        return Some((target, None));
    }
    let heading = link.heading.map(str::to_owned);
    Some((crate::world::repair_name(link.name, from), heading))
}

/// Whether a link at the end of a word needs a space before it.
fn space_before_link(source: &str, at: usize) -> bool {
    const MARKS: &[char] = &['.', '?', '!', ',', ':', ';', ']', ')'];
    let (before, after) = source.split_at(at);
    let ends = |c: char| c.is_whitespace() || MARKS.contains(&c);
    before.ends_with(|c: char| c.is_alphanumeric() || MARKS.contains(&c))
        && (after.is_empty() || after.starts_with(ends))
}

fn over(range: Range<usize>) -> InsertPlace {
    let (before, then) = ("", "");
    InsertPlace {
        range,
        before,
        then,
    }
}

impl NoteState {
    fn stamp_range(&self, range: &Range<usize>) -> Stamped<Range<NoteByte>> {
        let model = &self.model;
        model.stamp(model.byte(range.start)..model.byte(range.end))
    }

    fn links_range(&self) -> Option<Range<usize>> {
        let range = self.model.read(&self.picker.open.as_ref()?.range)?;
        Some(range.start.get()..range.end.get())
    }

    fn remember_link(&mut self, end: usize, block: bool) {
        self.picker.just_written = Some(self.model.stamp((self.model.byte(end), block)));
    }

    pub(super) fn change_npc(
        &mut self,
        change: impl FnOnce(&mut OpenCard<super::NoteRoll>, &mut Option<String>),
    ) {
        if let Some(open) = &mut self.picker.open
            && let Stage::Npc(Ok(card)) = &open.stage
        {
            change(&mut card.draft.borrow_mut(), &mut open.error);
        }
    }
}

impl Ed<'_, '_> {
    pub(super) fn links_given(&mut self, links: NoteLinks) {
        if let Some(open) = &mut self.s.picker.open {
            let (now, from) = (links.clone(), self.s.host.links.from.clone());
            let (ready, refreshed) = open.view.update(self.cx, |view, _| {
                let read = !view.links.ready() && now.ready();
                let refreshed = now.new_index_since(&view.links);
                (view.links, view.from) = (now, from);
                (read, refreshed)
            });
            // Save can see a file before the index does. On the next read the
            // destination preview owns this check, including when the file left.
            if refreshed && open.card().is_some() {
                open.error
                    .take_if(|why| crate::world::occupied_entry(why).is_some());
            }
            if ready {
                self.links_near();
            }
        }
        self.picker.source = Some(links);
        self.links_check();
    }

    /// Gives the open list the notes of tonight.
    fn links_near(&mut self) {
        let (Some(range), Some(open)) = (self.links_range(), &self.s.picker.open) else {
            return;
        };
        // The page can be in use now, for example while it draws.
        let (words, view) = (self.model.source().to_owned(), open.view.clone());
        self.cx.defer(move |cx| {
            let around = (&words[..range.start], &words[range.end..]);
            view.update(cx, |view, cx| {
                view.near = view.links.near(view.from.as_ref(), around, cx);
                cx.notify();
            });
        });
    }

    /// Opens the picker after a typed `[[` or `/`.
    pub(super) fn links_typed(&mut self, typed: Option<&str>) {
        let model = &self.model;
        let caret = model.selection().filter(|now| now.range().is_empty());
        let one = typed.is_some_and(|typed| typed.chars().count() == 1);
        let Some(caret) = caret.filter(|_| one && self.picker.open.is_none()) else {
            return;
        };
        let (caret, words) = (caret.head.get(), model.source());
        let (before, after) = words.split_at(caret);
        let (stage, start) = if before.ends_with("[[") && !before.ends_with("[[[") {
            (Stage::Link, caret - 2)
        } else if starts_command(words, caret) {
            let line = &before[..caret - 1];
            let block = (line.is_empty() || line.ends_with('\n'))
                && (after.is_empty() || after.starts_with('\n'))
                && model.link_context(caret - 1) == Some(LinkContext::Prose);
            (Stage::Command(block), caret - 1)
        } else {
            return;
        };
        if let Some(context) = model.link_context(start) {
            self.links_open(stage, start..caret, context);
        }
    }

    pub(super) fn resume_name(&mut self, words: &str, place: NamePlace) -> bool {
        if self.composing() || self.model.source() != words {
            return false;
        }
        let model = &self.model;
        let (definition, task, summary, range, context) = match place {
            NamePlace::Storyline(StoryTask { range, owner }) => {
                let context = model.link_context(range.start);
                let context = context.filter(|context| *context == LinkContext::Prose);
                let summary = slice(words, range.clone()).to_owned();
                (
                    &WorldDefinition::STORYLINE,
                    owner,
                    summary,
                    Some(range),
                    context,
                )
            }
            NamePlace::Command(definition, task) => {
                let range = saved_command(words, definition, &task)
                    .filter(|range| model.link_around(range.clone()).is_none());
                let context = range.as_ref().and_then(|at| model.link_context_for(at));
                (definition, task, String::new(), range, context)
            }
        };
        let Some((range, context)) = range.zip(context) else {
            return false;
        };
        self.program(|model| model.jump_to(range.end));
        self.reveal_caret();
        if !self.model.window().holds(range.start) {
            return false;
        }
        self.links_open(Stage::create(definition, task, summary), range, context);
        true
    }

    fn resume_picker(&mut self, caret: usize) -> Option<()> {
        let before = &self.model.source()[..caret];
        let link = before.rsplit('\n').next()?.rsplit_once("[[");
        let link = link.filter(|(_, typed)| link_words(typed).is_some());
        let (stage, start) = match link.filter(|(_, typed)| !typed.contains(['[', ']'])) {
            Some((_, typed)) => (Stage::Link, before.len() - typed.len() - 2),
            None => {
                let (start, typed) = name_command(before)?;
                let (links, task) = (self.picker.source.as_ref()?, command_owner(before));
                let mut drafts = BUILTINS.iter().filter(|definition| {
                    Command::Create(definition).matches(typed)
                        && links.entry_name(definition.kind(), &task).is_some()
                });
                let definition = drafts.next()?;
                let stage = match drafts.next() {
                    Some(_) => Stage::Command(false),
                    None => Stage::create(definition, task, String::new()),
                };
                (stage, start)
            }
        };
        let context = self.model.link_context_for(&(start..caret))?;
        self.links_open(stage, start..caret, context);
        Some(())
    }

    pub(super) fn change_link(&mut self, at: usize) -> bool {
        let found = self.dm(|model| {
            let (link, _) = model.link_around(at..at)?;
            model.set_selection(model.caret(link.start));
            model.resume_cell();
            Some(link.start)
        });
        let Some(at) = found else { return false };
        self.keyboard_to_note();
        self.choose_destination(at).is_some()
    }

    fn choose_destination(&mut self, at: usize) -> Option<()> {
        let model = &self.model;
        let (range, label) = model.link_around(at..at)?;
        let context = model.link_context_for(&range)?;
        let shown = slice(model.source(), label).to_owned();
        self.start_selection((range, shown), context);
        Some(())
    }

    pub(super) fn remove_link(&mut self, at: usize) {
        if let Some((link, label)) = self.model.link_around(at..at) {
            let words = slice(self.model.source(), label).to_owned();
            self.write_exact(link, &words, LinkEdit::Insert);
            self.keyboard_to_note();
        }
    }

    /// Ctrl+K. `at_caret`: a link can go at the caret, without words selected.
    pub(super) fn links_selection(&mut self, at_caret: bool) -> bool {
        self.settle();
        let selection = self.model.selection();
        let empty = selection.is_none_or(|now| now.range().is_empty());
        if let Some(now) = selection.filter(|_| empty) {
            let caret = now.head.get();
            if self.model.link_around(caret..caret).is_some() {
                return self.choose_destination(caret).is_some();
            }
            if self.resume_picker(caret).is_some() {
                return true;
            }
        }
        if let Some((chosen, context)) = link_choice(&self.model, at_caret) {
            self.start_selection(chosen, context);
            return true;
        }
        let refused = !at_caret && !empty;
        if refused {
            self.picker.refused = Some(LINK_SELECTION.to_owned());
            self.cx.notify();
        }
        refused
    }

    fn start_selection(&mut self, (range, shown): Chosen, context: LinkContext) {
        let selection = self.model.selection();
        let Some((links, selection)) = self.picker.source.as_ref().zip(selection) else {
            return;
        };
        let from = self.host.links.from.as_ref();
        let written = destination(self.model.source(), range.start, from, links);
        let changing = written.is_some();
        let (words, heading) = written.unwrap_or_else(|| (shown.clone(), None));
        let stage = Stage::Selection {
            shown,
            selected: selection.range(),
            changing,
        };
        self.links_open(stage, range, context);
        if let Some(open) = &mut self.s.picker.open {
            open.heading = heading;
            if let Some(list) = &open.list {
                list.set_words(&words, self.cx);
            }
        }
    }

    fn links_open(&mut self, stage: Stage, range: Range<usize>, context: LinkContext) {
        let Some(links) = self.picker.source.clone() else {
            return;
        };
        if matches!(stage, Stage::Command(_) | Stage::Npc(_))
            && let Some(card) = links.held_npc()
        {
            card.hidden.set(false);
        }
        let mode = match &stage {
            Stage::Types(_) => Mode::Types,
            Stage::Create(new) => Mode::Create(new.definition),
            Stage::Command(block) => Mode::Commands(*block),
            Stage::Link | Stage::Selection { .. } | Stage::Npc(_) => Mode::Notes,
        };
        let selection = matches!(stage, Stage::Selection { .. });
        let view = LinkView {
            links: links.clone(),
            from: self.host.links.from.clone(),
            mode,
            local: selection.then(|| anchors(self.model.source())),
            subject: String::new(),
            near: Vec::new(),
            more: Cell::new(false),
        };
        let view = self.cx.new(|_| view);
        let picker = Picker {
            editor: self.cx.weak_entity(),
            focus: self.cx.focus_handle(),
        };
        let list = (!matches!(stage, Stage::Npc(_)))
            .then(|| links_list(mode, view.clone(), picker.clone(), self.cx));
        let old = self.picker.open.as_ref().map(|open| &open.stage);
        let repair = matches!(old, Some(Stage::Selection { changing: true, .. }));
        let mut naming = matches!(stage, Stage::Types(_)).then_some(None);
        if let Stage::Create(new) = &stage {
            naming = Some(links.entry_name(new.definition.kind(), &new.task));
        }
        let kind = match &stage {
            Stage::Create(new) => Some(new.definition.kind()),
            _ => None,
        };
        let focus_field = naming.is_some() || selection;
        let place = naming.map(|name| {
            if let (Some(list), Some(name)) = (&list, &name) {
                list.set_words(&name.words, self.cx);
            }
            let place = name.map(|name| name.place);
            let place =
                place.unwrap_or_else(|| links.proposed_place(kind.as_ref(), repair, self.cx));
            Rc::new(Cell::new(place))
        });
        self.picker.end();
        self.picker.open = Some(Open {
            stage,
            place,
            heading: None,
            range: self.stamp_range(&range),
            context,
            view,
            list,
            error: None,
            focus_field,
            picker,
        });
        if mode == Mode::Notes {
            self.links_near();
        }
        self.links_check();
        self.cx.notify();
    }

    fn links_restage(&mut self, stage: Stage, range: Range<usize>) {
        if let Some(open) = &self.picker.open {
            let (heading, context) = (open.heading.clone(), open.context);
            self.links_open(stage, range, context);
            if let Some(open) = &mut self.picker.open {
                open.heading = heading;
            }
        }
    }

    pub(super) fn links_close(&mut self) {
        if self.picker.end() {
            self.cx.notify();
        }
    }

    /// Ctrl+K again: the words of the picker's field are a search of Lookup.
    pub(super) fn links_look_up(&mut self) {
        let list = self.s.picker.open.as_ref();
        let list = list.and_then(|open| open.list.clone());
        let words = list.map(|list| list.words(self.cx)).unwrap_or_default();
        self.links_close();
        let look = crate::gui::LookUp(words.into());
        self.window.dispatch_action(Box::new(look), self.cx);
    }

    /// Closes the picker when its words or its place are gone, else gives it the typed words.
    pub(super) fn links_check(&mut self) {
        let NoteState { model, picker, .. } = &mut *self.s;
        if picker.just_written(model).is_none() {
            picker.just_written = None;
        }
        let selected = model.selection().map(|now| now.range());
        if selected.as_ref().is_none_or(Range::is_empty) || picker.open.is_some() {
            let refused = &mut picker.refused;
            refused.take_if(|refused| refused == LINK_SELECTION);
        }
        let Some((open, links)) = picker.open.as_mut().zip(picker.source.as_ref()) else {
            return;
        };
        let kept = || model.read(&open.range).cloned();
        let range = match &open.stage {
            Stage::Link | Stage::Command(_) => model.typed_range(&open.range).filter(|range| {
                let end = range.end.get();
                selected == Some(end..end)
            }),
            Stage::Selection { selected: at, .. } => {
                kept().filter(|_| selected == Some(at.clone()))
            }
            Stage::Npc(Ok(card)) => {
                kept().filter(|_| links.held_npc().is_some_and(|now| now.id == card.id))
            }
            _ => kept(),
        };
        let typed = range.as_ref().and_then(|range| {
            let held = model.source().get(range.start.get()..range.end.get())?;
            match &open.stage {
                Stage::Link => held.strip_prefix("[[").and_then(link_words),
                Stage::Command(block) => held
                    .strip_prefix('/')
                    .filter(|typed| !commands(typed, *block).is_empty()),
                _ => Some(""),
            }
        });
        let (Some(range), Some(typed)) = (range, typed) else {
            return self.links_close();
        };
        let moved = model.read(&open.range) != Some(&range);
        open.range = model.stamp(range.clone());
        if let Stage::Link | Stage::Command(_) = open.stage
            && let Some(list) = &open.list
        {
            if list.words(self.cx) != typed {
                Open::renamed(&mut open.error);
                list.set_words(typed, self.cx);
            }
            open.view.update(self.cx, |view, _| {
                if matches!(open.stage, Stage::Command(_)) {
                    if !moved && !view.subject.is_empty() {
                        return;
                    }
                    view.subject = command_owner(&model.source()[..range.end.get()]);
                } else if typed.starts_with('#') && view.local.is_none() {
                    view.local = Some(anchors(model.source()));
                }
            });
        }
        if matches!(open.stage, Stage::Link | Stage::Selection { .. }) && !links.prepared() {
            let links = links.clone();
            self.cx.defer(move |cx| links.prepare(cx));
        }
    }

    fn links_pick(&mut self, pick: Pick<LinkKey>, words: &str) {
        let (range, links) = (self.links_range(), self.picker.source.clone());
        let (Some(range), Some(links), Some(open)) = (range, links, &mut self.s.picker.open) else {
            return self.links_close();
        };
        let query = links.link_text(words);
        let typed = match &open.stage {
            Stage::Selection { changing, .. } => !changing || query.heading.is_some(),
            stage => matches!(stage, Stage::Link),
        };
        if typed {
            open.heading = query.heading.map(str::to_owned);
        }
        let context = open.context;
        let by_alias = |key: &NoteKey| links.is_alias(key, &query.name.to_lowercase());
        let shown = match (&open.stage, &pick) {
            (Stage::Selection { shown, .. }, _) if !shown.is_empty() => Some(shown.clone()),
            (Stage::Types(shown), _) => shown.clone(),
            (Stage::Link, _) if words.contains('|') => {
                let label = splat::content::links::Inside::of(words).label;
                label.map(str::to_owned)
            }
            (Stage::Link, Pick::Row(LinkKey::Note(key) | LinkKey::Section(Some(key), _))) => {
                by_alias(key).then(|| query.name.to_owned())
            }
            _ => None,
        };
        let place = open.place.as_ref().and_then(|place| place.get());
        match pick {
            Pick::Row(LinkKey::ChooseType) => {
                let title = query.name.to_owned();
                self.links_restage(Stage::Types(shown), range);
                if let Some(open) = &self.s.picker.open {
                    open.view.update(self.cx, |view, _| view.subject = title);
                }
            }
            Pick::Row(LinkKey::Make(kind)) => {
                self.links_make(Made::Entry {
                    kind,
                    name: query.name.to_owned(),
                    shown,
                    place: None,
                    summary: String::new(),
                });
            }
            Pick::Row(LinkKey::Type(kind)) => {
                let name = open.view.read(self.cx).subject.trim().to_owned();
                self.links_make(Made::Entry {
                    kind,
                    name,
                    shown,
                    place,
                    summary: String::new(),
                });
            }
            Pick::Row(LinkKey::Note(key)) => {
                let link = match open.heading.as_deref() {
                    Some(heading) if !links.has_section(&key, heading) => Err(format!(
                        "This note has no #{heading}. Clear it or choose another heading or block."
                    )),
                    Some(heading) => links.section_link(&key, heading, shown.as_deref(), context),
                    None => {
                        let link = links.link(&key, shown.as_deref(), context);
                        link.map(|link| link.text().to_owned())
                    }
                };
                self.links_write(link);
            }
            Pick::Row(LinkKey::Section(Some(key), anchor)) => {
                self.links_write(links.section_link(&key, &anchor, shown.as_deref(), context));
            }
            Pick::Row(LinkKey::Section(None, anchor)) => {
                let base = shown.map_or("[[]]".to_owned(), |label| format!("[[|{label}]]"));
                self.links_write(with_section(&base, &anchor, context));
            }
            Pick::Row(LinkKey::Command(command)) => self.run_command(command, range, &links),
            Pick::Create(name) => {
                let made = match &open.stage {
                    Stage::Create(new) => Made::Entry {
                        kind: new.definition.kind(),
                        name,
                        shown,
                        place,
                        summary: new.summary.clone(),
                    },
                    _ => Made::Note {
                        name: query.name.to_owned(),
                        shown,
                    },
                };
                self.links_make(made);
            }
            Pick::Clear => {}
        }
    }

    fn run_command(&mut self, command: Command, range: Range<usize>, links: &NoteLinks) {
        match command {
            Command::Create(definition) => {
                let task = command_owner(&self.model.source()[..range.end]);
                self.links_restage(Stage::create(definition, task, String::new()), range);
            }
            Command::Link => {
                if let Some((written, _)) = self.links_replace("[[") {
                    self.links_restage(Stage::Link, written.range);
                }
            }
            Command::GenerateNpc => {
                let Some((written, _)) = self.links_replace("") else {
                    return;
                };
                let rolled = || {
                    let card = NpcCard::roll(links.npc_tables()?)?;
                    links.npc_action(NpcAction::Rolled(card.clone()));
                    Ok(card)
                };
                let card = links.held_npc().map_or_else(rolled, Ok);
                self.links_restage(Stage::Npc(card), written.range);
            }
            Command::Image => {
                self.links_close();
                if let Some(files) = crate::hermetic::pick_images() {
                    let images = files.into_iter().map(NewImage::File).collect();
                    self.attach_at(over(range), images);
                }
                self.keyboard_to_note();
            }
            Command::Table(_) | Command::Format(_) => {
                let edit = self.dm(|model| {
                    let typed = model.source().get(range.clone())?.strip_prefix('/')?;
                    match command {
                        Command::Table(size) if table_command(typed) == Some(command) => {
                            model.create_table(range, size.ok()?)
                        }
                        Command::Format(format) if command.matches(typed) => {
                            model.create_block(range, format.markdown)
                        }
                        _ => None,
                    }
                });
                if self.edited(edit) {
                    self.flush();
                    self.keyboard_to_note();
                }
                self.links_close();
            }
        }
    }

    fn links_error(&mut self, error: String) {
        if let Some(open) = &mut self.picker.open {
            open.error = Some(error);
        }
        self.cx.notify();
    }

    /// Writes the link first, then makes the note: a failed make takes the link out again.
    fn links_make(&mut self, made: Made) {
        let (Some(links), Some(open)) = (self.picker.source.clone(), self.picker.open.clone())
        else {
            return;
        };
        let Some(range) = self.links_range() else {
            return self.links_close();
        };
        let planned = links.plan(made, open.context, self.cx).and_then(|mut new| {
            if let Some(heading) = &open.heading {
                new.link = with_section(&new.link, heading, open.context)?;
            }
            Ok(new)
        });
        let mut new = match planned {
            Ok(new) => new,
            Err(error) => return self.links_error(error),
        };
        let source = self.model.source();
        let changing = matches!(open.stage, Stage::Selection { changing: true, .. });
        if (changing || matches!(open.stage, Stage::Types(_)))
            && let Made::Note { name, .. } | Made::Entry { name, .. } = &new.made
            && name.contains('/')
            && destination(source, range.start, self.host.links.from.as_ref(), &links)
                == Some((name.clone(), open.heading.clone()))
        {
            // The link already names the file that is made now: its words stay.
            new.link = slice(source, range.clone()).to_owned();
        }
        if let Stage::Create(entry) = &open.stage
            && !entry.summary.is_empty()
        {
            new.link = format!("{} {}", entry.summary, new.link);
        }
        let prose = open.context == LinkContext::Prose && range.is_empty();
        if open.card().is_some() && prose && space_before_link(source, range.start) {
            new.link.insert(0, ' ');
        }
        let Some((written, before)) = self.links_replace(&new.link) else {
            return;
        };
        match links.make(&new, self.cx) {
            Ok(file) => {
                if let Stage::Create(new) = &open.stage {
                    links.set_entry_name(new.definition.kind(), &new.task, "", None);
                }
                if let Some(card) = open.card() {
                    links.npc_action(NpcAction::Saved(card.id));
                }
                self.remember_link(written.range.end, false);
                self.s.picker.add(file, open.heading, written, self.cx);
                self.links_close();
            }
            Err(error) => {
                let (start, words) = (written.range.start, written.replaced);
                let back = self.write_exact(written.range, &words, LinkEdit::Cancel(before));
                let range = start..start + words.len();
                let source = self.model.source();
                if back.is_none() || source.get(range.clone()) != Some(words.as_str()) {
                    return self.links_close();
                }
                let range = self.stamp_range(&range);
                if let Some(open) = &mut self.picker.open {
                    open.range = range;
                    open.focus_field = true;
                    // The destination preview follows template repairs.
                    open.error = match error {
                        crate::world::CreateError::Template(..) => None,
                        crate::world::CreateError::Other(why) => Some(why),
                    };
                }
                self.cx.notify();
            }
        }
    }

    fn links_write(&mut self, link: Result<String, String>) {
        match link {
            Ok(link) => {
                if let Some((written, _)) = self.links_replace(&link) {
                    self.remember_link(written.range.end, false);
                }
                self.links_close();
            }
            Err(why) => self.links_error(why),
        }
    }

    /// Writes over the picker's words. It also gives the selection before the write.
    fn links_replace(&mut self, text: &str) -> Option<(Written, Selection)> {
        let written = self.links_range().and_then(|range| {
            let (start, model) = (range.start, &self.model);
            let replaced = slice(model.source(), range.clone()).to_owned();
            let before = model.selection().unwrap_or_else(|| model.caret(start));
            let written = Written {
                base: self.write_exact(range, text, LinkEdit::Insert)?,
                range: start..start + text.len(),
                link: text.to_owned(),
                replaced,
            };
            Some((written, before))
        });
        self.keyboard_to_note();
        if written.is_none() {
            self.links_close();
        }
        written
    }

    pub(super) fn write_exact(
        &mut self,
        range: Range<usize>,
        text: &str,
        action: LinkEdit,
    ) -> Option<BodyRevision> {
        let edit = self.dm(|model| model.pick(range, text, action))?;
        self.edited(Some(edit));
        self.flush().then_some(self.cache).flatten()
    }

    pub(super) fn insert_link(
        &mut self,
        key: &NoteKey,
        at_rest: impl FnOnce(&mut String, &str) -> Result<Range<usize>, String>,
    ) -> Result<Range<usize>, String> {
        let model = &self.model;
        let default = model.selection().is_none()
            || self.picker.last_link(model).is_some_and(|(_, block)| block);
        // A new draft may already have opened a blank line for the first item.
        // Continue a list there only if the page would write in that same place.
        let mut place = model.insert_place();
        let at = place.range.start;
        let line = (place.range.is_empty()
            && (at == 0 || model.source()[..at].ends_with('\n') || !place.before.is_empty()))
        .then_some(at + place.before.len());
        if default || line.is_some() {
            let links = self
                .picker
                .source
                .as_ref()
                .ok_or("The campaign’s notes are still loading.")?;
            let link = links.link(key, None, LinkContext::Prose)?;
            let mut words = model.source().to_owned();
            let block = at_rest(&mut words, link.text());
            if default || block.as_ref().is_ok_and(|range| Some(range.start) == line) {
                let range = block?;
                let made = self.dm(|model| model.insert_block(&words, range.end));
                if !self.edited(made) || !self.flush() {
                    return Err("The note changed. Choose the link again.".to_owned());
                }
                self.remember_link(range.end, true);
                return Ok(range);
            }
        }
        let mut shown = None;
        if let Some((range, label)) = chosen(model) {
            place = over(range);
            shown = Some(label);
        } else if model.selection().is_some_and(|now| !now.range().is_empty()) {
            return Err(LINK_SELECTION.to_owned());
        } else if place.before.is_empty()
            && place.then.is_empty()
            && space_before_link(model.source(), place.range.start)
        {
            place.before = " ";
        }
        let range = self.insert_with(place, |links, context| {
            links.link(key, shown.as_deref(), context)
        })?;
        if self.picker.just_written(&self.model) != Some(range.end) {
            self.program(|model| model.jump_to(range.end));
            self.remember_link(range.end, false);
        }
        Ok(range)
    }

    pub(super) fn drop_entry(&mut self, entry: &crate::lookup::EntryFile, place: InsertPlace) {
        let written = self.insert_with(place, |links, context| links.entry_link(entry, context));
        if written.is_ok() {
            self.keyboard_to_note();
        }
        self.picker.refused = written.err();
        self.cx.notify();
    }

    fn insert_with(
        &mut self,
        place: InsertPlace,
        write: impl FnOnce(&NoteLinks, LinkContext) -> Result<NoteLink, String>,
    ) -> Result<Range<usize>, String> {
        let links = self.picker.source.as_ref();
        let links = links.ok_or("The campaign’s notes are still loading.")?;
        let context = self.model.link_context_for(&place.range);
        let context =
            context.ok_or("No link can go here: it is code, a comment or the front matter.")?;
        let link = write(links, context)?;
        let written = format!("{}{}{}", place.before, link.text(), place.then);
        let start = place.range.start + place.before.len();
        let end = start + link.text().len();
        self.write_exact(place.range, &written, LinkEdit::Insert)
            .ok_or("The note changed as the link went in, so nothing was written.")?;
        if place.then.is_empty() {
            self.remember_link(end, false);
        }
        Ok(start..end)
    }

    pub(super) fn attach_at(&mut self, place: InsertPlace, images: Vec<NewImage>) {
        self.picker.refused = self.start_images(place, images).err();
        self.cx.notify();
    }

    fn start_images(&mut self, place: InsertPlace, images: Vec<NewImage>) -> Result<(), String> {
        let links = self.picker.source.clone();
        let links = links.ok_or("The campaign is still loading. Try again in a moment.")?;
        let file = self.host.file.clone();
        let file = file.ok_or("Images go into a note’s file, and this text has none.")?;
        self.model
            .link_context_for(&place.range)
            .ok_or("No image can go here: it is code, a comment or the front matter.")?;
        let editor = super::NoteHandle(self.cx.entity());
        let (campaign, origin) = links.image_target(&editor, self.cx)?;
        let kept = (self.cache, target(&self.model));
        let importing = &mut self.picker.importing;
        let waiting = importing.start(campaign.id, &file, origin, kept, &images)?;
        let preparing = links::prepare_images(&campaign, &file, images, self.cx);
        let typing = self.owns_keys(self.window, self.cx);
        self.cx
            .spawn_in(self.window, async move |this, cx| {
                let images = preparing.await;
                let at = this.update_in(cx, |state, window, cx| {
                    let here = state.picker.source.as_ref()?;
                    let (now, shown) = here
                        .image_target(&super::NoteHandle(cx.entity()), cx)
                        .ok()?;
                    if !state.focus.is_rendered(window)
                        || !state.picker.importing.owns(&waiting)
                        || state.host.file.as_ref() != Some(&file)
                        || here.host() != links.host()
                        || now.id != campaign.id
                        || now.path != campaign.path
                    {
                        return None;
                    }
                    if shown != waiting.place {
                        return Some(shown);
                    }
                    state.event(window, cx, |ed| {
                        let why = if typing && !ed.owns_keys(ed.window, ed.cx) {
                            Some("The keyboard moved away from the note.")
                        } else if ed.selecting() || ed.model.dragging() || ed.cx.has_active_drag() {
                            Some("A drag or selection was still in progress.")
                        } else if ed.composing() {
                            Some("The input method was still composing text.")
                        } else {
                            ed.commit();
                            ((ed.cache, target(&ed.model)) != waiting.target)
                                .then_some("The note or the selection changed.")
                        };
                        ed.picker.refused = if let Some(why) = why {
                            Some(format!(
                                "Splat stopped the import. {why} Try again in the note."
                            ))
                        } else {
                            ed.attach_all(&links, &campaign, place, images).err()
                        };
                        ed.cx.notify();
                    });
                    Some(shown)
                });
                let _ = cx.update(|_, cx| links.finish_images(&waiting, at.ok().flatten(), cx));
            })
            .detach();
        Ok(())
    }

    /// Publish the copies and embed them in one edit. `Err`: what was left out, and why.
    fn attach_all(
        &mut self,
        links: &NoteLinks,
        campaign: &crate::persistence::Campaign,
        place: InsertPlace,
        images: Vec<links::Prepared>,
    ) -> Result<(), String> {
        let model = &self.model;
        let joiner = model.joiner(place.range.start);
        let mut replaced = model.source()[place.range.clone()].to_owned();
        let total = images.len();
        let (mut saved, mut refused) = (Vec::new(), String::new());
        let mut written = place.before.to_owned();
        for (name, image) in images {
            match image.and_then(links::Image::publish) {
                Ok(done) => {
                    // The first embed also owns the words before it.
                    let start = if saved.is_empty() { 0 } else { written.len() };
                    if start > 0 {
                        written.push_str(&joiner);
                    }
                    written.push_str(&done.embed);
                    saved.push((done.made, start..written.len()));
                }
                Err(why) if total == 1 => return Err(why),
                Err(why) => {
                    let why = why.replace(", so nothing was added.", ".");
                    let said = refused.contains(SHOWN_FORMATS);
                    let detail = why.strip_prefix(SHOWN_FORMATS).filter(|_| said);
                    let why = detail.unwrap_or(&why).trim_start();
                    let name = name.filter(|name| !why.contains(name.as_str()));
                    let name = name.map(|name| format!("“{name}” — "));
                    refused += &format!(" {}{why}", name.unwrap_or_default());
                }
            }
        }
        if !refused.is_empty() {
            refused.insert_str(0, &format!("Added {} of {total} images.", saved.len()));
        }
        if let Some((_, last)) = saved.last_mut() {
            written.push_str(place.then);
            last.end = written.len();
            let at = place.range.start;
            let base = self.write_exact(place.range, &written, LinkEdit::Insert);
            let Some(base) = base else {
                const WHY: &str = "The note changed as the images went in, so no embed was added.";
                let copies = saved
                    .into_iter()
                    .filter_map(|(made, _)| made.map(|(file, _)| file))
                    .collect();
                links::discard_images(copies, self.cx, |state, errors| {
                    if state.picker.refused.as_deref() == Some(WHY) {
                        state.picker.refused = Some(format!("{WHY} {errors}"));
                    }
                });
                return Err(WHY.into());
            };
            for (made, span) in saved {
                let embed = Written {
                    base,
                    range: at + span.start..at + span.end,
                    link: written[span].to_owned(),
                    replaced: std::mem::take(&mut replaced),
                };
                if let Some((made, folder)) = made {
                    let file = links.added_image(campaign, made, folder, self.cx);
                    self.s.picker.add(file, None, embed, self.cx);
                }
            }
        }
        refused.is_empty().then_some(()).ok_or(refused)
    }

    pub(super) fn save_npc(&mut self) {
        self.links_check();
        if let Some(card) = self.picker.open.as_ref().and_then(Open::card) {
            let npc = card.draft.borrow().current().npc.clone();
            self.links_make(Made::Npc(npc));
        }
    }

    pub(super) fn discard_npc(&mut self) {
        let card = self.picker.open.as_ref().and_then(Open::card);
        if let Some((card, links)) = card.zip(self.picker.source.as_ref()) {
            links.npc_action(NpcAction::Discard(card.id));
        }
        self.links_dismiss();
    }

    pub(super) fn resume_npc(&mut self, card: NpcCard) {
        let place = self.dm(|model| {
            model.open();
            let at = model.selection()?.head.get();
            Some((at..at, model.link_context_for(&(at..at))?))
        });
        self.keyboard_to_note();
        if let Some((range, context)) = place {
            self.links_open(Stage::Npc(Ok(card)), range, context);
        }
        self.cx.notify();
    }

    pub(super) fn links_dismiss(&mut self) {
        self.links_close();
        self.keyboard_to_note();
    }
}

fn links_list(
    mode: Mode,
    view: Entity<LinkView>,
    picker: Picker,
    cx: &mut App,
) -> Hosted<LinkView, Rows> {
    let (id, name, create) = match mode {
        Mode::Notes => ("note-links", "Notes to link", Some("Create")),
        Mode::Types => ("note-types", "Note types", None),
        Mode::Create(definition) => ("note-entry", definition.prompt, Some(definition.command)),
        Mode::Commands(_) => ("note-commands", "Commands", None),
    };
    // The pick changes this list's own entity, so it runs after this event.
    let act = move |pick: Pick<LinkKey>, words: &str, window: &mut Window, cx: &mut App| {
        let (picker, words) = (picker.clone(), words.trim().to_owned());
        window.defer(cx, move |window, cx| {
            picker.update(window, cx, |ed| ed.links_pick(pick, &words));
        });
    };
    let other = act.clone();
    let list = Hosted::new(
        id,
        name,
        (Rows, view),
        create.map(Into::into),
        move |_, pick, words, window, cx| {
            act(pick, words, window, cx);
            Answer::Deferred
        },
        cx,
    );
    match mode {
        Mode::Commands(_) => list.compact().wrap_arrows(cx),
        Mode::Notes => {
            let list = FIRST_KINDS.iter().fold(list, |list, definition| {
                let (make, kind) = (other.clone(), definition.kind());
                list.create_kind(definition.command, move |_, words, window, cx| {
                    make(Pick::Row(LinkKey::Make(kind.clone())), words, window, cx);
                })
            });
            list.create_alternate("Create by type…", move |_, words, window, cx| {
                other(Pick::Row(LinkKey::ChooseType), words, window, cx);
            })
        }
        Mode::Types | Mode::Create(_) => list.stacked(),
    }
}

/// `true`: the open picker took the key.
pub(super) fn key(state: &Entity<NoteState>, key: Key, window: &mut Window, cx: &mut App) -> bool {
    let stroke = match key {
        Key::Vertical(Toward::Start, false) => "up",
        Key::Vertical(Toward::End, false) => "down",
        Key::Page(Toward::Start) => "pageup",
        Key::Page(Toward::End) => "pagedown",
        Key::Markdown(MarkdownKey::Enter) => "enter",
        _ => return false,
    };
    let Some(open) = open_picker(state, window, cx) else {
        return false;
    };
    let enter = stroke == "enter";
    let Some(list) = &open.list else {
        let saves = enter && open.card().is_some();
        if saves {
            edit(state, window, cx, |ed| ed.save_npc());
        }
        return saves;
    };
    let stroke = gpui::Keystroke::parse(stroke).expect("a key");
    if enter && matches!(open.stage, Stage::Link) {
        let links = open.view.read(cx).links.clone();
        match links.names() {
            IndexRead::Current => {}
            // A second press waits for the names too.
            IndexRead::Reading => return true,
            IndexRead::Failed(_) => {
                links.read_again(cx);
                return true;
            }
        }
    }
    // Enter writes no new line into the typed words, also while the notes are still loading.
    list.key(&stroke, window, cx) || (enter && !list.words(cx).trim().is_empty())
}

fn open_picker(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) -> Option<Open> {
    let open = state.read(cx).picker.open.clone()?;
    let composing = event(state, window, cx, |ed| ed.composing());
    (!composing).then_some(open)
}

/// Tab goes from the note into the NPC card.
pub(super) fn tab_in(
    state: &Entity<NoteState>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let open = open_picker(state, window, cx).filter(|open| open.card().is_some());
    open.is_some_and(|open| crate::gui::kit::menu::step_in(&open.picker.focus, forward, window, cx))
}
