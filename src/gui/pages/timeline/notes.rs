//! The notes of an open event, in the Timeline and in a session's plan.
use crate::design::{memo::Revision, text_draft::DraftId};
use crate::gui::{SplatRoot, kit, links};
use crate::timeline::{Book, page::DetailReveal};
use crate::world::UnmakeError;
use gpui::{App, Context, Div, ElementId, ParentElement, WeakEntity, Window, div};
use splat_content_ui::note_draft::NoteBody;
use splat_content_ui::note_editor::history::BodyRevision;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct State {
    open: Option<Draft>,
    /// Closed notes whose link and spelling results still have an Undo.
    kept: Vec<Draft>,
}

#[cfg(test)]
impl State {
    pub(super) fn editor(&self) -> &kit::NoteHandle {
        &self.open.as_ref().unwrap().handle
    }
}

struct Draft {
    /// The Timeline and the event in it: a copy of a campaign has the same events.
    file: Option<PathBuf>,
    event: String,
    view: ElementId,
    handle: kit::NoteHandle,
    body: NoteBody,
    revision: Revision,
}

impl Draft {
    fn is_of(&self, book: &Book, event: &str) -> bool {
        self.event == event && self.file.as_deref() == book.path()
    }

    fn follow(&mut self, book: &Book, words: &str) {
        if self.revision != book.revision() {
            if !self.body.same_words(words) {
                self.body.loaded(words);
            }
            self.revision = book.revision();
        }
    }
}

fn words_of<'a>(book: &'a Book, id: &str) -> Option<&'a str> {
    Some(&book.events()[book.position(id)?].notes)
}

/// Check that the event's words are in the file, before a file that they link to goes.
pub(crate) fn check_host(
    root: &SplatRoot,
    id: &str,
    base: BodyRevision,
) -> Result<(), UnmakeError> {
    let book = &root.app.timeline;
    let open = root.pages.timeline.notes.open.as_ref();
    let current = open.is_some_and(|draft| {
        draft.is_of(book, id)
            && draft.body.revision() == base
            && words_of(book, id).is_some_and(|words| draft.body.same_words(words))
    });
    let ended = |words: &str| Err(UnmakeError::Ended(words.to_owned()));
    if book.not_saved() {
        return ended(
            "Timeline.md could not be saved. The linked file stays. Check the Timeline first.",
        );
    }
    if !current || !book.file_unchanged().map_err(UnmakeError::Retry)? {
        return ended(
            "Splat could not verify this event in Timeline.md. The file stays. Check the event before removing it.",
        );
    }
    Ok(())
}

fn change<T>(
    root: &WeakEntity<SplatRoot>,
    owner: DraftId,
    cx: &mut App,
    update: impl FnOnce(&mut NoteBody) -> Option<T>,
) -> Option<T> {
    let change = |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
        let book = &mut root.app.timeline;
        let draft = root.pages.timeline.notes.open.as_mut()?;
        if draft.body.key().draft() != owner || !draft.is_of(book, &draft.event) {
            return None;
        }
        draft.follow(book, words_of(book, &draft.event)?);
        let before = draft.body.snapshot();
        let result = update(&mut draft.body)?;
        let after = draft.body.as_str();
        if !book.replace_text(&draft.event, |event| &mut event.notes, &before.words, after) {
            return None;
        }
        draft.revision = book.revision();
        cx.notify();
        Some(result)
    };
    root.update(cx, change).ok().flatten()
}

pub(crate) fn field(
    root: &mut SplatRoot,
    id: &str,
    key: ElementId,
    rows: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let book = &root.app.timeline;
    let Some(words) = words_of(book, id) else {
        return div();
    };
    let state = &mut root.pages.timeline.notes;
    if let Some(old) = state.open.take_if(|old| !old.is_of(book, id))
        && old.handle.has_results(window, cx)
    {
        state.kept.push(old);
    }
    let kept = state.kept.iter().position(|old| old.is_of(book, id));
    let kept = kept.map(|at| state.kept.remove(at));
    let draft = state.open.get_or_insert_with(|| {
        kept.unwrap_or_else(|| Draft {
            file: book.path().map(Into::into),
            event: id.to_owned(),
            view: key.clone(),
            handle: kit::NoteHandle::new("", window, cx),
            body: NoteBody::new(words),
            revision: book.revision(),
        })
    });
    if draft.view != key {
        if !draft.handle.has_results(window, cx) {
            draft.handle = kit::NoteHandle::new("", window, cx);
        }
        draft.view = key.clone();
    }
    let handle = draft.handle.clone();
    draft.follow(book, words);
    let now = draft.body.snapshot();
    let owner = draft.body.key().draft();
    let on_page = root.app.page == crate::Page::Timeline;
    let mut show = false;
    if on_page
        && let Some((_, DetailReveal::Notes(at))) = root.app.timeline_page.reveal_detail
        && let Some(rest) = words.get(at..)
    {
        root.app.timeline_page.reveal_detail = None;
        handle.follow(&now, window, cx);
        let end = at + rest.lines().next().unwrap_or_default().len();
        handle.show_passage(at..end, window, cx);
        show = true;
    }
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let note_links = links::note_links(root, cx, links::Host::Event(id.to_owned()));
    let from = document(root);
    let mut editor = kit::NoteEditor::new(key, now, note_links)
        .handle(&handle)
        .name("Notes on this event")
        .rows(rows)
        .document(from.clone())
        .on_note_link(crate::gui::pages::sessions::note::follow_link(from, cx))
        .on_edit(move |edit, base, _, cx| {
            change(&on_edit, owner, cx, |body| {
                Some(kit::EditAnswer {
                    applied: Some(body.edit(base, edit)),
                    now: body.snapshot(),
                })
            })
        })
        .on_step(move |back, _, cx| {
            change(&on_step, owner, cx, |body| {
                body.step(back).then(|| body.snapshot())
            })
        });
    if on_page {
        editor = editor.separate_results();
    }
    if let Some(path) = root.app.timeline.path() {
        editor = editor.file(path);
    }
    let field = kit::field("Notes", None, None, editor);
    match show {
        true => field.child(kit::reveal::reveal(kit::reveal::Align::Least)),
        false => field,
    }
}

/// The file of the events. A relative link in the notes of an event leads from its folder.
pub(super) fn document(root: &SplatRoot) -> Option<crate::lookup::NoteFile> {
    let path = root.app.timeline.path()?;
    crate::gui::pages::sessions::note::document(&root.app.campaigns, path)
}

pub(super) fn footer(
    root: &SplatRoot,
    id: &str,
    window: &Window,
    cx: &App,
) -> Vec<gpui::AnyElement> {
    let open = root.pages.timeline.notes.open.as_ref();
    let Some(draft) = open.filter(|draft| draft.is_of(&root.app.timeline, id)) else {
        return Vec::new();
    };
    let (links, spelling) = draft.handle.result_lines(&draft.view, window, cx);
    links.into_iter().chain(spelling).collect()
}
