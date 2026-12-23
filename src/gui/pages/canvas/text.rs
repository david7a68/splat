//! The visit owns the words until they reach the board or return to a local draft.
use super::{Campaign, Mode, Selection, SplatRoot, State, kit, theme, viewport};
use crate::canvas::{Card, Content, TextCard};
use crate::gui::theme::{Type, TypeFace};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, px};
use splat_content::recovery::{self, Editor, Kind};
use splat_content_ui::note_draft::SaveDeadline;
use std::time::Duration;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Drafts {
    editor: Editor,
    held: Vec<TextCard>,
}

impl Drafts {
    pub(super) fn rename(&mut self, old: &str, new: &str) {
        for card in &mut self.held {
            if card.board == old {
                new.clone_into(&mut card.board);
            }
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
    size: (i32, i32),
    fit: bool,
    focus: bool,
    copied: Option<kit::Copied<()>>,
}

fn now() -> Duration {
    Duration::from_secs_f64(splat_design::frame_clock::now())
}

fn height(window: &Window, width: i32, words: &str) -> i32 {
    let inset = (theme::S + theme::FOCUS_WIDTH) * 2.;
    let room = px(width as f32) - inset - theme::SCROLL_BAR_WIDTH;
    let lines = kit::measure::plain_lines(window, Type::Body, words, room);
    let measured = Type::Body.line_px() * lines.max(3) as f32 + inset;
    (f32::from(measured.ceil()) as i32).min(viewport::CARD_HEIGHT)
}

impl Visit {
    fn new(card: TextCard, save: Save) -> Self {
        Self {
            card,
            pan: None,
            save,
            size: (viewport::CARD_WIDTH, viewport::CARD_HEIGHT),
            fit: true,
            focus: true,
            copied: None,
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
        self.save = Save::Dirty(SaveDeadline::edited(previous, now()));
    }
}

impl State {
    fn unsaved_text(&self) -> Option<&TextCard> {
        match &self.mode {
            Mode::Text(v) if !matches!(v.save, Save::Clean) => Some(&v.card),
            _ => None,
        }
    }

    pub(crate) fn recover_text(&mut self, drafts: &mut recovery::Drafts, campaign: &Campaign) {
        let owner = (campaign.id, campaign.path.clone());
        let active = self.owner.as_ref() == Some(&owner);
        let text = if active {
            &mut self.active.text
        } else {
            &mut self.parked.entry(owner).or_default().text
        };
        let (claim, saved) = drafts.claim::<Vec<TextCard>>(&text.editor, Kind::CANVAS_TEXT);
        for card in saved.unwrap_or_default() {
            if !text
                .held
                .iter()
                .any(|v| v.board == card.board && v.id == card.id)
            {
                text.held.push(card);
            }
        }
        let mut pending: Vec<_> = text.held.iter().collect();
        if active
            && let Mode::Text(v) = &self.mode
            && !matches!(v.save, Save::Clean)
        {
            pending.push(&v.card);
        }
        claim.changes(drafts, !pending.is_empty(), || pending);
    }

    pub(crate) fn text_drafts(&self, campaign: Uuid) -> Vec<(String, String, String)> {
        let text = if self.owner.as_ref().is_some_and(|o| o.0 == campaign) {
            &self.active.text
        } else if let Some((_, ws)) = self.parked.iter().find(|(o, _)| o.0 == campaign) {
            &ws.text
        } else {
            return Vec::new();
        };
        text.held
            .iter()
            .chain(
                self.unsaved_text()
                    .filter(|_| self.owner.as_ref().is_some_and(|o| o.0 == campaign)),
            )
            .map(|card| {
                (
                    card.board.clone(),
                    card.id.clone(),
                    card.words
                        .lines()
                        .next()
                        .unwrap_or("Empty card")
                        .chars()
                        .take(48)
                        .collect(),
                )
            })
            .collect()
    }

    pub(crate) fn review_text(root: &mut SplatRoot, board: &str, id: &str) {
        root.app.lookup.close();
        root.app.sessions.notes_open = false;
        root.app.page = crate::Page::World;
        root.app
            .world_page
            .open_view(crate::world::page::View::Canvases);
        super::visit(root);
        let state = &mut root.pages.canvas;
        state.reset();
        state.reload();
        if state.names.iter().any(|name| name == board) {
            state.load(board.to_owned());
        }
        state.edit_text(board, id);
    }

    pub(super) fn add_text(&mut self, site: super::Site, words: String, window: &Window) {
        self.select(None);
        let Some(tab) = self.tab() else { return };
        let card = TextCard::new(&tab.board, site.at, words);
        let mut visit = Visit::new(card, Save::Clean);
        visit.pan = site.pan;
        if !visit.card.words.is_empty() {
            visit.measure(None, window);
            visit.save = Save::Dirty(SaveDeadline::edited(None, now()));
        }
        self.mode = Mode::Text(Box::new(visit));
    }

    pub(super) fn open_text(&mut self, id: &str) {
        if let Some(name) = self.active.current.clone() {
            self.edit_text(&name, id);
        }
    }

    fn edit_text(&mut self, name: &str, id: &str) {
        self.reset();
        let held = &mut self.active.text.held;
        let held = held
            .iter()
            .position(|v| v.board == name && v.id == id)
            .map(|i| held.remove(i));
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
        if let Some(tab) = self
            .tab_mut()
            .filter(|tab| tab.board.name() == name && tab.board.card(id).is_some())
        {
            tab.selection = Some(Selection::new(id.to_owned()));
        }
        self.mode = Mode::Text(Box::new(visit));
    }

    pub(super) fn poll_text(&mut self, ctx: &crate::state_context::StateContext) {
        if let Mode::Text(v) = &self.mode
            && let Save::Dirty(time) = v.save
        {
            let left = time.due.saturating_sub(now());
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
                if tab.selection.is_none() && tab.board.card(&v.card.id).is_some() {
                    tab.selection = Some(Selection::new(v.card.id.clone()));
                }
            }
            Err(why) => {
                v.save = Save::Review(why);
                self.refresh(true);
            }
        }
    }

    pub(super) fn finish_text(&mut self) {
        if let Some(card) = self.take_text() {
            self.active.text.held.push(card);
        }
    }

    fn take_text(&mut self) -> Option<TextCard> {
        if !matches!(self.mode, Mode::Text(_)) {
            return None;
        }
        self.save_text();
        let Mode::Text(mut v) = std::mem::take(&mut self.mode) else {
            unreachable!()
        };
        if let Some(wrote) = v.card.wrote.take() {
            v.card.at = None;
            if let Some(tab) = self.tab_mut() {
                tab.board.wrote = Some(wrote);
                self.wrote();
            }
        }
        (!matches!(v.save, Save::Clean)).then_some(v.card)
    }

    fn discard_text(&mut self) {
        let mut card = self.take_text();
        let Some(draft) = &card else { return };
        self.resume();
        let board = draft.board.clone();
        self.active.acts.done(
            format!("text/{board}/{}", draft.id),
            format!("Discarded the text card draft from {board}."),
            "Undo discard text",
            move |state| {
                let v = card.as_ref().unwrap();
                if state
                    .active
                    .text
                    .held
                    .iter()
                    .chain(state.unsaved_text())
                    .any(|other| other.board == v.board && other.id == v.id)
                {
                    return Err("The card already has a draft.".into());
                }
                state.active.text.held.push(card.take().unwrap());
                Ok(())
            },
        );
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
        .fill()
        .name("Text card editor")
        .focus(focus)
        .on_change(cx.listener(|root, words: &str, window, cx| {
            if let Mode::Text(v) = &mut root.pages.canvas.mode {
                v.edit(words, window);
                cx.notify();
            }
        }));
    let done =
        kit::Button::quiet("canvas-text-done", "Done").on_click(kit::clicked(cx, super::cancel));
    Some((
        at,
        kit::v_flex()
            .size_full()
            .gap(theme::XS)
            .child(field)
            .child(kit::button::flush_line([done]))
            .into_any_element(),
    ))
}

pub(super) fn review(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let state = &root.pages.canvas;
    let Mode::Text(v) = &state.mode else {
        return None;
    };
    let Save::Review(reason) = &v.save else {
        return None;
    };
    let board = state
        .tab()
        .map(|tab| &tab.board)
        .filter(|b| b.name() == v.card.board && state.read_error.is_none());
    let saved = board
        .and_then(|b| b.card(&v.card.id))
        .and_then(|c| match &c.content {
            Content::Text(words) => Some(words),
            _ => None,
        });
    let words = saved.cloned().unwrap_or_default();
    let comparison =
        kit::DraftComparison::new("canvas-text-compare", v.card.words.clone(), words).source();
    let mut buttons = vec![
        kit::Button::secondary("canvas-text-back", "Keep draft")
            .on_click(kit::clicked(cx, super::cancel)),
    ];
    if let Some(board) = board
        && (saved.is_some() || v.card.at.is_some() && board.card(&v.card.id).is_none())
    {
        let revision = board.revision();
        buttons.push(
            kit::Button::primary("canvas-text-save", "Use draft").on_click(cx.listener(
                move |root, _, window, cx| {
                    let state = &mut root.pages.canvas;
                    let Some(tab) = state.tab() else { return };
                    if tab.board.revision() != revision {
                        return;
                    }
                    let board = &tab.board;
                    let Mode::Text(v) = &state.mode else { return };
                    let mut fresh = TextCard::open(board, &v.card.id)
                        .unwrap_or_else(|| TextCard::new(board, v.card.at.unwrap(), String::new()));
                    fresh.words.clone_from(&v.card.words);
                    let mut visit =
                        Visit::new(fresh, Save::Dirty(SaveDeadline::edited(None, now())));
                    visit.measure(board.card(&visit.card.id), window);
                    state.take_text();
                    state.mode = Mode::Text(Box::new(visit));
                    state.save_text();
                    if matches!(&state.mode,Mode::Text(v) if matches!(v.save,Save::Clean)) {
                        state.resume();
                    }
                    cx.notify();
                },
            )),
        );
    }
    let copy = kit::Button::quiet("canvas-text-copy", "Copy draft")
        .copied(v.copied.as_ref().and_then(kit::Copied::owner).is_some())
        .on_click(cx.listener(|root, _, window, cx| {
            if let Mode::Text(v) = &mut root.pages.canvas.mode {
                v.copied = Some(kit::Copied::write((), v.card.words.clone(), window, cx));
            }
            cx.notify();
        }));
    buttons.push(copy);
    buttons.push(
        kit::Button::destructive("canvas-text-discard", "Discard draft")
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.pages.canvas.discard_text()
            })),
    );
    Some(
        kit::v_flex()
            .flex_1()
            .min_h_0()
            .gap(theme::S)
            .child(kit::help(reason.clone()))
            .child(comparison)
            .child(kit::button::line(buttons))
            .into_any_element(),
    )
}

pub(super) fn resume(state: &State, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    if !matches!(state.mode, Mode::Browse) {
        return None;
    }
    let draft = state.active.text.held.last()?;
    let (board, id) = (draft.board.clone(), draft.id.clone());
    let button = kit::Button::quiet("canvas-resume-text", "Review text").on_click(kit::clicked(
        cx,
        move |root: &mut SplatRoot| {
            let state = &mut root.pages.canvas;
            state.reset();
            if state.names.contains(&board) {
                state.load(board.clone());
            }
            state.edit_text(&board, &id);
        },
    ));
    Some(
        kit::Message::new(
            kit::Tone::Warning,
            format!("Text draft kept for {}.canvas.", draft.board),
        )
        .action(button)
        .into_any_element(),
    )
}
