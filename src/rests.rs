//! Rests the DM takes in play: for the whole party (the DM screen's party tile, and the session
//! plan's Add for the session being played) or for one player (a party tile row). One owner,
//! [`Rests`], keeps the three things a rest has:
//!
//! - **The ask.** A rest goes to D&D Beyond, which has no Undo, so a press first asks in the
//!   view it was pressed in (`AskedIn`): `Take a long rest for the party? It goes to 5 sheets on
//!   D&D Beyond, which cannot undo it.` with `Cancel` and `Take long rest`. Only the press of
//!   that line takes the rest, by its ticket.
//! - **The sending.** Each sheet gets the rest once, outside any sync
//!   (`combat_sync::send_once`): read, send, read back. The read after it goes to the party's
//!   copy of the sheet (`Party::take_read`).
//! - **The result.** A party rest adds its Timeline event to the session being played (a long
//!   rest with the full-HP ruling, as the plan's Add does), and its `Undo add` takes only that
//!   event off: the sheets keep the rest, and the words say so. A rest for one player adds no
//!   event and has no Undo. The result says what each sheet answered.
//!
//! What stops a rest is one function, [`rest_blocker`](crate::Splat::rest_blocker): no
//! connection to D&D Beyond, an open run, a rest still waiting for D&D Beyond, a sheet whose
//! changes are on their way, and for a party rest no session being played or a Timeline that
//! cannot be read. A control that offers a rest shows its words, and the press checks it again.
use crate::design::outcome::{
    Choice, Fault, FaultMessage, KeptLine, KeptOutcome, Lost, MessageChoice, Offer, PaneFrame,
    Said, Sentence, Severity, UndoStep, Verb,
};
use crate::design::results::{
    DiskChanged, Ends, Kept, Owner, OwnerChanged, Press, Results, Ticket,
};
use crate::state_context::StateContext;
use splat_party::combat_sync::{Sending, SentOnce, SheetAction};
use std::path::{Path, PathBuf};

/// A short rest or a long rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rest {
    Short,
    Long,
}

impl Rest {
    /// The order the controls offer them in.
    pub(crate) const BOTH: [Rest; 2] = [Rest::Short, Rest::Long];

    /// Its name on a control: `Long rest`.
    pub(crate) fn title(self) -> &'static str {
        self.kind().word()
    }

    /// Its icon, on a control that has no room for its name (a party tile's rests).
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Short => crate::design::icons::SHORT_REST,
            Self::Long => crate::design::icons::LONG_REST,
        }
    }

    /// Its name in a sentence: `long rest`.
    fn word(self) -> &'static str {
        match self {
            Self::Short => "short rest",
            Self::Long => "long rest",
        }
    }

    /// The ask's choice that takes it.
    fn take(self) -> &'static str {
        match self {
            Self::Short => "Take short rest",
            Self::Long => "Take long rest",
        }
    }

    /// Its Timeline event.
    pub(crate) fn kind(self) -> crate::timeline::Kind {
        match self {
            Self::Short => crate::timeline::Kind::ShortRest,
            Self::Long => crate::timeline::Kind::LongRest,
        }
    }

    /// The rest of a plan's Add of `kind`, when it is one.
    pub(crate) fn of_kind(kind: crate::timeline::Kind) -> Option<Self> {
        Self::BOTH.into_iter().find(|rest| rest.kind() == kind)
    }

    /// What D&D Beyond is sent: no hit dice spent (the Party page's rest spends them), and a
    /// long rest reduces Exhaustion, as the Party page's long rest does unless the DM says
    /// otherwise.
    fn action(self) -> SheetAction {
        match self {
            Self::Short => SheetAction::ShortRest {
                hit_dice: Default::default(),
                reset_max_hp_bonus: false,
            },
            Self::Long => SheetAction::LongRest {
                reset_max_hp_bonus: false,
                reduce_exhaustion: true,
            },
        }
    }
}

/// Who rests: the whole party, or one member by their D&D Beyond id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Party,
    One(String),
}

/// The view a rest was pressed in: its ask shows there only. Its result shows in every view
/// that offers that rest (`Rests::lines`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AskedIn {
    /// A party tile of the DM screen.
    Tile { grid: String, tile: String },
    /// The session plan's Add.
    Plan,
}

