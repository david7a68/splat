//! The rewards of a played fight, added to a session note under Loot and rewards.
use super::Sessions;
use crate::{
    design,
    encounter_run::{FindRunFault, RunTarget},
    saved_runs::SavedRuns,
    sessions::{
        ActFault, Draft, ListedLoot, NOT_SAVED, Note, RecordedRewards, RewardsBlock, RewardsFault,
        listed_loot, rewards_with_xp, xp_in_note,
    },
    timeline::{self, Book},
};
use splat_session_records::rewards::{Rewards as Found, checked_rewards};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use uuid::Uuid;

const NOT_READ: &str = "Splat cannot read this fight’s run, so its rewards are not known.";

/// The note that takes the rewards, and the fight's event.
type Owner = (Uuid, String);

/// The object of the result, for `Acts`.
fn object((note, event): &Owner) -> String {
    format!("rewards:{note}:{event}")
}

#[derive(Default)]
pub(super) struct Rewards {
    /// The session that the DM chose for a fight that went over several.
    destination: Option<(Uuid, Uuid)>,
    xp: BTreeMap<Owner, bool>,
    usual_xp: Option<(XpKey, bool)>,
    /// Closed notes whose rewards can still be taken back.
    parked: BTreeMap<Uuid, Draft>,
    /// Why the last act from the fight's own page did nothing, at that draft revision.
    fault: Option<(Owner, Option<u64>, String)>,
    /// The awards that the open note lists, at its revision.
    listed: Option<(Uuid, u64, ListedLoot)>,
}

type XpKey = (Uuid, u64, design::memo::Revision, Option<u64>);

impl Rewards {
    pub(super) fn park(&mut self, id: Uuid, draft: Draft) {
        let record = draft.rewards_now().filter(|_| !draft.unsaved());
        if record.is_some_and(|record| !record.live.is_empty()) {
            self.parked.insert(id, draft);
        } else {
            self.parked.remove(&id);
        }
    }

    /// Another campaign is open. The parked notes wait for an Undo in their own.
    pub(super) fn close(&mut self) {
        *self = Self {
            parked: std::mem::take(&mut self.parked),
            ..Self::default()
        };
    }

    pub(super) fn open(&mut self, note: &Note) -> Result<Draft, String> {
        if let Some(mut draft) = self.parked.remove(&note.id)
            && draft.follow_rewards(note)
        {
            return Ok(draft);
        }
        Draft::open(&note.path, note.id)
    }
}

/// What the DM reviewed before the add.
#[derive(Clone, Debug, PartialEq)]
pub struct RewardOffer {
    owner: Owner,
    pub run: Uuid,
    pub include_xp: bool,
    pub file: Option<RunTarget>,
    review: Option<Arc<RecordedRewards>>,
}

impl RewardOffer {
    pub fn note(&self) -> Uuid {
        self.owner.0
    }

    pub fn review(&self) -> Option<String> {
        let item = self.review.as_ref()?.loot.first()?;
        Some(format!(
            "Check “{item}” in the note. Add rewards only if this list is not an award."
        ))
    }
}

/// The rewards as the page of an ended fight shows them.
pub struct RunRewards {
    pub session: String,
    pub recorded: Option<Arc<RecordedRewards>>,
    pub offer: Box<RewardOffer>,
    pub status: RewardStatus,
    pub notice: Option<String>,
    undo: Option<design::ResultOrder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RewardStatus {
    Available,
    InDraft,
    InNotes,
}

impl RunRewards {
    pub fn note(&self) -> Uuid {
        self.offer.note()
    }

    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    pub fn undo_order(&self) -> Option<design::ResultOrder> {
        self.undo
    }
}

type SessionLabels = Arc<[(Uuid, String)]>;

pub enum RewardRow {
    Choose(SessionLabels),
    Ready(RunRewards, Option<SessionLabels>),
}

/// The one event of a run.
fn event_of(book: &mut Book, run: Uuid) -> Result<Option<usize>, String> {
    if let Some(why) = book.unreadable() {
        return Err(why.to_owned());
    }
    let mut entries = book.of_run(run).map(|(at, _)| at);
    let first = entries.next();
    match entries.next() {
        None => Ok(first),
        Some(_) => {
            Err("Several Timeline events name this fight. Keep one before adding rewards.".into())
        }
    }
}

fn is_played(book: &Book, id: &str) -> bool {
    book.position(id)
        .is_some_and(|at| book.events()[at].run.is_some())
}

/// The note's list item: the fight, then under it its XP and each line of loot.
fn rewards_block(reference: &str, xp: Option<&str>, loot: &[String]) -> String {
    let mut block = format!("- {reference}\n");
    for line in xp.into_iter().chain(loot.iter().map(String::as_str)) {
        block.push_str(&format!("  - {line}\n"));
    }
    block
}

fn result_words(
    fight: &str,
    found: &Found,
    include_xp: bool,
    (xp, fights): (u64, usize),
) -> String {
    let (_, sum, unknown) = found.xp_line();
    let mut words = format!("Rewards for “{fight}” added under Loot and rewards. ");
    if include_xp {
        let own = crate::difficulty::xp_words(sum);
        let xp = crate::encounter_run::grouped_number(xp);
        let fights = design::count(fights, "fight", "fights");
        words.push_str(&format!("{own}. XP this session: {xp} for {fights}."));
    } else {
        words.push_str("XP left out.");
    }
    match found.not_rolled {
        0 => {}
        1 => words.push_str(" 1 loot roll was not made."),
        n => words.push_str(&format!(" {n} loot rolls were not made.")),
    }
    match unknown * u64::from(include_xp) {
        0 => {}
        1 => words.push_str(" 1 award is not known."),
        n => words.push_str(&format!(" {n} awards are not known.")),
    }
    words
}

impl Sessions {
    pub fn gv_set_reward_xp(&mut self, run: Uuid, note: Uuid, include: bool, book: &mut Book) {
        if let Ok(Some(at)) = event_of(book, run) {
            let owner = (note, book.events()[at].id.clone());
            self.rewards.xp.insert(owner, include);
        }
    }

