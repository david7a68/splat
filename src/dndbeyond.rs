use crate::state_context::StateContext;
use crate::{
    auth::{Login, Session},
    campaigns::Campaigns,
    persistence::Campaign,
};
use reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;
use std::{
    collections::HashSet,
    io::Read,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
const URL: &str = "https://www.dndbeyond.com/api/campaign/stt/user-campaigns";
const MAX_RESPONSE: u64 = 4 * 1024 * 1024;
#[derive(Clone, Deserialize)]
pub struct Remote {
    #[serde(deserialize_with = "campaign_id")]
    pub id: String,
    pub name: String,
    #[serde(rename = "dmUsername")]
    pub dm: Option<String>,
    #[serde(rename = "playerCount")]
    pub players: Option<u64>,
}

pub fn campaign_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let id = match value {
        serde_json::Value::String(value) => value.parse::<u64>().ok(),
        serde_json::Value::Number(value) => value.as_u64(),
        _ => None,
    }
    .filter(|id| *id > 0)
    .ok_or_else(|| serde::de::Error::custom("invalid campaign ID"))?;
    Ok(id.to_string())
}

fn parse(bytes: &[u8]) -> Result<Vec<Remote>, String> {
    #[derive(Deserialize)]
    struct Envelope {
        status: String,
        data: Option<Vec<Remote>>,
    }
    let response: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| "D&D Beyond returned an unexpected campaign response. The site may be blocking the request.".to_owned())?;
    if response.status != "success" {
        return Err("D&D Beyond could not list campaigns. Try again later.".into());
    }
    let campaigns = response
        .data
        .ok_or("D&D Beyond omitted the campaign list.")?;
    let mut ids = HashSet::new();
    if campaigns
        .iter()
        .any(|c| c.name.trim().is_empty() || !ids.insert(&c.id))
    {
        return Err("D&D Beyond returned an invalid campaign list.".into());
    }
    Ok(campaigns)
}

pub fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(Policy::none())
        .user_agent("Splat/0.1")
        .build()
        .map_err(|_| "Could not start the D&D Beyond client.".into())
}

fn fetch(session: Session) -> Result<Vec<Remote>, String> {
    if cfg!(any(test, feature = "test-support")) {
        let remote = |id: &str, name: &str, players| Remote {
            id: id.into(),
            name: name.into(),
            dm: (id == "9002").then(|| "A DM".into()),
            players: Some(players),
        };
        return Ok(vec![
            remote("7700001", "The Emberfall Marches", 5),
            remote("7700002", "Quiet Harbor", 4),
            remote("9002", "Salt Road", 4),
        ]);
    }
    let response = crate::auth::website_request(
        &session,
        client()?.get(URL).header("Accept", "application/json"),
    )?
    .send()
    .map_err(|_| "Could not reach D&D Beyond. Check your connection.")?;
    match response.status().as_u16() {
        200..=299 => {},
        401 | 403 => return Err("D&D Beyond rejected the request. Reconnect in Settings, or try again later if the site is blocking access.".into()),
        429 => return Err("D&D Beyond is limiting requests. Wait before refreshing.".into()),
        _ => return Err("D&D Beyond could not list campaigns. Try again later.".into()),
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the campaign response.")?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("The campaign response is too large.".into());
    }
    parse(&bytes)
}

type CampaignReply = Receiver<Result<Vec<Remote>, String>>;

#[derive(Default)]
enum ListRead {
    #[default]
    Unread,
    Reading(CampaignReply),
    Refreshing(CampaignReply),
    Listed,
    Failed(String),
}

impl ListRead {
    fn start(&mut self, reply: CampaignReply) {
        *self = match self {
            Self::Unread | Self::Reading(_) => Self::Reading(reply),
            _ => Self::Refreshing(reply),
        };
    }
}

#[derive(Default)]
pub struct DndBeyond {
    account: (u64, bool),
    /// Keep the last good list for this account through a retry or failure.
    pub remotes: Vec<Remote>,
    read: ListRead,
    save_error: Option<String>,
}

/// One choice of a campaign's link: its ID, its label and why the DM cannot take it.
pub type LinkChoice = (Option<String>, String, Option<String>);

