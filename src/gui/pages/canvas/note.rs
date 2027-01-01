//! The words of a card: a preview, or World's own draft in the editor.
use super::viewport;
use crate::gui::pages::world::{self, reader};
use crate::gui::theme::{self, TypeFace as _};
use crate::gui::{SplatRoot, kit, links};
use crate::lookup::{Item, NoteFile, card::Destination};
use crate::world::texts::{Place, TextState, TextView};
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use uuid::Uuid;

pub(super) fn type_name(item: &Item) -> Option<String> {
    let kind = crate::world::world_type(&item.entry);
    (!item.is_world_note() && !kind.is_none()).then(|| crate::world::type_label(&kind))
}

pub(super) fn card_type(app: &crate::Splat, card: &crate::canvas::Card) -> Option<String> {
    let index = app.lookup.index()?;
    type_name(&index.items[super::resolve(app, card)?])
}

pub(super) fn card_words<'a>(item: &'a Item, held: Option<&'a TextView>) -> &'a str {
    held.map_or_else(
        || crate::world::edit::editor_body(&item.entry.body, &item.entry.name),
        |view| &view.words,
    )
}

/// A card draws and scrolls about 200 lines. The editor has the rest of a longer note.
const READ: Pixels = px(4000.);

pub(super) enum State {
    Existing(Option<usize>),
    New(Option<crate::world::MadeNote>),
    Open(Editor),
}

pub(super) struct Editor {
    campaign: Uuid,
    file: NoteFile,
    handle: kit::NoteHandle,
}

impl super::State {
    /// The pointer holds an entry over the words of the open note, which take it as a link.
    pub(super) fn takes_link(&self, cx: &App) -> bool {
        matches!(self.editor(), Some(State::Open(editor)) if editor.handle.holds_drop(cx))
    }
}

pub(super) fn save_key(root: &SplatRoot, window: &Window, cx: &App) -> bool {
    let Some(State::Open(editor)) = root.pages.canvas.editor() else {
        return false;
    };
    let here = root.app.campaigns.active_id() == Some(editor.campaign)
        && editor.handle.focused(window, cx);
    if here {
        let texts = &root.app.world_notes;
        texts.save_now(editor.campaign, editor.file.id());
    }
    here
}

