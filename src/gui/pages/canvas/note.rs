//! The words of a card: a preview, or World's own draft in the editor.
use crate::gui::pages::world::{self, reader};
use crate::gui::theme::{self, TypeFace as _};
use crate::gui::{SplatRoot, kit, links};
use crate::lookup::{Item, NoteFile, card::Destination};
use crate::world::texts::{Place, TextState, TextView};
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::FluentBuilder as _,
};
use uuid::Uuid;

pub(super) fn type_name(item: &Item) -> Option<String> {
    let kind = crate::world::world_type(&item.entry);
    (!item.is_world_note() && !kind.is_none()).then(|| crate::world::type_label(&kind))
}

pub(super) fn card_type(root: &SplatRoot, id: &str) -> Option<String> {
    let index = root.app.lookup.index()?;
    type_name(&index.items[super::resolved(root, id)?])
}

/// The words of a note, with edits that are not saved yet.
pub(super) fn card_words<'a>(item: &'a Item, held: Option<&'a TextView>) -> &'a str {
    held.map_or_else(
        || crate::world::edit::editor_body(&item.entry.body, &item.entry.name),
        |view| &view.words,
    )
}

pub(super) enum State {
    /// A press chose this byte. Enter goes back to the card's own caret.
    Existing(Option<usize>),
    New,
    Open(Editor),
}

pub(super) struct Editor {
    campaign: Uuid,
    card: String,
    file: NoteFile,
    handle: kit::NoteHandle,
}

pub(super) fn save_key(root: &SplatRoot, window: &Window, cx: &App) -> bool {
    let super::Mode::Editing(State::Open(editor)) = &root.pages.canvas.mode else {
        return false;
    };
    let here = root.app.campaigns.active_id() == Some(editor.campaign)
        && super::selected(root) == Some(&editor.card)
        && editor.handle.focused(window, cx);
    if here {
        let texts = root.app.world_notes.texts();
        texts.save_now(editor.campaign, editor.file.id());
    }
    here
}

fn preview(
    item: &Item,
    held: Option<&TextView>,
    (width, height): (Pixels, Pixels),
    hits: &mut kit::markdown::CardHits,
    window: &mut Window,
) -> AnyElement {
    let words = card_words(item, held);
    let fault = held.is_some_and(|view| view.state != TextState::Writing);
    let above = if fault {
        theme::Type::Small.line_px() + theme::XS
    } else {
        Pixels::ZERO
    };
    let text = match words {
        "" => kit::secondary_text("Write here").into_any_element(),
        words => kit::markdown::card(words, width, height - above, hits, window),
    };
    if !fault {
        return text;
    }
    let warning = kit::secondary_text("Check the unsaved draft.");
    kit::v_flex()
        .gap(theme::XS)
        .child(warning)
        .child(text)
        .into_any_element()
}

/// Why the words of the open editor are not in their file.
fn warning(
    campaign: Uuid,
    file: &NoteFile,
    view: &TextView,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let (tone, words) = match &view.state {
        TextState::Conflict { .. } => {
            let (id, path) = (file.id(), file.path().to_owned());
            let to = Destination::Object {
                id,
                path,
                heading: None,
            };
            let open = kit::clicked(cx, move |root| {
                if root.app.campaigns.active_id() == Some(campaign) {
                    root.app.lookup.open_destination(&to);
                }
            });
            let link = kit::Link::new("canvas-conflict", "Choose in Lookup").on_click(open);
            let words = kit::secondary_text("File changed. Editing a local draft.");
            let column = kit::v_flex().items_start().child(words).child(link);
            return Some(column.into_any_element());
        }
        TextState::Missing => (
            kit::Tone::Warning,
            "The file is missing. Your draft is safe.".to_owned(),
        ),
        TextState::Failed(words) => (kit::Tone::Error, words.clone()),
        TextState::Writing => (kit::Tone::Warning, view.read_only?.to_owned()),
    };
    Some(kit::Message::new(tone, words).small().into_any_element())
}

