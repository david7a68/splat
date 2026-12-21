//! The link picker: `[[`, `/` and Ctrl+K at the caret, and what a pick writes into the note.
use super::choices::{LinkKey, LinkView, Mode, Rows};
use super::commands::{
    Command, command_owner, commands, link_words, name_command, saved_command, starts_command,
    table_command,
};
use super::keys::Key;
use super::link_source::{
    Made, NamePlace, NewImage, NoteKey, NoteLink, NoteLinks, NpcAction, NpcCard,
};
use super::state::NoteState;
use crate::gui::kit::picker::{Answer, Hosted, Pick};
use crate::gui::links::{anchors, with_section};
use crate::world::{BUILTINS, WorldDefinition};
use gpui::{App, AppContext as _, Context, Entity, Window};
use splat_content_ui::note_editor::history::{BodyRevision, LinkEdit};
use splat_content_ui::note_editor::markdown_keys::MarkdownKey;
use splat_content_ui::note_editor::{
    InsertPlace, LinkContext, NoteByte, NoteModel, Selection, Stamped, Toward, slice,
};
use splat_content_ui::npc_generator::{Generated, OpenCard};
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
    Types {
        shown: Option<String>,
    },
    Create {
        definition: &'static WorldDefinition,
        summary: String,
        task: String,
    },
    Npc(Result<NpcCard, String>),
}

#[derive(Clone)]
pub(super) struct Open {
    pub stage: Stage,
    pub place: Option<Rc<Cell<Option<uuid::Uuid>>>>,
    /// The heading or block that the link keeps.
    pub heading: Option<String>,
    pub range: Stamped<Range<NoteByte>>,
    context: LinkContext,
    pub view: Entity<LinkView>,
    pub list: Option<Hosted<LinkView, Rows>>,
    pub error: Option<String>,
    pub focus_field: bool,
    pub picker: Picker,
}

/// The open picker for its own controls: an act from a closed one does nothing.
#[derive(Clone)]
pub(super) struct Picker {
    editor: gpui::WeakEntity<NoteState>,
    pub focus: gpui::FocusHandle,
}

impl Picker {
    pub(super) fn update(
        &self,
        window: &mut Window,
        cx: &mut App,
        act: impl FnOnce(&mut NoteState, &mut Window, &mut Context<NoteState>),
    ) {
        let _ = self.editor.update(cx, |state, cx| {
            let mine = |state: &NoteState| {
                let open = state.picker.open.as_ref();
                open.is_some_and(|open| open.picker.focus == self.focus)
            };
            if mine(state) {
                state.links_check(cx);
                if mine(state) {
                    act(state, window, cx);
                    cx.notify();
                }
            }
        });
    }

    pub(super) fn clear_error(&self, cx: &mut App) {
        let _ = self.editor.update(cx, |state, cx| {
            if let Some(open) = &mut state.picker.open {
                open.error = None;
                cx.notify();
            }
        });
    }

