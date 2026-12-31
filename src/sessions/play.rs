//! The session in play: where its events go, and the place that a restart leaves for the DM.
//! A saved place never starts play. Only the DM can accept it.
use super::evening::Before;
use super::plan::two_files;
use super::{Book, EventTarget, FolderFault, Form, Sessions, View};
use crate::design::ResultOrder;
use crate::design::memo::Revision;
use crate::timeline::Event;
use serde::{Deserialize, Serialize};
use splat_campaign::file_batch::Print;
use splat_content_ui::note_template::Date;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    rc::Rc,
    sync::Arc,
};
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

/// The session in play and what Splat remembers of play. It is one value, so the Undo of a start
/// puts all of it back.
#[derive(Clone, Default)]
pub struct Play {
    pub places: BTreeMap<Uuid, SessionPlace>,
    pub(super) next_event: Option<Option<Uuid>>,
    pub(super) events_to: EventTarget,
    /// The sessions of each campaign whose play ended, also before a restart. A copy of a campaign
    /// has sessions with the same IDs.
    pub ended: BTreeMap<Uuid, Arc<BTreeSet<Uuid>>>,
    /// Those that ended while Splat was open.
    pub(super) ended_now: HashSet<Uuid>,
    /// The session whose play started, until its rests have their order. It stays after End play
    /// while the Timeline cannot take the order.
    pub started: Option<Uuid>,
    /// The World notes from before the last play that began, for what the evening made.
    pub(super) before: Option<Rc<Before>>,
    /// Play that waited in a session that the DM deleted. The Undo of the delete takes it back,
    /// and play of another session ends it.
    pub(super) deleted: Option<Resume>,
    /// The fight that a restart interrupted. It keeps its session until the DM chooses play.
    pub(super) interrupted: Option<Interrupted>,
}

/// A start of play that the DM can take back while nothing was written in its session.
pub(super) struct Started {
    session: Uuid,
    /// The play and the Notes panel from before.
    before: (Play, bool),
    /// The note, as Splat read it, and the events of the session.
    note: Option<Print>,
    events: Vec<Event>,
    /// The rests that waited for their order. An order can change HP.
    rests: crate::timeline::WaitingRests,
    /// The changes of trackers that the session had. The first look after the start fills it.
    amounts: Option<Vec<String>>,
    /// The book and the trackers as last compared.
    seen: Option<(Revision, Revision)>,
    /// A recording is of the session, also after it stops.
    pub(super) recorded: bool,
    /// What the book and the trackers have now that they did not have at the start.
    written: Option<&'static str>,
}

const CHANGED: &str = "Something was written in this session since play started. Use End play.";
const GONE: &str = "The session that was in play before has no note now. Use End play.";
const RESTED: &str = "A long rest counts since play started, and it can change HP. Use End play.";

/// What `Play session` asks before play starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayQuestion {
    /// The play of another session has not ended.
    Waits(Resume),
    /// It was played, and its date is past.
    PlayedOn(String),
}

/// The result of End play, or of the start of play. It ends when play starts or ends again.
pub(super) const PLAY: &str = "play";
pub(super) const NOT_OPEN: &str = "Splat could not open this session.";
pub(super) const NO_FILE: &str = "Splat cannot find this note.";

pub fn fight_refusal(why: &str) -> String {
    format!("The fight did not start. {why}")
}

/// The session that goes in play with a fight, checked by `play_with_fight`.
pub struct FightPlays(Resume);

/// A question can stay open while sync removes a session from the list.
pub struct FightFile {
    id: Uuid,
    path: std::path::PathBuf,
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
    pub(super) fn place(&self) -> Option<&Resume> {
        let place = self.play.places.get(&self.campaign.as_ref()?.id)?;
        Some(&place.resume)
    }