    pub fn gv_choose_reward_session(&mut self, run: Uuid, note: Uuid) {
        self.rewards.destination = Some((run, note));
    }

    /// What `note` lists for `event`. A result ends when the open note no longer lists its fight.
    fn recorded(&mut self, (note, event): &Owner) -> Option<Arc<RecordedRewards>> {
        let Some(draft) = self.draft.as_ref().filter(|_| self.selected == Some(*note)) else {
            return self.folder_read.event_loot(*note)?.get(event).cloned();
        };
        let revision = draft.revision();
        let seen = self.rewards.listed.as_ref();
        if seen.is_none_or(|(of, at, _)| (*of, *at) != (*note, revision)) {
            let listed = listed_loot(&draft.body);
            let mine = format!("rewards:{note}:");
            let gone = |object: &String| {
                let event = object.strip_prefix(&mine);
                event.is_some_and(|event| listed.get(event).is_none_or(|record| record.review))
            };
            let objects = self.acts.newest_first().map(|act| act.object.clone());
            for object in objects.filter(gone).collect::<Vec<_>>() {
                self.acts.changed(object);
            }
            self.rewards.listed = Some((*note, revision, listed));
        }
        let (_, _, listed) = self.rewards.listed.as_ref()?;
        listed.get(event).cloned()
    }

    fn offer(
        &mut self,
        owner: Owner,
        run: Uuid,
        book: &Book,
        review: Option<Arc<RecordedRewards>>,
    ) -> RewardOffer {
        let chosen = self.rewards.xp.get(&owner).copied();
        let include_xp = chosen.unwrap_or_else(|| self.usual_xp(owner.0, book));
        RewardOffer {
            owner,
            run,
            include_xp,
            file: None,
            review,
        }
    }

    /// Whether the last rewards of the note, or of a session before it, have XP.
    fn usual_xp(&mut self, note: Uuid, book: &Book) -> bool {
        let draft = self.draft.as_ref().filter(|_| self.selected == Some(note));
        let key = (
            note,
            self.folder_read.words_revision(),
            book.shape_revision(),
            draft.map(|draft| draft.revision()),
        );
        if let Some((seen, usual)) = self.rewards.usual_xp
            && seen == key
        {
            return usual;
        }
        let text = draft.map(|draft| draft.body.as_str());
        let text = text.or_else(|| self.folder_read.body_of(note));
        let usual = rewards_with_xp([text], &|id| is_played(book, id))
            .or_else(|| self.folder_read.prior_xp(note, book))
            .unwrap_or(true);
        self.rewards.usual_xp = Some((key, usual));
        usual
    }

    /// The offer on a plan row, while the note does not list this fight's rewards.
    pub fn plan_offer(&mut self, event: &str, run: Uuid, book: &Book) -> Option<RewardOffer> {
        let owner = (self.selected?, event.to_owned());
        let record = self.recorded(&owner);
        if record.as_ref().is_some_and(|record| !record.review) {
            return None;
        }
        Some(self.offer(owner, run, book, record))
    }

