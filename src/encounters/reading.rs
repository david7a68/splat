//! The Encounters page's background read of its campaign (`Snapshot::load`, on a thread of its
//! own): one state for it ([`Reading`]) and one function for its moves ([`Reading::step`]), in
//! place of flags that can disagree.
//!
//! A read begins from the page's inputs as the app has them **then** (the registered campaign
//! with the page's id and folder, so its D&D Beyond link is the one now; the packages now), and
//! notes the change counts of the folders it reads (`changes::Seen`). It lands only while both
//! still hold: the page's campaign is the one it began from, and no change Splat made under
//! those folders (any writer, on any thread) landed after it began. Otherwise it is dropped and
//! replaced once, by the same start, from the inputs of that moment. Only `step` makes the value
//! a landing takes ([`Landed`]), so a read that was not checked cannot land.
//!
//! A change by another program is not counted; the app's own check of the files hears of it and
//! asks for a read (`Event::Want`), which ends the read in flight (its receiver goes).
use super::Snapshot;
use crate::campaigns::Campaigns;
use crate::persistence::{Campaign, Module};
use crate::state_context::StateContext;
use splat_campaign::changes::Seen;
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

    /// The folders a read of these inputs reads before it knows the run folder: the campaign's
    /// and each package's.
    fn folders(&self) -> Seen {
        Seen::begin(
            std::iter::once(self.campaign.path.as_path())
                .chain(self.modules.iter().map(|module| module.path.as_path())),
        )
    }
}

/// The campaign a read began from, and what it saw. Only `Read::start` makes one.
struct Ticket {
    campaign: Campaign,
    seen: Seen,
}

impl Ticket {
    /// The read still stands for the page's inputs now.
    fn holds(&self, now: Inputs<'_>) -> bool {
        self.campaign == *now.campaign && self.seen.holds()
    }
}

pub(super) struct Read {
    ticket: Ticket,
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
        let ticket = Ticket {
            campaign: inputs.campaign.clone(),
            // Before the thread starts, so a write that lands while it reads is counted.
            seen: inputs.folders(),
        };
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
        #[cfg(any(test, feature = "test-support"))]
        STARTS.with(|starts| starts.set(starts.get() + 1));
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = go;
        Self {
            ticket,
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

/// A read that may land: its campaign is still the page's, and nothing Splat wrote under its
/// folders landed after it began. Only `Reading::step` makes one.
pub(super) struct Landed {
    pub kind: Kind,
    pub result: Result<Snapshot, String>,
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

    fn poll(&mut self, inputs: Option<Inputs<'_>>, ctx: &StateContext, hold: Hold) -> Option<Landed> {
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
            Err(mpsc::TryRecvError::Disconnected) => Err("Loading stopped. Reload to retry.".into()),
            Ok(result) => result,
        };
        let kind = read.kind;
        if read.ticket.holds(inputs) {
            *self = Self::Idle;
            return Some(Landed { kind, result });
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
            ticket: Ticket {
                campaign: campaign.clone(),
                seen: inputs.folders(),
            },
            rx,
            kind: Kind::Refresh,
            go: None,
        };
        (Self::InFlight(read), tx)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Background reads started on this thread, for a check that a quiet frame starts none.
    static STARTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Background reads started on this thread so far.
#[cfg(any(test, feature = "test-support"))]
pub fn starts() -> usize {
    STARTS.with(std::cell::Cell::get)
}