/// The party of one campaign: the owner of its rests' ask and result. Another campaign hides
/// them, and coming back shows them again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PartyOf {
    campaign: PathBuf,
}

impl Owner for PartyOf {
    type Scope = Path;
    fn scope(&self) -> &Path {
        &self.campaign
    }
}

/// `Take a long rest for Mira? …`: a rest pressed and not yet taken. Its press uses it up.
pub(crate) struct Ask {
    owner: PartyOf,
    rest: Rest,
    who: Who,
    asked_in: AskedIn,
    /// The names of those who rest, as the ask showed them.
    names: Vec<String>,
}

impl Kept for Ask {
    type Owner = PartyOf;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Ends,
        press: Press::Use,
    };
    fn owner(&self) -> PartyOf {
        self.owner.clone()
    }
}

/// What one sheet answered.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Sending,
    Took,
    Failed(String),
}

/// One sheet of a rest taken.
struct Sheet {
    id: String,
    name: String,
    answer: Answer,
}

/// The Timeline event a party rest added, as the add left it.
struct Added {
    id: String,
    /// The session it went to, in words (`Session 4`).
    to: Option<String>,
    /// Its label (`Day 2 · Long rest`) and the count of events after the add: the result holds
    /// while the Timeline still holds them, as the plan's Add result does.
    label: String,
    count: usize,
    /// A long rest with the full-HP ruling.
    restores: bool,
}

impl Added {
    /// The Timeline still holds what the add left: as many events, and its event with its
    /// label. The result shows while this holds (`Splat::follow_rests`), and its Undo acts only
    /// while it holds, as the plan's Add result does.
    fn holds(&self, events: &[crate::timeline::Event], days: &[u32]) -> bool {
        events.len() == self.count
            && events
                .iter()
                .zip(days)
                .any(|(event, day)| event.id == self.id && event.label(*day) == self.label)
    }
}

/// A rest taken: its Timeline event, when it was a party rest, and each sheet's answer.
pub(crate) struct Rested {
    owner: PartyOf,
    rest: Rest,
    who: Who,
    event: Option<Added>,
    sheets: Vec<Sheet>,
}

impl Kept for Rested {
    type Owner = PartyOf;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        // While its event is on the Timeline as the add left it (`Rests::follow`).
        disk_changed: DiskChanged::Checked,
        press: Press::Undo,
    };
    fn owner(&self) -> PartyOf {
        self.owner.clone()
    }
}

/// A press of a rest's line: the ask's two choices, the result's Undo, and the fault line's
/// close icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestPress {
    Cancel,
    Take,
    Undo,
    Dismiss,
}

impl RestPress {
    const ALL: [RestPress; 4] = [
        RestPress::Cancel,
        RestPress::Take,
        RestPress::Undo,
        RestPress::Dismiss,
    ];

    /// Its code, for a view whose footer carries a number for another owner's press.
    pub(crate) fn code(self) -> u8 {
        Self::ALL
            .iter()
            .position(|press| *press == self)
            .expect("every press is in ALL") as u8
    }

    /// The press of `code`.
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }
}

/// The lines of one view's footer: the ask and the result, each kept with its ticket, then the
/// sheets that did not take the rest, as the owner's typed answer.
pub(crate) struct RestLines<'f, A> {
    pub kept: Vec<KeptLine<'f, A>>,
    pub fault: Option<FaultMessage<A>>,
}

/// The rests of the open campaign's party: the ask, what is on its way to D&D Beyond, and the
/// result.
#[derive(Default)]
pub(crate) struct Rests {
    asks: Results<PartyOf, Ask>,
    done: Results<PartyOf, Rested>,
    /// The sheets still waiting for D&D Beyond's answer, by member id, with the party they
    /// belong to. A new rest and a change of campaign wait until this is empty, so each answer
    /// belongs to the newest result and to the open campaign's folder.
    sending: Vec<(PartyOf, String, Sending)>,
    /// The hold on the newest result: D&D Beyond's answers and the fault line's close icon
    /// revise that result only, never a newer one.
    held: Option<crate::design::results::Hold>,
    /// The Timeline's revision the result was last checked against.
    timeline_seen: Option<crate::design::memo::Revision>,
}