    /// The sessions that a fight went over, and the one that takes its rewards: the DM's choice,
    /// else the only one that lists them.
    fn reward_sessions(
        &mut self,
        run: Uuid,
        event: &timeline::Event,
    ) -> (Option<Uuid>, SessionLabels) {
        let (mut labels, mut listed) = (Vec::new(), Vec::new());
        for id in event.sessions().flatten() {
            let Some(note) = self.gv_note_of(id).filter(|note| note.also.is_empty()) else {
                continue;
            };
            labels.push((id, note.label()));
            let record = self.recorded(&(id, event.id.clone()));
            if record.is_some_and(|record| !record.review) {
                listed.push(id);
            }
        }
        let chosen = self.rewards.destination;
        let chosen = chosen.filter(|(of, id)| *of == run && labels.iter().any(|(at, _)| at == id));
        let target = chosen.map(|(_, id)| id).or(match listed[..] {
            [only] => Some(only),
            _ => None,
        });
        (target, labels.into())
    }

    pub fn gv_run_rewards(
        &mut self,
        book: &mut Book,
        run: Uuid,
    ) -> Result<Option<RewardRow>, String> {
        let at = event_of(book, run)?
            .ok_or("This fight has no Timeline event. Copy rewards into a session note.")?;
        let event = book.events()[at].clone();
        let sessions: Vec<_> = event.sessions().flatten().collect();
        let (note, choices) = match sessions[..] {
            [] => return Ok(None),
            [only] => (only, None),
            _ => {
                let (target, labels) = self.reward_sessions(run, &event);
                if labels.is_empty() {
                    return Err("Check the session files before adding rewards.".into());
                }
                let Some(target) = target else {
                    return Ok(Some(RewardRow::Choose(labels)));
                };
                (target, Some(labels))
            }
        };
        let found = self.gv_note_of(note);
        let found = found.ok_or("This fight’s session note is missing.")?;
        let session = found.label();
        if !found.also.is_empty() {
            return Err(format!(
                "Several files claim {session}. Keep one before adding rewards."
            ));
        }
        let open = self.session_draft(note).is_some();
        if !open && self.folder_read.event_loot(note).is_none() {
            return Err(format!("Splat cannot read {session}."));
        }
        let owner = (note, event.id);
        let record = self.recorded(&owner);
        let (review, recorded) = match record {
            Some(record) if record.review => (Some(record), None),
            record => (None, record),
        };
        let act = self.acts.of(object(&owner));
        let undo = act.filter(|act| recorded.is_some() && act.undo.is_some());
        let undo = undo.map(|act| act.id);
        let refused = act.and_then(|act| act.refused.clone());
        let draft = self.draft.as_ref().filter(|_| open);
        let unsaved = draft.filter(|draft| draft.unsaved());
        let met = draft.map(|draft| draft.revision());
        let fault = self.rewards.fault.as_ref();
        let fault = fault.filter(|(of, at, _)| *of == owner && *at == met);
        let not_saved = unsaved.and_then(|draft| draft.save_notice());
        let shown = RunRewards {
            session,
            status: match (&recorded, unsaved) {
                (None, _) => RewardStatus::Available,
                (_, Some(_)) => RewardStatus::InDraft,
                (_, None) => RewardStatus::InNotes,
            },
            notice: fault
                .map(|(_, _, why)| why.clone())
                .or(refused)
                .or(not_saved.filter(|why| !why.is_empty())),
            recorded,
            offer: Box::new(self.offer(owner, run, book, review)),
            undo,
        };
        Ok(Some(RewardRow::Ready(shown, choices)))
    }

    /// The button of the fight's own page: add the rewards, or take them back.
    pub fn gv_press_run_rewards(
        &mut self,
        shown: &RunRewards,
        book: &mut Book,
        directory: Option<&Path>,
        expected: Option<&Found>,
        saved: &SavedRuns,
    ) {
        self.rewards.fault = None;
        if let Some(order) = shown.undo {
            design::acts::undo(self, |sessions| &mut sessions.acts, order);
            return;
        }
        if shown.status == RewardStatus::Available
            && let Err(why) = self.add_rewards(&shown.offer, book, directory, saved, expected)
        {
            let owner = shown.offer.owner.clone();
            let met = self.session_draft(owner.0).map(|draft| draft.revision());
            self.rewards.fault = Some((owner, met, why));
        }
    }

    pub fn add_plan_rewards(
        &mut self,
        offer: &RewardOffer,
        book: &mut Book,
        plan: &super::Plan<'_>,
    ) {
        let directory = plan.run_directory.as_deref();
        let added = self.add_rewards(offer, book, directory, plan.saved_runs, None);
        match added {
            Err(why) => self.acts.refuse(why),
            Ok(at) if self.selected == Some(offer.note()) => {
                let draft = self.draft.as_ref();
                let place = at.and_then(|at| draft?.body.place_now(at..at));
                self.caret_to_show = place.map(|place| (offer.note(), place));
            }
            Ok(_) => {}
        }
    }

