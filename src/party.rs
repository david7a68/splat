//! The Party page's words.
use crate::design::icons;
use splat_character::character::EntitySnapshot;
use splat_character::character::check::{FindingKind, Review};
use splat_content::content::character::{CampaignOptionState, Sheet};
use splat_content::content::{Entry, adapters};
use splat_party::combat_sync::SyncState;
use splat_party::party::{Party, record_age, spell_dc, text};
use splat_party::party_bar::known;

#[derive(Default)]
pub struct PartyPage {
    pub wants_link_page: bool,
    pub wants_settings: bool,
}

/// The page's header: its state words and which actions it offers.
pub struct PartyHeader {
    pub context: String,
    pub icon: &'static str,
    /// Why Refresh party waits.
    pub refresh_reason: Option<String>,
    /// `Connect D&D Beyond` shows.
    pub connect: bool,
    /// `Refresh party` shows.
    pub refresh: bool,
}

impl PartyHeader {
    pub fn of(party: &Party, connected: bool, linked: bool, showing_sheet: bool) -> Self {
        let reader = &party.reader;
        let selected = party.selected_sheet().filter(|_| showing_sheet);
        let sync = selected.and_then(|id| party.combat_for(id));
        let state = sync.map(|sync| sync.state());
        let failed =
            reader.error.is_some() || selected.is_some_and(|id| party.sheet_read_failed(id));
        let paused = linked && party.combat_sync() && !reader.members.is_empty();
        let (icon, word) = if !connected {
            let paused = if paused { " · Sync paused" } else { "" };
            (icons::OFFLINE, ["Not connected", paused].concat())
        } else {
            let (icon, word) = if !linked {
                (icons::OFFLINE, "Campaign not linked")
            } else if reader.loading() {
                (icons::BUSY, "Reading…")
            } else if failed {
                (icons::ERROR, "Read failed")
            } else if sync.is_some_and(|sync| sync.enabled && sync.error.is_some()) {
                (icons::ERROR, "Sync error")
            } else if state == Some(SyncState::Conflict) {
                (icons::WARN, "Connected · Conflict")
            } else if state == Some(SyncState::ReadOnly) {
                (icons::READ_ONLY, "Connected · Read only")
            } else if state == Some(SyncState::NotSent) {
                (icons::DRAFT, "Connected · Unsent sheet changes")
            } else if sync.is_some_and(|sync| sync.ready()) {
                (icons::ONLINE, "Connected · Combat sync on")
            } else if selected.is_some() && reader.stream_open() {
                (icons::ONLINE, "Connected · Live updates")
            } else {
                (icons::ONLINE, "Connected")
            };
            (icon, word.to_owned())
        };
        let read = selected.and_then(|id| party.sheet(id));
        let read = read.map(|record| format!(" · Last read {}", record_age(record)));
        // The notes of this computer change only through that computer and Obsidian Sync.
        let writer = reader.writer_elsewhere.as_ref();
        let writer = writer.map(|name| format!(" · Sheets save on {name}"));
        Self {
            context: [word, read.unwrap_or_default(), writer.unwrap_or_default()].concat(),
            icon,
            refresh_reason: reader.refresh_wait(),
            connect: !connected && reader.conflicts.is_empty(),
            refresh: linked && connected,
        }
    }
}