/// A sheet action's answer in D&D Beyond's or the sync's words.
struct Unconfirmed<'a>(&'a str);

impl Fault for Unconfirmed<'_> {
    fn severity(&self) -> Severity {
        Severity::NotSaved
    }
    /// D&D Beyond's or the sync's own words, taken as a sentence where the Timeline takes words
    /// made elsewhere.
    fn cause(&self) -> Sentence {
        crate::timeline::page::as_sentence(self.0)
    }
}

/// `Mira`, `Mira and Ash`, `Mira, Tobin and Ash`.
fn names_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// `Mira`, `the party`: who rests, in a sentence.
fn whom(who: &Who, names: &[String]) -> String {
    match who {
        Who::One(_) => names_list(names),
        Who::Party => "the party".to_owned(),
    }
}

/// `Mira’s sheet`, `5 sheets`: the sheets a rest goes to, after `It goes to`. A party's
/// members are counted, not named, so the line stays short in a small tile.
fn whose_sheets(who: &Who, names: &[String]) -> String {
    match (who, names) {
        (Who::One(_), [name]) => format!("{name}’s sheet"),
        _ => crate::design::count(names.len(), "sheet", "sheets"),
    }
}

impl Rests {
    /// The ask's line and the result's line for the view `asked_in`, in that order: the ask
    /// only in the view it was pressed in, the result in every view that offers its rest (a
    /// party tile offers both kinds, the plan only the party's). Each line's press comes back
    /// with its ticket (`Splat::rest_press`).
    pub(crate) fn lines<'f, A>(
        &self,
        frame: &'f PaneFrame,
        campaign: Option<&Path>,
        asked_in: &AskedIn,
        press: impl Fn(RestPress) -> A,
    ) -> RestLines<'f, A> {
        let mut lines = RestLines {
            kept: Vec::new(),
            fault: None,
        };
        let Some(campaign) = campaign else {
            return lines;
        };
        let owner = PartyOf {
            campaign: campaign.to_owned(),
        };
        if let Some(shown) = self.asks.get(&owner)
            && shown.value().asked_in == *asked_in
        {
            let line = shown.outcome(frame, |ask| {
                let words = crate::sentence!(
                    "Take a {} for {}? It goes to {} on D&D Beyond, which cannot undo it.",
                    ask.rest.word(),
                    whom(&ask.who, &ask.names),
                    whose_sheets(&ask.who, &ask.names)
                );
                Offer::new(
                    words,
                    Choice::new(MessageChoice::Choice("Cancel"), RestPress::Cancel),
                )
                .choice(Choice::new(
                    MessageChoice::Lose(ask.rest.take()),
                    RestPress::Take,
                ))
                .into()
            });
            lines.kept.push(line.map(&press));
        }
        if let Some(shown) = self.done.get(&owner)
            && (matches!(asked_in, AskedIn::Tile { .. }) || shown.value().who == Who::Party)
        {
            lines.fault = fault_line(shown.value(), press(RestPress::Dismiss));
            if result_line(shown.value()).is_some() {
                let line =
                    shown.outcome(frame, |rested| result_line(rested).expect("checked above"));
                lines.kept.push(line.map(&press));
            }
        }
        lines
    }

    /// The views that showed an ask went away (a tile left the screen, another page showed):
    /// an ask asked in one of them ends, so it never answers in a view that is not there.
    pub(crate) fn end_asks(&mut self, gone: impl Fn(&AskedIn) -> bool) {
        self.asks.end_unreachable(|ask| !gone(&ask.asked_in));
    }

    /// A rest is on its way to D&D Beyond: a new rest waits, and so does a change of campaign.
    pub(crate) fn waiting(&self) -> bool {
        !self.sending.is_empty()
    }
}

