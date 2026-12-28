//! Rests taken in play, from Party, the DM screen's party tile and the plan of the session in play.
//! The party's rest goes on the Timeline and to each linked sheet; one player's goes to their sheet.
use crate::design::{ResultOrder, acts::Act};
use crate::sessions::NoteUndo;
use crate::state_context::StateContext;
use crate::timeline::{Book, Kind};
use splat_campaign::and_list;
use splat_party::combat_sync::{Sending, SentOnce, SheetAction};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rest {
    Short,
    Long,
}

impl Rest {
    pub(crate) const BOTH: [Rest; 2] = [Rest::Short, Rest::Long];

    fn pick<T>(self, short: T, long: T) -> T {
        match self {
            Self::Short => short,
            Self::Long => long,
        }
    }

    pub(crate) fn title(self) -> &'static str {
        self.kind().word()
    }

    pub(crate) fn plan_label(self) -> &'static str {
        self.pick("Plan short rest", "Plan long rest")
    }

    pub(crate) fn record_label(self) -> &'static str {
        self.pick("Add short rest to Timeline", "Add long rest to Timeline")
    }

    pub(crate) fn party_label(self, sends: bool) -> &'static str {
        if sends {
            self.pick("Rest party (short)…", "Rest party (long)…")
        } else {
            let short = "Rest party (short, no Hit Dice)";
            self.pick(short, "Rest party (long, full HP)")
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        use crate::design::icons;
        self.pick(icons::SHORT_REST, icons::LONG_REST)
    }

    pub(crate) fn take(self) -> &'static str {
        self.pick("Take short rest", "Take long rest")
    }

    fn word(self) -> &'static str {
        self.pick("short rest", "long rest")
    }

    pub(crate) fn kind(self) -> Kind {
        self.pick(Kind::ShortRest, Kind::LongRest)
    }

    pub(crate) fn of_kind(kind: Kind) -> Option<Self> {
        Self::BOTH.into_iter().find(|rest| rest.kind() == kind)
    }

    fn action(self) -> SheetAction {
        SheetAction::rest(self == Self::Long)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Party,
    One(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AskedIn {
    Tile { grid: String, tile: String },
    Plan(Uuid),
    Party,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    campaign: Uuid,
    session: Option<Uuid>,
    pub(crate) rest: Rest,
    pub(crate) who: Who,
    asked_in: AskedIn,
    sheets: Vec<Target>,
    local: Vec<String>,
    /// What stopped the rest when the DM took it. The question is over, and only Cancel is left.
    pub(crate) refused: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct Target {
    id: String,
    name: String,
    to: Result<String, &'static str>,
}

impl Ask {
    pub(crate) fn words(&self) -> String {
        let (go, held): (Vec<_>, Vec<_>) = self.sheets.iter().partition(|sheet| sheet.to.is_ok());
        let names = |sheets: Vec<&Target>| sheets.iter().map(|s| s.name.clone()).collect();
        let go: Vec<String> = names(go);
        let who = match self.who {
            Who::One(_) => and_list(&go),
            Who::Party => "the party".into(),
        };
        if go.is_empty() {
            let rest = self.rest.word();
            return format!(
                "Take a {rest} for {who}? It goes on the Timeline. No sheet is linked now."
            );
        }
        let mut words = format!(
            "Take a {} for {who}? It goes to {} on D&D Beyond, which cannot undo it.",
            self.rest.word(),
            whose_sheets(&self.who, &go)
        );
        if self.who == Who::Party {
            let mut skipped: Vec<String> = names(held);
            skipped.extend(self.local.iter().cloned());
            if !skipped.is_empty() {
                words += &format!(" The rest skips {} on D&D Beyond.", and_list(&skipped));
            }
            if self.rest == Rest::Long {
                words = format!("{words} {}", crate::timeline::REST_RESTORES_WORDS);
            }
        }
        if self.rest == Rest::Short {
            words += " This spends no Hit Dice.";
        }
        words
    }
}

fn whose_sheets(who: &Who, names: &[String]) -> String {
    match (who, names) {
        (Who::One(_), [name]) => format!("{name}’s sheet"),
        _ => crate::design::count(names.len(), "sheet", "sheets"),
    }
}

/// A sheet can refuse a rest. A plan can fail to follow the rest or its Undo or Redo.
enum Refused {
    Sheet {
        id: String,
        name: String,
        plan: Option<Uuid>,
    },
    Plan {
        session: Uuid,
        name: Option<String>,
        /// Only the first check of the reminder depends on the Timeline action standing.
        event: Option<ResultOrder>,
    },
}

pub(crate) struct Refusal {
    pub(crate) id: ResultOrder,
    campaign: Uuid,
    by: Refused,
    words: String,
}

impl Refusal {
    fn plan_fault(
        campaign: Uuid,
        session: Uuid,
        name: Option<String>,
        event: Option<ResultOrder>,
        words: String,
    ) -> Self {
        Self {
            id: ResultOrder::issue(),
            campaign,
            by: Refused::Plan {
                session,
                name,
                event,
            },
            words,
        }
    }

    fn plan(&self) -> Option<Uuid> {
        match self.by {
            Refused::Sheet { plan, .. } => plan,
            Refused::Plan { session, .. } => Some(session),
        }
    }

    fn event(&self) -> Option<ResultOrder> {
        match self.by {
            Refused::Plan { event, .. } => event,
            Refused::Sheet { .. } => None,
        }
    }

    pub(crate) fn message(&self, asked_in: &AskedIn) -> (String, String) {
        match &self.by {
            Refused::Sheet { name, .. } => (
                self.words.clone(),
                format!("Dismiss the rest message for {name}"),
            ),
            Refused::Plan {
                name: Some(name), ..
            } => {
                let words = match asked_in {
                    AskedIn::Plan(_) => self.words.clone(),
                    _ => format!("{name} · {}", self.words),
                };
                (words, format!("Dismiss the plan message for {name}"))
            }
            Refused::Plan { .. } => (self.words.clone(), "Dismiss the plan message".into()),
        }
    }
}

/// The last rest, with whether each sheet took it (`None` until it answers).
struct Rested {
    receipt: ResultOrder,
    campaign: Uuid,
    session: Option<Uuid>,
    rest: Rest,
    who: Who,
    /// The Timeline results of the party's rests of this kind in a row. The last that stands speaks
    /// for them.
    events: Vec<ResultOrder>,
    sheets: Vec<(Target, Option<bool>)>,
}

impl Rested {
    fn plan(&self) -> Option<Uuid> {
        self.session.filter(|_| self.who == Who::Party)
    }

    fn refusal(&self, sheet: &Target, why: &str) -> Refusal {
        let (name, rest) = (&sheet.name, self.rest.word());
        Refusal {
            id: ResultOrder::issue(),
            campaign: self.campaign,
            by: Refused::Sheet {
                id: sheet.id.clone(),
                name: name.clone(),
                plan: self.plan(),
            },
            words: format!("{name}’s sheet did not take the {rest}: {why}"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Said {
    pub(crate) words: Option<(ResultOrder, String)>,
    pub(crate) undo: Option<(ResultOrder, String)>,
    /// Why the last Undo took nothing back.
    pub(crate) undo_refused: Option<(ResultOrder, String)>,
}

/// The tick of a rest in the plan goes back and forth with the act on the Timeline.
struct Tick {
    act: ResultOrder,
    campaign: Uuid,
    session: Uuid,
    rest: Rest,
    applied: bool,
    undo: NoteUndo,
}

#[derive(Default)]
pub(crate) struct Rests {
    ticks: Vec<Tick>,
    ask: Option<Ask>,
    done: Option<Rested>,
    refusals: Vec<Refusal>,
    sending: Vec<(String, Sending)>,
}

impl Rests {
    pub(crate) fn asked(&self, asked_in: &AskedIn) -> Option<&Ask> {
        self.ask.as_ref().filter(|ask| ask.asked_in == *asked_in)
    }

    pub(crate) fn cancel(&mut self) {
        self.ask = None;
    }

    pub(crate) fn end_asks(&mut self, gone: impl Fn(&AskedIn) -> bool) {
        self.ask = self.ask.take().filter(|ask| !gone(&ask.asked_in));
    }

    pub(crate) fn waiting(&self) -> bool {
        !self.sending.is_empty()
    }

    /// A new attempt ends the reasons for just those sheets or that plan.
    fn end_refusals(&mut self, campaign: Uuid, plan: Option<Uuid>, rests: impl Fn(&str) -> bool) {
        self.refusals.retain(|old| {
            old.campaign != campaign
                || match &old.by {
                    Refused::Sheet { id, .. } => !rests(id),
                    Refused::Plan { session, .. } => plan != Some(*session),
                }
        });
    }
}

impl crate::Splat {
    /// Party shows each rest of the campaign, and a plan its own.
    fn rest_shown(&self, asked_in: &AskedIn, campaign: Uuid, plan: Option<Uuid>) -> bool {
        self.campaigns.active_id() == Some(campaign)
            && !matches!(asked_in, AskedIn::Plan(id) if plan != Some(*id))
    }

    fn rest_refusals(&self, asked_in: &AskedIn) -> impl Iterator<Item = &Refusal> {
        self.rests
            .refusals
            .iter()
            .filter(move |refusal| self.rest_shown(asked_in, refusal.campaign, refusal.plan()))
            .filter(|refusal| {
                refusal
                    .event()
                    .is_none_or(|id| self.standing_event(id).is_some())
            })
    }

    /// A plan outside play still explains why its reminder did not follow the event.
    /// The question and the sheets' answers only belong in the plan in play.
    pub(crate) fn rest_messages(
        &mut self,
        asked_in: &AskedIn,
    ) -> (Option<&Ask>, Said, impl Iterator<Item = &Refusal>) {
        let live = self.can_ask_in(asked_in);
        let (ask, said) = if live {
            (self.rests.asked(asked_in), self.rest_said(asked_in))
        } else {
            (None, Said::default())
        };
        let refusals = self
            .rest_refusals(asked_in)
            .filter(move |r| live || matches!(r.by, Refused::Plan { .. }));
        (ask, said, refusals)
    }

    pub(crate) fn rest_said(&self, asked_in: &AskedIn) -> Said {
        let done = self.rests.done.as_ref();
        let Some(done) = done.filter(|done| self.rest_shown(asked_in, done.campaign, done.plan()))
        else {
            return Said::default();
        };
        let names = |which: Option<bool>| {
            let sheets = done.sheets.iter().filter(|(_, took)| *took == which);
            sheets
                .map(|(sheet, _)| sheet.name.clone())
                .collect::<Vec<_>>()
        };
        let sending = names(None);
        let took = names(Some(true));
        let rest = done.rest.word();
        let in_plan = matches!(asked_in, AskedIn::Plan(_));
        let newest = self.results(&done.events).next_back();
        let newest = newest.filter(|_| !in_plan);
        let undo_refused = newest.and_then(|act| Some((act.id, act.refused.clone()?)));
        let stand = self.standing(done);
        let mut words = Vec::new();
        let mut undo = None;
        if let Some(act) = stand.last()
            && !in_plan
        {
            let one = format!("“{}”", done.rest.title());
            words.push(match stand.len() {
                1 => act.words.clone(),
                many => act.words.replacen(&one, &format!("{many} {rest}s"), 1),
            });
            undo = act.undo.clone().map(|label| (act.id, label));
            if done.rest == Rest::Short && done.sheets.is_empty() {
                words.push("No Hit Dice spent.".into());
            }
        }
        if !sending.is_empty() {
            let whose = whose_sheets(&done.who, &sending);
            words.push(format!("Sending it to {whose} on D&D Beyond."));
        } else if !took.is_empty() {
            let all = done.sheets.len();
            let whom = match &done.who {
                Who::One(_) => and_list(&took),
                Who::Party if took.len() == all => "the party".into(),
                Who::Party => format!("{} of {all} sheets", took.len()),
            };
            words.push(format!("D&D Beyond took the {rest} for {whom}."));
        }
        if !stand.is_empty() && !done.sheets.is_empty() && !words.is_empty() {
            words.push("Undo takes it off the Timeline only.".into());
        }
        Said {
            words: (!words.is_empty()).then(|| (done.receipt, words.join(" "))),
            undo,
            undo_refused,
        }
    }

    pub(crate) fn dismiss_rest_fault(&mut self, id: ResultOrder) {
        self.rests.refusals.retain(|refusal| refusal.id != id);
    }

    /// The Undo of this act, or why it was refused, is on screen where a rest was asked.
    pub(crate) fn shows_rest(&self, asked_in: &AskedIn, act: ResultOrder) -> bool {
        let said = self.rest_said(asked_in);
        let mut shown = said.undo.into_iter().chain(said.undo_refused);
        shown.any(|(id, _)| id == act)
    }

    pub(crate) fn undo_rest(&mut self) {
        let done = self.rests.done.as_ref();
        if let Some(event) = done.and_then(|done| Some(self.standing(done).last()?.id)) {
            self.timeline.undo(event);
        }
    }

    fn results(&self, events: &[ResultOrder]) -> impl DoubleEndedIterator<Item = &Act<Book>> {
        events.iter().filter_map(|id| self.timeline.act(*id))
    }

    /// A result and its plan warning use the same test for an event that still stands.
    fn standing_event(&self, id: ResultOrder) -> Option<&Act<Book>> {
        self.timeline.act(id).filter(|act| act.stands())
    }

    fn standing(&self, done: &Rested) -> Vec<&Act<Book>> {
        done.events
            .iter()
            .filter_map(|id| self.standing_event(*id))
            .collect()
    }

    fn rest_targets(&self, who: &Who) -> impl Iterator<Item = Target> {
        let reader = &self.party.reader;
        let members = match who {
            Who::Party => &reader.members[..],
            Who::One(id) => reader
                .member(id)
                .map(std::slice::from_ref)
                .unwrap_or_default(),
        };
        members.iter().map(|member| Target {
            id: member.id.clone(),
            name: member.name.clone(),
            to: self.party.rest_destination(&member.id).map(str::to_owned),
        })
    }

    pub(crate) fn rest_on_sheets(&self, who: &Who) -> bool {
        let linked = !self.party.reader.members.is_empty();
        *who != Who::Party || (linked && self.settings.login().is_some())
    }

    /// Where the party's rest goes, in the words of each place that offers it.
    pub(crate) fn party_rest_goes(&self) -> &'static str {
        match self.rest_on_sheets(&Who::Party) {
            true => "D&D Beyond and Splat",
            false => "Splat only",
        }
    }

    pub(crate) fn rest_blocker(&mut self, who: &Who) -> Option<String> {
        let party = *who == Who::Party;
        let hold = if !self.party.has_members() {
            Some("No players in this campaign’s party yet.")
        } else if let Some(why) = crate::timeline::rest_blocked_by_run(self.encounters.has_run()) {
            Some(why)
        } else if self.rests.waiting() {
            Some("Wait for D&D Beyond to answer the last rest.")
        } else if party && self.timeline.unreadable().is_some() {
            Some("The Timeline cannot be read, so the rest cannot go on it.")
        } else if party && self.sessions.gv_played().is_none() {
            Some("Press Play session first, or add the rest on Timeline.")
        } else if self.rest_on_sheets(who) && !self.party.connected() {
            Some("Connect to D&D Beyond in Settings to send rests to the sheets.")
        } else {
            None
        };
        if hold.is_some() || !self.rest_on_sheets(who) {
            return hold.map(str::to_owned);
        }
        let Who::One(id) = who else {
            return (!self.party.can_rest())
                .then(|| "No player’s sheet can take a rest now.".into());
        };
        let Some(member) = self.party.reader.member(id) else {
            return Some("No linked sheet for this rest.".into());
        };
        self.party
            .rest_destination(id)
            .err()
            .map(|why| format!("{}’s sheet: {why}", member.name))
    }

    fn plan_in_play(&mut self) -> Option<Uuid> {
        let played = self.sessions.gv_played();
        played.filter(|id| self.sessions.gv_selected() == Some(*id))
    }

    pub(crate) fn plan_rest_blocker(&mut self) -> Option<String> {
        if self.plan_in_play().is_none() {
            return Some("Open the session in play to rest the party.".into());
        }
        self.rest_blocker(&Who::Party)
    }

    fn can_ask_in(&mut self, asked_in: &AskedIn) -> bool {
        match asked_in {
            AskedIn::Tile { .. } => true,
            AskedIn::Party => self.page == crate::Page::Party,
            AskedIn::Plan(id) => {
                self.page == crate::Page::Sessions && self.plan_in_play() == Some(*id)
            }
        }
    }

    fn rest_now(&mut self, rest: Rest, who: Who, asked_in: AskedIn) -> Option<Ask> {
        let campaign = self.campaigns.active_id()?;
        if !self.can_ask_in(&asked_in) || self.rest_blocker(&who).is_some() {
            return None;
        }
        let sends = self.rest_on_sheets(&who);
        let local = self.party.by_hand.members().iter();
        let local = local.filter(|_| who == Who::Party);
        Some(Ask {
            campaign,
            session: self.sessions.gv_played(),
            rest,
            asked_in,
            sheets: if sends {
                self.rest_targets(&who).collect()
            } else {
                Vec::new()
            },
            local: local.map(|member| member.facts.name.clone()).collect(),
            who,
            refused: None,
        })
    }

    /// Ask before a rest goes to D&D Beyond. A rest in Splat only has an Undo and needs no
    /// question.
    pub(crate) fn ask_rest(&mut self, rest: Rest, who: Who, asked_in: AskedIn) {
        match self.rest_now(rest, who, asked_in) {
            Some(ask) if ask.sheets.is_empty() => self.take_rest(ask, None),
            Some(ask) => self.rests.ask = Some(ask),
            None => {}
        }
    }

    pub(crate) fn answer_rest(&mut self, choose_dice: bool, ctx: &StateContext) -> Option<String> {
        let ask = self.rests.ask.take()?;
        let Some(now) = self.rest_now(ask.rest, ask.who.clone(), ask.asked_in.clone()) else {
            let refused = self.rest_blocker(&ask.who);
            self.rests.ask = refused.is_some().then_some(Ask { refused, ..ask });
            return None;
        };
        if now != ask {
            self.rests.ask = Some(now);
            return None;
        }
        match &ask.who {
            // The old reason stays until the sheet gets a rest: the DM can still cancel.
            Who::One(id) if choose_dice => return Some(id.clone()),
            _ => self.take_rest(ask, Some(ctx)),
        }
        None
    }

    /// The form of this sheet sent a rest.
    pub(crate) fn sheet_rested(&mut self, sheet: &str) {
        if let Some(campaign) = self.campaigns.active_id() {
            self.rests.end_refusals(campaign, None, |id| id == sheet);
        }
    }

    fn take_rest(&mut self, ask: Ask, ctx: Option<&StateContext>) {
        let session = self.settings.campaign_session().1;
        let mut events = Vec::new();
        let mut warning = None;
        if ask.who == Who::Party {
            let Some((event, refused)) = self.add_rest_event(&ask) else {
                return;
            };
            warning = refused;
            let same = |done: &Rested| {
                let of = (done.campaign, done.session, done.rest);
                of == (ask.campaign, ask.session, ask.rest) && done.who == ask.who
            };
            let before = self.rests.done.as_ref().filter(|done| same(done));
            let stand = before.map_or_else(Vec::new, |done| self.standing(done));
            // The reason of an Undo that was refused ends here, so that rest leaves the line.
            let stand = stand.iter().filter(|act| act.refused.is_none());
            events = stand.map(|act| act.id).collect();
            events.push(event);
        }
        let mut done = Rested {
            receipt: ResultOrder::issue(),
            campaign: ask.campaign,
            session: ask.session,
            rest: ask.rest,
            who: ask.who,
            events,
            sheets: Vec::new(),
        };
        let asked = |id: &str| ask.sheets.iter().any(|sheet| sheet.id == id);
        self.rests.end_refusals(done.campaign, done.plan(), asked);
        self.rests.refusals.extend(warning);
        for sheet in ask.sheets {
            let took = match (&sheet.to, &session, ctx) {
                (Ok(campaign), Some(session), Some(ctx)) => {
                    let sending = splat_party::combat_sync::send_once(
                        session.clone(),
                        campaign.clone(),
                        sheet.id.clone(),
                        ask.rest.action(),
                        ctx.waker(),
                    );
                    self.rests.sending.push((sheet.id.clone(), sending));
                    None
                }
                (to, ..) => {
                    let why = to.as_ref().err().unwrap_or(&"Splat is not connected.");
                    let why = format!("{why} The rest did not go to it.");
                    self.rests.refusals.push(done.refusal(&sheet, &why));
                    Some(false)
                }
            };
            done.sheets.push((sheet, took));
        }
        self.rests.done = Some(done);
    }

    fn add_rest_event(&mut self, ask: &Ask) -> Option<(ResultOrder, Option<Refusal>)> {
        let played = ask.session?;
        let rest = ask.rest;
        let book = &mut self.timeline;
        let id = match rest {
            Rest::Long => book.add_long_rest(played),
            Rest::Short => book.add(rest.kind(), Some(played)),
        };
        book.edit_event(&id, |event| event.title = event.kind.word().to_owned());
        let to = self.sessions.added_to_name(Some(played));
        let act = book.record_party_rest(&id, to.as_deref(), &self.encounters.saved_runs())?;
        let ticked = self.sessions.complete_rest(played, rest.title());
        let ticked = ticked.map(|undo| {
            self.rests.ticks.extend(undo.map(|undo| Tick {
                act,
                campaign: ask.campaign,
                session: played,
                rest,
                applied: true,
                undo,
            }));
        });
        let warning = ticked
            .err()
            .map(|words| Refusal::plan_fault(ask.campaign, played, to, Some(act), words));
        Some((act, warning))
    }

    /// Each way to Undo and Redo moves the act, so its tick follows here. A plan that cannot follow
    /// says why, and keeps its words from then on.
    fn follow_ticks(&mut self) {
        let Self {
            rests,
            sessions,
            timeline,
            ..
        } = self;
        // Keep a first check through Undo for Redo, but never past its history.
        rests.refusals.retain(|r| {
            r.event()
                .is_none_or(|id| timeline.acts.applied(id).is_some())
        });
        rests.ticks.retain_mut(|tick| {
            let Some(applied) = timeline.acts.applied(tick.act) else {
                return false;
            };
            if applied == tick.applied {
                return true;
            }
            tick.applied = applied;
            if let Err(words) = sessions.swap_rest_tick(&mut tick.undo, tick.rest.title()) {
                let name = sessions.added_to_name(Some(tick.session));
                rests.refusals.push(Refusal::plan_fault(
                    tick.campaign,
                    tick.session,
                    name,
                    None,
                    words,
                ));
                return false;
            }
            true
        });
    }

    pub(crate) fn follow_rests(&mut self) {
        self.follow_ticks();
        if let Some(ask) = self.rests.ask.clone() {
            let holds = self.settings.login().is_some()
                && self.campaigns.active_id() == Some(ask.campaign)
                && self.sessions.gv_played() == ask.session
                && self.can_ask_in(&ask.asked_in);
            let allowed = ask.refused.is_some() && self.rest_blocker(&ask.who).is_none();
            if !holds || allowed {
                self.rests.ask = None;
            }
        }
        if !self.rests.waiting() {
            return;
        }
        let mut answered = Vec::new();
        let connection = self.party.reader.connection();
        self.rests.sending.retain(|(id, sending)| {
            let answer = sending.answer(connection);
            let waits = answer.is_none();
            answered.extend(answer.map(|answer| (id.clone(), answer)));
            waits
        });
        let open = self.campaigns.active_id();
        for (id, SentOnce { taken, record }) in answered {
            let done = self.rests.done.as_mut();
            let Some(done) = done.filter(|done| Some(done.campaign) == open) else {
                continue;
            };
            if let Some(at) = done.sheets.iter().position(|(sheet, _)| sheet.id == id) {
                done.sheets[at].1 = Some(taken.is_ok());
                let refused = taken.as_ref().err();
                let refused = refused.map(|why| done.refusal(&done.sheets[at].0, why));
                self.rests.refusals.extend(refused);
            }
            // The party's long rest is on the Timeline, which gives everyone's HP.
            let long = taken.is_ok() && done.rest == Rest::Long && done.who != Who::Party;
            if let Some(record) = record {
                self.party.take_read(record);
            }
            if long {
                self.party.long_rest_taken(&id);
                self.carry_key = None;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn simulate_rest_answer(&mut self, id: &str, taken: Result<(), String>) {
        let record = self.party.sheet(id).cloned();
        if let Some((_, sending)) = self.rests.sending.iter().find(|(one, _)| one == id) {
            sending.simulate_answer(SentOnce { taken, record });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Splat;
    use crate::fixtures::{PLAIN_LAST, PLAIN_TONIGHT, RUN, Seed, World};
    use crate::settings::Account;
    use crate::test_support::sheets::HEROES;
    use splat_party::party_sync::Member;

    #[test]
    fn rest_blockers_follow_the_target_and_play_state() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut app = World::build(root, &root.join("cache"), "rest-blockers", Seed::Plain).app();
        let ctx = StateContext::new();
        let campaign = app.campaigns.active_campaign().unwrap();
        app.sessions.poll(&ctx, Some(&campaign), &mut app.timeline);
        let note = |title| {
            app.sessions
                .gv_notes()
                .iter()
                .find(|note| note.title == title)
                .unwrap()
                .id
        };
        let (live, previous) = (note(PLAIN_TONIGHT), note(PLAIN_LAST));
        app.sessions.open(live);
        assert!(app.sessions.play_shown(live, &app.timeline).is_ok());

        let [first, second, ..] = &HEROES;
        for hero in [first, second] {
            let sheet = hero.snapshot().unwrap();
            app.party.reader.members.push(Member {
                id: hero.id.to_owned(),
                name: sheet.definition.splat_name.clone(),
                level: Some(6),
            });
            app.party.take_read(sheet);
        }
        let connect = |app: &mut Splat, account| {
            app.settings.simulate(account);
            app.party.sync(&ctx, None, app.settings.login(), false);
        };
        let party = Who::Party;
        let one = Who::One(first.id.to_owned());

        let expect = |app: &mut Splat, state, party_tile, one_tile, plan| {
            for (surface, actual, expected) in [
                ("party tile", app.rest_blocker(&party), party_tile),
                ("one sheet tile", app.rest_blocker(&one), one_tile),
                ("session plan", app.plan_rest_blocker(), plan),
            ] {
                assert_eq!(actual.as_deref(), expected, "{state}, {surface}");
            }
        };

        connect(&mut app, Account::NotConnected);
        let offline = Some("Connect to D&D Beyond in Settings to send rests to the sheets.");
        assert!(!app.rest_on_sheets(&party));
        expect(&mut app, "offline", None, offline, None);

        connect(&mut app, Account::Connected);
        assert!(app.rest_on_sheets(&party));
        expect(&mut app, "ready", None, None, None);

        // The question holds what it asked. A sign-out under it asks again.
        let here = AskedIn::Plan(live);
        app.page = crate::Page::Sessions;
        // A change of permission between the question and the answer changes who can rest.
        app.ask_rest(Rest::Long, Who::Party, here.clone());
        for hero in [first, second] {
            let mut sheet = hero.snapshot().unwrap();
            sheet.source.raw["canEdit"] = false.into();
            app.party.take_read(sheet);
            app.answer_rest(false, &ctx);
            assert!(!app.rests.waiting() && app.rests.done.is_none());
        }
        let none = Some("No player’s sheet can take a rest now.");
        let denied =
            Some("Brannoch Vale’s sheet: This sign-in cannot edit this character on D&D Beyond.");
        expect(&mut app, "read only", none, denied, none);
        assert_eq!(app.rests.asked(&here).unwrap().refused.as_deref(), none);
        app.rests.cancel();
        app.party.take_read(first.snapshot().unwrap());
        expect(&mut app, "one writable", None, None, None);
        let member = app.party.reader.members.remove(0);
        app.party.reader.glances_changed();
        let missing = Some("No linked sheet for this rest.");
        expect(&mut app, "left the party", none, missing, none);
        app.party.reader.members.push(member);
        app.party.reader.glances_changed();
        expect(&mut app, "joined at the end", None, None, None);
        app.party.take_read(second.snapshot().unwrap());

        app.ask_rest(Rest::Long, Who::Party, here.clone());
        let asked = app.rests.asked(&here).unwrap().words();
        connect(&mut app, Account::NotConnected);
        app.answer_rest(false, &ctx);
        assert!(app.rests.done.is_none(), "nothing was taken");
        let again = app.rests.asked(&here).unwrap().words();
        assert_ne!(asked, again);
        assert!(again.contains("No sheet is linked now."), "{again}");
        app.rests.cancel();
        connect(&mut app, Account::Connected);

        // The question of Party goes when the DM leaves the page.
        app.page = crate::Page::Party;
        app.ask_rest(Rest::Long, Who::Party, AskedIn::Party);
        app.follow_rests();
        assert!(app.rests.asked(&AskedIn::Party).is_some());
        app.page = crate::Page::Sessions;
        app.follow_rests();
        assert!(app.rests.asked(&AskedIn::Party).is_none());

        // The plan closes its own reasons. The choice of Hit Dice keeps the reason of that sheet
        // until it gets a rest.
        app.ask_rest(Rest::Long, Who::Party, here.clone());
        app.answer_rest(false, &ctx);
        app.simulate_rest_answer(first.id, Ok(()));
        app.simulate_rest_answer(second.id, Err("No.".into()));
        app.follow_rests();
        app.page = crate::Page::Party;
        app.ask_rest(Rest::Long, one.clone(), AskedIn::Party);
        app.answer_rest(false, &ctx);
        app.simulate_rest_answer(first.id, Err("No.".into()));
        app.follow_rests();
        let faults = |app: &Splat, asked_in| {
            app.rest_refusals(asked_in)
                .map(|fault| fault.words.matches("did not take the").count())
                .sum::<usize>()
        };
        assert_eq!([&here, &AskedIn::Party].map(|at| faults(&app, at)), [1, 2]);
        let refusal = app.rest_refusals(&here).next().unwrap().id;
        // The sheet form can send a rest from another campaign, even for the same player.
        let other = app
            .campaigns
            .all()
            .iter()
            .find(|c| c.name == crate::fixtures::QUIET_CAMPAIGN)
            .unwrap()
            .id;
        app.campaigns.choose(Some(other));
        assert_eq!(faults(&app, &AskedIn::Party), 0);
        app.sheet_rested(first.id);
        app.campaigns.choose(Some(campaign.id));
        assert_eq!(
            [&here, &AskedIn::Party].map(|at| faults(&app, at)),
            [1, 2],
            "only a retry in this campaign ends these refusals"
        );
        app.dismiss_rest_fault(refusal);
        assert_eq!([&here, &AskedIn::Party].map(|at| faults(&app, at)), [0, 1]);
        app.ask_rest(Rest::Short, one.clone(), AskedIn::Party);
        assert_eq!(app.answer_rest(true, &ctx).as_deref(), Some(first.id));
        assert_eq!(faults(&app, &AskedIn::Party), 1);
        app.sheet_rested(first.id);
        assert_eq!(faults(&app, &AskedIn::Party), 0);
        app.page = crate::Page::Sessions;

        app.party.reader.sheets.remove(first.id).unwrap();
        let unread = Some("Brannoch Vale’s sheet: Splat has not read it yet.");
        expect(&mut app, "unread sheet", None, unread, None);

        app.party.take_read(first.snapshot().unwrap());
        let pending = splat_party::combat_sync::send_once(
            app.settings.campaign_session().1.unwrap(),
            campaign.dndbeyond_campaign_id.clone().unwrap(),
            first.id.to_owned(),
            Rest::Short.action(),
            ctx.waker(),
        );
        app.rests.sending.push((first.id.to_owned(), pending));
        let sending = Some("Wait for D&D Beyond to answer the last rest.");
        expect(&mut app, "sending", sending, sending, sending);

        app.rests.sending.clear();
        app.sessions.open(previous);
        let wrong_plan = Some("Open the session in play to rest the party.");
        expect(
            &mut app,
            "previous session selected",
            None,
            None,
            wrong_plan,
        );

        assert!(app.sessions.gv_end_play());
        let no_play = Some("Press Play session first, or add the rest on Timeline.");
        expect(&mut app, "not playing", no_play, None, wrong_plan);

        app.sessions.open(live);
        assert!(app.sessions.play_shown(live, &app.timeline).is_ok());
        app.encounters
            .refresh_now(&campaign, app.campaigns.modules());
        let saved = app
            .encounters
            .saved_runs()
            .iter()
            .find(|run| run.encounter == RUN || run.label.contains(RUN))
            .unwrap()
            .path
            .clone();
        app.encounters.open_saved_run(&saved, &campaign);
        connect(&mut app, Account::NotConnected);
        let fight = Some("Close the open fight before a rest.");
        expect(&mut app, "fight open and offline", fight, fight, fight);
    }
}
