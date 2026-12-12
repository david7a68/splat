//! Rests the DM takes in play: for the whole party (the DM screen's party tile, and the session
//! plan's Add for the session being played) or for one player (a party tile row). One owner,
//! [`Rests`], keeps the three things a rest has:
//!
//! - **The ask.** A rest sent to D&D Beyond has no Undo, so a press first asks in the
//!   view it was pressed in (`AskedIn`): `Take a long rest for the party? It goes to 5 sheets on
//!   D&D Beyond, which cannot undo it.` with `Cancel` and `Take long rest`. Only the press of
//!   that line takes the rest, by its ticket.
//! - **The sending.** Each sheet gets the rest once, outside any sync
//!   (`combat_sync::send_once`): read, send, read back. The read after it goes to the party's
//!   copy of the sheet (`Party::take_read`).
//! - **The result.** A party rest adds its Timeline event to the session being played (a long
//!   rest with the full-HP ruling, as the plan's Add does) and holds the Timeline's own add
//!   result (`Book::record_added`): its `Undo add` is the Timeline's (`Book::undo_added`), which
//!   takes only that event off, while it is as the add left it. The result stays with what the
//!   sheets answered, and takes the answers still to come. The sheets keep the rest, and the
//!   words say so. In the plan, the Timeline's own Add line shows the event and its Undo. A rest for one player adds no event and has no Undo. The result says
//!   what each sheet answered, and a fault line names each sheet that did not take it.
//!
//! Without a connection or linked players, the party tile records only the Timeline event.
//! The plan does the same. A single player's rest always needs their sheet.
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