/// The result's line: what the rest did on the Timeline, and which sheets took it or are
/// still waiting. A sheet that did not take it is the fault line's (`fault_line`). `None` when
/// there is nothing else to say (one player's rest that failed).
fn result_line(rested: &Rested) -> Option<KeptOutcome<RestPress>> {
    let mut words = Vec::new();
    if let Some(added) = &rested.event {
        words.push(crate::timeline::page::added_message(
            rested.rest.title(),
            added.to.as_deref(),
            added.restores.then(Vec::new),
        ));
    }
    let sending = rested.names(|answer| *answer == Answer::Sending);
    let took = rested.names(|answer| *answer == Answer::Took);
    let failed = rested.names(|answer| matches!(answer, Answer::Failed(_)));
    if !sending.is_empty() {
        words.push(format!(
            "Sending it to {} on D&D Beyond.",
            whose_sheets(&rested.who, &sending)
        ));
    } else if !took.is_empty() {
        // The party's sheets are counted, so the line stays short in a small tile; the fault
        // line names those that did not take it.
        let whom = match &rested.who {
            Who::Party if failed.is_empty() => "the party".to_owned(),
            Who::Party => format!(
                "{} of {}",
                took.len(),
                crate::design::count(rested.sheets.len(), "sheet", "sheets")
            ),
            Who::One(_) => names_list(&took),
        };
        words.push(format!(
            "D&D Beyond took the {} for {whom}.",
            rested.rest.word()
        ));
        if rested.event.is_some() {
            words.push("Undo takes it off the Timeline only.".to_owned());
        }
    }
    if words.is_empty() {
        return None;
    }
    let said = Said::new(crate::timeline::page::as_sentence(&words.join(" ")));
    Some(match rested.event {
        Some(_) => said
            .undo(UndoStep::of(Verb::Add, rested.rest.title()).pressed_as(RestPress::Undo))
            .into(),
        None => said.into(),
    })
}

/// The sheets that did not take the rest, each with D&D Beyond's or the sync's words, and the
/// close icon, which ends them (`RestPress::Dismiss`).
fn fault_line<A>(rested: &Rested, dismiss: A) -> Option<FaultMessage<A>> {
    // Each sheet's name and reason first, so a line cut short in a small tile keeps them.
    let causes: Vec<String> = rested
        .sheets
        .iter()
        .filter_map(|sheet| match &sheet.answer {
            Answer::Failed(why) => Some(format!(
                "{}’s sheet did not take the {}: {why}",
                sheet.name,
                rested.rest.word()
            )),
            Answer::Sending | Answer::Took => None,
        })
        .collect();
    if causes.is_empty() {
        return None;
    }
    let words = causes.join(" ");
    Some(
        FaultMessage::new(&Unconfirmed(&words))
            .choice(Choice::new(MessageChoice::Dismiss(Lost::Nothing), dismiss)),
    )
}

impl Rested {
    /// The names of the sheets whose answer is `which`, in the party's order.
    fn names(&self, which: impl Fn(&Answer) -> bool) -> Vec<String> {
        self.sheets
            .iter()
            .filter(|sheet| which(&sheet.answer))
            .map(|sheet| sheet.name.clone())
            .collect()
    }
}

impl crate::Splat {
    /// The open campaign's party, as the rests' owner names it.
    fn party_of(&self) -> Option<PartyOf> {
        self.campaigns.active_campaign().map(|campaign| PartyOf {
            campaign: campaign.path,
        })
    }

    /// The members a rest goes to: their ids and names.
    fn resting(&self, who: &Who) -> Vec<(String, String)> {
        self.party
            .reader
            .members
            .iter()
            .filter(|member| match who {
                Who::Party => true,
                Who::One(id) => member.id == *id,
            })
            .map(|member| (member.id.clone(), member.name.clone()))
            .collect()
    }

    /// Why `who` cannot take a rest now, in the words a control shows; `None` when they can.
    /// Every control that offers a rest, and the press that takes it, ask this one function.
    pub(crate) fn rest_blocker(&mut self, who: &Who) -> Option<String> {
        let resting = self.resting(who);
        if resting.is_empty() {
            return Some("No players in this campaign’s party yet.".to_owned());
        }
        if !self.party.connected() {
            return Some("Connect to D&D Beyond in Settings to send rests to the sheets.".into());
        }
        if self.encounters.has_run() {
            return Some("Close the run before a rest.".to_owned());
        }
        if self.rests.waiting() {
            return Some("Wait for D&D Beyond to answer the last rest.".to_owned());
        }
        if *who == Who::Party {
            if self.timeline.unreadable().is_some() {
                return Some("The Timeline cannot be read, so the rest cannot go on it.".into());
            }
            if self.sessions.gv_played().is_none() {
                return Some("No session is being played.".to_owned());
            }
        }
        for (id, name) in &resting {
            if !self.party.reader.sheets.contains_key(id) {
                return Some(format!("Splat has not read {name}’s sheet yet."));
            }
            if let Some(reason) = self.party.sync_holds(id) {
                return Some(format!("{name}’s sheet: {reason}"));
            }
        }
        None
    }

