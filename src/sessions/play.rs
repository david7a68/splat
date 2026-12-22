//! The event destination during play and the choice left for a later visit.
//! A saved place never starts play. Only the DM can accept it.
use super::{EventTarget, FolderFault, Sessions};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPlace {
    AddTo(Option<Uuid>),
    Resume(Resume),
}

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

    pub(super) fn after_play(&self) -> EventTarget {
        match self.place() {
            Some(SessionPlace::AddTo(session)) => EventTarget::Chosen(*session),
            _ => EventTarget::Latest,
        }
    }

    pub(super) fn choose(&mut self, choice: Option<SessionPlace>) {
        let target = match &choice {
            None => EventTarget::Latest,
            Some(SessionPlace::AddTo(session)) => EventTarget::Chosen(*session),
            Some(SessionPlace::Resume(place)) => EventTarget::Playing(place.session),
        };
        self.remember(choice);
        self.target(target);
    }

    fn remember(&mut self, choice: Option<SessionPlace>) {
        if let Some(campaign) = &self.campaign {
            if let Some(choice) = choice {
                self.places.insert(campaign.id, choice);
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
        self.choose(Some(SessionPlace::Resume(Resume {
            session,
            label,
            section,
        })));
    }

    pub(super) fn follow_fight(&mut self, book: &super::Book) {
        let reopened = self.reopened_run.take();
        if self.running.is_none() {
            if matches!(
                self.events_to,
                EventTarget::Interrupted(_) | EventTarget::Unassigned
            ) {
                self.target(self.after_play());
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
                let label = self
                    .gv_note_of(id)
                    .map_or_else(|| "Session".into(), |note| note.label());
                self.remember(Some(SessionPlace::Resume(Resume {
                    session: id,
                    label,
                    section: None,
                })));
            }
            self.target(EventTarget::Interrupted(owner));
        } else if matches!(self.events_to, EventTarget::Latest | EventTarget::Chosen(_)) {
            if let Some(id) = self.current()
                && let Some(note) = self.gv_note_of(id)
            {
                let label = note.label();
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
        let Some(note) = self.gv_note_of(session) else {
            return false;
        };
        let label = note.label();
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
        let Some(note) = self.gv_note_of(session) else {
            return false;
        };
        let label = note.label();
        self.choose(Some(SessionPlace::Resume(Resume {
            session,
            label,
            section,
        })));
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

    pub fn dismiss_resume(&mut self, offer: &Resume) {
        if self.resume_offer() != Some(offer) {
            return;
        }
        let next = self
            .latest_destination()
            .is_none()
            .then_some(SessionPlace::AddTo(None));
        self.remember(next);
        if self.events_to == EventTarget::Latest {
            self.target(self.after_play());
        }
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
        if self.resume_blocked(id).is_some() {
            return false;
        }
        self.select(Some(id));
        self.selected == Some(id)
            && self
                .draft
                .as_mut()
                .is_some_and(|draft| draft.check_for_act(id, super::Apply::Now).is_ok())
            && self.begin_play(id, offer.section.clone())
    }

    pub fn gv_start_play(&mut self, id: Uuid) -> bool {
        self.begin_play(id, None)
    }

    pub fn gv_end_play(&mut self) -> bool {
        let free = self.play_lock().is_none();
        if free {
            self.choose(None);
        }
        free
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