pub(super) fn render(
    root: &mut SplatRoot,
    card: &str,
    at: usize,
    room: (Pixels, Pixels),
    hits: &mut kit::markdown::CardHits,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some((campaign, index)) = world::world(root) else {
        return div().into_any_element();
    };
    let item = &index.items[at];
    let file = NoteFile::of(&item.entry);
    let texts = root.app.world_notes.texts();
    if !super::editing(root, card) {
        let held = texts.held_view(&campaign, &file);
        return preview(item, held.as_ref(), room, hits, window);
    }
    if !crate::world::edit::editable_text(item, &index) {
        return kit::secondary_text("Open World to check this note.").into_any_element();
    }
    let view = match texts.view(&campaign, item, Place::World) {
        Ok(view) => view,
        Err(why) => {
            return kit::Message::new(kit::Tone::Error, why)
                .small()
                .into_any_element();
        }
    };
    let (campaign, id) = (campaign.id, file.id());
    let warning = warning(campaign, &file, &view, cx);
    let handle = editor(root, campaign, card, item, &index, &view, window, cx);
    if handle.focused(window, cx) {
        root.app.world_notes.texts().writing(campaign, id);
    }
    // The last edit on a blur belongs to this note, even when another card has the keyboard.
    let (write, step) = (cx.weak_entity(), cx.weak_entity());
    let editor = kit::NoteEditor::new(
        ElementId::Name(format!("canvas-body-{card}-{id}").into()),
        view.snapshot,
        links::note_links(root, cx, links::Host::World(id)),
    )
    .resume_task(reader::resume_task(id, cx))
    .name("Canvas note text")
    .handle(&handle)
    .fill()
    .document(file.clone())
    .file(std::path::Path::new(file.path()))
    .entry(item.entry.name.clone())
    .when(!item.is_world_note(), |editor| {
        editor.managed(crate::world::texts::managed_block)
    })
    .on_note_link(crate::gui::pages::sessions::note::follow_link(
        Some(file),
        cx,
    ))
    .on_edit(move |edit, base, _, cx| {
        let write = write.update(cx, |root, cx| {
            reader::text_edited(root, campaign, id, Place::World, base, edit, cx)
        });
        write.ok().flatten()
    })
    .on_step(move |back, _, cx| {
        let step = step.update(cx, |root, cx| {
            reader::text_stepped(root, campaign, id, Place::World, back, cx)
        });
        step.ok().flatten()
    });
    let keys = cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            window.focus(&root.focus, cx);
            super::cancel(root);
            cx.stop_propagation();
            cx.notify();
        }
    });
    kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .on_key_down(keys)
        .child(div().flex_1().min_h_0().child(editor))
        .children(warning)
        .into_any_element()
}

/// The open editor, or a new one with its caret where the DM asked for it.
#[allow(
    clippy::too_many_arguments,
    reason = "the window and context of a draw"
)]
fn editor(
    root: &mut SplatRoot,
    campaign: Uuid,
    card: &str,
    item: &Item,
    index: &crate::lookup::ContentIndex,
    view: &TextView,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::NoteHandle {
    let file = NoteFile::of(&item.entry);
    let state = &mut root.pages.canvas;
    let opened = state.tab().map(|tab| tab.opened);
    let (super::Mode::Editing(editing), Some(opened)) = (&mut state.mode, opened) else {
        unreachable!("only an open canvas has an editor");
    };
    if let State::Open(open) = editing
        && (open.campaign, open.card.as_str(), &open.file) == (campaign, card, &file)
    {
        return open.handle.clone();
    }
    let key = (opened, card.to_owned(), file.id());
    let handle = state.active.editors.open(key, &view.snapshot, window, cx);
    handle.follow(&view.snapshot, window, cx);
    if let State::Existing(Some(at)) = *editing {
        let at = view.words.floor_char_boundary(at.min(view.words.len()));
        handle.set_caret(at, window, cx);
    }
    // A new note waits for the index. The DM can write somewhere else by then.
    let new = matches!(editing, State::New);
    if !new || root.focus.is_focused(window) {
        handle.focus(window, cx);
    }
    if new && !view.words.is_empty() {
        let kind = crate::world::world_type(&item.entry);
        let summary = kind == crate::world::WorldType::NPC
            && view.words.starts_with("## ")
            && !crate::world::uses_template(index, &kind);
        let line = if summary {
            reader::SUMMARY_LINE
        } else {
            let empty = crate::sessions::empty_sections(&view.snapshot.headings());
            let next = empty.first().map_or(view.words.len(), |prompt| prompt.end);
            crate::sessions::fresh_line_at(&view.words, next)
        };
        handle.open_line(line, window, cx);
    }
    let card = card.to_owned();
    *editing = State::Open(Editor {
        campaign,
        card,
        file,
        handle: handle.clone(),
    });
    handle
}
