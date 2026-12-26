//! The Party page's words.
use crate::design::icons;
use crate::design::{reader::human_label, signed};
use splat_character::character::check::{self, FindingKind};
use splat_character::character::{ABILITIES, EntitySnapshot};
use splat_content::content::character::{CampaignOptionState, Sheet};
use splat_content::content::{Entry, adapters};
use splat_party::combat_sync::fraction;
use splat_party::party::{Party, calendar_time, hit_dice, record_age, sheet_slots, text};
use splat_party::party_bar::Glance;

const CONNECTED: &str = "Connected";
pub const SYNC_PAUSED: &str = "Sync paused";

/// The connection, the age of the shown sheet and where the party's HP comes from. A sheet's card
/// and its own state say the rest. `Combat sync` is a wish that stays offline, and an open fight
/// has its own (`apart`: that one is off), so the words name what waits.
pub fn page_status(
    party: &Party,
    (connected, linked, apart): (bool, bool, bool),
    showing_sheet: bool,
    hp_from: Option<&str>,
) -> (&'static str, String) {
    let reader = &party.reader;
    let wishes = party.combat_sync() && linked && !reader.members.is_empty();
    let (icon, word) = if !connected {
        (icons::OFFLINE, "Offline")
    } else if !linked {
        (icons::OFFLINE, "Campaign not linked")
    } else if reader.loading() {
        (icons::BUSY, "Reading…")
    } else if wishes && apart {
        (icons::SYNC_OFF, "Party sync on. This fight: off")
    } else {
        (icons::ONLINE, CONNECTED)
    };
    let shown = party.selected_sheet().filter(|_| showing_sheet);
    let sheet = shown.and_then(|id| party.sheet(id));
    let locked = sheet.filter(|record| record.source.raw["canEdit"] == false);
    let locked = locked.map(|_| "Read only".to_owned());
    // On a narrow page, keep the age beside Offline, ahead of the saved sync choice.
    let prefix = if connected { "Last read " } else { "" };
    let read = sheet.map(|record| format!("{prefix}{}", record_age(record)));
    let paused = (!connected && wishes).then(|| SYNC_PAUSED.to_owned());
    let writer = reader.writer_elsewhere.as_ref();
    let writer = writer.map(|name| format!("Sheets save on {name}"));
    let hp = hp_from.map(|source| format!("HP from {source}"));
    // The icon says that Splat is connected, so a narrow header has room for the age or the HP.
    let said = word == CONNECTED && (read.is_some() || hp.is_some());
    let words = (!said).then(|| word.to_owned()).into_iter().chain(read);
    let words = words.chain(paused).chain(hp).chain(locked).chain(writer);
    (icon, words.collect::<Vec<_>>().join(" · "))
}

pub fn missing_runs(party: &Party) -> Option<String> {
    let missing = party.story().missing();
    (!missing.is_empty()).then(|| format!("Could not read the run of {}.", missing.join(", ")))
}

pub fn classes_and_level(classes: &str, level: Option<impl std::fmt::Display>) -> String {
    let level = level.map(|level| format!("Level {level}"));
    match level {
        Some(level) if classes.is_empty() => level,
        Some(level) => format!("{classes} · {level}"),
        None => classes.to_owned(),
    }
}

pub fn classes(record: &EntitySnapshot) -> String {
    let names = record.character.classes.iter().map(|c| text(&c["name"]));
    names.collect::<Vec<_>>().join(" / ")
}

pub fn class_line(record: &EntitySnapshot) -> String {
    let level = classes_and_level(&classes(record), Some(record.character.level));
    format!("{} · {level}", record.character.species)
}

pub fn technical(record: &EntitySnapshot) -> Vec<String> {
    let source = &record.source;
    let mut lines = vec!["D&D Beyond supplies these totals.".to_owned()];
    lines.extend(record.coverage.iter().cloned());
    if let Ok(entry) = record.entry() {
        let actions = entry.fields.get("splat_actions");
        let actions = actions.and_then(|actions| Some(actions.as_mapping()?.len()));
        lines.push(format!(
            "Campaign content: {} inventory rows, {} action definitions.",
            entry.inventory.len(),
            actions.unwrap_or(0)
        ));
        lines.extend(options(&entry));
        lines.push("Character check:".into());
        lines.extend(check(record, &entry));
        lines.extend(import(&entry));
    }
    lines.extend([
        format!(
            "Last read {} UTC. Source details {} UTC.",
            calendar_time(source.fetched_at),
            calendar_time(source.raw_fetched_at),
        ),
        format!("Local creature UUID: {}", record.definition.splat_id),
        format!(
            "Source character: {} · Campaign: {}",
            source.character_id, source.campaign_id
        ),
    ]);
    lines
}

fn import(entry: &Entry) -> Vec<String> {
    let Some(import) = entry.fields.get("splat_import") else {
        return Vec::new();
    };
    let list = |key| {
        let list = import.get(key).and_then(|list| list.as_sequence());
        list.map_or(&[][..], Vec::as_slice)
    };
    let unsupported = list("engine_gaps").iter().filter_map(|gap| gap.as_str());
    let unsupported = unsupported.filter(|gap| !adapters::is_implemented(gap));
    let mut lines = vec![format!(
        "{} not read yet · {} not supported in Splat",
        crate::design::count(list("gaps").len(), "rule", "rules"),
        unsupported.count()
    )];
    for (title, key) in [
        ("Rule still to read", "gaps"),
        ("Character or encounter input", "required_inputs"),
    ] {
        let reasons = list(key).iter();
        let reasons = reasons.filter_map(|item| item.get("reason")?.as_str());
        lines.extend(reasons.map(|reason| format!("{title}: {reason}")));
    }
    lines
}

