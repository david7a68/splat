//! The background read of a campaign’s encounters.

use super::list::Prints;
use super::*;
use splat_campaign::changes::{Change, Concern, Side};
use std::sync::mpsc;

const LISTED: Concern = listed;

fn listed(change: &Change<'_>) -> bool {
    [change.before, change.after]
        .into_iter()
        .any(|side| match side {
            Side::Unknown => true,
            Side::Absent => false,
            Side::Print(_) => content::is_note_file(change.path),
            Side::Bytes(bytes) => lists_from(change.path, bytes),
        })
}

fn lists_from(path: &Path, bytes: &[u8]) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    let (Some(name), true) = (name, content::is_note_file(path)) else {
        return false;
    };
    if name == "Campaign.md" {
        return true;
    }
    let entry = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| Entry::parse(name, text).ok());
    entry.is_some_and(|entry| {
        let kinds = [
            "creature",
            "encounter",
            "encounter_group",
            "rule",
            "campaign",
        ];
        kinds.contains(&entry.kind.as_str()) || crate::world::fights(&entry)
    })
}

/// What a read started from. While it holds, the read is up to date.
pub(super) struct Basis {
    campaign: Campaign,
    modules: Vec<Module>,
    seen: Seen,
}

impl Basis {
    pub fn begin(campaign: &Campaign, modules: &[Module]) -> Self {
        let own = std::iter::once((campaign.path.as_path(), LISTED));
        let packages = modules.iter().map(|module| (module.path.as_path(), ANY));
        Self {
            campaign: campaign.clone(),
            modules: modules.to_vec(),
            seen: Seen::begin(own.chain(packages)),
        }
    }

    pub fn holds(&self, campaign: &Campaign, modules: &[Module]) -> bool {
        self.campaign == *campaign && self.modules == modules && self.seen.holds()
    }
}

struct Flight {
    basis: Basis,
    rx: mpsc::Receiver<Result<Snapshot, String>>,
}

#[derive(Default)]
pub(super) struct Reading {
    wanted: bool,
    flight: Option<Flight>,
    failed: Option<String>,
}

impl Reading {
    /// Read again. A read on its way is out of date.
    pub fn want(&mut self) {
        *self = Self {
            wanted: true,
            ..Self::default()
        };
    }

    /// Why the campaign is not read: the fault of the last read, or it is still on its way.
    pub fn why_not(&self) -> &str {
        self.failed.as_deref().unwrap_or(STILL_READING)
    }

    pub fn busy(&self) -> bool {
        self.wanted || self.flight.is_some()
    }

    pub fn poll(
        &mut self,
        campaign: &Campaign,
        modules: &[Module],
        since: Option<Arc<Prints>>,
        ctx: &StateContext,
    ) -> Option<(Result<Snapshot, String>, Basis)> {
        if std::mem::take(&mut self.wanted) {
            let (own, packages) = (campaign.clone(), modules.to_vec());
            self.flight = Some(Flight {
                basis: Basis::begin(campaign, modules),
                rx: ctx.background(move || Snapshot::load(&own, &packages, since)),
            });
        }
        let result = match self.flight.as_ref()?.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("Loading stopped. Reload to retry.".into()),
            Ok(result) => result,
        };
        self.failed = result.as_ref().err().cloned();
        Some((result, self.flight.take()?.basis))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some(flight) = &mut self.flight {
            crate::state_context::wait_for_answer(&mut flight.rx);
        }
    }
}