    /// Whether the plan's Add of a rest is a rest the party takes (it asks, and goes to D&D
    /// Beyond): the plan shows the session being played, the party has players, and Splat is
    /// connected to D&D Beyond. Else the Add puts the event on the Timeline only, as for any
    /// other session, so a rest can be planned without a connection.
    pub(crate) fn plan_rest_asks(&mut self) -> bool {
        let played = self.sessions.gv_played();
        played.is_some()
            && self.sessions.gv_selected() == played
            && self.party.has_members()
            && self.party.connected()
    }

    /// Why the plan's Add of a rest cannot act now: the party's rest's reason, while the Add is
    /// a rest the party takes (`plan_rest_asks`).
    pub(crate) fn plan_rest_blocker(&mut self) -> Option<String> {
        if self.plan_rest_asks() {
            self.rest_blocker(&Who::Party)
        } else {
            None
        }
    }

    /// A rest pressed in `asked_in`: it asks there first. A press while the rest is blocked
    /// does nothing (its control is off and says why).
    pub(crate) fn ask_rest(&mut self, rest: Rest, who: Who, asked_in: AskedIn) {
        if self.rest_blocker(&who).is_some() {
            return;
        }
        let Some(owner) = self.party_of() else {
            return;
        };
        let names = self
            .resting(&who)
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        self.rests.asks.record(Ask {
            owner,
            rest,
            who,
            asked_in,
            names,
        });
    }

    /// A press of a rest's line, with the ticket of the line it was pressed on: a line that
    /// was replaced or ended reaches nothing.
    pub(crate) fn rest_press(
        &mut self,
        press: RestPress,
        ticket: Option<Ticket>,
        ctx: &StateContext,
    ) {
        match (press, ticket) {
            (RestPress::Cancel, Some(ticket)) => {
                self.rests.asks.use_press_by(ticket);
            }
            (RestPress::Take, Some(ticket)) => {
                if let Some(ask) = self.rests.asks.use_press_by(ticket) {
                    self.take_rest(ask, ctx);
                }
            }
            // The fault line is the owner's answer, with no ticket: it ends the failures of
            // the result it was drawn from, the newest.
            (RestPress::Dismiss, _) => {
                let open = self.party_of();
                if let Some(held) = &self.rests.held {
                    let _ = self.rests.done.revise_held(held, |rested| {
                        // Only the open campaign's line was drawn.
                        if open.as_ref() == Some(&rested.owner) {
                            rested
                                .sheets
                                .retain(|sheet| !matches!(sheet.answer, Answer::Failed(_)));
                        }
                    });
                }
            }
            (RestPress::Undo, Some(ticket)) => {
                let timeline = &mut self.timeline;
                let _ = self.rests.done.undo_by(ticket, |rested| {
                    let added = rested.event.as_ref().ok_or(())?;
                    let days = crate::timeline::day_numbers(timeline.events());
                    if !added.holds(timeline.events(), &days) {
                        return Err(());
                    }
                    timeline.undo_add(&added.id);
                    Ok(())
                });
            }
            (RestPress::Cancel | RestPress::Take | RestPress::Undo, None) => {}
        }
    }

    /// Take the rest the ask named: checked again, as the state may have changed since the ask
    /// showed. A party rest adds its Timeline event first, then every sheet is sent the rest.
    fn take_rest(&mut self, ask: Ask, ctx: &StateContext) {
        if self.rest_blocker(&ask.who).is_some() {
            return;
        }
        // The sign-in first: nothing is added to the Timeline for a rest that cannot go.
        let (_, session) = self.settings.campaign_session();
        let Some(session) = session else {
            return;
        };
        let event = match ask.who {
            Who::Party => self.add_rest_event(ask.rest),
            Who::One(_) => None,
        };
        let mut sheets = Vec::new();
        for (id, name) in self.resting(&ask.who) {
            let Some(campaign) = self
                .party
                .reader
                .sheets
                .get(&id)
                .map(|record| record.source.campaign_id.clone())
            else {
                continue;
            };
            let sending = splat_party::combat_sync::send_once(
                session.clone(),
                campaign,
                id.clone(),
                ask.rest.action(),
                ctx.waker(),
            );
            self.rests
                .sending
                .push((ask.owner.clone(), id.clone(), sending));
            sheets.push(Sheet {
                id,
                name,
                answer: Answer::Sending,
            });
        }
        self.rests.held = Some(self.rests.done.record_held(Rested {
            owner: ask.owner,
            rest: ask.rest,
            who: ask.who,
            event,
            sheets,
        }));
    }