impl DndBeyond {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn listed_for_test(list: &[(&str, &str)]) -> Self {
        let remote = |(id, name): &(&str, &str)| Remote {
            id: (*id).into(),
            name: (*name).into(),
            dm: None,
            players: None,
        };
        Self {
            account: (0, true),
            remotes: list.iter().map(remote).collect(),
            read: ListRead::Listed,
            ..Default::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reply_for_test(&mut self, list: &[(&str, &str)]) {
        self.request_for_test()
            .send(Ok(Self::listed_for_test(list).remotes))
            .unwrap();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn request_for_test(&mut self) -> mpsc::Sender<Result<Vec<Remote>, String>> {
        let (tx, rx) = mpsc::channel();
        self.read.start(rx);
        tx
    }

    pub fn poll(&mut self, epoch: u64, login: Option<&Login>, local: &mut Campaigns) {
        let account = (epoch, login.is_some());
        if self.account != account {
            *self = Self {
                account,
                ..Default::default()
            };
            local.pause_import();
            return;
        }
        if let ListRead::Reading(rx) | ListRead::Refreshing(rx) = &self.read {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("The campaign request stopped. Try refreshing.".into())
                }
            };
            self.read = match result {
                Ok(remotes) => {
                    self.remotes = remotes;
                    self.save_error = self.save_linked_name(local).err();
                    ListRead::Listed
                }
                Err(why) => ListRead::Failed(why),
            };
        }
        if let Some(id) = local.import_id()
            && (self.remote(id).is_none() || local.linked_campaign(id).is_some())
        {
            local.pause_import();
        }
    }

    /// The open campaign shows the name of its link while Splat is offline.
    fn save_linked_name(&self, local: &mut Campaigns) -> Result<(), String> {
        let open = local.active_campaign();
        let linked =
            open.and_then(|c| Some((c.id, self.remote(c.dndbeyond_campaign_id.as_ref()?)?)));
        linked.map_or(Ok(()), |(id, remote)| {
            local.cache_remote_name(id, &remote.id, &remote.name)
        })
    }

    pub fn refresh(&mut self, session: Session, ctx: &StateContext) {
        if self.account == (session.epoch(), true) {
            self.save_error = None;
            self.read.start(ctx.background(move || fetch(session)));
        }
    }

    pub fn refresh_first(&mut self, session: Option<&Session>, ctx: &StateContext) {
        if let Some(session) = session
            && matches!(self.read, ListRead::Unread)
        {
            self.refresh(session.clone(), ctx);
        }
    }

    pub fn refreshing(&self) -> bool {
        matches!(self.read, ListRead::Reading(_) | ListRead::Refreshing(_))
    }

    pub fn listed(&self) -> bool {
        matches!(self.read, ListRead::Listed)
    }

