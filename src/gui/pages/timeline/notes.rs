//! One open event's note editor, shared by Timeline and the session plan.
//! The book saves the words. Keep closed editors only while they have results.
use crate::design::memo::Revision;
use crate::design::text_draft::DraftId;
use crate::gui::{SplatRoot, kit, links};
use crate::timeline::{Book, OfEvent};
use gpui::{App, Context, Div, ElementId, WeakEntity, Window, div};
use splat_content_ui::note_draft::NoteBody;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct State {
    open: Option<(OfEvent, Draft)>,
    kept: HashMap<OfEvent, Draft>,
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
        let result = update(&mut draft.body)?;
        book.edit_event(&key.id, |event| event.notes = draft.body.to_string());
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
    let state = &mut root.pages.timeline.notes;
    let owner = book.of_event(id);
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
    .on_note_link(crate::gui::pages::sessions::note::follow_link(cx))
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
    if let Some(path) = root.app.timeline.path() {
        editor = editor.file(path);
    }
    kit::field("Notes", None, None, editor)
}
