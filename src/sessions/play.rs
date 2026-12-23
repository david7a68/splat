//! The session in play: where its events go, and the place that a restart leaves for the DM.
//! A saved place never starts play. Only the DM can accept it.
use super::{Book, EventTarget, FolderFault, Sessions};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlace {
    Resume(Resume),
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
    fn place(&self) -> Option<&SessionPlace> {
        self.places.get(&self.campaign.as_ref()?.id)
    }

    pub(super) fn choose(&mut self, choice: Option<Resume>) {
        let target = match &choice {
            None => EventTarget::Latest,
            Some(place) => EventTarget::Playing(place.session),
        };
        self.remember(choice);
        self.target(target);
    }

    fn remember(&mut self, choice: Option<Resume>) {
        if let Some(campaign) = &self.campaign {
            if let Some(choice) = choice {
                self.acts.changed(PLAY);
                self.places
                    .insert(campaign.id, SessionPlace::Resume(choice));
            } else {
                self.places.remove(&campaign.id);
            }
        }
    }

    pub(super) fn target(&mut self, target: EventTarget) {
        self.events_to = target;
        self.next_event = None;
        if self.notes_open && self.current() != self.selected {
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
        let section = self
            .resume_offer()
            .filter(|place| place.session == session)
            .and_then(|place| place.section.clone());
        self.choose(Some(Resume {
            session,
            label,
            section,
        }));
    }

    pub(super) fn follow_fight(&mut self, book: &super::Book) {
        let reopened = self.reopened_run.take();
        if self.running.is_none() {
            if matches!(
                self.events_to,
                EventTarget::Interrupted(_) | EventTarget::Unassigned
            ) {
                self.target(EventTarget::Latest);
            }
            return;
        }
        if let Some(run) = reopened {
            let owner = match run {
                ReopenedRun::Saved(session) => session,
                ReopenedRun::FromEvent(id) => book.run_session(id),
            };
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
        } else if self.events_to == EventTarget::Latest {
            if let Some(id) = self.current()
                && let Some(label) = self.label_of(id)
            {
                self.play_for_activity(id, label);
            } else {
                self.target(EventTarget::Unassigned);
            }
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
        match self.place()? {
            SessionPlace::Resume(place) if self.explicit_play() == Some(place.session) => {
                Some(place)
            }
            _ => None,
        }
    }

    pub fn resume_offer(&self) -> Option<&Resume> {
        match self.place()? {
            SessionPlace::Resume(place) if self.explicit_play().is_none() => Some(place),
            _ => None,
        }
    }

    pub fn keep_section(&mut self, session: Uuid, section: Section) {
        if self.explicit_play() == Some(session)
            && let Some(campaign) = &self.campaign
            && let Some(SessionPlace::Resume(place)) = self.places.get_mut(&campaign.id)
        {
            place.section = Some(section);
        }
    }

    /// `None`: Splat has no record of its play, and it is not one of the sessions to come.
    pub fn stage(&self, id: Uuid, book: &Book) -> Option<Stage> {
        if matches!(self.place(), Some(SessionPlace::Resume(place)) if place.session == id) {
            return Some(Stage::InPlay);
        }
        let shape = book.shape();
        let mut events = shape.of_session(Some(id)).iter();
        let fought = events.any(|at| book.events()[*at].run.is_some());
        let written = self.folder_read.was_played(id);
        if fought || self.ended.contains(&id) || written == Some(true) {
            return Some(Stage::Played);
        }
        let at = self.place_of(id).filter(|_| written.is_some())?;
        let to_come = crate::hermetic::today() <= self.notes[at].date;
        (at == 0 || to_come).then_some(Stage::Planned)
    }

    /// The date of a session that was played, when it is not in play and the date is past.
    pub fn played_on(&self, id: Uuid, book: &Book) -> Option<&str> {
        let date = &self.notes[self.place_of(id)?].date;
        let past = *date < crate::hermetic::today();
        (past && self.stage(id, book) == Some(Stage::Played)).then_some(date)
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
        let Some(note) = self.gv_note_of(session) else {
            return Some("Splat cannot find this note.");
        };
        if !note.also.is_empty() {
            return Some("Two files claim this session. Choose one on the Session page first.");
        }
        let path = note.path.clone();
        (matches!(self.folder_error, Some(FolderFault::Missing(_)))
            || self.folder_read.note_print(&path).is_none())
        .then_some("Splat cannot read this note. Check the Session page.")
    }

    pub fn resume_play(&mut self, offer: &Resume) -> bool {
        if self.resume_offer() != Some(offer) {
            return false;
        }
        let id = offer.session;
        if self.form.is_some() {
            self.refresh();
        } else {
            self.scan_folder();
        }
        self.resume_blocked(id).is_none() && self.play_at(offer)
    }

    fn play_at(&mut self, place: &Resume) -> bool {
        let id = place.session;
        self.select(Some(id));
        self.selected == Some(id)
            && self
                .draft
                .as_mut()
                .is_some_and(|draft| draft.check_for_act(id).is_ok())
            && self.begin_play(id, place.section.clone())
    }

    pub fn gv_start_play(&mut self, id: Uuid) -> bool {
        self.begin_play(id, None)
    }

    /// Play ends, also play that waits for the DM after a restart. The session opens, with an
    /// Undo that plays it again from the same place.
    pub fn gv_end_play(&mut self) -> bool {
        if self.play_lock().is_some() {
            return false;
        }
        let place = self.place().cloned();
        self.choose(None);
        if let Some(SessionPlace::Resume(place)) = place
            && let Some(label) = self.label_of(place.session)
        {
            let id = place.session;
            self.ended.insert(id);
            self.open(id);
            let words = format!("Play of “{label}” ended.");
            self.acts.done(PLAY, words, "Resume play", move |sessions| {
                match sessions.resume_blocked(id) {
                    Some(reason) => Err(reason.to_owned()),
                    None if sessions.play_at(&place) => Ok(()),
                    None => Err("Splat could not open this session.".to_owned()),
                }
            });
            self.acts.owned_by(id);
        }
        true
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

    pub fn restore_run(&mut self, id: Uuid, (saved, session): (Uuid, Option<Uuid>)) {
        self.reopened_run = Some(if saved == id {
            ReopenedRun::Saved(session)
        } else {
            ReopenedRun::FromEvent(id)
        });
    }

    pub fn run_destination(&self) -> Option<Uuid> {
        if let EventTarget::Interrupted(owner) = self.events_to {
            return owner;
        }
        self.destination().unwrap_or_else(|| self.current())
    }
}

pub(super) enum ReopenedRun {
    Saved(Option<Uuid>),
    FromEvent(Uuid),
}
