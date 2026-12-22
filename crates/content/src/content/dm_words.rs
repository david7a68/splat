pub const PACKAGE_MEANS: &str = "A package is a folder of entries, such as creatures, spells and rules. Each campaign chooses which entries it uses from its packages.";

pub const NEW_KINDS: [(&str, &str, &str); 6] = [
    (
        "creature",
        "Creature",
        "A monster or NPC with a stat block.",
    ),
    (
        "spell",
        "Spell",
        "A spell with its level, school and casting.",
    ),
    ("item", "Item", "A magic item or a piece of gear."),
    (
        "effect",
        "Effect",
        "A change that lasts for a time or a count of uses, such as a curse.",
    ),
    (
        "rule",
        "Rule",
        "How the game works in one case, such as a house rule.",
    ),
    (
        "rule_group",
        "Rule group",
        "Rules that a campaign turns on together.",
    ),
];

pub fn kind_word(kind: &str) -> String {
    if let Some((_, word, _)) = NEW_KINDS.iter().find(|(k, ..)| *k == kind) {
        return (*word).to_owned();
    }
    let words = kind.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + letters.as_str()
    })
}

pub fn kind_help(kind: &str) -> Option<&'static str> {
    NEW_KINDS
        .iter()
        .find(|(k, ..)| *k == kind)
        .map(|(_, _, help)| *help)
}