    pub(super) fn choose(&mut self, choice: Option<Resume>) {
        self.play.interrupted = None;
        let target = match &choice {
            None => EventTarget::Latest,
            Some(place) => {
                if self.in_play() != Some(place.session) {
                    self.play.started = Some(place.session);
                }
                EventTarget::Playing(place.session)
            }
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
                // Another section of the session in play leaves the start and its Undo.
                if self.explicit_play() != next {
                    self.acts.changed(PLAY);
                    self.acts.settle_all();
                    self.play.before = None;
                }
                self.play.deleted = None;
                self.play
                    .places
                    .insert(campaign.id, SessionPlace { resume })
            }
            None => self.play.places.remove(&campaign.id),
        };
        let last = last.map(|place| place.resume.session);
        let ended = Arc::make_mut(self.play.ended.entry(campaign.id).or_default());
        if let Some(next) = next {
            ended.remove(&next);
        }
        if let Some(last) = last.filter(|last| Some(*last) != next) {
            ended.insert(last);
            self.play.ended_now.insert(last);
        }
    }

    pub(super) fn target(&mut self, target: EventTarget) {
        self.play.events_to = target;
        self.play.next_event = None;
        // After the end of a fight whose play waits, the panel stays with the offer to resume.
        let moved = self.notes_session() != self.selected && self.resume_offer().is_none();
        self.notes_open &= !moved;
    }

    pub fn play_blocked(&mut self, session: Option<Uuid>) -> Option<&'static str> {
        if let Some(why) = session.and_then(|id| self.session_use_blocked(id)) {
            return Some(why);
        }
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
        let waits = self.resume_offer().or(self.play.deleted.as_ref());
        let waits = waits.filter(|place| place.session == session);
        Resume {
            session,
            label,
            section: waits.and_then(|place| place.section.clone()),
        }
    }

    pub(super) fn follow_fight(&mut self, book: &super::Book) {
        let Some(run) = self.running else {
            if matches!(
                self.play.events_to,
                EventTarget::Interrupted(_) | EventTarget::Unassigned
            ) {
                self.target(EventTarget::Latest);
            }
            return;
        };
        if self.play.events_to != EventTarget::Latest {
            return;
        }
        // Also when the DM takes its end back.
        if let Some(of) = self.play.interrupted.as_ref().filter(|of| of.run == run) {
            let owner = of.owner.unwrap_or_else(|| book.run_session(run));
            if let Some(id) = owner
                && self.resume_offer().is_none_or(|place| place.session != id)
            {
                let label = self.distinct_name(id).unwrap_or_else(|| "Session".into());
                self.remember(Some(self.start_of(id, label)));
            }
            self.target(EventTarget::Interrupted(owner));
        } else if let Some(id) = self.current()
            && self.session_use_blocked(id).is_none()
            && let Some(label) = self.distinct_name(id)
        {
            self.play_for_activity(id, label);
        } else {
            self.target(EventTarget::Unassigned);
        }
    }

    pub fn live_place(&self) -> Option<&Resume> {
        self.place()
            .filter(|place| self.explicit_play() == Some(place.session))
    }

    pub fn resume_offer(&self) -> Option<&Resume> {
        self.place().filter(|_| self.explicit_play().is_none())
    }

    /// The session of the play that goes on or waits, also when its file is gone, else of the form
    /// that the last run left open.
    fn left_open(&self) -> Option<Uuid> {
        let here = |id: &Uuid| self.place_of(*id).is_some();
        let play = self.in_play();
        let play = play.filter(|id| self.explicit_play().is_none() || here(id));
        let form = self.form.as_ref().filter(|form| form.recovered);
        play.or_else(|| form.and_then(Form::owner).filter(here))
    }

    /// The session that the Session page and the DM screen show until the DM opens one: the one
    /// left open, else the session of today or the newest. After the play of today ended, a newer
    /// session that the DM made for the next evening comes first, unless its date is past.
    pub(super) fn opens_with(&self) -> Option<Uuid> {
        self.left_open().or_else(|| {
            let latest = self.latest_destination()?;
            let newest = self.notes.first().map(|note| note.id);
            let next = newest.filter(|id| self.play_ended(latest) && !self.play_ended(*id));
            let next = next.filter(|_| self.past_date(0) != Some(true));
            next.or(Some(latest))
        })
    }

    /// The session that takes the words of Ctrl+J. The open session whose play ended keeps them, also
    /// after midnight, but not from a session of today that waits for its play.
    pub(super) fn takes_notes(&self) -> Option<Uuid> {
        let today = self.days.get(&crate::hermetic::today());
        let next = today.is_some_and(|id| !self.play_ended(*id));
        let past = |id| self.place_of(id).and_then(|at| self.past_date(at)) == Some(true);
        let now = |id: &Uuid| self.play.ended_now.contains(id) && self.play_ended(*id);
        let ended = self.selected.filter(now);
        let ended = ended.filter(|id| !(next && past(*id)));
        let last = self.left_open().or(ended);
        last.or_else(|| self.latest_destination())
    }

    /// The DM ended its play, or played another session after it, and did not start it again. This
    /// says which session Splat opens. Words, a recording or a fight do not end play: the DM can
    /// write them before it and during it. They only say that a session was played, in `stage`.
    pub(super) fn play_ended(&self, id: Uuid) -> bool {
        self.ended_here().is_some_and(|ended| ended.contains(&id))
    }

    pub(super) fn ended_here(&self) -> Option<&BTreeSet<Uuid>> {
        let ended = self.play.ended.get(&self.campaign.as_ref()?.id)?;
        Some(ended)
    }

    pub fn on_screen(&mut self) -> OnScreen {
        match self.explicit_play() {
            Some(id) => OnScreen::Playing(id),
            None => self.opens_with().map_or(OnScreen::Nothing, OnScreen::Next),
        }
    }

    /// The session of today, or the newest, while the play of another one waits.
    pub fn gv_instead(&mut self) -> Option<Uuid> {
        self.resume_offer()?;
        self.latest_destination()
    }

    pub fn keep_section(&mut self, session: Uuid, section: Section) {
        if self.explicit_play() == Some(session)
            && let Some(campaign) = &self.campaign
            && let Some(place) = self.play.places.get_mut(&campaign.id)
        {
            place.resume.section = Some(section);
        }
    }

    /// A session was played when its play ended, or when it has a fight, a recording or words under
    /// What happened. `None`: Splat has no record of its play, and it is not one of the sessions to
    /// come.
    pub fn stage(&self, id: Uuid, book: &Book) -> Option<Stage> {
        self.stage_while(id, &[self.in_play()], book)
    }

    /// `stage`, when these sessions are in play.
    fn stage_while(&self, id: Uuid, playing: &[Option<Uuid>], book: &Book) -> Option<Stage> {
        if playing.contains(&Some(id)) {
            return Some(Stage::InPlay);
        }
        if self.record_of_play(id, book)? {
            return Some(Stage::Played);
        }
        let at = self.place_of(id)?;
        (at == 0 || self.past_date(at) == Some(false)).then_some(Stage::Planned)
    }

    fn record_of_play(&self, id: Uuid, book: &Book) -> Option<bool> {
        if self.play_ended(id) || book.shape().fought(id) {
            Some(true)
        } else {
            self.folder_read.was_played(id)
        }
    }

    /// Splat has a record of its play, or the DM plays it now.
    pub(super) fn has_play(&self, id: Uuid, book: &Book) -> bool {
        matches!(self.stage(id, book), Some(Stage::InPlay | Stage::Played))
    }

    /// The DM still has to play it, so a rest in it waits. Without a record of its play it is to
    /// come, also after its date, until a newer session has one. A note that Splat did not read yet
    /// is to come too.
    pub fn is_to_come(&self, session: Option<Uuid>, book: &Book) -> bool {
        session.is_some_and(self.to_come_while(&[self.in_play()], book))
    }

    /// Of the sessions with a waiting rest, those that are already over.
    pub fn sessions_over(&self, waiting: &[Uuid], book: &Book) -> HashSet<Uuid> {
        let playing = [self.in_play()];
        let waits = self.to_come_while(&playing, book);
        waiting.iter().copied().filter(|&id| !waits(id)).collect()
    }

    /// Whether a long rest counts for the starting HP of its session, as the DM says now.
    pub fn count_rest(&self, book: &mut Book, rest: &str, counts: bool) {
        let session = book.position(rest).and_then(|at| book.events()[at].session);
        let to_come = self.is_to_come(session, book);
        book.set_restores(rest, counts, to_come);
    }

    pub fn in_play(&self) -> Option<Uuid> {
        self.place().map(|place| place.session)
    }

    /// Of the sessions in `waiting`, those whose rests take their order from the play of `plays`,
    /// the oldest first: itself, and at the start of play the older ones that waited for it. Only
    /// this gives a waiting rest its order. A session that was over before has none, but for one of
    /// today or later: words in its note do not say that its play ended.
    pub fn ordered_by(&self, waiting: &[Uuid], plays: Uuid, book: &Book) -> Vec<Uuid> {
        let place = self.in_play();
        let before = place.filter(|id| *id != plays);
        let goes_on = place == Some(plays) && self.play.started != place;
        let playing = [before, Some(plays)];
        let was = self.to_come_while(&playing[..1], book);
        let now = self.to_come_while(&playing, book);
        let past = self.place_of(plays).and_then(|at| self.past_date(at));
        let own = [place, self.play.started].contains(&Some(plays))
            || past == Some(false) && !self.play_ended(plays);
        let ends = |id: &Uuid| own && *id == plays || !goes_on && was(*id) && !now(*id);
        let mut ordered: Vec<_> = waiting.iter().copied().filter(ends).collect();
        ordered.sort_by_key(|id| std::cmp::Reverse(self.place_of(*id)));
        ordered.dedup();
        ordered
    }

    /// The notes are newest first. Find the newest play once for all the rests that wait.
    fn to_come_while(&self, playing: &[Option<Uuid>], book: &Book) -> impl Fn(Uuid) -> bool {
        let newest = std::cell::LazyCell::new(move || {
            self.notes.iter().position(|note| {
                playing.contains(&Some(note.id)) || self.record_of_play(note.id, book) == Some(true)
            })
        });
        move |id| match self.stage_while(id, playing, book) {
            Some(stage) => stage == Stage::Planned,
            None if self.folder_read.was_played(id).is_none() => true,
            None => self
                .place_of(id)
                .is_none_or(|at| newest.is_none_or(|played| at <= played)),
        }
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

    /// Why the play of this session cannot start or go on. Play writes in no note, so words that wait
    /// for the DM's choice do not stop it, in this note or in another one.
    pub fn resume_blocked(&mut self, session: Uuid) -> Option<String> {
        let blocked = self.play_blocked(Some(session)).map(str::to_owned);
        blocked.or_else(|| self.note_blocked(session))
    }

    /// Why Splat cannot tell which file is the note of this session.
    pub(super) fn note_blocked(&mut self, session: Uuid) -> Option<String> {
        let Some(note) = self.gv_note_of(session) else {
            return Some(NO_FILE.to_owned());
        };
        let path = note.path.clone();
        if !note.also.is_empty() {
            let also = note.also.clone();
            let both = two_files(&path, &also, self.campaign_root().as_deref());
            return Some(format!("{both} Choose on the Session page first."));
        }
        (matches!(self.folder_error, Some(FolderFault::Missing(_)))
            || self.folder_read.note_print(&path).is_none())
        .then(|| "Splat cannot read this note. Check the Session page.".to_owned())
    }

    /// The name of the session that can go in play now, or why it cannot.
    fn can_play(&mut self, session: Uuid) -> Result<String, String> {
        match self.resume_blocked(session) {
            Some(why) => Err(why),
            None => self
                .distinct_name(session)
                .ok_or_else(|| NO_FILE.to_owned()),
        }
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

    /// `Play session`, on each page.
    pub fn play_shown(&mut self, session: Uuid, book: &Book) -> Result<(), String> {
        let before = (self.play.clone(), self.notes_open);
        let goes_on = self.explicit_play() == Some(session);
        self.play_at(&self.start_of(session, String::new()))?;
        if goes_on {
            return Ok(());
        }
        self.undo_play = Some(Started {
            session,
            before,
            note: self.print_of(session),
            events: events_of(session, book),
            rests: book.before_play(),
            amounts: None,
            seen: None,
            recorded: false,
            written: None,
        });
        let label = self.distinct_name(session).unwrap_or_default();
        let words = format!("Play of “{label}” started.");
        self.acts
            .done(PLAY, words, "Undo start of play", Self::undo_start);
        self.acts.owned_by(super::files::EACH_PAGE);
        Ok(())
    }

    fn print_of(&mut self, session: Uuid) -> Option<Print> {
        let path = self.gv_note_of(session)?.path.clone();
        self.folder_read.note_print(&path)
    }

    /// Compare the events and the amounts of the session with those at its start, after each change
    /// of the book and the trackers. What the DM took back does not count.
    pub fn follow_start(
        &mut self,
        book: &Book,
        trackers: Revision,
        amounts: impl FnOnce(Uuid) -> Vec<String>,
    ) {
        let now = Some((book.revision(), trackers));
        let start = self.undo_play.as_mut();
        let Some(start) = start.filter(|start| start.seen != now) else {
            return;
        };
        start.seen = now;
        let amounts = amounts(start.session);
        let more = *start.amounts.get_or_insert_with(|| amounts.clone()) != amounts;
        start.written = if start.rests.counted(book) {
            Some(RESTED)
        } else {
            (more || events_of(start.session, book) != start.events).then_some(CHANGED)
        };
    }

    /// Whether this act is the start of the play that goes on.
    pub fn is_start(&self, act: ResultOrder) -> bool {
        let start = self.undo_play.as_ref().map(|start| start.session);
        start.is_some_and(|id| self.explicit_play() == Some(id))
            && self.acts.of(PLAY).is_some_and(|play| play.id == act)
    }

    /// Why the start of play stays: the one answer for its Undo.
    fn start_stays(&mut self) -> Option<&'static str> {
        let start = self.undo_play.as_ref();
        let Some(start) = start.filter(|start| self.explicit_play() == Some(start.session)) else {
            return Some("This play ended or moved to another session.");
        };
        let (session, note) = (start.session, start.note);
        let written = start.written.or(start.recorded.then_some(CHANGED));
        // Play goes back to its session only while that one has a note.
        let gone = if let EventTarget::Playing(id) = start.before.0.events_to {
            if let Some(why) = self.session_use_blocked(id) {
                return Some(why);
            }
            self.place_of(id).is_none()
        } else {
            false
        };
        let unsaved = self.selected == Some(session) && self.has_unsaved_words();
        let noted = unsaved || self.print_of(session) != note;
        let written = written.or(noted.then_some(CHANGED));
        self.play_lock().or(written).or(gone.then_some(GONE))
    }

    fn undo_start(&mut self) -> Result<(), String> {
        if let Some(why) = self.start_stays() {
            return Err(why.to_owned());
        }
        if let Some(start) = self.undo_play.take() {
            start.rests.undo_start();
            (self.play, self.notes_open) = start.before;
        }
        Ok(())
    }

    /// The same session for the setup header, starting HP and the question before play.
    pub fn fight_destination(&self, chosen: Option<Uuid>) -> Option<Uuid> {
        chosen.or_else(|| self.current()).or_else(|| self.in_play())
    }

    pub fn fight_file(&mut self, session: Option<Uuid>) -> Option<FightFile> {
        let note = self.gv_note_of(session?)?;
        Some(FightFile {
            id: note.id,
            path: note.path.clone(),
        })
    }

    /// A refresh drops notes claimed by another campaign. Keep the paths of the
    /// original plan and the chosen destination so the refusal names the file.
    pub fn refresh_for_fight(
        &mut self,
        source: Option<&FightFile>,
        chosen: Option<Uuid>,
    ) -> Result<(), String> {
        let other = chosen.filter(|id| source.is_none_or(|file| file.id != *id));
        let target = self.fight_file(other);
        self.refresh();
        for file in source.into_iter().chain(target.as_ref()) {
            if self.gv_note_of(file.id).is_none()
                && let Some(campaign) = self.file_owner()
                && let Err(why) = campaign.check_note(&file.path)
            {
                if self.form.is_none() {
                    self.follow_note_path();
                }
                return Err(fight_refusal(&why));
            }
        }
        Ok(())
    }

    /// Check the chosen session before opening a fight. Keep the old play until it opens.
    pub fn play_with_fight(&mut self, id: Uuid) -> Result<Option<FightPlays>, String> {
        if self.explicit_play() == Some(id) {
            return Ok(None);
        }
        let label = self.can_play(id);
        let label = label.map_err(|why| fight_refusal(&why))?;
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
        let id = place.session;
        // A press from before Undo must leave the open draft and its selection alone.
        if let Some(why) = self.session_use_blocked(id) {
            return Err(why.to_owned());
        }
        // The session shows first, so that the answer stands with it. A form with words stays open,
        // and so does a note that waits for a choice.
        self.view = View::Notes;
        self.form.take_if(|form| !form.changed());
        self.read_folder();
        if self.place_of(id).is_some() && !self.draft_held() {
            self.select(Some(id));
            // Play starts at a section of the file as it is now. A note that waits keeps its words,
            // and `can_play` has the reason for one that cannot be read.
            if let Some(draft) = self.session_draft(id) {
                draft.check_for_act(id).ok();
            }
        }
        let label = self.can_play(id)?;
        self.choose(Some(Resume {
            label,
            ..place.clone()
        }));
        Ok(())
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
            let label = self
                .distinct_name(id)
                .unwrap_or_else(|| place.label.clone());
            if self.place_of(id).is_some() {
                self.open(id);
            } else if self.draft.is_none() {
                self.select(self.opens_with());
            }
            let words = format!("Play of “{label}” ended.");
            let before = self.play.before.clone();
            let undo = move |sessions: &mut Self| {
                // Taking End play back continues that play. Only a new start orders older rests.
                let started = sessions.play.started;
                sessions.play_at(&place)?;
                sessions.play.started = started;
                sessions.play.before.clone_from(&before);
                Ok(())
            };
            self.acts.done(PLAY, words, "Resume play", undo);
            self.acts.owned_by(super::files::EACH_PAGE);
        }
        true
    }

    pub fn gv_explicit_play(&mut self) -> Option<Uuid> {
        self.explicit_play()
            .filter(|id| self.note_places().contains_key(id))
    }

    pub fn explicit_play(&self) -> Option<Uuid> {
        match self.play.events_to {
            EventTarget::Playing(id) => Some(id),
            _ => None,
        }
    }

    pub fn restore_run(&mut self, run: Uuid, (saved, session): (Uuid, Option<Uuid>)) {
        let owner = (saved == run).then_some(session);
        self.play.interrupted = Some(Interrupted { run, owner });
    }

    /// The interrupted fight goes on in a copy of its file, which has its own id.
    pub fn adopt_run_file(&mut self, previous: Uuid, current: Uuid) {
        if let Some(of) = self
            .play
            .interrupted
            .as_mut()
            .filter(|of| of.run == previous)
        {
            of.run = current;
        }
    }

    pub fn run_destination(&self) -> Option<Uuid> {
        self.destination().unwrap_or_else(|| self.current())
    }
}

fn events_of(session: Uuid, book: &Book) -> Vec<Event> {
    let shape = book.shape();
    let own = shape.of_session(Some(session)).iter();
    own.map(|&at| book.events()[at].clone()).collect()
}

#[derive(Clone)]
pub(super) struct Interrupted {
    run: Uuid,
    /// The session that it was in, or none. Not known: the event of the fight says it.
    owner: Option<Option<Uuid>>,
}