    /// An event handler that acts on the open picker.
    pub(super) fn on<E: ?Sized>(
        &self,
        act: impl Fn(&mut NoteState, &E, &mut Window, &mut Context<NoteState>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let picker = self.clone();
        move |event, window, cx| {
            picker.update(window, cx, |state, window, cx| {
                act(state, event, window, cx)
            });
        }
    }
}

#[derive(Default)]
pub(super) struct Links {
    pub source: Option<NoteLinks>,
    pub open: Option<Open>,
    just_written: Option<Stamped<NoteByte>>,
    pub added: Vec<super::results::Added>,
    pub hidden_npc: Option<uuid::Uuid>,
    pub refused: Option<String>,
}

impl Links {
    /// The end of the link that Splat just wrote, while the caret is still there.
    pub(super) fn just_written(&self, model: &NoteModel) -> Option<usize> {
        let end = *model.read(self.just_written.as_ref()?)?;
        let selection = model.selection()?;
        (selection.head == end && selection.range().is_empty()).then_some(end.get())
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    #[cfg(test)]
    pub(super) fn list(&self) -> Option<Hosted<LinkView, Rows>> {
        self.open.as_ref()?.list.clone()
    }

    fn end(&mut self) -> bool {
        let open = self.open.take();
        if let Some(Stage::Npc(Ok(card))) = open.as_ref().map(|open| &open.stage) {
            card.draft.borrow_mut().close();
        }
        open.is_some()
    }
}

/// The words of a link that Splat wrote, and what they replaced.
pub(super) struct Written {
    pub base: BodyRevision,
    pub range: Range<usize>,
    pub link: String,
    pub replaced: String,
}

struct Chosen {
    range: Range<usize>,
    shown: String,
    selected: Range<usize>,
}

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
    (!shown.contains("[[") && !shown.contains("]]")).then_some(Chosen {
        range,
        shown,
        selected,
    })
}

fn link_choice(model: &NoteModel, at_caret: bool) -> Option<(Chosen, LinkContext)> {
    let words = chosen(model).or_else(|| {
        let range = model.selection()?.range();
        let free = range.is_empty() && model.link_around(range.clone()).is_none();
        (at_caret && free).then(|| Chosen {
            selected: range.clone(),
            range,
            shown: String::new(),
        })
    })?;
    let context = model.link_context_for(&words.range)?;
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
            let path = splat::content::links::RelativePath::of(&path)?;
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

impl NoteState {
    pub(super) fn links_given(&mut self, links: NoteLinks, cx: &mut Context<Self>) {
        if let Some(open) = &self.picker.open {
            let links = links.clone();
            open.view.update(cx, |view, _| view.links = links);
        }
        self.picker.source = Some(links);
        self.links_check(cx);
    }

    /// Opens the picker after a typed `[[` or `/`.
    pub(super) fn links_typed(&mut self, typed: Option<&str>, cx: &mut Context<Self>) {
        let model = &self.model;
        let caret = model.selection().filter(|now| now.range().is_empty());
        let one = typed.is_some_and(|typed| typed.chars().count() == 1);
        let Some(caret) = caret.filter(|_| one && !self.picker.is_open()) else {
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
            self.links_open(stage, start..caret, context, cx);
        }
    }

    /// Opens an unfinished name again at its task or its command.
    pub(super) fn resume_name(
        &mut self,
        words: &str,
        place: NamePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.composing(window, cx) || self.model.source() != words {
            return false;
        }
        match place {
            NamePlace::Storyline(task) => {
                self.program(window, cx, |model| model.jump_to(task.range.start));
                self.reveal_caret(cx);
                self.story_title(words, task, cx)
            }
            NamePlace::Command(definition, task) => {
                let range = saved_command(words, definition, &task)
                    .filter(|range| self.model.link_around(range.clone()).is_none());
                let Some(range) = range else { return false };
                let Some(context) = self.model.link_context_for(&range) else {
                    return false;
                };
                self.program(window, cx, |model| model.jump_to(range.end));
                self.reveal_caret(cx);
                if !self.model.window().holds(range.start) {
                    return false;
                }
                let stage = Stage::Create {
                    definition,
                    summary: String::new(),
                    task,
                };
                self.links_open(stage, range, context, cx);
                true
            }
        }
    }

    pub(super) fn story_title(
        &mut self,
        words: &str,
        task: crate::sessions::StoryTask,
        cx: &mut Context<Self>,
    ) -> bool {
        let crate::sessions::StoryTask { range, owner } = task;
        let prose = Some(LinkContext::Prose);
        if self.model.source() != words || self.model.link_context(range.start) != prose {
            return false;
        }
        let stage = Stage::Create {
            definition: &WorldDefinition::STORYLINE,
            summary: slice(words, range.clone()).to_owned(),
            task: owner,
        };
        self.links_open(stage, range, LinkContext::Prose, cx);
        true
    }

    /// Opens the picker again for an unfinished `[[` or `/` before the caret.
    fn resume_picker(&mut self, caret: usize, cx: &mut Context<Self>) -> Option<()> {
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
                    None => Stage::Create {
                        definition,
                        summary: String::new(),
                        task,
                    },
                };
                (stage, start)
            }
        };
        let context = self.model.link_context_for(&(start..caret))?;
        self.links_open(stage, start..caret, context, cx);
        Some(())
    }

    pub(super) fn change_link(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.composing(window, cx) {
            return false;
        }
        let found = self.dm(window, cx, |model, _, _| {
            let (link, label) = model.link_around(at..at)?;
            model.set_selection(model.caret(label.start));
            model.resume_cell();
            Some(link.start)
        });
        let Some(at) = found else { return false };
        self.keyboard_to_note(window, cx);
        self.choose_destination(at, cx).is_some()
    }

    fn choose_destination(&mut self, at: usize, cx: &mut Context<Self>) -> Option<()> {
        let model = &self.model;
        let (range, label) = model.link_around(at..at)?;
        let (context, selected) = (model.link_context_for(&range)?, model.selection()?.range());
        let shown = slice(model.source(), label).to_owned();
        let chosen = Chosen {
            range,
            shown,
            selected,
        };
        self.start_selection(chosen, context, cx);
        Some(())
    }

    pub(super) fn remove_link(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((link, label)) = self.model.link_around(at..at) {
            let words = slice(self.model.source(), label).to_owned();
            self.write_exact(link, &words, LinkEdit::Insert, window, cx);
            self.keyboard_to_note(window, cx);
        }
    }

    /// Ctrl+K. `at_caret`: a link can go at the caret, without words selected.
    pub(super) fn links_selection(&mut self, at_caret: bool, cx: &mut Context<Self>) -> bool {
        let selection = self.model.selection();
        let empty = selection.is_none_or(|now| now.range().is_empty());
        if let Some(now) = selection.filter(|_| empty) {
            let caret = now.head.get();
            if self.model.link_around(caret..caret).is_some() {
                return self.choose_destination(caret, cx).is_some();
            }
            if self.resume_picker(caret, cx).is_some() {
                return true;
            }
        }
        if let Some((chosen, context)) = link_choice(&self.model, at_caret) {
            self.start_selection(chosen, context, cx);
            return true;
        }
        if !at_caret && !empty {
            self.picker.refused = Some(LINK_SELECTION.to_owned());
            cx.notify();
        }
        !at_caret && !empty
    }

    fn start_selection(&mut self, chosen: Chosen, context: LinkContext, cx: &mut Context<Self>) {
        let Some(links) = &self.picker.source else {
            return;
        };
        let (start, from) = (chosen.range.start, self.links.from.as_ref());
        let written = destination(self.model.source(), start, from, links);
        let changing = written.is_some();
        let (words, heading) = written.unwrap_or_else(|| (chosen.shown.clone(), None));
        self.picker
            .refused
            .take_if(|refused| refused == LINK_SELECTION);
        let stage = Stage::Selection {
            shown: chosen.shown,
            selected: chosen.selected,
            changing,
        };
        self.links_open(stage, chosen.range, context, cx);
        if let Some(open) = &mut self.picker.open {
            open.heading = heading;
            if let Some(list) = &open.list {
                list.set_words(&words, cx);
            }
        }
    }

    fn links_open(
        &mut self,
        stage: Stage,
        range: Range<usize>,
        context: LinkContext,
        cx: &mut Context<Self>,
    ) {
        let Some(links) = self.picker.source.clone() else {
            return;
        };
        if matches!(stage, Stage::Command(_) | Stage::Npc(_)) {
            self.picker.hidden_npc = None;
        }
        let model = &self.model;
        let range = model.stamp(model.byte(range.start)..model.byte(range.end));
        let mode = match &stage {
            Stage::Types { .. } => Mode::Types,
            Stage::Create { definition, .. } => Mode::Create(definition),
            Stage::Command(block) => Mode::Commands(*block),
            Stage::Link | Stage::Selection { .. } | Stage::Npc(_) => Mode::Notes,
        };
        let selection = matches!(stage, Stage::Selection { .. });
        let view = cx.new(|_| LinkView {
            links: links.clone(),
            mode,
            local: selection.then(|| anchors(self.model.source())),
            subject: String::new(),
            found: Cell::new((0, 0)),
        });
        let picker = Picker {
            editor: cx.weak_entity(),
            focus: cx.focus_handle(),
        };
        let list = (!matches!(stage, Stage::Npc(_)))
            .then(|| links_list(mode, view.clone(), picker.clone(), cx));
        let mut restored = None;
        if let (
            Some(list),
            Stage::Create {
                definition, task, ..
            },
        ) = (&list, &stage)
            && let Some(name) = links.entry_name(definition.kind(), task)
        {
            list.set_words(&name.words, cx);
            restored = Some(name.place);
        }
        let old = self.picker.open.as_ref().map(|open| &open.stage);
        let repair = matches!(old, Some(Stage::Selection { changing: true, .. }));
        let naming = matches!(stage, Stage::Create { .. } | Stage::Types { .. });
        let place = naming.then(|| {
            let place = restored.unwrap_or_else(|| links.proposed_place(repair, cx));
            Rc::new(Cell::new(place))
        });
        self.picker.end();
        self.picker.open = Some(Open {
            stage,
            place,
            heading: None,
            range,
            context,
            view,
            list,
            error: None,
            focus_field: naming || selection,
            picker,
        });
        self.links_check(cx);
        cx.notify();
    }

    fn links_restage(&mut self, stage: Stage, range: Range<usize>, cx: &mut Context<Self>) {
        if let Some(open) = &self.picker.open {
            let (heading, context) = (open.heading.clone(), open.context);
            self.links_open(stage, range, context, cx);
            if let Some(open) = &mut self.picker.open {
                open.heading = heading;
            }
        }
    }

    pub(super) fn links_close(&mut self, cx: &mut Context<Self>) {
        if self.picker.end() {
            cx.notify();
        }
    }

    /// Closes the picker when its words or its place are gone, else gives it the typed words.
    pub(super) fn links_check(&mut self, cx: &mut Context<Self>) {
        let model = &self.model;
        if self.picker.just_written(model).is_none() {
            self.picker.just_written = None;
        }
        let selected = model.selection().map(|now| now.range());
        if selected.as_ref().is_none_or(Range::is_empty) {
            self.picker
                .refused
                .take_if(|refused| refused == LINK_SELECTION);
        }
        let Some((open, links)) = self.picker.open.as_mut().zip(self.picker.source.as_ref()) else {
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
            return self.links_close(cx);
        };
        open.range = model.stamp(range.clone());
        if let Stage::Link | Stage::Command(_) = open.stage
            && let Some(list) = &open.list
        {
            if list.words(cx) != typed {
                open.error = None;
                list.set_words(typed, cx);
            }
            open.view.update(cx, |view, _| {
                if matches!(open.stage, Stage::Command(_)) {
                    view.subject = command_owner(&model.source()[..range.end.get()]);
                } else if typed.starts_with('#') && view.local.is_none() {
                    view.local = Some(anchors(model.source()));
                }
            });
        }
        if matches!(open.stage, Stage::Link | Stage::Selection { .. }) && !links.prepared() {
            let links = links.clone();
            cx.defer(move |cx| links.prepare(cx));
        }
    }

    fn links_pick(
        &mut self,
        pick: Pick<LinkKey>,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (range, links) = (self.links_range(), self.picker.source.clone());
        let (Some(range), Some(links), Some(open)) = (range, links, &mut self.picker.open) else {
            return self.links_close(cx);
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
        let alias = |key: &NoteKey| {
            let at = links.place(key)?;
            links.name_match(at, &query.name.to_lowercase())
        };
        let shown = match (&open.stage, &pick) {
            (Stage::Selection { shown, .. }, _) if !shown.is_empty() => Some(shown.clone()),
            (Stage::Link, _) if words.contains('|') => {
                let label = splat::content::links::Inside::of(words).label;
                label.map(str::to_owned)
            }
            (Stage::Link, Pick::Row(LinkKey::Note(key) | LinkKey::Section(Some(key), _))) => {
                (alias(key) == Some((0, true))).then(|| query.name.to_owned())
            }
            _ => None,
        };
        let place = open.place.as_ref().and_then(|place| place.get());
        match pick {
            Pick::Row(LinkKey::ChooseType) => {
                let title = query.name.to_owned();
                self.links_restage(Stage::Types { shown }, range, cx);
                if let Some(open) = &self.picker.open {
                    open.view.update(cx, |view, _| view.subject = title);
                }
            }
            Pick::Row(LinkKey::Type(kind)) => {
                if let Stage::Types { shown } = &open.stage {
                    let made = Made::Entry {
                        kind,
                        name: open.view.read(cx).subject.trim().to_owned(),
                        shown: shown.clone(),
                        place,
                        summary: String::new(),
                    };
                    self.links_make(made, window, cx);
                }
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
                self.links_write(link, window, cx);
            }
            Pick::Row(LinkKey::Section(Some(key), anchor)) => {
                let link = links.section_link(&key, &anchor, shown.as_deref(), context);
                self.links_write(link, window, cx);
            }
            Pick::Row(LinkKey::Section(None, anchor)) => {
                let base = shown.map_or("[[]]".to_owned(), |label| format!("[[|{label}]]"));
                self.links_write(with_section(&base, &anchor, context), window, cx);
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
                        place,
                        summary: summary.clone(),
                    },
                    _ => Made::Note {
                        name: query.name.to_owned(),
                        shown,
                    },
                };
                self.links_make(made, window, cx);
            }
            Pick::Row(LinkKey::Command(command)) => {
                self.run_command(command, range, &links, window, cx);
            }
            Pick::Clear => {}
        }
    }

    fn run_command(
        &mut self,
        command: Command,
        range: Range<usize>,
        links: &NoteLinks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::Create(definition) => {
                let stage = Stage::Create {
                    definition,
                    summary: String::new(),
                    task: command_owner(&self.model.source()[..range.end]),
                };
                self.links_restage(stage, range, cx);
            }
            Command::Link => {
                if let Some((written, _)) = self.links_replace("[[", window, cx) {
                    self.links_restage(Stage::Link, written.range, cx);
                }
            }
            Command::GenerateNpc => {
                let Some((written, _)) = self.links_replace("", window, cx) else {
                    return;
                };
                let card = links.held_npc().map_or_else(
                    || {
                        let tables = links.npc_tables()?;
                        let card = NpcCard::new(splat_content_ui::npc_generator::roll(&tables)?);
                        links.npc_action(NpcAction::Rolled(card.clone()));
                        Ok(card)
                    },
                    Ok,
                );
                self.links_restage(Stage::Npc(card), written.range, cx);
            }
            Command::Image => {
                self.links_close(cx);
                if let Some(files) = crate::hermetic::pick_images() {
                    let (before, then) = ("", "");
                    let place = InsertPlace {
                        range,
                        before,
                        then,
                    };
                    let images = files.into_iter().map(NewImage::File).collect();
                    self.attach_at(place, images, window, cx);
                }
                self.keyboard_to_note(window, cx);
            }
            Command::Table(size) => {
                let edit = self.dm(window, cx, |model, _, _| {
                    let typed = model.source().get(range.clone())?.strip_prefix('/')?;
                    let same = table_command(typed) == Some(command);
                    size.ok()
                        .filter(|_| same)
                        .and_then(|size| model.create_table(range, size))
                });
                if self.edited(edit) {
                    self.flush(window, cx);
                    self.keyboard_to_note(window, cx);
                }
                self.links_close(cx);
            }
        }
    }

    fn links_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.picker.open {
            open.error = Some(error);
        }
        cx.notify();
    }

    /// Writes the link first, then makes the note: a failed make takes the link out again.
    fn links_make(&mut self, made: Made, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(links), Some(open)) = (self.picker.source.clone(), self.picker.open.clone())
        else {
            return;
        };
        let Some(range) = self.links_range() else {
            return self.links_close(cx);
        };
        let planned = links.plan(made, open.context, cx).and_then(|mut new| {
            if let Some(heading) = &open.heading {
                new.link = with_section(&new.link, heading, open.context)?;
            }
            Ok(new)
        });
        let mut new = match planned {
            Ok(new) => new,
            Err(error) => return self.links_error(error, cx),
        };
        let source = self.model.source();
        let repairs = matches!(
            open.stage,
            Stage::Selection { changing: true, .. } | Stage::Types { .. }
        );
        if repairs
            && let Made::Note { name, .. } | Made::Entry { name, .. } = &new.made
            && name.contains('/')
            && destination(source, range.start, self.links.from.as_ref(), &links)
                == Some((name.clone(), open.heading.clone()))
        {
            // The link already names the file that is made now: its words stay.
            new.link = slice(source, range.clone()).to_owned();
        }
        if let Stage::Create { summary, .. } = &open.stage
            && !summary.is_empty()
        {
            new.link = format!("{summary} {}", new.link);
        }
        let saved = match &open.stage {
            Stage::Npc(Ok(card)) => Some(card.id),
            _ => None,
        };
        if saved.is_some()
            && open.context == LinkContext::Prose
            && range.is_empty()
            && space_before_link(source, range.start)
        {
            new.link.insert(0, ' ');
        }
        let Some((written, before)) = self.links_replace(&new.link, window, cx) else {
            return;
        };
        match links.make(&new, cx) {
            Ok(file) => {
                if let Stage::Create {
                    definition, task, ..
                } = &open.stage
                {
                    links.set_entry_name(definition.kind(), task, "", None);
                }
                if let Some(id) = saved {
                    links.npc_action(NpcAction::Saved(id));
                }
                self.remember_link(written.range.end);
                self.picker.add(file, open.heading, written);
                self.links_close(cx);
            }
            Err(error) => {
                let (start, words) = (written.range.start, written.replaced);
                let undo = LinkEdit::Cancel(before);
                let back = self.write_exact(written.range, &words, undo, window, cx);
                let range = start..start + words.len();
                let model = &self.model;
                if back.is_none() || model.source().get(range.clone()) != Some(words.as_str()) {
                    return self.links_close(cx);
                }
                let range = model.stamp(model.byte(range.start)..model.byte(range.end));
                if let Some(open) = &mut self.picker.open {
                    open.range = range;
                    open.focus_field = true;
                }
                self.links_error(error, cx);
            }
        }
    }

    fn links_range(&self) -> Option<Range<usize>> {
        let range = self.model.read(&self.picker.open.as_ref()?.range)?;
        Some(range.start.get()..range.end.get())
    }

    fn links_write(
        &mut self,
        link: Result<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match link {
            Ok(link) => {
                if let Some((written, _)) = self.links_replace(&link, window, cx) {
                    self.remember_link(written.range.end);
                }
                self.links_close(cx);
            }
            Err(why) => self.links_error(why, cx),
        }
    }

    fn remember_link(&mut self, end: usize) {
        self.picker.just_written = Some(self.model.stamp(self.model.byte(end)));
    }

    /// Writes over the picker's words. It also gives the selection before the write.
    fn links_replace(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Written, Selection)> {
        self.dm(window, cx, |_, _, _| ());
        let written = self.links_range().and_then(|range| {
            let (start, model) = (range.start, &self.model);
            let replaced = slice(model.source(), range.clone()).to_owned();
            let before = model.selection().unwrap_or_else(|| model.caret(start));
            let base = self.write_exact(range, text, LinkEdit::Insert, window, cx)?;
            let written = Written {
                base,
                range: start..start + text.len(),
                link: text.to_owned(),
                replaced,
            };
            Some((written, before))
        });
        self.keyboard_to_note(window, cx);
        if written.is_none() {
            self.links_close(cx);
        }
        written
    }

    pub(super) fn write_exact(
        &mut self,
        range: Range<usize>,
        text: &str,
        action: LinkEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<BodyRevision> {
        let edit = self.dm(window, cx, |model, _, _| model.pick(range, text, action))?;
        self.edited(Some(edit));
        self.flush(window, cx).then_some(self.cache).flatten()
    }

    /// Writes a link to a note over the selected words, or at the caret.
    pub(super) fn insert_link(
        &mut self,
        key: &NoteKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.dm(window, cx, |_, _, _| ());
        let model = &self.model;
        let chosen = chosen(model);
        let shown = chosen.as_ref().map(|chosen| chosen.shown.clone());
        let place = if let Some(Chosen { range, .. }) = chosen {
            let (before, then) = ("", "");
            InsertPlace {
                range,
                before,
                then,
            }
        } else if model.selection().is_some_and(|now| !now.range().is_empty()) {
            return Err(LINK_SELECTION.to_owned());
        } else {
            let mut place = model.insert_place();
            let inline = place.before.is_empty() && place.then.is_empty();
            if inline && space_before_link(model.source(), place.range.start) {
                place.before = " ";
            }
            place
        };
        self.insert_with(place, window, cx, |links, context| {
            links.link(key, shown.as_deref(), context)
        })
    }

    /// Writes the link to an entry that the DM dropped on the note.
    pub(super) fn drop_entry(
        &mut self,
        entry: &crate::lookup::EntryFile,
        place: InsertPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.insert_with(place, window, cx, |links, context| {
            links.entry_link(entry, None, context)
        });
        if written.is_ok() {
            self.keyboard_to_note(window, cx);
        }
        self.picker.refused = written.err();
        cx.notify();
    }

    fn insert_with(
        &mut self,
        place: InsertPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
        write: impl FnOnce(&NoteLinks, LinkContext) -> Result<NoteLink, String>,
    ) -> Result<(), String> {
        let links = self.picker.source.as_ref();
        let links = links.ok_or("The campaign’s notes are still loading.")?;
        let context = self.model.link_context_for(&place.range);
        let context =
            context.ok_or("No link can go here: it is code, a comment or the front matter.")?;
        let link = write(links, context)?;
        let written = format!("{}{}{}", place.before, link.text(), place.then);
        let end = place.range.start + written.len();
        self.write_exact(place.range, &written, LinkEdit::Insert, window, cx)
            .ok_or("The note changed as the link went in, so nothing was written.")?;
        if place.then.is_empty() {
            self.remember_link(end);
        }
        Ok(())
    }

    pub(super) fn attach(
        &mut self,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dm(window, cx, |_, _, _| ());
        self.attach_at(self.model.insert_place(), images, window, cx);
    }

    pub(super) fn attach_at(
        &mut self,
        place: InsertPlace,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker.refused = self.attach_all(place, images, window, cx).err();
        cx.notify();
    }

    /// Saves the images and embeds them in one edit. `Err`: what was left out, and why.
    fn attach_all(
        &mut self,
        place: InsertPlace,
        images: Vec<NewImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let links = self.picker.source.clone();
        let links = links.ok_or("The campaign is still loading. Try again in a moment.")?;
        let file = self.file.clone();
        let file = file.ok_or("Images go into a note’s file, and this text has none.")?;
        let model = &self.model;
        model
            .link_context_for(&place.range)
            .ok_or("No image can go here: it is code, a comment or the front matter.")?;
        let joiner = model.joiner(place.range.start);
        let mut replaced = model.source()[place.range.clone()].to_owned();
        let total = images.len();
        let (mut attached, mut skipped) = (Vec::new(), Vec::new());
        for image in images {
            let name = match &image {
                NewImage::File(path) => path.file_name(),
                NewImage::Pasted { .. } => None,
            };
            let name = name.map(|name| name.to_string_lossy().into_owned());
            match links.attach(&file, image, cx) {
                Ok(done) => attached.push(done),
                Err(why) => skipped.push((name, why)),
            }
        }
        let refused = left_out(attached.len(), total, skipped);
        if attached.is_empty() {
            return refused;
        }
        let mut written = place.before.to_owned();
        let mut starts = Vec::new();
        for done in &attached {
            starts.push(if starts.is_empty() { 0 } else { written.len() });
            if starts.len() > 1 {
                written.push_str(&joiner);
            }
            written.push_str(&done.embed);
        }
        written.push_str(place.then);
        starts.push(written.len());
        let at = place.range.start;
        let base = self.write_exact(place.range, &written, LinkEdit::Insert, window, cx);
        let Some(base) = base else {
            let made = attached.into_iter().filter_map(|done| done.made);
            let kept = made.filter_map(|made| Some((made.unmake)(cx).err()?.reason()));
            let mut why = vec!["The note changed as the images went in, so no embed was added."];
            let kept: Vec<_> = kept.collect();
            why.extend(kept.iter().map(String::as_str));
            return Err(why.join(" "));
        };
        for (done, span) in attached.into_iter().zip(starts.windows(2)) {
            let replaced = std::mem::take(&mut replaced);
            if let Some(file) = done.made {
                let embed = Written {
                    base,
                    range: at + span[0]..at + span[1],
                    link: written[span[0]..span[1]].to_owned(),
                    replaced,
                };
                self.picker.add(file, None, embed);
            }
        }
        refused
    }

    pub(super) fn save_npc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links_check(cx);
        if let Some(Stage::Npc(Ok(card))) = self.picker.open.as_ref().map(|open| &open.stage) {
            let npc = card.draft.borrow().current().clone();
            self.links_make(Made::Npc(npc), window, cx);
        }
    }

    pub(super) fn discard_npc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Stage::Npc(Ok(card))) = self.picker.open.as_ref().map(|open| &open.stage)
            && let Some(links) = &self.picker.source
        {
            links.npc_action(NpcAction::Discard(card.id));
        }
        self.links_dismiss(window, cx);
    }

    pub(super) fn change_npc(
        &mut self,
        change: impl FnOnce(&mut OpenCard<Generated>) -> Result<(), String>,
    ) {
        if let Some(open) = &mut self.picker.open
            && let Stage::Npc(Ok(card)) = &open.stage
        {
            open.error = change(&mut card.draft.borrow_mut()).err();
        }
    }

    /// Opens a held NPC at the caret.
    pub(super) fn resume_npc(
        &mut self,
        card: NpcCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.dm(window, cx, |model, _, _| {
            model.open();
            let at = model.selection()?.head.get();
            Some((at..at, model.link_context_for(&(at..at))?))
        });
        self.keyboard_to_note(window, cx);
        if let Some((range, context)) = place {
            self.links_open(Stage::Npc(Ok(card)), range, context, cx);
        }
        cx.notify();
    }

    pub(super) fn links_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links_close(cx);
        self.keyboard_to_note(window, cx);
    }
}

