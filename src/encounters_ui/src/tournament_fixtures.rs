//! The same campaign for Tracker and desktop tests.
use std::fs;

const EXAMPLE: &str = include_str!("../../../docs/design/world-examples/heralds-tournament.md");

fn table(heading: &str, key: &str, dice: &str, rows: &[(&str, &str)]) -> String {
    let mut text = format!(
        "## {heading}\n\n<!-- splat:rolls key={key} dice={dice} -->\n\n| {} | Result |\n| --- | --- |\n",
        dice.trim_start_matches('1')
    );
    for (value, row) in rows {
        text.push_str(&format!("| {value} | {row} |\n"));
    }
    text.push('\n');
    text
}

/// The vault's Tournament note as the example writes it (with `Fight minute` asking for its
/// amount), its tables, and the note in play, as the switch in Campaign → Rules and runs saves it.
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures in a temporary folder"
)]
pub fn write_race(campaign: &crate::persistence::Campaign) {
    let dir = &campaign.path;
    let start = EXAMPLE.find("````markdown\n").unwrap() + "````markdown\n".len();
    let end = start + EXAMPLE[start..].find("````").unwrap();
    let id = splat::character::stable_id("Tournament.md");
    let note = EXAMPLE[start..end]
        .replace("<a new UUID>", &id.to_string())
        .replace(
            ">     - label: Fight minute\n>       add: 1",
            ">     - label: Fight minute\n>       add: ask",
        );
    fs::write(dir.join("Tournament.md"), note).unwrap();
    let rival = [
        ("1", "Loses its way in the Kitchens."),
        ("2–5", "Moves one room on."),
        ("6", "Takes a seal and wounds a rival."),
    ];
    let wander = [
        ("1-6", "Nothing comes."),
        ("7-8", "Two Sand Wraiths at the next door."),
    ];
    let tables = [
        table("Rival Track", "rival_track", "1d6", &rival),
        table("Wandering, 0:00 to 0:39", "wander_early", "1d8", &wander),
        table("Wandering, 0:40 to 1:19", "wander_middle", "1d8", &wander),
        table("Wandering, 1:20 and later", "wander_late", "1d8", &wander),
        table("Gifts", "gifts", "1d6", &[("1-6", "A healing potion.")]),
    ];
    fs::write(
        dir.join("Undercroft Tables.md"),
        format!("# Undercroft Tables\n\n{}", tables.concat()),
    )
    .unwrap();
    let catalogue = crate::content_workspace::Catalogue::load(&[], Some(campaign)).unwrap();
    let mut options = crate::encounter_settings::Options::load(campaign, &catalogue).unwrap();
    options.rules.in_play.as_mut().unwrap().push(id);
    let document = crate::content_workspace::CampaignDocument::load(campaign).unwrap();
    options.save(campaign, &document.text).unwrap();
}

/// A sync leaves a readable manifest with a name in place of the rule list.
pub fn wrong_rule_list(saved: &str) -> String {
    let wrong = saved.replacen(
        "splat_in_play:",
        "splat_in_play: Renown\nsplat_old_list:",
        1,
    );
    assert_ne!(wrong, saved);
    wrong
}