pub(super) fn preview(
    root: &SplatRoot,
    at: usize,
    (width, height): (Pixels, Pixels),
    hits: Option<&mut kit::markdown::CardHits>,
    window: &mut Window,
) -> AnyElement {
    let Some((campaign, index)) = world::world(root) else {
        return div().into_any_element();
    };
    let item = &index.items[at];
    let texts = &root.app.world_notes;
    let held = texts.held_view(&campaign, &NoteFile::of(&item.entry));
    let held = held.as_ref();
    let words = card_words(item, held);
    let fault = held.is_some_and(|view| view.state != TextState::Writing);
    let above = if fault {
        theme::Type::Small.line_px() + theme::XS
    } else {
        Pixels::ZERO
    };
    let text = match words {
        "" if hits.is_some() => kit::secondary_text("Write here").into_any_element(),
        "" => div().into_any_element(),
        words => kit::markdown::card(
            words,
            width,
            height - above,
            hits.unwrap_or(&mut Default::default()),
            window,
        ),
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

/// The height that shows the words of a new card. Four lines leave room to edit them there.
pub(super) fn fitted(root: &SplatRoot, item: &Item, window: &Window) -> i32 {
    let Some((campaign, index)) = world::world(root) else {
        return viewport::CARD_HEIGHT;
    };
    let held = &root.app.world_notes;
    let held = held.held_view(&campaign, &NoteFile::of(&item.entry));
    let above = viewport::card_frame() + super::properties::height(root, item, &index);
    let inset = (theme::S + theme::FOCUS_WIDTH) * 2.;
    let width = px(viewport::CARD_WIDTH as f32) - inset - theme::SCROLL_BAR_WIDTH;
    let most = px(viewport::CARD_MOST as f32) - above;
    let mut hits = kit::markdown::CardHits::default();
    kit::markdown::card(
        card_words(item, held.as_ref()),
        width,
        most,
        &mut hits,
        window,
    );
    let words = hits.height.max(viewport::least_words());
    f32::from((above + words).ceil()) as i32
}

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
            let column = kit::v_flex()
                .items_start()
                .pl(theme::XS)
                .child(words)
                .child(link);
            return Some(column.into_any_element());
        }
        TextState::Missing => (
            kit::Tone::Warning,
            "The file is missing. Your draft is safe.".to_owned(),
        ),
        TextState::Failed(words) => (kit::Tone::Error, words.clone()),
        TextState::Writing => (
            kit::Tone::Warning,
            view.read_only?.draft_warning().to_owned(),
        ),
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
) -> gpui::Div {
    let body = div().w_full().flex_1().min_h_0();
    // The preview has the lines of the editor, which keeps the room of its scroll bar.
    let (width, height) = (room.0 - theme::SCROLL_BAR_WIDTH, room.1);
    if !super::editing(root, card) {
        let note = world::world(root).map(|(_, index)| NoteFile::of(&index.items[at].entry).id());
        let only = super::selection(root).is_some_and(|selection| selection.only(card));
        let state = root.pages.canvas.viewport();
        let place = state.reading(card, note);
        // The other cards lay out only the words that they show.
        if !only && !state.points_at(card) && place.offset().y == Pixels::ZERO {
            let words = preview(root, at, (width, height), Some(hits), window);
            return body.overflow_hidden().child(words);
        }
        let words = preview(root, at, (width, height.max(READ)), Some(hits), window);
        let id = ElementId::Name(format!("canvas-read-{card}").into());
        // The column clips its own words and draws its ring outside their left edge.
        let column = kit::scroll_column(id, words).tracked(&place);
        // The keyboard stops only in the selected card, so the pointer does not change the Tab order.
        return body.child(column.when(only, |column| column.reading()));
    }
    let body = body.overflow_hidden();
    let Some((campaign, index)) = world::world(root) else {
        return body;
    };
    let item = &index.items[at];
    let file = NoteFile::of(&item.entry);
    let texts = &root.app.world_notes;
    if !crate::world::edit::editable_text(item, &index) {
        return body.child(kit::secondary_text("Open World to check this note."));
    }
    let created = match root.pages.canvas.editor() {
        Some(State::New(made)) => made.as_ref(),
        _ => None,
    };
    let view = match texts.view_with_creation(&campaign, item, Place::World, created) {
        Ok(view) => view,
        Err(why) => return body.child(kit::Message::new(kit::Tone::Error, why).small()),
    };
    let (campaign, id) = (campaign.id, file.id());
    let warning = warning(campaign, &file, &view, cx);
    let handle = editor(root, campaign, card, item, &index, &view, window, cx);
    if handle.focused(window, cx) {
        root.app.world_notes.writing(campaign, id);
    }
    // The last edit on a blur belongs to this note, even when another card has the keyboard.
    let (write, step) = (cx.weak_entity(), cx.weak_entity());
    let editor = kit::NoteEditor::new(
        ElementId::Name(format!("canvas-body-{card}-{id}").into()),
        view.snapshot,
        links::note_links(root, cx, links::Host::World(id)),
    )
    .name("Canvas note text")
    .handle(&handle)
    .fill()
    .marked_by_caller()
    .measure(width)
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
    let column = kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .on_key_down(keys)
        .child(div().flex_1().min_h_0().child(editor))
        .children(warning);
    body.child(column)
}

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
    let (Some(editing), Some(opened)) = (state.editor(), opened) else {
        unreachable!("only an open canvas has an editor");
    };
    if let State::Open(open) = editing
        && (open.campaign, &open.file) == (campaign, &file)
    {
        return open.handle.clone();
    }
    let new = matches!(editing, State::New(_));
    let caret = match editing {
        State::Existing(at) => *at,
        _ => None,
    };
    let key = (opened, card.to_owned(), file.id());
    let handle = state.active.editors.open(key, &view.snapshot, window, cx);
    handle.follow(&view.snapshot, window, cx);
    if let Some(at) = caret {
        let at = view.words.floor_char_boundary(at.min(view.words.len()));
        handle.set_caret(at, window, cx);
    }
    // A new note waits for the index. The DM can write somewhere else by then.
    if !new
        || state
            .board_focus
            .as_ref()
            .is_some_and(|board| board.is_focused(window))
    {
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
    state.set_editor(Some(State::Open(Editor {
        campaign,
        file,
        handle: handle.clone(),
    })));
    handle
}
