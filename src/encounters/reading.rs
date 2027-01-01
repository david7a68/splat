//! The background read of a campaign’s encounters.

use super::list::Prints;
use super::*;
use crate::content_workspace::CatalogueRead;
use splat_campaign::changes::{Change, Concern, Side};
use std::sync::mpsc;

const LISTED: Concern = listed;

fn listed(change: &Change<'_>) -> bool {
    if let (Side::Bytes(before), Side::Bytes(after)) = (change.before, change.after) {
        return lists_changed(change.path, before, Some(after));
    }
    [change.before, change.after]
        .into_iter()
        .any(|side| match side {
            Side::Unknown => true,
            Side::Absent => false,
            Side::Print(_) => content::is_note_file(change.path),
            Side::Bytes(bytes) => lists_changed(change.path, bytes, None),
        })
}

fn lists_changed(path: &Path, bytes: &[u8], other: Option<&[u8]>) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    let (Some(name), true) = (name, content::is_note_file(path)) else {
        return false;
    };
    if name == "Campaign.md" {
        return true;
    }
    let read = |bytes: &[u8]| Entry::parse(name, std::str::from_utf8(bytes).ok()?).ok();
    let notes = [read(bytes), other.and_then(read)];
    let relevant = |entry: &Entry| {
        matches!(
            entry.kind.as_str(),
            "creature" | "encounter" | "encounter_group" | "rule" | "campaign"
        ) || crate::world::fights(entry)
    };
    if !notes.iter().flatten().any(relevant) {
        return false;
    }
    let [Some(before), Some(after)] = notes else {
        return true;
    };
    !crate::world::same_roster_fields(&before, &after)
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
    read: CatalogueRead<Snapshot>,
}

#[derive(Default)]
pub(super) struct Reading {
    wanted: bool,
    flight: Option<Flight>,
    failed: Option<String>,
}

impl Encounters {
    /// A failed refresh leaves the previous settings and their drafts available.
    pub fn settings_read_error(&self) -> Option<&str> {
        self.reading.failed.as_deref()
    }

    /// A private plain note with an unused name changes only future copy warnings.
    pub fn add_plain_name(&mut self, campaign: &Campaign, entry: &Entry) {
        if self
            .active
            .as_ref()
            .is_some_and(|own| own.place() == campaign.place())
            && let Some(snapshot) = &mut self.snapshot
        {
            snapshot.copy_names.add_plain(entry);
        }
    }

    pub(super) fn needs_catalogue(&mut self, change: &CatalogueChange) -> bool {
        let current = self.snapshot.as_ref().map(|s| s.catalogue.source());
        let pending = self.reading.flight.as_mut().map(|flight| &mut flight.read);
        self.reading.failed.is_some() || CatalogueRead::needed(pending, current.as_ref(), change)
    }

    /// A new snapshot checks the files of both open and parked editors.
    pub fn needs_file_check(&self) -> bool {
        self.snapshot.is_none()
            || self.reading.busy()
            || self.reading.failed.is_some()
            || self.editor_open()
            || !self.clean_history.is_empty()
            || self.open.creature.is_some()
            || self.unsaved()
    }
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
                read: CatalogueRead::new(
                    ctx.background(move || Snapshot::load(&own, &packages, since)),
                ),
            });
        }
        let read = &self.flight.as_ref()?.read;
        let result = match read.answer.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("Loading stopped. Reload to retry.".into()),
            Ok(result) => result,
        };
        let source = result.as_ref().ok().map(|s| s.catalogue.source());
        if read.stale(source.as_ref()) {
            self.want();
            ctx.request_repaint();
            return None;
        }
        self.failed = result.as_ref().err().cloned();
        Some((result, self.flight.take()?.basis))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait(&mut self) {
        if let Some(flight) = &mut self.flight {
            crate::state_context::wait_for_answer(&mut flight.read.answer);
        }
    }
}
