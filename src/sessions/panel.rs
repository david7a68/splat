//! The panels beside the open note, and the notes panel beside the other pages.
use super::note::NoteLine;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    Compare,
    Editor,
    Outline,
    Canvas,
    Recordings,
    List,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum PanelState {
    #[default]
    Auto,
    Open(Panel),
    Closed(Panel),
}

/// What the Sessions page keeps for a campaign.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Notebook {
    pub(super) panel: PanelState,
    pub(super) template: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
impl Notebook {
    pub fn with_list() -> Self {
        Self {
            panel: PanelState::Open(Panel::List),
            template: None,
        }
    }
}

/// What the notes panel beside another page shows.
pub enum NotesPanel {
    NoSession,
    NoCurrent,
    Note { title: String, date: Option<String> },
}

impl Sessions {
    pub(super) fn session_open(&self) -> bool {
        self.gv_selected_note().is_some()
    }

    pub(super) fn notebook(&self) -> Option<&Notebook> {
        self.notebooks.get(&self.campaign_id()?)
    }

    pub(super) fn panel_state(&self) -> PanelState {
        match self.notebook().map(|book| book.panel) {
            None | Some(PanelState::Auto) => self.initial_panel,
            Some(panel) => panel,
        }
    }

    fn set_panel(&mut self, panel: PanelState) {
        match &self.campaign {
            Some(campaign) => self.notebooks.entry(campaign.id).or_default().panel = panel,
            None => self.initial_panel = panel,
        }
    }

    fn panel_choice(&self) -> Panel {
        match self.panel_state() {
            PanelState::Auto
            | PanelState::Open(Panel::Compare)
            | PanelState::Closed(Panel::Compare) => {
                if self.notes.len() < 2 {
                    Panel::Outline
                } else {
                    Panel::Compare
                }
            }
            PanelState::Open(panel) | PanelState::Closed(panel) => panel,
        }
    }

    /// The first panel of a campaign: the comparison, open on a wide page.
    pub fn gv_init_panel(&mut self, compare: bool) {
        if self.panel_state() == PanelState::Auto && self.notes.len() > 1 {
            self.initial_panel = match compare {
                true => PanelState::Open(Panel::Compare),
                false => PanelState::Closed(Panel::Compare),
            };
        }
    }

    pub fn gv_left_panel(&self) -> (Panel, bool) {
        if !self.session_open() {
            return (Panel::List, true);
        }
        let open = matches!(self.panel_state(), PanelState::Open(_));
        (self.panel_choice(), open)
    }

    pub fn gv_choose_panel(&mut self, panel: Panel) {
        self.set_panel(PanelState::Open(panel));
    }

    pub fn gv_hide_panel(&mut self) {
        self.set_panel(PanelState::Closed(self.panel_choice()));
    }

    pub fn gv_toggle_panel(&mut self) {
        match self.gv_left_panel() {
            (_, true) => self.gv_hide_panel(),
            (panel, false) => self.gv_choose_panel(panel),
        }
    }

    pub fn toggle_list(&mut self) {
        match self.list_open() {
            true => self.gv_hide_panel(),
            false => self.gv_choose_panel(Panel::List),
        }
    }

    pub fn list_open(&self) -> bool {
        self.panel_state() == PanelState::Open(Panel::List)
    }

    /// The page shows a note, or the form of its details.
    pub fn notebook_visible(&self) -> bool {
        self.on_page
            && self.view == View::Notes
            && (!self.gv_form_open() || self.gv_editing_details())
    }

    pub fn panel_available(&self) -> bool {
        self.view == View::Notes
            && !self.gv_form_open()
            && self.session_open()
            && self.folder.is_some()
            && !self.folder_missing()
    }

    pub fn agenda_open(&self) -> bool {
        self.agenda != Agenda::Closed && (self.panel_available() || self.gv_editing_details())
    }

    pub fn toggle_agenda(&mut self) {
        self.agenda = match self.agenda {
            Agenda::Closed => Agenda::FocusAdd,
            Agenda::FocusAdd | Agenda::Open => Agenda::Closed,
        };
    }

    pub fn gv_panel(&self) -> NotesPanel {
        if self.selected.is_none() && self.notes.is_empty() {
            return NotesPanel::NoSession;
        }
        if self.selected.is_none() || self.current() != self.selected {
            return NotesPanel::NoCurrent;
        }
        let note = self.gv_selected_note();
        let date = note.map(|note| note.date.clone());
        NotesPanel::Note {
            title: note.map_or_else(|| "Notes".to_owned(), Note::label),
            date: date.filter(|date| !date.is_empty()),
        }
    }

    pub fn gv_panel_takes_words(&self) -> bool {
        matches!(self.gv_panel(), NotesPanel::Note { .. }) && self.draft.is_some()
    }

    pub fn fresh_focus_in_panel(&mut self) {
        self.focus_notes = (self.notes_open && self.current().is_some()).then_some(NoteLine::Play);
    }

    /// What Ctrl+J does now.
    pub fn notes_hint(&mut self) -> String {
        if self.form.is_some() {
            return "Press Escape to keep the draft, then press Ctrl+J for Notes.".into();
        }
        let Some(id) = self.current() else {
            let words = match self.resume_offer() {
                Some(_) => "Resume or dismiss the interrupted session before taking notes.",
                None => "Choose a session to play before taking notes.",
            };
            return words.into();
        };
        let other = self.selected.is_some() && self.selected != Some(id);
        let back = if other { " Alt+Left goes back." } else { "" };
        let name = self.gv_note_of(id).map(Note::label);
        let name = name.unwrap_or_else(|| "the current session".to_owned());
        format!("Go to What happened in {name} (Ctrl+J).{back}")
    }

    pub fn toggle_notes(&mut self, on_this_page: bool) {
        self.gv_cancel_note_jump();
        if on_this_page && self.form.is_some() {
            let hint = self.notes_hint();
            if let Some(form) = &mut self.form {
                form.error.get_or_insert(hint);
            }
            return;
        }
        if !on_this_page {
            self.notes_open = !self.notes_open;
            if !self.notes_open {
                return;
            }
        }
        let Some(current) = self.current() else {
            if on_this_page {
                let hint = self.notes_hint();
                self.acts.refuse(hint);
            }
            return;
        };
        if self.selected != Some(current) {
            let previous = self.before_panel.or(self.selected);
            self.select(Some(current));
            if self.selected != Some(current) {
                self.notes_open = false;
                self.wants_sessions_page = true;
                return;
            }
            if !on_this_page {
                self.before_panel = previous;
            }
        }
        self.focus_notes = Some(NoteLine::Play);
        if on_this_page {
            self.view = View::Notes;
        }
    }

    pub fn notes_come_back(&mut self) {
        self.gv_cancel_note_jump();
        if self.selected.is_some() && self.current() == self.selected {
            self.notes_open = true;
            self.refocus_note = true;
        } else if !self.on_page {
            self.toggle_notes(false);
        }
    }
}
