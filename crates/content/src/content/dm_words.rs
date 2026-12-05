//! The DM's words for content (`CONTEXT.md`): each entry kind's word, and what a package is.
//! The one table of kind words: the Library's New entry form and list rows, and the package
//! change review read it, so no screen shows a code word such as `rule_group`.

/// What a package is, in the DM's words (`CONTEXT.md`, Package and Package selection), where the
/// DM first meets the word.
pub const PACKAGE_MEANS: &str = "A package is a folder of entries, such as creatures, spells and rules. Each campaign chooses which entries it uses from its packages.";

/// The kinds a new entry can be, each with the DM's word for it (`CONTEXT.md`) and one line on
/// what it is. The one table of kind words: the New entry form, a list row's second line and a
/// change review read it (`kind_word`), so no screen shows a code word such as `rule_group`.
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

/// The DM's word for an entry kind: the table's word, else the kind in plain words
/// (`class_feature`: `Class feature`).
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

/// What a kind of new entry is, in one line (`NEW_KINDS`).
pub fn kind_help(kind: &str) -> Option<&'static str> {
    NEW_KINDS
        .iter()
        .find(|(k, ..)| *k == kind)
        .map(|(_, _, help)| *help)
}
