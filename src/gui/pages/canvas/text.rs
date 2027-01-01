//! The visit owns the words until they reach the board or return to a local draft.
use super::{Mode, Selection, SplatRoot, State, kit, theme, viewport};
use crate::canvas::{Card, Content, Side, TextCard};
use crate::design::memo::Revision;
use crate::design::{DraftChoice, OVERWRITE_DRAFT, RELOAD_DRAFT, SaveWord};
use crate::gui::theme::{Type, TypeFace};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, px};
use splat_campaign::file_batch::Print;
use splat_content::recovery::{self, Editor, Kind};
use splat_content_ui::note_draft::SaveDeadline;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
use uuid::Uuid;

pub(super) const CHOOSE_FIRST: &str = "Choose what to do with the text card draft first.";

#[derive(Default)]
pub(super) struct Drafts {
    editor: Editor,
    held: BTreeMap<(String, String), TextCard>,
    /// The name now of each canvas that got another one. A removed canvas keeps its entry, because
    /// its Undo brings it back under that name.
    renamed: HashMap<Revision, String>,
}

impl Drafts {
    fn park(&mut self, card: TextCard) {
        // A name can be reused after a file goes away. Keep the earlier
        // version for copying, without a destination it could overwrite.
        let key = (card.board.clone(), card.id.clone());
        if let Some(previous) = self.held.get_mut(&key) {
            if previous.words != card.words {
                let mut copy = std::mem::replace(previous, card);
                copy.id = crate::hermetic::new_uuid().simple().to_string();
                copy.at = None;
                self.held
                    .insert((copy.board.clone(), copy.id.clone()), copy);
            }
        } else {
            self.held.insert(key, card);
        }
    }

    pub(super) fn rename(&mut self, canvas: Revision, old: &str, new: &str) {
        if old == new {
            return;
        }
        self.renamed.insert(canvas, new.to_owned());
        let moved: Vec<_> = self.held.extract_if(.., |_, v| v.board == old).collect();
        for (_, mut card) in moved {
            new.clone_into(&mut card.board);
            self.park(card);
        }
    }
}

enum Save {
    Clean,
    Dirty(SaveDeadline<Duration>),
    Review(String),
}

pub(super) struct Visit {
    pub card: TextCard,
    pub pan: Option<super::AutoPan>,
    save: Save,
    pub size: (i32, i32),
    fit: bool,
    focus: bool,
    caret: Option<usize>,
    /// Typing or a paste on the board began this visit.
    typed: bool,
}

pub(super) fn height(window: &Window, width: i32, words: &str) -> i32 {
    let inset = (theme::S + theme::FOCUS_WIDTH) * 2.;
    let room = px(width as f32) - inset - theme::SCROLL_BAR_WIDTH;
    let lines = kit::measure::plain_lines(window, Type::ProseCompact, words, room);
    // A line with a link is as high as a target.
    let line = match words.contains('[') || words.contains("://") {
        true => theme::MIN_TARGET,
        false => Type::ProseCompact.line_px(),
    };
    let measured = line * lines.max(3) as f32 + inset;
    (f32::from(measured.ceil()) as i32).min(viewport::CARD_MOST)
}

impl Visit {
    /// An empty new card has no file change, even after a save.
    pub(super) fn status(&self) -> Option<SaveWord> {
        match self.save {
            Save::Dirty(_) => Some(SaveWord::Edited),
            Save::Clean if self.card.wrote.is_some() => Some(SaveWord::Saved),
            Save::Clean | Save::Review(_) => None,
        }
    }

    fn new(card: TextCard, save: Save) -> Self {
        Self {
            card,
            pan: None,
            save,
            size: (viewport::CARD_WIDTH, viewport::CARD_HEIGHT),
            fit: true,
            focus: true,
            caret: None,
            typed: false,
        }
    }

    fn measure(&mut self, saved: Option<&Card>, window: &Window) {
        if let Some(card) = saved
            && let Content::Text(text) = &card.content
        {
            self.size = (card.width, card.height);
            self.fit = (card.height - height(window, card.width, text)).abs() <= 2;
        }
        if self.fit {
            self.size.1 = height(window, self.size.0, &self.card.words);
        }
    }