    pub fn refresh_error(&self) -> Option<&str> {
        match &self.read {
            ListRead::Failed(why) => Some(why),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.save_error.as_deref().or_else(|| self.refresh_error())
    }

    pub fn remote(&self, id: &str) -> Option<&Remote> {
        self.remotes.iter().find(|remote| remote.id == id)
    }

    /// The name, and what tells it from the other campaigns with that name.
    pub fn label(&self, remote: &Remote, local: &Campaigns) -> String {
        if local.all().iter().any(|c| {
            c.dndbeyond_campaign_name.as_ref() == Some(&remote.name)
                && c.dndbeyond_campaign_id
                    .as_deref()
                    .is_some_and(|id| self.remote(id).is_none())
        }) {
            return format!("#{} · {}", remote.id, remote.name);
        }
        let same = self.remotes.iter().filter(|r| r.name == remote.name);
        if same.clone().count() == 1 {
            return remote.name.clone();
        }
        match remote.dm.as_ref().filter(|dm| !dm.trim().is_empty()) {
            Some(dm) if same.filter(|r| r.dm == remote.dm).count() == 1 => {
                format!("{} · DM {dm}", remote.name)
            }
            _ => format!("{} · #{}", remote.name, remote.id),
        }
    }

    pub fn missing_link(&self, campaign: &Campaign) -> bool {
        self.listed()
            && campaign
                .dndbeyond_campaign_id
                .as_deref()
                .is_some_and(|id| self.remote(id).is_none())
    }

    /// Use this label in both Settings and the link picker. Only a completed
    /// account read can say that a saved campaign is absent.
    pub fn link_label(&self, local: &Campaigns, campaign: &Campaign) -> Option<String> {
        let id = campaign.dndbeyond_campaign_id.as_deref()?;
        if let Some(remote) = self.remote(id) {
            return Some(self.label(remote, local));
        }
        let name = campaign.dndbeyond_campaign_name.as_deref();
        let label = match self.read {
            ListRead::Unread | ListRead::Reading(_) => {
                return Some(
                    name.map(str::to_owned)
                        .unwrap_or_else(|| format!("Campaign {id}")),
                );
            }
            ListRead::Listed => format!("Not in list · #{id}"),
            _ => format!("#{id}"),
        };
        Some(match name {
            Some(name) => format!("{label} · {name}"),
            None => label,
        })
    }

    pub fn link_choices(&self, local: &Campaigns) -> Vec<LinkChoice> {
        let Some(campaign) = local.active_campaign().filter(|c| local.link_known(c.id)) else {
            return Vec::new();
        };
        let mut choices = vec![(None, "Not linked".to_owned(), None)];
        if let Some(id) = &campaign.dndbeyond_campaign_id
            && self.remote(id).is_none()
        {
            let name = self.link_label(local, &campaign).expect("the saved link");
            choices.push((Some(id.clone()), name, None));
        }
        choices.extend(self.remotes.iter().map(|remote| {
            let other = local.linked_campaign(&remote.id);
            let other = other.filter(|other| other.id != campaign.id);
            let lock = other.and_then(|other| local.campaign_label(other.id));
            let lock = lock.map(|name| format!("Already linked to “{name}”. Open it in Settings."));
            (Some(remote.id.clone()), self.label(remote, local), lock)
        }));
        choices
    }

    pub fn choose_link(&mut self, local: &mut Campaigns, selected: Option<String>) {
        let Some(campaign) = local.active_campaign().filter(|c| local.link_known(c.id)) else {
            return;
        };
        if selected == campaign.dndbeyond_campaign_id {
            return;
        }
        let name = selected.as_deref().and_then(|id| self.remote(id));
        let name = name.map(|remote| remote.name.clone());
        match local.write_link(campaign.id, selected, name) {
            Ok(()) => self.record_link(local, campaign),
            Err(error) => self.save_error = Some(error),
        }
    }

    /// The open campaign has a new link. Undo puts back the link that it had in `before`.
    pub fn record_link(&mut self, local: &mut Campaigns, before: Campaign) {
        self.save_error = None;
        let saved = local
            .campaign(before.id)
            .map(|c| c.dndbeyond_campaign_id.clone());
        local.links.done(
            before.id,
            "Campaign link saved.",
            "Undo link campaign",
            move |page| {
                let now = page.campaign(before.id);
                if now.map(|c| c.dndbeyond_campaign_id.clone()) != saved {
                    return Err("The campaign link changed. Reload before undoing.".into());
                }
                let (link, name) = (
                    &before.dndbeyond_campaign_id,
                    &before.dndbeyond_campaign_name,
                );
                page.write_link(before.id, link.clone(), name.clone())
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_numeric_and_string_ids_and_optional_details() {
        let campaigns = parse(br#"{"status":"success","data":[{"id":12,"name":"One","dmUsername":"DM","playerCount":3},{"id":"34","name":"Two"}]}"#).unwrap();
        assert_eq!(campaigns[0].id, "12");
        assert_eq!(campaigns[1].id, "34");
        assert_eq!(campaigns[0].players, Some(3));
        let mut list = DndBeyond::listed_for_test(&[
            ("1", "Road"),
            ("2", "Road"),
            ("3", "Road"),
            ("4", "Gate"),
        ]);
        list.remotes[0].dm = Some("Lee".into());
        let local = Campaigns::default();
        let labels: Vec<_> = list.remotes.iter().map(|r| list.label(r, &local)).collect();
        assert_eq!(labels, ["Road · DM Lee", "Road · #2", "Road · #3", "Gate"]);
    }
    #[test]
    fn rejects_unexpected_and_duplicate_data() {
        for bytes in [
            b"<html>Login</html>".as_slice(),
            br#"{"status":"failure","data":null}"#,
            br#"{"status":"success","data":[{"id":"../bad","name":"Bad"}]}"#,
            br#"{"status":"success","data":[{"id":1,"name":"One"},{"id":1,"name":"Two"}]}"#,
        ] {
            assert!(parse(bytes).is_err());
        }
        assert!(
            parse(br#"{"status":"success","data":[]}"#)
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn disconnect_discards_pending_campaign_response() {
        let mut campaigns = DndBeyond::default();
        let tx = campaigns.request_for_test();
        campaigns.poll(1, None, &mut Campaigns::default());
        assert!(tx.send(Ok(Vec::new())).is_err());
        let ctx = StateContext::new();
        let mut local = Campaigns::default();
        let mut login = crate::auth::Login::new(
            2,
            crate::auth::Credentials::for_test(Duration::from_secs(60), Duration::from_secs(90)),
        );
        campaigns.poll(2, Some(&login), &mut local);
        let new = campaigns.request_for_test();
        campaigns.refresh(
            Session::for_test(Duration::from_secs(60), Duration::from_secs(90)),
            &ctx,
        );
        assert!(new.send(Ok(Vec::new())).is_ok());
        login.renew(crate::auth::Credentials::for_test(
            Duration::ZERO,
            Duration::ZERO,
        ));
        campaigns.poll(2, Some(&login), &mut local);
        assert!(campaigns.listed());
    }
}
