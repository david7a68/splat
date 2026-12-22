use super::DndBeyond;
use crate::state_context::StateContext;
use crate::{auth::Session, campaigns::Campaigns};

pub struct Remote<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub dm: Option<&'a str>,
    pub players: Option<u64>,
}

impl DndBeyond {
    pub fn remotes(&self) -> impl Iterator<Item = Remote<'_>> {
        self.campaigns.iter().map(|remote| Remote {
            id: &remote.id,
            name: &remote.name,
            dm: remote.dm_username.as_deref(),
            players: remote.player_count,
        })
    }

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

    pub fn refreshing(&self) -> bool {
        self.pending.is_some()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn wants_first_list(&self) -> bool {
        !self.loaded && self.error.is_none() && self.pending.is_none()
    }

    pub fn refresh_list(&mut self, session: Session, ctx: &StateContext) {
        self.fetch(session, ctx, None);
    }

    pub fn link_refresh_lock<'a>(
        &self,
        blocked: Option<&'a str>,
        connected: bool,
    ) -> Option<&'a str> {
        blocked
            .or((!connected).then_some("Connect to D&D Beyond in Settings first."))
            .or(self.refreshing().then_some("Already refreshing."))
    }

    fn link(local: &Campaigns) -> Option<(uuid::Uuid, String)> {
        let campaign = local.active_campaign()?;
        Some((campaign.id, campaign.dndbeyond_campaign_id?))
    }

    pub fn refresh_link(&mut self, session: Session, local: &Campaigns, ctx: &StateContext) {
        self.fetch(session, ctx, Self::link(local));
    }

    pub fn link_in_view(
        &mut self,
        session: Option<Session>,
        local: &Campaigns,
        ctx: &StateContext,
    ) {
        self.visible_last_frame = true;
        let key = Self::link(local);
        if (self.wants_first_list() || (key.is_some() && key != self.requested_visible_link))
            && self.pending.is_none()
            && let Some(session) = session
        {
            self.fetch(session, ctx, key);
        }
    }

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

    pub fn record_link(
        &mut self,
        local: &mut Campaigns,
        campaign: &crate::persistence::Campaign,
        saved: Option<String>,
    ) {
        self.requested_visible_link = None;
        let before = campaign.clone();
        local.links.done(
            campaign.id,
            "Campaign link saved.",
            "Undo link campaign",
            move |page| {
                if page
                    .active_campaign()
                    .is_none_or(|c| c.id != before.id || c.dndbeyond_campaign_id != saved)
                {
                    return Err("The campaign link changed. Reload before undoing.".into());
                }
                page.write_link(
                    before.id,
                    before.dndbeyond_campaign_id.clone(),
                    before.dndbeyond_campaign_name.clone(),
                )
            },
        );
        self.error = None;
    }

    pub fn choose_link(&mut self, local: &mut Campaigns, selected: Option<String>) {
        let Some(campaign) = local.active_campaign() else {
            return;
        };
        if selected == campaign.dndbeyond_campaign_id {
            return;
        }
        let name = self
            .campaigns
            .iter()
            .find(|c| Some(&c.id) == selected.as_ref())
            .map(|c| c.name.clone());
        match local.write_link(campaign.id, selected.clone(), name) {
            Ok(()) => self.record_link(local, &campaign, selected),
            Err(error) => self.error = Some(error),
        }
    }
}
