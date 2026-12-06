//! The Encounters page's background read of its campaign (`Snapshot::load`, on a thread of its
//! own): one state for it ([`Reading`]) and one function for its moves ([`Reading::step`]), in
//! place of flags that can disagree.
//!
//! A read begins from the page's inputs as the app has them **then** (the registered campaign
//! with the page's id and folder, so its D&D Beyond link is the one now; the registered packages)
//! and notes the change counts of the folders it reads ([`Basis`]): the campaign's folder under
//! the rule of what the list reads ([`LISTED`]), each package's folder whole. It lands only while
//! its basis holds: the same inputs, and no change Splat made since (any writer, on any thread)
//! that concerns it. Otherwise it is dropped and replaced once, by the same start, from the
//! inputs of that moment. Only `step` makes the value a landing takes ([`Landed`]), so a read
//! that was not checked cannot land. The list keeps the basis of its read, and the idle page
//! makes the same compare on each frame (`Encounters::follow_reads`), so no writer asks for a
//! read after its own save.
//!
//! A change by another program is not counted; the app's own check of the files hears of it and
//! asks for a read (`Event::Want`), which ends the read in flight (its receiver goes).
use super::Snapshot;
use crate::campaigns::Campaigns;
use crate::persistence::{Campaign, Module};
use crate::state_context::StateContext;
use splat_campaign::changes::{ANY, Change, Concern, Seen, Side};
use std::sync::mpsc;

/// What a read keeps of the list on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// The campaign's first read, or a reload: the page starts empty.
    Load,
    /// New content: the open draft and the settings being edited stay.
    Refresh,
}

impl Kind {
    /// Two asks before a start are one read: a reload wins, since the page was emptied for it.
    fn and(self, other: Self) -> Self {
        if self == Self::Load || other == Self::Load {
            Self::Load
        } else {
            Self::Refresh
        }
    }
}

/// The page's campaign and packages as the app has them now, borrowed: a frame copies nothing
/// until a read starts.
#[derive(Clone, Copy)]
pub(super) struct Inputs<'a> {
    pub campaign: &'a Campaign,
    pub modules: &'a [Module],
}

impl<'a> Inputs<'a> {
    /// The registered campaign with this id and folder (its D&D Beyond link can change with
    /// neither), and the packages now. `None`: no such campaign is registered now.
    pub fn now(campaigns: &'a Campaigns, page: &Campaign) -> Option<Self> {
        let campaign = campaigns
            .all()
            .iter()
            .find(|now| now.id == page.id && now.path == page.path)?;
        Some(Self {
            campaign,
            modules: campaigns.modules(),
        })
    }
}

/// What the list takes rows or settings from, in the campaign's folder: a note whose kind, before
/// or after the change, is one the list reads (an encounter, a group, a creature or a party
/// sheet, a rule of the run settings, an NPC that fights) and the campaign's document (its
/// packages, its run folder, its settings). A session note, a Timeline event, a plain World note,
/// a recording or a run file (the run folder has a watch of its own) moves nothing for it.
pub(super) static LISTED: Concern = Concern {
    name: "encounters: notes the list reads",
    test: listed,
};

fn listed(change: &Change<'_>) -> bool {
    [change.before, change.after]
        .into_iter()
        .any(|side| match side {
            Side::Unknown => true,
            Side::Absent => false,
            Side::Bytes(bytes) => lists_from(change.path, bytes),
        })
}

/// Whether the list reads a note at `path` that holds `bytes`.
fn lists_from(path: &std::path::Path, bytes: &[u8]) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !splat::content::is_note_file(path) {
        return false;
    }
    if name == "Campaign.md" {
        return true;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    // The catalogue's own parse: the kind is the one the list's read sees.
    splat::content::Entry::parse(name, text).is_ok_and(|entry| {
        matches!(
            entry.kind.as_str(),
            "creature" | "encounter" | "encounter_group" | "rule" | "campaign"
        ) || (entry.kind == "world" && crate::world::fights(&entry))
    })
}

/// What a read was made from: the page's inputs when it began (its campaign and the registered
/// packages, copied), and the change counts of the folders it reads, noted before it read them.
/// A read in flight lands only while its basis holds; the list on screen keeps the basis of the
/// read it came from, and the idle page reads again when that no longer holds.
pub(super) struct Basis {
    campaign: Campaign,
    modules: Vec<Module>,
    seen: Seen,
}

impl Basis {
    /// The basis of a read that begins now, from `inputs`.
    pub fn begin(inputs: Inputs<'_>) -> Self {
        Self {
            campaign: inputs.campaign.clone(),
            modules: inputs.modules.to_vec(),
            seen: Seen::begin(
                std::iter::once((inputs.campaign.path.as_path(), &LISTED)).chain(
                    inputs
                        .modules
                        .iter()
                        .map(|module| (module.path.as_path(), &ANY)),
                ),
            ),
        }
    }

    /// The read still stands for the page's inputs now: the same campaign (its link too), the
    /// same packages, and no change Splat made since that concerns it. O(packages), no file read.
    pub fn holds(&self, now: Inputs<'_>) -> bool {
        self.campaign == *now.campaign && self.modules == now.modules && self.seen.holds()
    }
}

pub(super) struct Read {
    basis: Basis,
    rx: mpsc::Receiver<Result<Snapshot, String>>,
    kind: Kind,
    /// Test only: a gated read waits for this before it reads (`Hold::gate`).
    #[cfg(any(test, feature = "test-support"))]
    go: Option<mpsc::Sender<()>>,
}