/// Where the session left the party's HP and which runs could not be read.
pub fn tonight_words(party: &Party) -> Option<String> {
    let carry = party.tonight()?;
    let full = !carry.has_fights() && carry.full;
    let missing = !carry.missing.is_empty();
    let parts = [
        full.then(|| "HP is full after the long rest.".to_owned()),
        missing.then(|| format!("Could not read the run of {}.", carry.missing.join(", "))),
    ];
    let words = parts.into_iter().flatten().collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

/// `Fighter · Level 6`.
pub fn classes_and_level(classes: &str, level: Option<impl std::fmt::Display>) -> String {
    let level = level.map(|level| format!("Level {level}"));
    match level {
        Some(level) if classes.is_empty() => level,
        Some(level) => format!("{classes} · {level}"),
        None => classes.to_owned(),
    }
}

/// `Fighter / Wizard`.
pub fn classes(record: &EntitySnapshot) -> String {
    let names = record.character.classes.iter().map(|c| text(&c["name"]));
    names.collect::<Vec<_>>().join(" / ")
}

pub fn class_line(record: &EntitySnapshot) -> String {
    let level = classes_and_level(&classes(record), Some(record.character.level));
    format!("{} · {level}", record.character.species)
}

/// Passive Perception, passive Insight and spell save DC.
pub fn compare_values(record: Option<&EntitySnapshot>) -> [String; 3] {
    let stat = |key| known(record.and_then(|record| record.stat(key)));
    [
        stat("passive_perception"),
        stat("passive_insight"),
        known(record.and_then(spell_dc)),
    ]
}

/// The technical details of a sheet: lines that always show, then titled lists.
#[derive(Default)]
pub struct Technical {
    pub lines: Vec<String>,
    pub lists: Vec<(&'static str, Vec<String>)>,
}

impl Technical {
    pub fn of(entry: &Entry, review: &Result<Review, String>) -> Self {
        let mut all = Self::default();
        all.lists.extend(options(entry));
        all.lists.push(("Character check", check(review)));
        let actions = entry.fields.get("splat_actions");
        let actions = actions.and_then(|actions| Some(actions.as_mapping()?.len()));
        all.lines.push(format!(
            "Campaign content: {} inventory rows, {} action definitions.",
            entry.inventory.len(),
            actions.unwrap_or(0)
        ));
        if let Some(import) = entry.fields.get("splat_import") {
            let list = |key| {
                let list = import.get(key).and_then(|list| list.as_sequence());
                list.map_or(&[][..], Vec::as_slice)
            };
            let unsupported = list("engine_gaps").iter().filter_map(|gap| gap.as_str());
            let unsupported = unsupported.filter(|gap| !adapters::is_implemented(gap));
            all.lines.push(format!(
                "{} not read yet · {} not supported in Splat",
                crate::design::count(list("gaps").len(), "rule", "rules"),
                unsupported.count()
            ));
            for (title, key) in [
                ("Rules still to read", "gaps"),
                ("Required character or encounter inputs", "required_inputs"),
            ] {
                let reasons = list(key).iter();
                let reasons = reasons.filter_map(|item| Some(item.get("reason")?.as_str()?.into()));
                all.lists.push((title, reasons.collect()));
            }
        }
        all
    }
}

/// What matches the SRD rules, then each kind of finding under its title.
fn check(review: &Result<Review, String>) -> Vec<String> {
    let review = match review {
        Ok(review) => review,
        Err(message) => return vec![format!("The check could not run: {message}")],
    };
    let mut lines = vec![if review.matched.is_empty() {
        "Nothing could be compared with the SRD rules.".to_owned()
    } else {
        format!("Matches the SRD rules: {}.", review.matched.join(", "))
    }];
    for (kind, title) in [
        (FindingKind::Differs, "Differs from the SRD rules:"),
        (FindingKind::MissingChoice, "Missing choices:"),
        (
            FindingKind::InvalidChoice,
            "Choices the rules do not allow:",
        ),
        (FindingKind::NotChecked, "Not compared:"),
    ] {
        let found = review.findings.iter().filter(|found| found.kind == kind);
        let mut found = found.map(|found| found.message.clone()).peekable();
        if found.peek().is_some() {
            lines.push(title.to_owned());
            lines.extend(found);
        }
    }
    lines
}

/// Each optional rule's state on the sheet, or `None` when the sheet says nothing of them.
fn options(entry: &Entry) -> Option<(&'static str, Vec<String>)> {
    let sheet = entry.fields.get("splat_character")?.clone();
    let sheet = serde_yaml_ng::from_value::<Sheet>(sheet).ok()?;
    let mut lines = Vec::new();
    for (key, name) in [
        ("dark_bargain", "Dark Bargain"),
        ("character_threads", "Character Threads"),
        ("runestones", "Runestones"),
    ] {
        let mut say = |words: &str| lines.push(format!("{name}: {words}."));
        match sheet.campaign_options.get(key) {
            Some(CampaignOptionState::Inactive) => say("inactive (not granted on the sheet)"),
            Some(CampaignOptionState::Unselected) => {
                say("no effect selected. No effect imported");
            }
            Some(CampaignOptionState::Unknown) => say("source selection data is unavailable"),
            Some(CampaignOptionState::Active { selections }) => {
                for selected in selections {
                    let converted = selected.rule.is_some();
                    let status = ["needs rule conversion", "converted"][usize::from(converted)];
                    say(&format!("{} ({status})", selected.name));
                }
            }
            None => {}
        }
    }
    lines.push(
        "Selections follow the D&D Beyond sheet. Active choices can need further details. \
         Simulation support is separate."
            .into(),
    );
    Some(("Optional character rules", lines))
}