    /// A party rest's Timeline event, at the end of the session being played, as the plan's
    /// Add makes it: its kind's word as its title, and a long rest with the full-HP ruling.
    fn add_rest_event(&mut self, rest: Rest) -> Option<Added> {
        let played = self.sessions.gv_played()?;
        let book = &mut self.timeline;
        let id = match rest {
            Rest::Long => book.add_long_rest(Some(played)),
            Rest::Short => book.add(rest.kind(), Some(played)),
        };
        if let Some(event) = book.events_mut().iter_mut().find(|event| event.id == id) {
            event.title = event.kind.word().to_owned();
        }
        let days = crate::timeline::day_numbers(book.events());
        let at = book.events().iter().position(|event| event.id == id)?;
        Some(Added {
            label: book.events()[at].label(days[at]),
            count: book.events().len(),
            restores: rest == Rest::Long,
            to: self.sessions.added_to_name(Some(played)),
            id,
        })
    }

    /// Each frame: D&D Beyond's answers, the Timeline the result rests on, and the plan's ask,
    /// which ends when the plan no longer shows the session being played.
    pub(crate) fn follow_rests(&mut self) {
        if self.page != crate::Page::Sessions || !self.plan_rest_asks() {
            self.rests.end_asks(|asked_in| *asked_in == AskedIn::Plan);
        }
        let mut answered = Vec::new();
        self.rests
            .sending
            .retain(|(owner, id, sending)| match sending.answer() {
                Some(sent) => {
                    answered.push((owner.clone(), id.clone(), sent));
                    false
                }
                None => true,
            });
        let open = self.party_of();
        for (owner, id, SentOnce { taken, record }) in answered {
            // A change of campaign waits for the answer (`blocked_switch`); were it to come for
            // another campaign, its sheet is not this campaign's to keep.
            if open.as_ref() != Some(&owner) {
                continue;
            }
            if let Some(record) = record {
                self.party.take_read(id.clone(), record);
            }
            let mut long_rest_for_one = false;
            if let Some(held) = &self.rests.held {
                let _ = self.rests.done.revise_held(held, |rested| {
                    if let Some(sheet) = rested.sheets.iter_mut().find(|sheet| sheet.id == id) {
                        sheet.answer = match &taken {
                            Ok(()) => Answer::Took,
                            Err(why) => Answer::Failed(why.clone()),
                        };
                    }
                    long_rest_for_one = taken.is_ok()
                        && rested.rest == Rest::Long
                        && matches!(&rested.who, Who::One(one) if *one == id);
                });
            }
            if long_rest_for_one {
                self.party.long_rest_taken(&id);
                // Tonight's values are built again without the value the rest replaced.
                self.carry_key = None;
            }
        }
        let revision = self.timeline.revision();
        if self.rests.timeline_seen != Some(revision) {
            self.rests.timeline_seen = Some(revision);
            let events = self.timeline.events();
            let days = crate::timeline::day_numbers(events);
            self.rests.done.disk_changed(|rested| {
                rested
                    .event
                    .as_ref()
                    .is_none_or(|added| added.holds(events, &days))
            });
        }
    }

    /// Answer a sheet's rest in a test build, which never reaches D&D Beyond.
    #[cfg(test)]
    pub(crate) fn simulate_rest_answer(&mut self, id: &str, taken: Result<(), String>) {
        let record = self
            .party
            .reader
            .sheets
            .get(id)
            .map(|sheet| (**sheet).clone());
        if let Some((_, _, sending)) = self.rests.sending.iter().find(|(_, one, _)| one == id) {
            sending.simulate_answer(SentOnce { taken, record });
        }
    }
}
