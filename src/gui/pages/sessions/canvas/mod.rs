//! A canvas is a view beside the active session draft. Cards own their
//! positions and visual arrows. World owns the note's words and fields.
mod actions;
mod controls;
mod note;
mod properties;
#[cfg(test)]
mod tests;
mod viewport;

use crate::canvas::{self, Board};
use crate::gui::{SplatRoot, kit, theme};
use crate::sessions::page::Panel;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
};
use serde::{Deserialize, Serialize};
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct State {
    owner: Option<(Uuid, PathBuf)>,
    names: Vec<String>,
    open: HashMap<String, Tab>,
    current: Option<String>,
    viewport: viewport::State,
    properties: properties::State,
    actions: actions::State,
    mode: Mode,
    error: Option<String>,
    editor: Editor,
    pending: Rc<BTreeMap<Input, String>>,
}

struct Tab {
    board: Board,
    selection: Option<String>,
    parked: viewport::State,
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Editing(note::State),
    Search {
        replace: Option<String>,
    },
    Target,
    Form {
        field: Input,
        focus: bool,
    },
}

/// The label belongs to one directed pair on one board. A dismissed input
/// waits for the same command. Only submission or clearing the field ends it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Input {
    Name,
    Arrow {
        board: String,
        from: String,
        to: String,
    },
}

impl State {
    pub(crate) fn recover(&mut self, drafts: &mut Drafts) {
        let Some((campaign, _)) = &self.owner else {
            return;
        };
        if Some(*campaign) != drafts.campaign() {
            return;
        }
        let (draft, saved) = drafts.claim::<Vec<(Input, String)>>(&self.editor, Kind::CANVAS);
        for (key, words) in saved.into_iter().flatten() {
            Rc::make_mut(&mut self.pending).entry(key).or_insert(words);
        }
        draft.changes(drafts, !self.pending.is_empty(), || {
            self.pending.iter().collect::<Vec<_>>()
        });
    }

    fn tab(&self) -> Option<&Tab> {
        self.open.get(self.current.as_ref()?)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.open.get_mut(self.current.as_ref()?)
    }

    fn reset(&mut self) {
        self.mode = Mode::Browse;
        self.actions = actions::State::default();
        self.error = None;
    }

    fn switch(&mut self, name: Option<String>) {
        self.reset();
        let previous = std::mem::take(&mut self.viewport);
        if let Some(tab) = self.tab_mut() {
            tab.parked = previous;
        }
        self.current = name;
        if let Some(tab) = self.tab_mut() {
            self.viewport = std::mem::take(&mut tab.parked);
        }
    }

    fn install(&mut self, board: Board) {
        let name = board.name().to_owned();
        self.open.insert(
            name.clone(),
            Tab {
                board,
                selection: None,
                parked: Default::default(),
            },
        );
        self.switch(Some(name));
    }

