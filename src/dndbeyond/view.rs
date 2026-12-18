//! D&D Beyond's remote list and the active campaign's link, free of any toolkit, for the GPUI
//! pages (`src/gui/pages/settings/`, `src/gui/pages/campaigns/`).
#![warn(deprecated)]
use super::{DndBeyond, SavedLink};
use crate::state_context::StateContext;
use crate::{auth::Session, campaigns::Campaigns};

/// One remote campaign as a page shows it.
pub struct Remote<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub dm: Option<&'a str>,
    pub players: Option<u64>,
}

impl DndBeyond {
    /// The remote campaigns of the last list.
    pub fn remotes(&self) -> impl Iterator<Item = Remote<'_>> {
        self.campaigns.iter().map(|remote| Remote {
            id: &remote.id,
            name: &remote.name,
            dm: remote.dm_username.as_deref(),
            players: remote.player_count,
        })
    }

    /// Use the DM to distinguish duplicate campaign names. If even that
    /// matches, or no DM is known, the remote id is unambiguous.
    pub fn labeled_remotes(&self) -> impl Iterator<Item = (Remote<'_>, String)> {
        let mut names = std::collections::HashMap::new();
        let mut owners = std::collections::HashMap::new();
        for remote in self.remotes() {
            *names.entry(remote.name).or_insert(0) += 1;
            *owners.entry((remote.name, remote.dm)).or_insert(0) += 1;
        }
        self.remotes().map(move |remote| {
            let label = if names[remote.name] == 1 {
                remote.name.to_owned()
            } else if let Some(dm) = remote.dm.filter(|dm| !dm.trim().is_empty())
                && owners[&(remote.name, remote.dm)] == 1
            {
                format!("{} · DM {dm}", remote.name)
            } else {
                format!("{} · #{}", remote.name, remote.id)
            };
            (remote, label)
        })
    }

    /// A list is on its way.
    pub fn refreshing(&self) -> bool {
        self.pending.is_some()
    }

    /// A list came, possibly empty.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// The import list asks for its first list by itself when it opens.
    pub fn wants_first_list(&self) -> bool {
        !self.loaded && self.error.is_none() && self.pending.is_none()
    }

    /// `Refresh from D&D Beyond`.
    pub fn refresh_list(&mut self, session: Session, ctx: &StateContext) {
        self.fetch(session, ctx, None);
    }

    /// Why the link's `Refresh list` waits.
    pub fn link_refresh_lock<'a>(
        &self,
        blocked: Option<&'a str>,
        connected: bool,
    ) -> Option<&'a str> {
        if let Some(lock) = blocked {
            Some(lock)
        } else if !connected {
            Some("Connect to D&D Beyond in Settings first.")
        } else if self.pending.is_some() {
            Some("Already refreshing.")
        } else {
            None
        }
    }

    /// `Refresh list` on Link and folder: the list comes again, and with it the linked
    /// campaign's name.
    pub fn refresh_link(&mut self, session: Session, local: &Campaigns, ctx: &StateContext) {
        let Some(campaign) = local.active_campaign() else {
            return;
        };
        let link = campaign
            .dndbeyond_campaign_id
            .clone()
            .map(|id| (campaign.id, id));
        self.fetch(session, ctx, link);
    }

    /// The link's picker is in view this frame: a link the list has not named yet asks for the
    /// list once.
    pub fn link_in_view(
        &mut self,
        session: Option<Session>,
        local: &Campaigns,
        ctx: &StateContext,
    ) {
        self.visible_last_frame = true;
        let Some(campaign) = local.active_campaign() else {
            return;
        };
        let key = campaign
            .dndbeyond_campaign_id
            .clone()
            .map(|id| (campaign.id, id));
        if (self.wants_first_list() || (key.is_some() && key != self.requested_visible_link))
            && self.pending.is_none()
            && let Some(session) = session
        {
            // Its own read for the linked campaign: the link's result and its Undo stay.
            self.fetch(session, ctx, key);
        }
    }

    /// The link's choices: `Not linked`, a saved link the list does not hold, then each remote
    /// campaign, with the reason one already linked elsewhere waits.
    pub fn link_choices(&self, local: &Campaigns) -> Vec<(Option<String>, String, Option<String>)> {
        let Some(campaign) = local.active_campaign() else {
            return Vec::new();
        };
        let mut choices = vec![(None, "Not linked".to_owned(), None)];
        if let Some(id) = campaign
            .dndbeyond_campaign_id
            .as_ref()
            .filter(|id| !self.campaigns.iter().any(|c| &c.id == *id))
        {
            let name = campaign
                .dndbeyond_campaign_name
                .clone()
                .unwrap_or_else(|| format!("Campaign {id}"));
            choices.push((Some(id.clone()), name, None));
        }
        let linked = local.linked_labels();
        for (remote, label) in self.labeled_remotes() {
            let lock = remote
                .id
                .parse::<u64>()
                .ok()
                .and_then(|id| linked.get(&id))
                .filter(|(owner, _)| *owner != campaign.id)
                .map(|(_, name)| format!("Already linked to “{name}”. Open it in Settings."));
            choices.push((Some(remote.id.to_owned()), label, lock));
        }
        choices
    }

    /// The import form can open a different campaign in the same write as its link.
    pub fn record_link(&mut self, campaign: &crate::persistence::Campaign, saved: Option<String>) {
        self.open = Some(campaign.id);
        self.requested_visible_link = None;
        self.message.record(SavedLink {
            campaign: campaign.id,
            before: campaign.dndbeyond_campaign_id.clone(),
            before_name: campaign.dndbeyond_campaign_name.clone(),
            saved,
        });
        self.error = None;
    }

    /// The DM chose a link (or `Not linked`).
    pub fn choose_link(&mut self, local: &mut Campaigns, selected: Option<String>) {
        let Some(campaign) = local.active_campaign() else {
            return;
        };
        if selected == campaign.dndbeyond_campaign_id {
            return;
        }
        match local.link(selected.clone()) {
            Ok(()) => {
                self.record_link(&campaign, selected.clone());
                if let Some(remote) = self
                    .campaigns
                    .iter()
                    .find(|c| Some(&c.id) == selected.as_ref())
                    && let Err(error) =
                        local.cache_remote_name(campaign.id, &remote.id, &remote.name)
                {
                    self.error = Some(error);
                }
            }
            // A failed attempt is the newest answer: the older success ends.
            Err(error) => {
                self.error = Some(error);
                self.end_link_result();
            }
        }
    }

    /// `Undo link campaign`, by the ticket of the line pressed: the campaign's earlier link
    /// comes back while it still has the one saved. A refusal keeps the result, with its reason.
    pub fn undo_link(&mut self, local: &mut Campaigns, ticket: crate::design::results::Ticket) {
        let undone = self.message.undo(&ticket, &()).apply(|saved| {
            local.put_link_back(
                saved.campaign,
                saved.saved.as_deref(),
                saved.before.clone(),
                saved.before_name.clone(),
            )
        });
        match undone {
            Ok(_) => self.error = None,
            Err(crate::design::results::ByTicket::Failed(error)) => self.error = Some(error),
            Err(crate::design::results::ByTicket::Gone) => {}
        }
    }
}