    fn edit(&mut self, words: &str, window: &Window) {
        let previous = match self.save {
            Save::Review(_) => return,
            Save::Dirty(deadline) => Some(deadline),
            Save::Clean => None,
        };
        words.clone_into(&mut self.card.words);
        if self.fit {
            self.size.1 = height(window, self.size.0, words);
        }
        self.save = Save::Dirty(SaveDeadline::edited_now(previous));
    }
}

impl State {
    pub(super) fn unsaved_text(&self) -> Option<&TextCard> {
        match &self.mode {
            Mode::Text(v) if !matches!(v.save, Save::Clean) => Some(&v.card),
            _ => None,
        }
    }

    pub(crate) fn recover_text(&mut self, drafts: &mut recovery::Drafts, campaign: Uuid) {
        let text = if self.active_id() == Some(campaign) {
            &mut self.active.text
        } else {
            &mut self.parked.entry(campaign).or_default().text
        };
        let (claim, saved) = drafts.claim::<Vec<TextCard>>(&text.editor, Kind::CANVAS_TEXT);
        for card in saved.unwrap_or_default() {
            text.park(card);
        }
        let pending: Vec<_> = self.text_drafts(campaign).collect();
        claim.changes(drafts, !pending.is_empty(), || pending);
    }

    pub(crate) fn text_drafts(&self, campaign: Uuid) -> impl Iterator<Item = &TextCard> {
        let active = self.active_id() == Some(campaign);
        let workspace = if active {
            Some(&self.active)
        } else {
            self.parked.get(&campaign)
        };
        workspace
            .into_iter()
            .flat_map(|ws| ws.text.held.values())
            .chain(self.unsaved_text().filter(|_| active))
    }

    /// The timer writes this card to its board. Nothing asks the DM.
    pub(crate) fn saves_itself(&self, card: &TextCard) -> bool {
        matches!(&self.mode, Mode::Text(v)
            if matches!(v.save, Save::Dirty(_)) && std::ptr::eq(&v.card, card))
    }

    // World saves open editors before it checks what a rename would overwrite.
    pub(crate) fn protect_text(&mut self, campaign: Uuid) -> impl Iterator<Item = super::DraftUse> {
        if matches!(&self.mode, Mode::Text(v) if matches!(v.save, Save::Dirty(_))) {
            self.finish_text();
        }
        self.text_drafts(campaign).map(|card| {
            super::DraftUse::in_file(
                format!("Canvases/{}.canvas", card.board),
                card.words.clone(),
            )
        })
    }

    pub(crate) fn review_text(root: &mut SplatRoot, board: &str, id: &str) {
        root.app.close_panels();
        root.app.page = crate::Page::World;
        root.app
            .world_page
            .open_view(crate::world::page::View::Canvases);
        super::visit(root);
        root.pages.canvas.resume_text(board, id);
    }

    /// The DM typed the first letter on the board, or pasted the words there.
    pub(super) fn type_text(&mut self, site: super::Site, words: String, window: &Window) {
        self.add_text(site, words, window);
        if let Mode::Text(visit) = &mut self.mode {
            visit.typed = true;
        }
    }

    pub(super) fn add_text(&mut self, site: super::Site, words: String, window: &Window) {
        self.select(None);
        let Some(tab) = self.tab() else { return };
        let card = TextCard::new(&tab.board, site.at, words);
        let mut visit = Visit::new(card, Save::Clean);
        visit.pan = site.pan;
        if !visit.card.words.is_empty() {
            visit.measure(None, window);
            visit.save = Save::Dirty(SaveDeadline::edited_now(None));
        }
        self.mode = Mode::Text(Box::new(visit));
    }

