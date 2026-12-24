//! The session in play: where its events go, and the place that a restart leaves for the DM.
//! A saved place never starts play. Only the DM can accept it.
use super::{Book, EventTarget, FolderFault, Form, Sessions, View};
use serde::{Deserialize, Serialize};
use splat_content_ui::note_draft::Refused;
use splat_content_ui::note_template::Date;
use splat_content_ui::requests::Ask;
use uuid::Uuid;

/// The form in the UI state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPlace {
    pub resume: Resume,
}

/// Where a session stands, for its title and its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Planned,
    InPlay,
    Played,
}

impl Stage {
    pub fn word(self) -> &'static str {
        match self {
            Self::Planned => "Planned",
            Self::InPlay => "In play",
            Self::Played => "Played",
        }
    }
}

/// The session that the DM screen shows. The bar and each tile read this one answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnScreen {
    /// It is in play, and the tiles write in its note. The note can be missing.
    Playing(Uuid),
    /// It is not in play. The tiles read its note.
    Next(Uuid),
    /// The campaign has no session.
    Nothing,
}

impl OnScreen {
    pub fn session(self) -> Option<Uuid> {
        match self {
            Self::Playing(id) | Self::Next(id) => Some(id),
            Self::Nothing => None,
        }
    }
}

/// What `Play session` asks before play starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayQuestion {
    /// The play of another session has not ended.
    Waits(Resume),
    /// It was played, and its date is past.
    PlayedOn(String),
}

/// The result of End play. It ends when play starts again.
const PLAY: &str = "play";
pub(super) const NO_FILE: &str = "Splat cannot find this note.";

/// The session that goes in play with a fight, checked by `play_with_fight`.
pub struct FightPlays(Resume);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    pub session: Uuid,
    pub label: String,
    pub section: Option<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub words: String,
    pub repeated: bool,
}

impl Sessions {
    pub(super) fn place(&self) -> Option<&Resume> {
        let place = self.places.get(&self.campaign.as_ref()?.id)?;
        Some(&place.resume)
    }

    pub(super) fn choose(&mut self, choice: Option<Resume>) {
        self.interrupted = None;
        let target = match &choice {
            None => EventTarget::Latest,
            Some(place) => EventTarget::Playing(place.session),
        };
        self.remember(choice);
        self.target(target);
    }

    /// The one place where a session goes in play or out of it.
    pub(super) fn remember(&mut self, choice: Option<Resume>) {
        let Some(campaign) = &self.campaign else {
            return;
        };
        let next = choice.as_ref().map(|place| place.session);
        let last = match choice {
            Some(resume) => {
                self.acts.changed(PLAY);
                self.deleted_play = None;
                self.places.insert(campaign.id, SessionPlace { resume })
            }
            None => self.places.remove(&campaign.id),
        };
        let last = last.map(|place| place.resume.session);
        self.ended.extend(last.filter(|last| Some(*last) != next));
    }

    pub(super) fn target(&mut self, target: EventTarget) {
        self.events_to = target;
        self.next_event = None;
        if self.notes_open && self.notes_session() != self.selected {
            self.notes_open = false;
        }
    }

