//! The background read of a campaign’s encounters.

use super::Snapshot;
use crate::campaigns::Campaigns;
use crate::persistence::{Campaign, Module};
use crate::state_context::StateContext;
use splat_campaign::changes::{ANY, Change, Concern, Seen, Side};
use std::sync::mpsc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Load,
    Refresh,
}

impl Kind {
    fn and(self, other: Self) -> Self {
        if self == Self::Load || other == Self::Load {
            Self::Load
        } else {
            Self::Refresh
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Inputs<'a> {
    pub campaign: &'a Campaign,
    pub modules: &'a [Module],
}

impl<'a> Inputs<'a> {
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
    splat::content::Entry::parse(name, text).is_ok_and(|entry| {
        matches!(
            entry.kind.as_str(),
            "creature" | "encounter" | "encounter_group" | "rule" | "campaign"
        ) || (entry.kind == "world" && crate::world::fights(&entry))
    })
}

pub(super) struct Basis {
    pub(super) campaign: Campaign,
    modules: Vec<Module>,
    seen: Seen,
}

impl Basis {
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

    pub fn holds(&self, now: Inputs<'_>) -> bool {
        self.campaign == *now.campaign && self.modules == now.modules && self.seen.holds()
    }
}

pub(super) struct Read {
    basis: Basis,
    rx: mpsc::Receiver<Result<Snapshot, String>>,
    kind: Kind,
    #[cfg(any(test, feature = "test-support"))]
    go: Option<mpsc::Sender<()>>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Hold {
    pub results: bool,
    pub gate: bool,
}

impl Read {
    fn start(inputs: Inputs<'_>, kind: Kind, ctx: &StateContext, hold: Hold) -> Self {
        let basis = Basis::begin(inputs);
        let (campaign, modules) = (inputs.campaign.clone(), inputs.modules.to_vec());
        let (go, gate) = if hold.gate {
            let (go, gate) = mpsc::channel::<()>();
            (Some(go), Some(gate))
        } else {
            (None, None)
        };
        let rx = ctx.background(move || {
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            match kind {
                Kind::Load => Snapshot::load(&campaign, &modules),
                Kind::Refresh => Snapshot::roster(&campaign, &modules),
            }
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

#[derive(Default)]
pub(super) enum Reading {
    #[default]
    Idle,
    Wanted(Kind),
    InFlight(Read),
}

pub(super) struct Landed {
    pub kind: Kind,
    pub result: Result<Snapshot, String>,
    pub basis: Basis,
}

pub(super) enum Event<'a> {
    Want(Kind),
    ReadNow,
    Poll {
        inputs: Option<Inputs<'a>>,
        ctx: &'a StateContext,
        hold: Hold,
    },
}

impl Reading {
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
            *self = Self::Idle;
            return None;
        };
        let read = match std::mem::take(self) {
            Self::Idle => return None,
            Self::Wanted(kind) => Read::start(inputs, kind, ctx, hold),
            Self::InFlight(read) => read,
        };
        if hold.results {
            *self = Self::InFlight(read);
            return None;
        }
        let result = match read.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                *self = Self::InFlight(read);
                return None;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Loading stopped. Reload to retry.".into())
            }
            Ok(result) => result,
        };
        let kind = read.kind;
        if read.basis.holds(inputs) {
            return Some(Landed {
                kind,
                result,
                basis: read.basis,
            });
        }
        *self = Self::InFlight(Read::start(inputs, kind, ctx, hold));
        None
    }

    pub fn busy(&self) -> bool {
        !matches!(self, Self::Idle)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Reading {
    pub fn wait(&mut self) {
        if let Self::InFlight(read) = self {
            if let Some(go) = read.go.take() {
                let _ = go.send(());
            }
            crate::state_context::wait_for_answer(&mut read.rx);
        }
    }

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