    /// The first save of this card also writes the arrow to it.
    pub(super) fn link_text(
        &mut self,
        site: super::Site,
        (from, side): (&str, Side),
        words: String,
        window: &Window,
    ) {
        self.add_text(site, words, window);
        if let Mode::Text(visit) = &mut self.mode {
            visit.card.from = Some((from.to_owned(), side));
        }
    }

    fn resume_text(&mut self, name: &str, id: &str) {
        self.open(name);
        self.edit_text(name, id);
    }

    pub(super) fn open(&mut self, name: &str) {
        self.reload();
        if self.names.iter().any(|n| n == name) {
            self.load(name.to_owned());
        }
    }

    pub(super) fn check_text(&self, id: &str) -> Result<(), String> {
        if let Some(name) = &self.active.current
            && self
                .active
                .text
                .held
                .contains_key(&(name.clone(), id.to_owned()))
        {
            return Err("Review the text card draft before making a note.".into());
        }
        Ok(())
    }

    pub(super) fn make_note(&mut self, id: &str) {
        self.select(Some(id.to_owned()));
        let Some(tab) = self.tab() else { return };
        let Some(name) = tab.board.card(id).and_then(Card::note_name) else {
            return;
        };
        if let Err(why) = self.check_text(id) {
            self.error = Some(why);
            return;
        }
        let field = super::Field::MakeNote {
            id: id.to_owned(),
            revision: tab.board.revision(),
        };
        self.open_form(field, name.to_owned());
    }

    /// The caret goes to this byte of the words, or after the last one.
    pub(super) fn open_text(&mut self, id: &str, at: Option<usize>) {
        if let Some(name) = self.active.current.clone() {
            self.edit_text(&name, id);
            if let Mode::Text(visit) = &mut self.mode {
                visit.caret = at;
            }
        }
    }

    fn edit_text(&mut self, name: &str, id: &str) {
        self.reset();
        let held = self
            .active
            .text
            .held
            .remove(&(name.to_owned(), id.to_owned()));
        let board = self
            .tab()
            .map(|tab| &tab.board)
            .filter(|b| b.name() == name);
        let visit = if let Some(card) = held {
            Visit::new(
                card,
                Save::Review(format!("Review the text card draft from {name}.canvas.")),
            )
        } else if let Some(card) = board.and_then(|b| TextCard::open(b, id)) {
            Visit::new(card, Save::Clean)
        } else {
            return;
        };
        if let Some(tab) = self.tab_mut().filter(|tab| tab.board.name() == name) {
            tab.selection = tab.board.card(id).map(|_| Selection::new(id.to_owned()));
        }
        self.mode = Mode::Text(Box::new(visit));
    }

    pub(super) fn text_changed(&mut self) {
        let Mode::Text(v) = &mut self.mode else {
            return;
        };
        match v.save {
            Save::Clean => self.finish_text(),
            Save::Dirty(_) if v.card.at.is_some() && v.card.wrote.is_none() => {
                v.save = Save::Review(format!("{}.canvas changed.", v.card.board))
            }
            Save::Dirty(_) => {
                v.save = Save::Review(format!(
                    "{}.canvas changed. Check both versions.",
                    v.card.board
                ))
            }
            Save::Review(_) => {}
        }
    }

