//! One open event's note editor, shared by Timeline and the session plan.
//! The book saves the words. Keep closed editors only while they have results.
use crate::design::memo::Revision;
use crate::design::text_draft::DraftId;
use crate::gui::{SplatRoot, kit, links};
use crate::timeline::{Book, OfEvent};
use crate::world::UnmakeError;
use gpui::{App, Context, Div, ElementId, ParentElement, Pixels, WeakEntity, Window, div};
use splat_content_ui::note_draft::NoteBody;
use splat_content_ui::note_editor::history::BodyRevision;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct State {
    open: Option<(OfEvent, Draft)>,
    kept: HashMap<OfEvent, Draft>,
    /// The room the open event had above its results in the last layout.
    room: Option<Pixels>,
}

#[cfg(test)]
impl State {
    pub(super) fn editor(&self) -> &kit::NoteHandle {
        &self.open.as_ref().unwrap().1.handle
    }
}

struct Draft {
    view: ElementId,
    handle: kit::NoteHandle,
    body: NoteBody,
    revision: Revision,
}

impl Draft {
    fn follow(&mut self, book: &Book, words: &str) {
        if self.revision != book.revision() {
            if !self.body.same_words(words) {
                self.body.loaded(words);
            }
            self.revision = book.revision();
        }
    }
}

/// An event may have changed in the book since the last frame, or on disk since the last
/// poll. The link is only safe to take back if the editor, its draft and the event agree.
pub(crate) fn check_host(
    root: &SplatRoot,
    id: &str,
    base: BodyRevision,
) -> Result<(), UnmakeError> {
    let book = &root.app.timeline;
    let current = root
        .pages
        .timeline
        .notes
        .open
        .as_ref()
        .is_some_and(|(key, draft)| {
            key == &book.of_event(id)
                && draft.body.revision() == base
                && book
                    .position(id)
                    .is_some_and(|at| draft.body.same_words(&book.events()[at].notes))
        });
    if book.not_saved() {
        return Err(UnmakeError::Ended(
            "Timeline.md could not be saved. The linked file stays. Check the Timeline first."
                .to_owned(),
        ));
    }
    if !current || !book.check_event_on_disk(id).map_err(UnmakeError::Retry)? {
        return Err(UnmakeError::Ended("Splat could not verify this event in Timeline.md. The file stays. Check the event before removing it.".to_owned()));
    }
    Ok(())
}

/// Follow a reload before handling a key. A late callback cannot write into another event.
fn change<T>(
    root: &WeakEntity<SplatRoot>,
    owner: DraftId,
    cx: &mut App,
    update: impl FnOnce(&mut NoteBody) -> Option<T>,
) -> Option<T> {
    root.update(cx, |root, cx| {
        let book = &mut root.app.timeline;
        let (key, draft) = root.pages.timeline.notes.open.as_mut()?;
        if draft.body.key().draft() != owner || key.file != book.file() {
            return None;
        }
        let event = &book.events()[book.position(&key.id)?];
        draft.follow(book, &event.notes);
        let before = draft.body.snapshot();
        let result = update(&mut draft.body)?;
        if !book.replace_text(
            key,
            crate::timeline::EventText::Notes,
            &before.words,
            draft.body.as_str(),
        ) {
            return None;
        }
        draft.revision = book.revision();
        cx.notify();
        Some(result)
    })
    .ok()
    .flatten()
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
    let Some(at) = book.position(id) else {
        return div();
    };
    let words = &book.events()[at].notes;
    let room = root.pages.timeline.detail_room.get().1;
    let state = &mut root.pages.timeline.notes;
    let owner = book.of_event(id);
    let less_room = state.open.as_ref().is_some_and(|(old, _)| *old == owner)
        && state.room.is_some_and(|old| room < old);
    state.room = (root.app.page == crate::Page::Timeline).then_some(room);
    if let Some((old, draft)) = state.open.take_if(|(old, _)| *old != owner)
        && draft.handle.has_results(window, cx)
    {
        state.kept.insert(old, draft);
    }
    let (_, draft) = state.open.get_or_insert_with(|| {
        let draft = state.kept.remove(&owner).unwrap_or_else(|| Draft {
            view: key.clone(),
            handle: kit::NoteHandle::new("", window, cx),
            body: NoteBody::new(words),
            revision: book.revision(),
        });
        (owner, draft)
    });
    // Start the other view at rest unless the editor itself owns an Undo or message.
    if draft.view != key {
        if !draft.handle.has_results(window, cx) {
            draft.handle = kit::NoteHandle::new("", window, cx);
        }
        draft.view = key.clone();
    }
    let handle = draft.handle.clone();
    draft.follow(book, words);
    let now = draft.body.snapshot();
    let show = if root.app.page == crate::Page::Timeline
        && let Some((_, crate::timeline::page::DetailReveal::Notes(at))) =
            root.app.timeline_page.reveal_detail
        && let Some(rest) = words.get(at..)
    {
        root.app.timeline_page.reveal_detail = None;
        handle.follow(&now, window, cx);
        let end = at + rest.lines().next().unwrap_or_default().len();
        handle.show_passage(at..end, window, cx);
        true
    } else {
        false
    };
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let owner = draft.body.key().draft();
    let mut editor = kit::NoteEditor::new(
        key,
        now,
        links::note_links(root, cx, links::Host::Event(id.to_owned())),
    )
    .handle(&handle)
    .name("Notes on this event")
    .rows(rows)
    .on_note_link(crate::gui::pages::sessions::note::follow_link(None, cx))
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
            body.step(back)?;
            Some(body.snapshot())
        })
    });
    if root.app.page == crate::Page::Timeline {
        editor = editor.separate_results();
    }
    if let Some(path) = root.app.timeline.path() {
        editor = editor.file(path);
    }
    let field = kit::field("Notes", None, None, editor);
    // A new result or an expanded list of earlier additions can cover the
    // editor. Scroll the form once so the DM can see the link and its Undo.
    if show || (less_room && handle.has_results(window, cx)) {
        field.child(kit::reveal::reveal(kit::reveal::Align::Least))
    } else {
        field
    }
}

/// The event's own editor supplies the footer, including results created on the plan.
pub(super) fn footer(
    root: &SplatRoot,
    id: &str,
    window: &Window,
    cx: &App,
) -> Vec<gpui::AnyElement> {
    let Some((owner, draft)) = &root.pages.timeline.notes.open else {
        return Vec::new();
    };
    if owner != &root.app.timeline.of_event(id) {
        return Vec::new();
    }
    let (links, spelling) = draft.handle.result_lines(&draft.view, window, cx);
    links.into_iter().chain(spelling).collect()
}
