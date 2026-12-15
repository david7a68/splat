//! Starter headings for new World notes without a campaign template.

macro_rules! sections {
    ($($heading:literal),+ $(,)?) => {
        concat!($("\n## ", $heading, "\n",)+ "\n## Log\n")
    };
}

pub(super) const NPC: &str = sections!(
    "Appearance",
    "Personality and mannerisms",
    "Voice",
    "Motivations",
    "Secrets",
    "Background",
);

pub(super) const LOCATION: &str = sections!(
    "Description",
    "First impressions",
    "Points of interest",
    "Services",
    "Dangers",
    "Secrets",
    "History",
);

pub(super) const ORGANIZATION: &str = sections!(
    "Purpose",
    "Beliefs",
    "Goals",
    "Structure and ranks",
    "Resources",
    "Methods",
    "Secrets",
    "History",
);

pub(super) const EVENT: &str = sections!(
    "What happened",
    "Causes",
    "Consequences",
    "Different accounts",
    "Secrets",
);

// Canvas puts the first words in the first empty section. Keep Party plan first.
pub const STORYLINE: &str = sections!(
    "Party plan",
    "Waiting for",
    "Background",
    "Objectives",
    "Clues",
    "Complications",
    "Possible outcomes",
    "Reminders",
);