    /// Read the run and the note's files again, then write the block. The place of its end, if
    /// this call wrote it.
    fn add_rewards(
        &mut self,
        offer: &RewardOffer,
        book: &mut Book,
        directory: Option<&Path>,
        saved: &SavedRuns,
        expected: Option<&Found>,
    ) -> Result<Option<usize>, String> {
        let owner = offer.owner.clone();
        let (note, event) = (owner.0, &owner.1);
        let current = book.read_if_changed();
        if current && book.event_unsaved(event) {
            book.save();
        }
        let at = event_of(book, offer.run).ok().flatten().filter(|at| {
            let found = &book.events()[*at];
            let mine = found.id == *event && found.is_in(Some(note));
            current && mine && book.event_not_saved(event).is_none()
        });
        let at = at.ok_or("Check the fight’s session in Timeline before adding rewards.")?;
        let fight = book.events()[at].title.clone();
        let fail = |why: &str| format!("Rewards for “{fight}” not added. {why}");
        let campaign = self.campaign_id();
        let (directory, campaign) = directory.zip(campaign).ok_or_else(|| fail(NOT_READ))?;
        let path = saved.recheck(directory, campaign, offer.run);
        let path = path.map_err(|fault| match fault {
            FindRunFault::Folder(folder) => fail(&folder.message()),
            FindRunFault::File(why) => fail(&format!("{NOT_READ} {why}")),
        })?;
        let found = checked_rewards(&path, campaign, offer.run, offer.file.as_ref());
        let found = found.map_err(|why| fail(&format!("{NOT_READ} {why}")))?;
        if expected.is_some_and(|shown| *shown != found) {
            return Err(fail("The saved rewards differ from this run."));
        }
        let reference = timeline::reference(&book.events()[at], book.shape().days[at]);
        let xp = found.xp_line().0;
        let block = rewards_block(
            &reference,
            offer.include_xp.then_some(xp.as_str()),
            &found.loot,
        );
        let end = block.len() - 1;
        let mut listed = false;
        let wrote = self.write_rewards(note, |draft| {
            let (at, _) = draft.add_rewards(note, |text| {
                // A sync can have brought them a moment ago.
                let there = listed_loot(text).get(event).cloned();
                listed = there.is_some_and(|there| !there.review || offer.review != Some(there));
                (!listed).then_some(RewardsBlock {
                    id: event.clone(),
                    block,
                })
            })?;
            Ok((at, xp_in_note(&draft.body, &|id| is_played(book, id))))
        });
        if listed {
            return Ok(None);
        }
        let (at, tonight) = wrote.map_err(|why| fail(&why))?;
        self.acts.done(
            object(&owner),
            result_words(&fight, &found, offer.include_xp, tonight),
            "Undo add rewards",
            move |sessions| {
                let undone =
                    sessions.write_rewards(owner.0, |draft| draft.undo_rewards(owner.0, &owner.1));
                let failed = |why| format!("Rewards for “{fight}” not taken back. {why}");
                undone.map(drop).map_err(failed)
            },
        );
        self.acts.owned_by(note);
        Ok(Some(at + end))
    }

    /// An act on the rewards of `note`, through its open draft, or through a draft of its own
    /// that must save. That draft is parked with its record, so its Undo still works later.
    fn write_rewards<R>(
        &mut self,
        note: Uuid,
        act: impl FnOnce(&mut Draft) -> Result<R, RewardsFault>,
    ) -> Result<R, String> {
        let why = |fault: RewardsFault| match fault {
            RewardsFault::Act(ActFault::LineChanged) => {
                "The note changed after they were added.".to_owned()
            }
            RewardsFault::Act(fault) => fault.words().to_owned(),
            RewardsFault::NotRead(why) => why.to_owned(),
        };
        let folder = self
            .folder
            .clone()
            .ok_or("The session folder is missing.")?;
        if self.folder_read.scan(&folder, std::time::SystemTime::now()) {
            self.take_folder_read();
        }
        let Some(file) = self.folder_read.unique(note).cloned() else {
            self.refresh();
            return Err(
                "Check the session folder. The note is missing or has more than one copy.".into(),
            );
        };
        if let Some(draft) = self.session_draft(note) {
            if draft.path != file.path && !draft.follow_rewards(&file) {
                return Err(
                    "The session note moved. Open it again before changing rewards.".into(),
                );
            }
            return act(draft).map_err(why);
        }
        let root = self.campaign_root();
        let draft = self.rewards.open(&file)?;
        let mut draft = draft.in_campaign(root.as_deref());
        let before = draft.rewards_now().is_some().then(|| draft.clone());
        let done = act(&mut draft).map_err(why);
        let failed = draft.unsaved();
        if let Some(keep) = if failed { before } else { Some(draft) } {
            self.rewards.park(note, keep);
        }
        self.read_note_again(note, &file.path);
        match failed {
            true => Err(NOT_SAVED.to_owned()),
            false => done,
        }
    }
}