fn check(record: &EntitySnapshot, entry: &Entry) -> Vec<String> {
    let review = match check::review(record, entry) {
        Ok(review) => review,
        Err(message) => return vec![format!("The check could not run: {message}")],
    };
    let mut lines = vec![if review.matched.is_empty() {
        "Nothing could be compared with the SRD rules.".to_owned()
    } else {
        format!("Matches the SRD rules: {}.", review.matched.join(", "))
    }];
    lines.extend(review.findings.iter().map(|found| {
        let title = match found.kind {
            FindingKind::Differs => "Differs from the SRD rules",
            FindingKind::MissingChoice => "Missing choice",
            FindingKind::InvalidChoice => "Choice the rules do not allow",
            FindingKind::NotChecked => "Not compared",
        };
        format!("{title}: {}", found.message)
    }));
    lines
}

fn options(entry: &Entry) -> Vec<String> {
    let sheet = entry.fields.get("splat_character").cloned();
    let sheet = sheet.and_then(|sheet| serde_yaml_ng::from_value::<Sheet>(sheet).ok());
    let Some(sheet) = sheet else {
        return Vec::new();
    };
    let mut lines = vec!["Optional character rules:".to_owned()];
    for (key, state) in &sheet.campaign_options {
        let name = crate::design::reader::human_label(key);
        let mut say = |words: &str| lines.push(format!("{name}: {words}."));
        match state {
            CampaignOptionState::Inactive => say("not granted on the sheet"),
            CampaignOptionState::Unselected => say("no effect selected"),
            CampaignOptionState::Unknown => say("D&D Beyond gives no selection"),
            CampaignOptionState::Active { selections } => {
                for selected in selections {
                    let status = ["needs rule conversion", "converted"];
                    let status = status[usize::from(selected.rule.is_some())];
                    say(&format!("{} ({status})", selected.name));
                }
            }
        }
    }
    lines
}

/// The members in two tables: what the DM asks the whole party for. The best number of a column
/// is bold.
pub fn compare(party: &Party, members: &[Glance]) -> String {
    let sheets: Vec<_> = members.iter().map(|m| party.sheet(&m.id)).collect();
    let stat = |key: String| sheets.iter().map(move |r| r.and_then(|r| r.stat(&key)));
    let best = |numbers: Vec<Option<i64>>, words: fn(i64) -> String| {
        let known = || numbers.iter().flatten();
        let best = known().max().filter(|best| known().any(|n| n != *best));
        let cell = |n: &Option<i64>| match n {
            Some(n) if Some(n) == best => format!("**{}**", words(*n)),
            n => n.map_or_else(|| "—".to_owned(), words),
        };
        numbers.iter().map(cell).collect::<Vec<_>>()
    };
    let passive = [
        ("Perception", members.iter().map(|m| m.perception).collect()),
        ("Insight", members.iter().map(|m| m.insight).collect()),
        (
            "Investigation",
            members.iter().map(|m| m.investigation).collect(),
        ),
    ];
    let passive =
        passive.map(|(name, numbers)| (name.to_owned(), best(numbers, |n| n.to_string())));
    let saves = ABILITIES.iter().map(|ability| {
        let numbers = stat(format!("{ability}_save")).collect();
        (human_label(&ability[..3]), best(numbers, signed))
    });
    let of = |words: &dyn Fn(&EntitySnapshot) -> Vec<String>| {
        let cells = sheets.iter().map(|record| {
            let words = record.map(words).filter(|words| !words.is_empty());
            words.map_or_else(|| "—".to_owned(), |words| words.join(", "))
        });
        cells.collect::<Vec<_>>()
    };
    let senses = of(&|record| {
        let senses = record.character.senses.iter();
        let senses = senses.map(|sense| (text(&sense["name"]), text(&sense["distance"])));
        senses
            .map(|(name, far)| format!("{name} {}", far.trim_end_matches('.')))
            .collect()
    });
    let languages = of(&|record| {
        let groups = record.character.proficiencies.iter();
        let groups = groups.filter(|group| text(&group["group"]) == "Languages");
        groups
            .map(|group| text(&group["values"]).to_owned())
            .collect()
    });
    let dice = of(&|record| {
        let left = hit_dice(record).map(|(left, level)| fraction(left, level));
        left.into_iter().collect()
    });
    let slots = of(&|record| {
        let slots = sheet_slots(record).into_iter();
        slots
            .map(|(level, left, max)| format!("L{level} {}", fraction(left, max)))
            .collect()
    });
    let left = [
        ("Senses", senses),
        ("Languages", languages),
        ("Hit Dice", dice),
        ("Spell slots", slots),
    ];
    let names: Vec<_> = members.iter().map(|member| member.name.clone()).collect();
    let table = |columns: Vec<(String, Vec<String>)>| {
        let columns = [("Character".to_owned(), names.clone())]
            .into_iter()
            .chain(columns);
        let columns: Vec<_> = columns.collect();
        let line = |cells: Vec<String>| {
            let cells = cells.iter().map(|cell| cell.replace('|', "\\|"));
            format!("| {} |\n", cells.collect::<Vec<_>>().join(" | "))
        };
        let head = line(columns.iter().map(|(name, _)| name.clone()).collect());
        let rule = format!("{}|\n", "| --- ".repeat(columns.len()));
        let row = |at: usize| line(columns.iter().map(|(_, cells)| cells[at].clone()).collect());
        head + &rule + &(0..names.len()).map(row).collect::<String>()
    };
    let numbers = table(passive.into_iter().chain(saves).collect());
    let left = left.map(|(name, cells)| (name.to_owned(), cells));
    format!(
        "### Passive scores and saves\n\n{numbers}\n### Senses, languages and what is left\n\n{}",
        table(left.into())
    )
}