    fn load(&mut self, name: String) -> Result<(), String> {
        if let Some(tab) = self.open.get_mut(&name) {
            let refresh = tab.board.refresh();
            if matches!(refresh, Ok(true)) {
                tab.selection = None;
            }
            self.switch(Some(name));
            refresh?;
        } else if let Some((_, folder)) = &self.owner {
            match Board::open(folder, &name) {
                Ok(board) => self.install(board),
                Err(why) => {
                    self.switch(Some(name));
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    fn reload(&mut self) -> Result<(), String> {
        let Some((_, folder)) = &self.owner else {
            return Ok(());
        };
        self.names = canvas::list(folder)?;
        self.open
            .retain(|key, _| self.names.binary_search(key).is_ok());
        let next = self
            .current
            .clone()
            .filter(|name| self.names.binary_search(name).is_ok())
            .or_else(|| self.names.first().cloned());
        if let Some(name) = next {
            self.load(name)?;
        } else {
            self.switch(None);
        }
        Ok(())
    }

    fn submit(&mut self) -> Result<(), String> {
        let Mode::Form { ref field, .. } = self.mode else {
            return Ok(());
        };
        let field = field.clone();
        let words = self.pending.get(&field).map_or("", String::as_str);
        match &field {
            Input::Name => {
                let Some((_, folder)) = &self.owner else {
                    return Ok(());
                };
                let board = Board::create(folder, words)?;
                self.names.push(board.name().to_owned());
                self.names.sort();
                self.install(board);
            }
            Input::Arrow { board, from, to } => {
                let tab = self
                    .open
                    .get_mut(board)
                    .ok_or("Open the canvas before adding this arrow.")?;
                tab.board.connect(from, to, words)?;
                tab.selection = Some(from.clone());
                self.reset();
                self.viewport.return_to(from);
            }
        }
        Rc::make_mut(&mut self.pending).remove(&field);
        Ok(())
    }
}

fn board(root: &SplatRoot) -> Option<&Board> {
    root.pages.sessions.canvas.tab().map(|tab| &tab.board)
}

fn selected(root: &SplatRoot) -> Option<&str> {
    root.pages.sessions.canvas.tab()?.selection.as_deref()
}

/// Never resolve a card by its title. Two files can share a name, and
/// a different note can take a typed note's former path after a rename.
fn resolved(root: &SplatRoot, id: &str) -> Option<usize> {
    let card = board(root)?.card(id)?;
    let campaign = root.app.campaigns.active_id()?;
    let index = root.app.lookup.index()?;
    let at = index.campaign_file(campaign, &card.file)?;
    let item = &index.items[at];
    (crate::world::is_world(item) && card.note_id.is_none_or(|note| item.entry.id == note))
        .then_some(at)
}

fn title(root: &SplatRoot, id: &str) -> String {
    if let Some(at) = resolved(root, id)
        && let Some(index) = root.app.lookup.index()
    {
        return index.items[at].entry.name.clone();
    }
    board(root)
        .and_then(|b| b.card(id))
        .map(|c| c.file.clone())
        .unwrap_or_default()
}

fn error(root: &mut SplatRoot, reason: String) {
    root.pages.sessions.canvas.error = Some(reason);
}

fn finish_editing(root: &mut SplatRoot) {
    if matches!(root.pages.sessions.canvas.mode, Mode::Editing(_)) {
        cancel(root);
    }
}

fn cancel(root: &mut SplatRoot) {
    let state = &mut root.pages.sessions.canvas;
    if let Some(id) = state.tab().and_then(|tab| tab.selection.clone()) {
        state.viewport.return_to(&id);
    }
    state.reset();
}

fn connect_mode(root: &SplatRoot) -> bool {
    matches!(root.pages.sessions.canvas.mode, Mode::Target)
}

fn editing(root: &SplatRoot, id: &str) -> bool {
    matches!(root.pages.sessions.canvas.mode, Mode::Editing(_)) && selected(root) == Some(id)
}

fn choose_card(root: &mut SplatRoot, id: &str) {
    let state = &mut root.pages.sessions.canvas;
    let target = matches!(state.mode, Mode::Target);
    let Some(tab) = state.tab_mut() else { return };
    if tab.board.card(id).is_none() {
        return;
    }
    if target && let Some(from) = &tab.selection {
        if from == id {
            state.error = Some("Choose another card for this arrow.".into());
            return;
        }
        let field = Input::Arrow {
            board: tab.board.name().to_owned(),
            from: from.clone(),
            to: id.to_owned(),
        };
        state.mode = Mode::Form { field, focus: true };
        state.error = None;
    } else {
        tab.selection = Some(id.to_owned());
        state.reset();
    }
}

fn edit_card(root: &mut SplatRoot, id: &str) {
    if editing(root, id) {
        return;
    }
    let target = connect_mode(root);
    choose_card(root, id);
    if !target && selected(root) == Some(id) && resolved(root, id).is_some() {
        root.pages.sessions.canvas.mode = Mode::Editing(note::State::Existing);
    }
}

fn search(root: &mut SplatRoot, replace: Option<String>) {
    let state = &mut root.pages.sessions.canvas;
    state.reset();
    state.mode = Mode::Search { replace };
}

fn reconnect(root: &mut SplatRoot, id: &str) {
    if connect_mode(root) {
        choose_card(root, id);
    } else {
        search(root, Some(id.to_owned()));
    }
}

fn reconnecting(root: &SplatRoot) -> bool {
    matches!(
        root.pages.sessions.canvas.mode,
        Mode::Search { replace: Some(_) }
    )
}

fn place(root: &mut SplatRoot, file: &str, note_id: Option<Uuid>, new: bool) {
    let (x, y) = viewport::next_position(root);
    let state = &mut root.pages.sessions.canvas;
    let Mode::Search { replace } = &state.mode else {
        return;
    };
    let replace = replace.clone();
    let Some(tab) = state.tab_mut() else { return };
    let result = match replace {
        Some(id) => tab.board.reconnect(&id, file, note_id).map(|()| id),
        None => tab.board.add(
            file,
            note_id,
            x,
            y,
            viewport::CARD_WIDTH,
            viewport::CARD_HEIGHT,
        ),
    };
    match result {
        Ok(id) => {
            choose_card(root, &id);
            if new {
                root.pages.sessions.canvas.mode = Mode::Editing(note::State::New);
            }
            viewport::reveal(root, &id);
        }
        Err(reason) if new => error(
            root,
            format!("Created {file}. Could not add its card. {reason}"),
        ),
        Err(reason) => error(root, reason),
    }
}

fn change(root: &mut SplatRoot, write: impl FnOnce(&mut Board) -> Result<(), String>) {
    let state = &mut root.pages.sessions.canvas;
    if let Some(tab) = state.tab_mut() {
        state.error = write(&mut tab.board).err();
    }
}

fn remove_edge(root: &mut SplatRoot, id: &str) {
    change(root, |b| b.remove_edge(id));
}

fn move_card(root: &mut SplatRoot, id: &str, x: i32, y: i32) {
    change(root, |b| b.move_card(id, x, y));
}

pub(crate) fn save_key(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.app.page == crate::Page::Sessions
        && root.app.sessions.gv_left_panel() == (Panel::Canvas, true)
        && note::save_key(root, window, cx)
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let state = &mut root.pages.sessions.canvas;
    let owner = root.app.campaigns.active_campaign().map(|c| (c.id, c.path));
    if state.owner != owner {
        *state = State {
            owner,
            ..Default::default()
        };
        state.error = state.reload().err();
    }
    let scope = kit::UndoScope::new("session-canvas");
    let mut panel = kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .child(controls::render(root, width, window, cx));
    if matches!(root.pages.sessions.canvas.mode, Mode::Search { .. }) {
        panel = panel.child(actions::render(root, cx));
    } else if let Some(board) = board(root) {
        if board.cards().is_empty() {
            panel = panel.child(kit::secondary_text("Add a note to start this canvas."));
        } else {
            panel = panel.child(viewport::render(root, window, cx));
        }
    } else if root.pages.sessions.canvas.names.is_empty() {
        panel = panel.child(kit::secondary_text(
            "Arrange notes and connect ideas beside this draft.",
        ));
    }
    panel = panel.children(controls::footer(root, &scope, cx));
    let panel = panel.on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
        if event.keystroke.key == "escape"
            && !event.keystroke.modifiers.modified()
            && connect_mode(root)
        {
            cancel(root);
            cx.stop_propagation();
            cx.notify();
        }
    }));
    let surface = scope.surface(panel);
    kit::tabs::scope(kit::v_flex().size_full().child(surface), controls::TABS).into_any_element()
}