    pub(super) fn poll_text(&mut self, ctx: &crate::state_context::StateContext) {
        // The edit takes Undo now, before this visit enters the board's history.
        if self.text_edited() {
            self.leave_discard();
        }
        if let Mode::Text(v) = &self.mode
            && let Save::Dirty(time) = v.save
        {
            let left = time.remaining();
            if left.is_zero() {
                self.save_text();
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    pub(super) fn save_text(&mut self) {
        let Mode::Text(v) = &mut self.mode else {
            return;
        };
        if !matches!(v.save, Save::Dirty(_)) {
            return;
        }
        let Some(tab) = self.active.open.get_mut(&v.card.board) else {
            return;
        };
        match v.card.save(&mut tab.board, v.size) {
            Ok(()) => {
                v.save = Save::Clean;
                if tab.selection.is_none() || tab.selected() == Some(&v.card.id) {
                    tab.selection = tab
                        .board
                        .card(&v.card.id)
                        .map(|card| Selection::new(card.id.clone()));
                }
            }
            Err(why) => {
                v.save = Save::Review(why);
                self.refresh(true);
            }
        }
    }

    /// A text card is open, and the DM changed nothing in it.
    pub(crate) fn text_unchanged(&self) -> bool {
        let Mode::Text(v) = &self.mode else {
            return false;
        };
        v.card.wrote.is_none() && matches!(v.save, Save::Clean)
    }

    /// The active editor has unsaved words or has written during this visit.
    pub(super) fn text_edited(&self) -> bool {
        matches!(&self.mode, Mode::Text(v)
            if self.active.current.as_ref() == Some(&v.card.board) && v.status().is_some())
    }

    pub(crate) fn finish_text(&mut self) {
        if let Some(card) = self.take_text() {
            self.active.text.park(card);
        }
    }

    fn take_text(&mut self) -> Option<TextCard> {
        self.save_text();
        let Mode::Text(_) = self.mode else {
            return None;
        };
        let Mode::Text(mut v) = std::mem::take(&mut self.mode) else {
            unreachable!()
        };
        self.error.take_if(|why| why == CHOOSE_FIRST);
        if let Some(mut wrote) = v.card.wrote.take() {
            // The step owns the saved version. Keep the proposed position with
            // the draft in case the saved card is gone when the DM returns.
            if let Some(tab) = self
                .tab_mut()
                .filter(|tab| tab.board.name() == v.card.board)
            {
                let current = v.card.current(&tab.board);
                if let Some(words) = wrote.text.as_deref() {
                    let title = crate::design::short_name(words, "Empty card");
                    let target = format!("{} · {title}", v.card.board);
                    wrote.words = format!("{target} · {}", wrote.words);
                    wrote.undo = format!("{} · {target}", wrote.undo);
                }
                tab.board.wrote = Some(wrote);
                self.wrote(None);
                if !current {
                    self.tab_mut().unwrap().acted = None;
                }
            }
        }
        (!matches!(v.save, Save::Clean)).then_some(v.card)
    }

    /// The card that this visit makes.
    pub(super) fn new_text(&self) -> Option<String> {
        match &self.mode {
            Mode::Text(v) if v.card.made => Some(v.card.id.clone()),
            _ => None,
        }
    }

    /// Ends the visit. After a new card the board has the keyboard, so the next letter starts the
    /// next card.
    pub(super) fn leave(&mut self, made: Option<String>) {
        let Some(id) = made else {
            return self.resume();
        };
        self.select(None);
        self.viewport().return_to(&id);
        self.viewport().focus_board();
        // A card that the DM emptied is not on the board. The row goes on from the one before it.
        if let Some(tab) = self.tab_mut().filter(|tab| tab.board.card(&id).is_some()) {
            tab.made = Some(id);
        }
    }

    fn use_text(&mut self, window: &Window) {
        let Some(tab) = self.tab() else { return };
        let board = &tab.board;
        let Mode::Text(v) = &self.mode else { return };
        let made = self.new_text();
        if v.card.emptied(board) {
            let ids = [v.card.id.clone()].into();
            let draft = self.take_text();
            if self.change(|board| board.remove_cards(&ids)).is_some() {
                self.leave(made);
            } else if let Some(draft) = draft {
                // The card is still there, so the choice is too.
                let why = self.error.take().unwrap_or_default();
                self.mode = Mode::Text(Box::new(Visit::new(draft, Save::Review(why))));
            }
            return;
        }
        let Some(fresh) = v.card.on_board(board) else {
            return;
        };
        let mut visit = Visit::new(fresh, Save::Dirty(SaveDeadline::edited_now(None)));
        visit.measure(board.card(&visit.card.id), window);
        let made = made.map(|_| visit.card.id.clone());
        self.take_text();
        self.mode = Mode::Text(Box::new(visit));
        self.save_text();
        if self.unsaved_text().is_none() {
            self.leave(made);
        }
    }

    fn discard_text(&mut self) {
        let made = self.new_text();
        let mut card = self.take_text();
        let Some(draft) = &card else { return };
        self.leave(made);
        let (board, id) = (draft.board.clone(), draft.id.clone());
        let words = Print::of(draft.words.as_bytes());
        let tab = self.tab().filter(|tab| tab.board.name() == board);
        let opened = tab.map(|tab| tab.opened);
        let key = discard_key(draft);
        let title = crate::design::short_name(&draft.words, "Empty card");
        self.active.acts.swap(
            &key,
            format!("Discarded the text card draft “{title}” from {board}."),
            format!("Undo discard text · {board} · {title}"),
            crate::design::acts::Redo::NoWords,
            move |root| {
                let state = &mut root.pages.canvas;
                // The canvas can have another name since then.
                let now = opened.and_then(|canvas| state.active.text.renamed.get(&canvas));
                let board = now.unwrap_or(&board).clone();
                if matches!(&state.mode, Mode::Text(v) if v.card.board == board && v.card.id == id)
                {
                    return Err(format!("This text card is already open on {board}.canvas."));
                }
                use std::collections::btree_map::Entry;
                match state.active.text.held.entry((board.clone(), id.clone())) {
                    Entry::Vacant(slot) if card.is_some() => {
                        slot.insert(card.take().unwrap()).board = board;
                    }
                    Entry::Occupied(slot)
                        if card.is_none() && Print::of(slot.get().words.as_bytes()) == words =>
                    {
                        card = Some(slot.remove())
                    }
                    _ => return Err("The text card draft has changed.".into()),
                }
                Ok(())
            },
        );
        if opened.is_some() {
            self.compact(super::Compact::Discard(key));
        }
    }
}

pub(super) fn editor(
    root: &mut SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<((i32, i32), AnyElement)> {
    let state = &mut root.pages.canvas;
    let Mode::Text(v) = &mut state.mode else {
        return None;
    };
    let card = state.active.open.get(&v.card.board)?.board.card(&v.card.id);
    let at = card.map(|c| (c.x, c.y)).or(v.card.at)?;
    let focus = std::mem::take(&mut v.focus);
    if focus {
        v.measure(card, window);
    }
    let id = format!("canvas-text-{}-{}", v.card.board, v.card.id);
    let field = kit::TextEditor::new(gpui::SharedString::from(id), v.card.words.clone())
        .inset()
        .text_type(Type::ProseCompact)
        .name("Text card editor")
        .focus(focus)
        .caret(v.caret)
        .on_change(cx.listener(|root, words: &str, window, cx| {
            if let Mode::Text(v) = &mut root.pages.canvas.mode {
                v.edit(words, window);
                cx.notify();
            }
        }));
    let field = match focus && v.typed {
        true => field.focus_typed(),
        false => field,
    };
    Some((at, field.into_any_element()))
}

impl State {
    /// Keep the last good layout for navigation, but never offer it as the disk version.
    pub(super) fn draft_read_error(&self) -> Option<&str> {
        match &self.mode {
            Mode::Text(v)
                if matches!(v.save, Save::Review(_))
                    && self.active.current.as_ref() == Some(&v.card.board) =>
            {
                self.read_error.as_deref()
            }
            _ => None,
        }
    }
}

pub(super) fn review(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let state = &root.pages.canvas;
    let Mode::Text(v) = &state.mode else {
        return None;
    };
    let Save::Review(reason) = &v.save else {
        return None;
    };
    let error = state.draft_read_error();
    let board = state
        .tab()
        .map(|tab| &tab.board)
        .filter(|b| b.name() == v.card.board && error.is_none());
    let current = board.and_then(|b| b.card(&v.card.id));
    let saved = current.and_then(|c| match &c.content {
        Content::Text(words) => Some(words),
        _ => None,
    });
    let new_card = v.card.at.is_some() && current.is_none();
    let reason = if let Some(why) = error {
        why.to_owned()
    } else if saved.is_none() && v.card.at.is_none() {
        format!(
            "The text card is missing from {}.canvas. You can copy the draft.",
            v.card.board
        )
    } else {
        reason.clone()
    };
    let comparison = if error.is_some() {
        let text = kit::text(Type::Mono, theme::colors().text, v.card.words.clone());
        let draft = kit::v_flex()
            .flex_1()
            .min_h_0()
            .child(kit::group_heading("Your draft", 0, true))
            .child(kit::scroll_column("canvas-draft-only", text).reading());
        kit::target(draft, "Text card draft").into_any_element()
    } else {
        let words = saved.cloned().unwrap_or_default();
        kit::DraftComparison::new("canvas-text-compare", v.card.words.clone(), words)
            .source()
            .into_any_element()
    };
    let keep = kit::Button::quiet("canvas-text-back", "Keep draft")
        .on_click(kit::clicked(cx, super::cancel));
    let message = kit::Message::new(kit::Tone::Warning, reason)
        .copy_draft("canvas-text-copy", v.card.words.clone());
    let message = if let Some(board) = board
        && (saved.is_some() || new_card)
    {
        let revision = board.revision();
        let (message, save, discard) = if new_card && !v.card.words.is_empty() {
            let help =
                kit::secondary_text("This card is not on the current canvas. Saving adds it.");
            (message.detail(help), "Add card", "Discard draft")
        } else {
            (message, OVERWRITE_DRAFT, RELOAD_DRAFT)
        };
        message.draft_choices(
            ("canvas-text-save", save),
            ("canvas-text-discard", discard),
            kit::message::DraftRisk::Undo,
            cx.listener(move |root, choice: &DraftChoice, window, cx| {
                if super::at_revision(root, revision)
                    && root.pages.canvas.draft_read_error().is_none()
                {
                    let state = &mut root.pages.canvas;
                    match choice {
                        DraftChoice::Keep => state.use_text(window),
                        DraftChoice::Discard => state.discard_text(),
                    }
                    cx.notify();
                }
            }),
        )
    } else {
        message.action(
            kit::Button::destructive("canvas-text-discard", "Discard draft").on_click(
                kit::clicked(cx, |root: &mut SplatRoot| root.pages.canvas.discard_text()),
            ),
        )
    };
    Some(
        kit::v_flex()
            .flex_1()
            .min_h_0()
            .gap(theme::S)
            .child(kit::button::flush_line([keep]))
            .child(message)
            .child(comparison)
            .into_any_element(),
    )
}

const DISCARD: &str = "text/";

fn discard_key(card: &TextCard) -> String {
    format!("{DISCARD}{}/{}", card.board, card.id)
}

/// The same draft that the Review text button opens.
fn resumable(state: &State) -> Option<&TextCard> {
    if !matches!(state.mode, Mode::Browse) {
        return None;
    }
    state.active.text.held.values().next_back()
}

pub(super) fn shows_discard(
    root: &SplatRoot,
    id: crate::design::ResultOrder,
    owner: &str,
) -> Option<bool> {
    if !owner.starts_with(DISCARD) {
        return None;
    }
    let state = &root.pages.canvas;
    Some(match state.active.acts.applied(id) {
        Some(true) => super::controls::compact(root)
            .is_some_and(|(shown, label)| shown == id && label.is_some()),
        Some(false) => resumable(state).is_some_and(|draft| discard_key(draft) == owner),
        None => false,
    })
}

pub(super) fn resume(state: &State, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let draft = resumable(state)?;
    let title = crate::design::short_name(&draft.words, "Empty card");
    let (board, id) = (draft.board.clone(), draft.id.clone());
    let button = kit::Button::quiet("canvas-resume-text", "Review text").on_click(kit::clicked(
        cx,
        move |root: &mut SplatRoot| {
            root.pages.canvas.resume_text(&board, &id);
        },
    ));
    Some(
        kit::Message::new(
            kit::Tone::Warning,
            format!("Text draft kept for {}.canvas. “{title}”", draft.board),
        )
        .action(button)
        .into_any_element(),
    )
}