/// One sentence for each image that was not added.
fn left_out(
    added: usize,
    total: usize,
    skipped: Vec<(Option<String>, String)>,
) -> Result<(), String> {
    use crate::world::attach::SHOWN_FORMATS;
    if total == 1 || skipped.is_empty() {
        return skipped
            .into_iter()
            .next()
            .map_or(Ok(()), |(_, why)| Err(why));
    }
    let mut words = format!("Added {added} of {total} images.");
    for (name, why) in skipped {
        let why = why.replace(", so nothing was added.", ".");
        let why = match why.strip_prefix(SHOWN_FORMATS) {
            Some(rest) if words.contains(SHOWN_FORMATS) => rest.trim_start(),
            _ => &why,
        };
        words.push(' ');
        if let Some(name) = name.filter(|name| !why.contains(name.as_str())) {
            words.push_str(&format!("“{name}” — "));
        }
        words.push_str(why);
    }
    Err(words)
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
            picker.update(window, cx, |state, window, cx| {
                state.links_pick(pick, &words, window, cx);
            });
        });
    };
    let types = act.clone();
    let list = Hosted::with_search_words(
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
        Mode::Notes => list.create_alternate("Create by type…", move |_, words, window, cx| {
            types(Pick::Row(LinkKey::ChooseType), words, window, cx);
        }),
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
    let Some(list) = open.list else {
        let card = enter && matches!(open.stage, Stage::Npc(Ok(_)));
        if card {
            state.update(cx, |state, cx| state.save_npc(window, cx));
        }
        return card;
    };
    let stroke = gpui::Keystroke::parse(stroke).expect("a key");
    // Enter with rows and none chosen writes no new line into the typed words.
    let held = |cx: &mut App| !list.words(cx).trim().is_empty() && list.count(cx) > 0;
    list.key(&stroke, window, cx) || (enter && held(cx))
}

fn open_picker(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) -> Option<Open> {
    let open = state.read(cx).picker.open.clone()?;
    let composing = state.update(cx, |state, cx| state.composing(window, cx));
    (!composing).then_some(open)
}

/// Tab goes from the note into the NPC card.
pub(super) fn tab_in(
    state: &Entity<NoteState>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let open = open_picker(state, window, cx);
    let card = open.filter(|open| matches!(open.stage, Stage::Npc(Ok(_))));
    card.is_some_and(|open| crate::gui::kit::menu::step_in(&open.picker.focus, forward, window, cx))
}

pub(super) fn escape(state: &Entity<NoteState>, window: &mut Window, cx: &mut App) -> bool {
    let open = open_picker(state, window, cx).is_some();
    if open {
        state.update(cx, |state, cx| state.links_close(cx));
    }
    open
}
