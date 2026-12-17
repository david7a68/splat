//! Cards borrow World's draft and its typing history. A preview reads the held
//! words without opening a draft or keeping an editor alive.
use crate::gui::pages::world::{self, reader};
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::{Item, NoteFile};
use crate::sessions;
use crate::world::texts::{Place, TextState};
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::FluentBuilder as _,
};
use uuid::Uuid;

/// Types belong to the World file, including when a DM changes one outside Splat.
pub(super) fn type_name(item: &Item) -> Option<String> {
    if item.is_world_note() {
        return None;
    }
    let kind = crate::world::world_type(&item.entry);
    (!kind.is_none()).then(|| crate::world::type_label(&kind))
}

pub(super) fn card_type(root: &SplatRoot, id: &str) -> Option<String> {
    let index = root.app.lookup.index()?;
    type_name(&index.items[super::resolved(root, id)?])
}

/// The full Markdown behind a preview, including edits still in the draft.
pub(super) fn card_words<'a>(
    item: &'a Item,
    held: Option<&'a crate::world::texts::TextView>,
) -> &'a str {
    match held {
        Some(view) => &view.words,
        None => crate::world::edit::editor_body(&item.entry.body, &item.entry.name),
    }
}

pub(super) enum State {
    /// A pointer chooses a byte. Enter resumes this card's own selection.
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

pub(crate) fn save_key(root: &SplatRoot, window: &Window, cx: &App) -> bool {
    if let super::Mode::Editing(State::Open(editor)) = &root.pages.canvas.mode
        && root.app.campaigns.active_id() == Some(editor.campaign)
        && super::selected(root) == Some(&editor.card)
        && editor.handle.focused(window, cx)
    {
        root.app
            .world_notes
            .texts()
            .save_now(editor.campaign, editor.file.id());
        return true;
    }
    false
}

pub(super) fn render(
    root: &mut SplatRoot,
    card: &str,
    at: usize,
    (width, height): (Pixels, Pixels),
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
    let workspace = &mut root.pages.canvas.active;
    let selected = workspace
        .current
        .as_ref()
        .and_then(|name| workspace.open.get(name))
        .filter(|tab| tab.selection.as_deref() == Some(card));
    let (state, opened) = match (&mut root.pages.canvas.mode, selected) {
        (super::Mode::Editing(state), Some(tab)) => (state, tab.opened),
        _ => {
            let held = texts.held_view(&campaign, &file);
            let words = card_words(item, held.as_ref());
            let fault = held
                .as_ref()
                .is_some_and(|view| view.state != TextState::Writing);
            let preview = if words.is_empty() {
                kit::secondary_text("Write here").into_any_element()
            } else {
                let room = if fault {
                    use crate::gui::theme::TypeFace as _;
                    height - theme::Type::Small.line_px() - theme::XS
                } else {
                    height
                };
                kit::markdown::card(words, width, room, hits, window)
            };
            return match held {
                Some(view) if view.state != TextState::Writing => kit::v_flex()
                    .gap(theme::XS)
                    .child(kit::secondary_text("Check the unsaved draft."))
                    .child(preview)
                    .into_any_element(),
                _ => preview,
            };
        }
    };
    if !crate::world::edit::editable_text(item, &index) {
        return kit::secondary_text("Open World to check this note.").into_any_element();
    }
    let view = match texts.view(&campaign, item, Place::World) {
        Ok(view) => view,
        Err(error) => {
            return kit::Message::new(kit::Tone::Error, error)
                .small()
                .into_any_element();
        }
    };
    let campaign = campaign.id;
    let id = file.id();
    let warning = match view.state {
        TextState::Conflict { .. } => {
            let to = crate::lookup::card::Destination::Object {
                id,
                path: file.path().to_owned(),
                heading: None,
            };
            Some(
                kit::v_flex()
                    .items_start()
                    .child(kit::secondary_text("File changed. Editing a local draft."))
                    .child(
                        kit::Link::new("canvas-conflict", "Choose in Lookup").on_click(
                            kit::clicked(cx, move |root| {
                                if root.app.campaigns.active_id() == Some(campaign) {
                                    root.app.lookup.open_destination(&to);
                                }
                            }),
                        ),
                    )
                    .into_any_element(),
            )
        }
        TextState::Missing => Some(
            kit::Message::new(
                kit::Tone::Warning,
                "The file is missing. Your draft is safe.",
            )
            .small()
            .into_any_element(),
        ),
        TextState::Failed(words) => Some(
            kit::Message::new(kit::Tone::Error, words)
                .small()
                .into_any_element(),
        ),
        TextState::Writing => view.read_only.map(|words| {
            kit::Message::new(kit::Tone::Warning, words)
                .small()
                .into_any_element()
        }),
    };
    let handle = match state {
        State::Open(held)
            if held.campaign == campaign && held.card == card && held.file == file =>
        {
            held.handle.clone()
        }
        _ => {
            let handle =
                workspace
                    .editors
                    .open((opened, card.to_owned(), id), &view.snapshot, window, cx);
            handle.follow(&view.snapshot, window, cx);
            if let State::Existing(Some(at)) = *state {
                handle.set_caret(
                    view.words.floor_char_boundary(at.min(view.words.len())),
                    window,
                    cx,
                );
            }
            // Creation parked focus on the page until the index found the new file.
            // Leave it alone if the DM has since moved to the draft or Lookup.
            if !matches!(state, State::New) || root.focus.is_focused(window) {
                handle.focus(window, cx);
            }
            // Start a built-in NPC at its summary. The DM's own template
            // and the other note types still start at the first blank prompt.
            if matches!(state, State::New) && !view.words.is_empty() {
                let kind = crate::world::world_type(&item.entry);
                let line = if kind == crate::world::WorldType::NPC
                    && view.words.starts_with("## ")
                    && !crate::world::uses_template(&index, &kind)
                {
                    reader::SUMMARY_LINE
                } else {
                    let next = sessions::empty_sections(&view.snapshot.headings())
                        .first()
                        .map_or(view.words.len(), |prompt| prompt.end);
                    sessions::fresh_line_at(&view.words, next)
                };
                handle.open_line(line, window, cx);
            }
            *state = State::Open(Editor {
                campaign,
                file: file.clone(),
                card: card.to_owned(),
                handle: handle.clone(),
            });
            handle
        }
    };
    if handle.focused(window, cx) {
        texts.writing(campaign, id);
    }
    // A final edit on blur still belongs to the draft that supplied this
    // snapshot, even when the next card already has the keyboard.
    let (write, step) = (cx.weak_entity(), cx.weak_entity());
    let editor = kit::NoteEditor::new(
        ElementId::Name(format!("canvas-body-{card}-{id}").into()),
        view.snapshot,
        crate::gui::links::note_links(root, cx, crate::gui::links::Host::World(id)),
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
        write
            .update(cx, |root, cx| {
                reader::text_edited(root, campaign, id, Place::World, base, edit, cx)
            })
            .ok()
            .flatten()
    })
    .on_step(move |back, _, cx| {
        step.update(cx, |root, cx| {
            reader::text_stepped(root, campaign, id, Place::World, back, cx)
        })
        .ok()
        .flatten()
    });
    kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                window.focus(&root.focus, cx);
                super::finish_editing(root);
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .child(div().flex_1().min_h_0().child(editor))
        .children(warning)
        .into_any_element()
}