/// The Timeline event a party rest added, held by the Timeline's own add result
/// (`Book::record_added`), as Trackers holds the event its `Add to Timeline` made: the Timeline
/// decides when the add stands and what its Undo may remove (`Book::undo_added`, which checks
/// the whole event and the file).
struct Added {
    ticket: Ticket,
    /// The session it went to, in words (`Session 4`).
    to: Option<String>,
    /// A long rest with the full-HP ruling.
    restores: bool,
    /// The Timeline's add still stands (no later act on the event, no change of it).
    stands: bool,
    /// Why the Timeline refused its last Undo, while that stands.
    refused: Option<crate::design::results::Refusal>,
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
        // The sheets' answers stay; the Timeline's part follows the Timeline's own add
        // (`Added::stands`).
        disk_changed: DiskChanged::Stays,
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
    /// The Timeline's acts as the result last read them (`Book::acts_revision`).
    acts_seen: Option<crate::design::memo::Revision>,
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
            // In the plan, the Timeline's own Add line shows the event and its Undo; the rests'
            // line says only what the sheets answered.
            let with_event = matches!(asked_in, AskedIn::Tile { .. });
            lines.fault = fault_line(shown.value(), press(RestPress::Dismiss));
            if result_line(shown.value(), with_event).is_some() {
                let line = shown.outcome(frame, |rested| {
                    result_line(rested, with_event).expect("checked above")
                });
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

/// The result's line: what the rest did on the Timeline (`with_event`: not in the plan, whose
/// own Add line shows it), and which sheets took it or are still waiting. A sheet that did not
/// take it is the fault line's (`fault_line`). `None` when there is nothing else to say.
fn result_line(rested: &Rested, with_event: bool) -> Option<KeptOutcome<RestPress>> {
    let mut words = Vec::new();
    let sending = rested.names(|answer| *answer == Answer::Sending);
    // The Timeline's part, with its Undo, shows while its add stands. Its Undo takes only the
    // event: the result keeps what the sheets answered, and those still to come.
    let added = rested
        .event
        .as_ref()
        .filter(|added| added.stands && with_event);
    let undo = added.is_some();
    if let Some(added) = added {
        if let Some(refused) = &added.refused {
            words.push(refused.words().as_str().to_owned());
        }
        words.push(crate::timeline::page::added_message(
            rested.rest.title(),
            added.to.as_deref(),
            added.restores.then(Vec::new),
        ));
    }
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
        if undo {
            words.push("Undo takes it off the Timeline only.".to_owned());
        }
    }
    if words.is_empty() {
        return None;
    }
    let said = Said::new(crate::timeline::page::as_sentence(&words.join(" ")));
    Some(if undo {
        said.undo(UndoStep::of(Verb::Add, rested.rest.title()).pressed_as(RestPress::Undo))
            .into()
    } else {
        said.into()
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

    /// One player's rest always needs their sheet. A party with no linked sheets
    /// or no connection can record a rest on the Timeline alone.
    pub(crate) fn rest_on_sheets(&self, who: &Who) -> bool {
        *who != Who::Party || (self.party.connected() && !self.party.reader.members.is_empty())
    }

    /// The tile and its press check the same destination.
    pub(crate) fn tile_rest_blocker(&mut self, who: &Who) -> Option<String> {
        if self.rest_on_sheets(who) {
            self.rest_blocker(who)
        } else {
            self.rest_hold(who)
        }
    }

    /// What holds a rest even when no sheet will be sent one.
    fn rest_hold(&mut self, who: &Who) -> Option<String> {
        if !self.party.has_members() {
            return Some("No players in this campaign’s party yet.".into());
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
        None
    }

    /// Why the rest cannot go to D&D Beyond. A confirmed send never silently changes
    /// to a Timeline-only rest when the connection changes.
    pub(crate) fn rest_blocker(&mut self, who: &Who) -> Option<String> {
        if let Some(reason) = self.rest_hold(who) {
            return Some(reason);
        }
        if !self.party.connected() {
            return Some("Connect to D&D Beyond in Settings to send rests to the sheets.".into());
        }
        let resting = self.resting(who);
        if resting.is_empty() {
            return Some("No linked sheet for this rest.".to_owned());
        }
        if *who == Who::Party && resting.iter().all(|(id, _)| self.sheet_holds(id).is_some()) {
            return Some("No player’s sheet can take a rest now.".to_owned());
        }
        // One player's sheet stops only that player's rest: in a party rest it is that sheet's
        // own answer (`sheet_holds`).
        if let (Who::One(_), [(id, name)]) = (who, resting.as_slice())
            && let Some(reason) = self.sheet_holds(id)
        {
            return Some(format!("{name}’s sheet: {reason}"));
        }
        None
    }

    /// Why the rest cannot go to sheet `id` now: not read yet, or the Party page's sync of it
    /// has a change on its way, a conflict or a read running.
    fn sheet_holds(&self, id: &str) -> Option<&'static str> {
        if !self.party.reader.sheets.contains_key(id) {
            Some("Splat has not read it yet.")
        } else {
            self.party.sync_holds(id)
        }
    }

    /// Whether the plan's Add of a rest is a rest the party takes (it asks, and goes to D&D
    /// Beyond): the plan shows the session being played, the party has players, and Splat is
    /// connected to D&D Beyond. Else the Add puts the event on the Timeline only, as for any
    /// other session, so a rest can be planned without a connection.
    pub(crate) fn plan_rest_asks(&mut self) -> bool {
        let played = self.sessions.gv_played();
        played.is_some()
            && self.sessions.gv_selected() == played
            && self.rest_on_sheets(&Who::Party)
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

    /// Ask before sending to a sheet. A Timeline event on its own has Undo.
    pub(crate) fn ask_rest(&mut self, rest: Rest, who: Who, asked_in: AskedIn) {
        if self.tile_rest_blocker(&who).is_some() {
            return;
        }
        let Some(owner) = self.party_of() else {
            return;
        };
        if !self.rest_on_sheets(&who) {
            if let Some(event) = self.add_rest_event(rest) {
                self.rests.held = Some(self.rests.done.record_held(Rested {
                    owner,
                    rest,
                    who,
                    event: Some(event),
                    sheets: Vec::new(),
                }));
            }
            return;
        }
        // The sheets the rest will go to: in a party rest, a sheet that cannot take it now is not
        // counted (it is named in the fault line when the rest is taken).
        let names = self
            .resting(&who)
            .into_iter()
            .filter(|(id, _)| self.sheet_holds(id).is_none())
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
            // The Timeline's own Undo of its add: the event goes only while it is as the add
            // left it, in the book and in the file; else the Timeline keeps why, and the result
            // opens with it (`follow_rests`).
            (RestPress::Undo, Some(ticket)) => {
                let gone = self
                    .rests
                    .done
                    .get_by(&ticket)
                    .and_then(|shown| shown.value().event.as_ref())
                    .and_then(|added| self.timeline.undo_added(&added.ticket))
                    .is_some();
                // The event went: the result keeps what the sheets answered, and those to come.
                if gone {
                    let _ = self
                        .rests
                        .done
                        .revise_by(&ticket, |rested| rested.event = None);
                }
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
            let campaign = self
                .party
                .reader
                .sheets
                .get(&id)
                .map(|record| record.source.campaign_id.clone());
            let (Some(campaign), None) = (campaign, self.sheet_holds(&id)) else {
                // This sheet stops only itself: the others rest, and the fault line says why.
                let why = self
                    .sheet_holds(&id)
                    .unwrap_or("Splat has not read it yet.");
                sheets.push(Sheet {
                    id,
                    name,
                    answer: Answer::Failed(format!("{why} The rest did not go to it.")),
                });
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
        if let Some(event) = book.event_mut(&id) {
            event.title = event.kind.word().to_owned();
        }
        Some(Added {
            ticket: book.record_added(&id)?,
            restores: rest == Rest::Long,
            to: self.sessions.added_to_name(Some(played)),
            stands: true,
            refused: None,
        })
    }

    /// Each frame: D&D Beyond's answers, the Timeline the result rests on, and the plan's ask,
    /// which ends when the plan no longer shows the session being played.
    pub(crate) fn follow_rests(&mut self) {
        if !self.party.connected() {
            self.rests.end_asks(|_| true);
        } else if self.page != crate::Page::Sessions || !self.plan_rest_asks() {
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
        // The Timeline's part of the result follows the Timeline's own add, read again only
        // when the events' acts changed.
        let revision = self.timeline.acts_revision();
        if self.rests.acts_seen != Some(revision) {
            self.rests.acts_seen = Some(revision);
            let timeline = &self.timeline;
            if let Some(held) = &self.rests.held {
                let _ = self.rests.done.revise_held(held, |rested| {
                    if let Some(added) = &mut rested.event {
                        let now = timeline.added_by(&added.ticket);
                        added.stands = now.is_some();
                        added.refused = now.flatten();
                    }
                });
            }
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