/// What a test holds of the read; nothing, in the app.
#[derive(Clone, Copy, Default)]
pub(super) struct Hold {
    /// A result waits where it is: no read lands (`Encounters::hold_reads`).
    pub results: bool,
    /// Each read started waits to read until a test waits for it (`Encounters::gate_reads`), as
    /// a read does on a loaded computer.
    pub gate: bool,
}

impl Read {
    /// The one start of a background read.
    fn start(inputs: Inputs<'_>, kind: Kind, ctx: &StateContext, hold: Hold) -> Self {
        // Before the thread starts, so a write that lands while it reads is counted.
        let basis = Basis::begin(inputs);
        let (campaign, modules) = (inputs.campaign.clone(), inputs.modules.to_vec());
        let (tx, rx) = mpsc::channel();
        let waker = ctx.waker();
        let (go, gate) = if hold.gate {
            let (go, gate) = mpsc::channel::<()>();
            (Some(go), Some(gate))
        } else {
            (None, None)
        };
        std::thread::spawn(move || {
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            let _ = tx.send(Snapshot::load(&campaign, &modules));
            waker.request_repaint();
        });
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = go;
        Self {
            basis,
            rx,
            kind,
            #[cfg(any(test, feature = "test-support"))]
            go,
        }
    }
}

/// The page's read, in one of three states.
#[derive(Default)]
pub(super) enum Reading {
    /// No read is in flight or asked for: the list on screen is the last that landed.
    #[default]
    Idle,
    /// A read is asked for: the next poll starts it from the inputs of that moment.
    Wanted(Kind),
    /// A read is in flight.
    InFlight(Read),
}

/// A read that may land: its basis holds for the page's inputs now. Only `Reading::step` makes
/// one. The list keeps its basis, which the idle page compares on each frame.
pub(super) struct Landed {
    pub kind: Kind,
    pub result: Result<Snapshot, String>,
    pub basis: Basis,
}

pub(super) enum Event<'a> {
    /// A read is asked for: a reload, new content on disk, a save that changed groups. A read in
    /// flight is older than what asked: it ends here (its receiver goes).
    Want(Kind),
    /// The page read its campaign now, on the frame's thread (`Encounters::read_now`): it is
    /// newer than any read in flight or asked for, which end.
    ReadNow,
    /// A frame's poll, with the page's inputs now (`None`: its campaign is not registered now).
    Poll {
        inputs: Option<Inputs<'a>>,
        ctx: &'a StateContext,
        hold: Hold,
    },
}

impl Reading {
    /// The one function for the read's moves. A poll returns the read that lands, if one does.
    pub fn step(&mut self, event: Event<'_>) -> Option<Landed> {
        match event {
            Event::Want(kind) => {
                *self = Self::Wanted(match std::mem::take(self) {
                    Self::Idle => kind,
                    Self::Wanted(asked) => asked.and(kind),
                    Self::InFlight(read) => read.kind.and(kind),
                });
                None
            }
            Event::ReadNow => {
                *self = Self::Idle;
                None
            }
            Event::Poll { inputs, ctx, hold } => self.poll(inputs, ctx, hold),
        }
    }

    fn poll(
        &mut self,
        inputs: Option<Inputs<'_>>,
        ctx: &StateContext,
        hold: Hold,
    ) -> Option<Landed> {
        let Some(inputs) = inputs else {
            // The campaign left the registry: nothing to read it from.
            *self = Self::Idle;
            return None;
        };
        if let Self::Wanted(kind) = *self {
            *self = Self::InFlight(Read::start(inputs, kind, ctx, hold));
        }
        let Self::InFlight(read) = self else {
            return None;
        };
        if hold.results {
            return None;
        }
        let result = match read.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Loading stopped. Reload to retry.".into())
            }
            Ok(result) => result,
        };
        let kind = read.kind;
        if read.basis.holds(inputs) {
            let Self::InFlight(read) = std::mem::take(self) else {
                unreachable!("the read in flight was matched above");
            };
            return Some(Landed {
                kind,
                result,
                basis: read.basis,
            });
        }
        // Older than the page's campaign or than a change Splat made: replaced once, by the same
        // start, from the inputs now.
        *self = Self::InFlight(Read::start(inputs, kind, ctx, hold));
        None
    }

    /// A read is in flight or asked for: the page is still reading its campaign.
    pub fn busy(&self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// Test helpers: a read in flight held, waited for, or made by hand.
#[cfg(any(test, feature = "test-support"))]
impl Reading {
    /// Block until the read in flight has its result (its completion signal, never a clock), and
    /// hand that result to the next poll, which takes it as it takes any.
    pub fn wait(&mut self) {
        if let Self::InFlight(read) = self {
            if let Some(go) = read.go.take() {
                let _ = go.send(());
            }
            let (tx, ready) = mpsc::channel();
            if let Ok(result) = read.rx.recv() {
                let _ = tx.send(result);
            }
            read.rx = ready;
        }
    }

    /// A test's read in flight for `campaign`, begun now, whose result the test sends on the
    /// channel it keeps.
    #[cfg(test)]
    pub fn by_hand(
        campaign: &Campaign,
        modules: &[Module],
    ) -> (Self, mpsc::Sender<Result<Snapshot, String>>) {
        let inputs = Inputs { campaign, modules };
        let (tx, rx) = mpsc::channel();
        let read = Read {
            basis: Basis::begin(inputs),
            rx,
            kind: Kind::Refresh,
            go: None,
        };
        (Self::InFlight(read), tx)
    }
}