    pub fn play_blocked(&mut self, session: Option<Uuid>) -> Option<&'static str> {
        let lock = self.play_lock()?;
        let owner = self.run_destination();
        (session.is_none() || owner.is_some() && owner != session).then_some(lock)
    }

    pub(super) fn play_for_activity(&mut self, session: Uuid, label: String) {
        if self.explicit_play() == Some(session) {
            return;
        }
        self.choose(Some(self.start_of(session, label)));
    }

    /// Play of a session goes on where it waits.
    fn start_of(&self, session: Uuid, label: String) -> Resume {
        let waits = self.resume_offer().filter(|place| place.session == session);
        Resume {
            session,
            label,
            section: waits.and_then(|place| place.section.clone()),
        }
    }

    pub(super) fn follow_fight(&mut self, book: &super::Book) {
        let Some(run) = self.running else {
            if matches!(
                self.events_to,
                EventTarget::Interrupted(_) | EventTarget::Unassigned
            ) {
                self.target(EventTarget::Latest);
            }
            return;
        };
        if self.events_to != EventTarget::Latest {
            return;
        }
        // Also when the DM takes its end back.
        if let Some(of) = self.interrupted.as_ref().filter(|of| of.run == run) {
            let owner = of.owner.unwrap_or_else(|| book.run_session(run));
            if let Some(id) = owner
                && self.resume_offer().is_none_or(|place| place.session != id)
            {
                let label = self.label_of(id).unwrap_or_else(|| "Session".into());
                self.remember(Some(Resume {
                    session: id,
                    label,
                    section: None,
                }));
            }
            self.target(EventTarget::Interrupted(owner));
        } else if let Some(id) = self.current()
            && let Some(label) = self.label_of(id)
        {
            self.play_for_activity(id, label);
        } else {
            self.target(EventTarget::Unassigned);
        }
    }

    pub fn switch_play(&mut self, session: Uuid) -> bool {
        if self.play_blocked(Some(session)).is_some() {
            return false;
        }
        let Some(label) = self.label_of(session) else {
            return false;
        };
        self.play_for_activity(session, label);
        true
    }

    pub(super) fn begin_play(&mut self, session: Uuid, section: Option<Section>) -> bool {
        if self.selected != Some(session)
            || self.draft.is_none()
            || self.gv_locked()
            || self.play_blocked(Some(session)).is_some()
        {
            return false;
        }
        let Some(label) = self.label_of(session) else {
            return false;
        };
        self.choose(Some(Resume {
            session,
            label,
            section,
        }));
        true
    }

    pub fn live_place(&self) -> Option<&Resume> {
        self.place()
            .filter(|place| self.explicit_play() == Some(place.session))
    }

    pub fn resume_offer(&self) -> Option<&Resume> {
        self.place().filter(|_| self.explicit_play().is_none())
    }

    /// The session that the Session page, the DM screen and the Notes panel show until the DM opens
    /// one: play, also when it waits and its file is gone, then the form that the last run left
    /// open, then the session of today or the newest.
    pub(super) fn opens_with(&self) -> Option<Uuid> {
        let here = |id: &Uuid| self.place_of(*id).is_some();
        let play = self.place().map(|place| place.session);
        let play = play.filter(|id| self.explicit_play().is_none() || here(id));
        let form = self.form.as_ref().filter(|form| form.recovered);
        let form = form.and_then(Form::owner).filter(here);
        play.or(form).or_else(|| self.latest_destination())
    }

    pub fn on_screen(&mut self) -> OnScreen {
        self.note_places();
        match self.explicit_play() {
            Some(id) => OnScreen::Playing(id),
            None => self.opens_with().map_or(OnScreen::Nothing, OnScreen::Next),
        }
    }

    /// The session of today, or the newest, while the play of another one waits.
    pub fn gv_instead(&mut self) -> Option<Uuid> {
        self.note_places();
        self.resume_offer()?;
        self.latest_destination()
    }

    pub fn keep_section(&mut self, session: Uuid, section: Section) {
        if self.explicit_play() == Some(session)
            && let Some(campaign) = &self.campaign
            && let Some(place) = self.places.get_mut(&campaign.id)
        {
            place.resume.section = Some(section);
        }
    }

    /// `None`: Splat has no record of its play, and it is not one of the sessions to come.
    pub fn stage(&self, id: Uuid, book: &Book) -> Option<Stage> {
        if self.place().is_some_and(|place| place.session == id) {
            return Some(Stage::InPlay);
        }
        let written = self.folder_read.was_played(id);
        if book.shape().fought(id) || self.ended.contains(&id) || written == Some(true) {
            return Some(Stage::Played);
        }
        let at = self.place_of(id).filter(|_| written.is_some())?;
        (at == 0 || self.past_date(at) == Some(false)).then_some(Stage::Planned)
    }

    /// The word of a row. Most rows of a long list were played: only the others say it.
    pub fn row_stage(&self, id: Uuid, book: &Book) -> Option<Stage> {
        self.stage(id, book).filter(|stage| *stage != Stage::Played)
    }

    /// `None`: the note has no date that Splat can read.
    fn past_date(&self, at: usize) -> Option<bool> {
        let date = &self.notes[at].date;
        Date::parse(date).map(|_| *date < crate::hermetic::today())
    }

    /// The date of a session that was played, when it is not in play and the date is past.
    pub fn played_on(&self, id: Uuid, book: &Book) -> Option<&str> {
        let at = self.place_of(id)?;
        let asks = self.past_date(at) == Some(true) && self.stage(id, book) == Some(Stage::Played);
        asks.then_some(&self.notes[at].date)
    }

    pub fn play_question(&self, id: Uuid, book: &Book) -> Option<PlayQuestion> {
        if let Some(offer) = self.resume_offer().filter(|offer| offer.session != id) {
            return Some(PlayQuestion::Waits(offer.clone()));
        }
        let date = self.played_on(id, book)?;
        Some(PlayQuestion::PlayedOn(date.to_owned()))
    }

    pub fn resume_blocked(&mut self, session: Uuid) -> Option<&'static str> {
        if let Some(reason) = self.play_blocked(Some(session)) {
            return Some(reason);
        }
        if self.gv_locked() || self.draft_held() {
            return Some("Finish editing the open note first.");
        }
        self.note_blocked(session)
    }

    /// Why Splat cannot tell which file is the note of this session.
    fn note_blocked(&mut self, session: Uuid) -> Option<&'static str> {
        let Some(note) = self.gv_note_of(session) else {
            return Some(NO_FILE);
        };
        if !note.also.is_empty() {
            return Some("Two files claim this session. Choose one on the Session page first.");
        }
        let path = note.path.clone();
        (matches!(self.folder_error, Some(FolderFault::Missing(_)))
            || self.folder_read.note_print(&path).is_none())
        .then_some("Splat cannot read this note. Check the Session page.")
    }

    /// Why play did not go on, for the page to say.
    pub fn resume_play(&mut self, offer: &Resume) -> Result<(), String> {
        if self.resume_offer() != Some(offer) {
            return Err("This play ended or moved to another session.".to_owned());
        }
        // Resume in the Notes panel goes on in that panel.
        let notes = self.notes_open;
        let resumed = self.play_at(offer);
        self.notes_open = notes;
        self.fresh_focus_in_panel();
        resumed
    }

    /// `Play session` on the DM screen.
    pub fn play_shown(&mut self, session: Uuid) -> Result<(), String> {
        self.play_at(&Resume {
            session,
            label: String::new(),
            section: None,
        })
    }

    /// A fight on the DM screen takes the session of the screen in play with it. This only asks:
    /// the error says why neither starts, and `None` that no play starts. Play needs no open note
    /// here, so words that wait in another note do not stop the fight.
    pub fn play_with_fight(&mut self) -> Result<Option<FightPlays>, String> {
        let OnScreen::Next(id) = self.on_screen() else {
            return Ok(None);
        };
        // An open form keeps the folder unread, and a sync can change it at any time.
        self.refresh();
        let blocked = self.play_blocked(Some(id));
        let blocked = blocked.or_else(|| self.note_blocked(id));
        let ready = blocked.map_or_else(|| self.label_of(id).ok_or(NO_FILE), Err);
        let label = ready.map_err(|why| format!("The fight did not start. {why}"))?;
        Ok(Some(FightPlays(self.start_of(id, label))))
    }

    /// The fight is open, and nothing can stop its session now. The answer is that session, and
    /// the words that play started.
    pub fn fight_plays(&mut self, FightPlays(place): FightPlays) -> (Uuid, String) {
        let started = format!("Play of “{}” started.", place.label);
        let session = place.session;
        self.choose(Some(place));
        (session, started)
    }

    fn play_at(&mut self, place: &Resume) -> Result<(), String> {
        const NOT_OPEN: &str = "Splat could not open this session.";
        let id = place.session;
        // The session shows first, so that the answer stands with it. A form with words stays open.
        self.view = View::Notes;
        self.form.take_if(|form| !form.changed());
        match self.form {
            Some(_) => self.refresh(),
            None => self.scan_folder(),
        }
        if self.place_of(id).is_some() {
            self.select(Some(id));
        }
        if let Some(reason) = self.resume_blocked(id) {
            return Err(reason.to_owned());
        }
        let draft = self.draft.as_mut().filter(|_| self.selected == Some(id));
        let ready = draft.ok_or(NOT_OPEN)?.check_for_act(id);
        ready.map_err(|why| match why {
            Refused::Missing(_) => {
                "The file of this session moved. Close its form, then resume again.".to_owned()
            }
            why => why.words(),
        })?;
        let played = self.begin_play(id, place.section.clone());
        played.then_some(()).ok_or_else(|| NOT_OPEN.to_owned())
    }

    pub fn gv_start_play(&mut self, id: Uuid) -> bool {
        self.begin_play(id, None)
    }

    /// Play ends, also play that waits for the DM after a restart. The session opens where it can.
    /// The result has an Undo that plays the session again from the same place. It belongs to the
    /// page, so each session and view shows it until play starts again.
    pub fn gv_end_play(&mut self) -> bool {
        if self.play_lock().is_some() {
            return false;
        }
        let place = self.place().cloned();
        self.choose(None);
        if let Some(place) = place {
            let id = place.session;
            let label = self.label_of(id).unwrap_or_else(|| place.label.clone());
            if self.place_of(id).is_some() {
                self.open(id);
            } else if self.draft.is_none() {
                self.select(self.opens_with());
            }
            let words = format!("Play of “{label}” ended.");
            let undo = move |sessions: &mut Self| sessions.play_at(&place);
            self.acts.done(PLAY, words, "Resume play", undo);
            self.acts.owned_by(super::files::EACH_PAGE);
            if self.place_of(id).is_some() {
                let write = move |sessions: &mut Self| sessions.write_what_happened(id);
                self.acts.offer("Write what happened", write);
            }
            if self.place_of(id) == Some(0) {
                let next = Self::gv_start_new_session;
                self.acts.offer("Prepare the next session", next);
            }
        }
        true
    }

    /// The keyboard goes to a new line at the end of `What happened`, as Ctrl+J does.
    fn write_what_happened(&mut self, session: Uuid) {
        let found = self.place_of(session).ok_or(NO_FILE);
        if let Err(why) = found.and_then(|_| self.gv_go_to_note(session)) {
            return self.acts.refuse(why);
        }
        let opened = self.draft.is_some();
        self.focus_notes = opened.then_some(super::note::NoteLine::Play);
        self.asks.push(Ask::SessionsPage);
    }

    pub fn gv_explicit_play(&mut self) -> Option<Uuid> {
        self.explicit_play()
            .filter(|id| self.note_places().contains_key(id))
    }

    pub(super) fn explicit_play(&self) -> Option<Uuid> {
        match self.events_to {
            EventTarget::Playing(id) => Some(id),
            _ => None,
        }
    }

    pub fn restore_run(&mut self, run: Uuid, (saved, session): (Uuid, Option<Uuid>)) {
        let owner = (saved == run).then_some(session);
        self.interrupted = Some(Interrupted { run, owner });
    }

    /// The interrupted fight goes on in a copy of its file, which has its own id.
    pub fn adopt_run_file(&mut self, previous: Uuid, current: Uuid) {
        if let Some(of) = self.interrupted.as_mut().filter(|of| of.run == previous) {
            of.run = current;
        }
    }

    pub fn run_destination(&self) -> Option<Uuid> {
        if let EventTarget::Interrupted(owner) = self.events_to {
            return owner;
        }
        self.destination().unwrap_or_else(|| self.current())
    }
}

pub(super) struct Interrupted {
    run: Uuid,
    /// The session that it was in, or none. Not known: the event of the fight says it.
    owner: Option<Option<Uuid>>,
}
