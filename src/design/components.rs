//! Words and states that several pages show in one form.
use super::{icons, tokens::*};

/// A list shows the whole line. A pane shows the first part as a heading, over the advice.
#[macro_export]
macro_rules! no_matches {
    (heading $things:literal) => {
        concat!("No ", $things, " match")
    };
    ($things:literal, $next:literal) => {
        concat!($crate::no_matches!(heading $things), ". ", $next)
    };
    ($things:literal) => {
        concat!($crate::no_matches!(heading $things), ". ", $crate::no_matches!(advice))
    };
    (advice) => {
        "Try fewer words."
    };
}
pub use crate::no_matches;

/// A search with no results, when the next step is to change the words.
pub fn no_matches(things: &str) -> String {
    format!(no_matches!("{}"), things)
}

/// The words that fit `width`, and `…` for the rest. The cut comes after no joining word.
pub fn words_that_fit_by(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> String {
    let mut words: Vec<_> = text.split_whitespace().collect();
    let full = words.join(" ");
    if measure(&full) <= width || words.is_empty() {
        return full;
    }
    while let Some(word) = words.last() {
        let joining = ["to", "of", "on", "from", "and", "the", "de", "von", "·"]
            .iter()
            .any(|joining| word.eq_ignore_ascii_case(joining));
        if !joining {
            let fitted = format!("{}…", words.join(" "));
            if words.len() == 1 || measure(&fitted) <= width {
                return fitted;
            }
        }
        words.pop();
    }
    "…".to_owned()
}

pub fn temp_hp_text(temp: i64) -> String {
    format!("{} +{temp}", icons::TEMP_HP)
}

#[derive(Clone, Debug, Default)]
pub struct AddField {
    pub words: String,
    /// The field takes focus on the next frame.
    pub focus: bool,
}

impl AddField {
    pub fn clear(&mut self) {
        self.words.clear();
    }
}

/// A state as an icon, a word and a colour. Colour is never the only signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status<'a> {
    pub icon: &'a str,
    pub word: &'a str,
    pub color: Color,
}

/// Healthy and damaged HP need no word.
pub fn hp_word(hp: Option<i64>, max: Option<i64>) -> Option<(&'static str, &'static str, Color)> {
    let c = colors();
    match hp_state(hp, max) {
        HpState::Zero => Some((icons::ZERO_HP, "0 HP", c.hp.zero)),
        HpState::Bloodied => Some((icons::BLOODIED, "Bloodied", c.hp.bloodied)),
        HpState::Unknown => Some((icons::WARN, "HP unknown", c.muted)),
        _ => None,
    }
}

/// How HP stands. Bloodied is half or less, and it is a label with no rule behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HpState {
    Unknown,
    Healthy,
    Damaged,
    Bloodied,
    Zero,
}

pub fn hp_state(hp: Option<i64>, max: Option<i64>) -> HpState {
    match (hp, max) {
        (Some(0), _) => HpState::Zero,
        (Some(hp), Some(max)) if max > 0 && hp <= max / 2 => HpState::Bloodied,
        (Some(hp), Some(max)) if hp < max => HpState::Damaged,
        (Some(_), Some(_)) => HpState::Healthy,
        _ => HpState::Unknown,
    }
}

pub fn hp_color(state: HpState) -> Color {
    colors().hp.for_state(state)
}

impl<C> Hp<C> {
    pub fn for_state(self, state: HpState) -> C {
        match state {
            HpState::Unknown => self.unknown,
            HpState::Healthy => self.healthy,
            HpState::Damaged => self.damaged,
            HpState::Bloodied => self.bloodied,
            HpState::Zero => self.zero,
        }
    }
}

pub fn fraction(current: impl std::fmt::Display, maximum: impl std::fmt::Display) -> String {
    format!("{current}/{maximum}")
}

/// A whole number as the DM types it or as [`signed`] writes it: `−3`, `-3`, `+2`, ` 2 `.
pub fn parse_signed(text: &str) -> Option<i64> {
    text.trim().replace('\u{2212}', "-").parse().ok()
}

/// A modifier, with a true minus sign: `+3`, `−1`.
pub fn signed(value: i64) -> String {
    if value < 0 {
        format!("\u{2212}{}", value.unsigned_abs())
    } else {
        format!("+{value}")
    }
}

/// `2,310`
pub fn grouped_number(n: usize) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// `1,204 of 2,310 entries chosen`: the one form of a count of chosen things.
pub fn chosen_count(chosen: usize, total: usize, unit: &str) -> String {
    let (chosen, total) = (grouped_number(chosen), grouped_number(total));
    let space = if unit.is_empty() { "" } else { " " };
    format!("{chosen} of {total}{space}{unit} chosen")
}

/// `1 entry`, `2 entries`, and nothing for none.
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 0 {
        return String::new();
    }
    let grouped = grouped_number(n);
    let unit = if n == 1 { one } else { many };
    if unit.is_empty() {
        grouped
    } else {
        format!("{grouped} {unit}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Info,
    Success,
    Warning,
    Error,
}

impl Tone {
    pub fn parts(self) -> (&'static str, Color) {
        self.parts_in(colors().result)
    }

    pub fn parts_in<C>(self, result: ResultTones<C>) -> (&'static str, C) {
        match self {
            Self::Info => (icons::INFO, result.info),
            Self::Success => (icons::SUCCESS, result.success),
            Self::Warning => (icons::WARN, result.warning),
            Self::Error => (icons::ERROR, result.error),
        }
    }
}

/// A footer’s messages in their order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum FooterRank {
    Answer,
    Undo,
    Reason,
    Notice,
}

/// When an action was done: a later one is larger. The default is older than all.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ResultOrder(u64);

impl ResultOrder {
    pub(crate) fn issue() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn numbered(n: u64) -> Self {
        Self(n)
    }
}

pub const RELOAD_DRAFT: &str = "Use disk version";
pub const OVERWRITE_DRAFT: &str = "Overwrite with my draft";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftChoice {
    Keep,
    Discard,
}

/// The width of a panel beside a page: Lookup, or the run's side panel.
pub fn side_panel_width(available: f32) -> f32 {
    (available * 0.36).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH)
}

/// The heading of a group of notes by its folder: `Lore/Old/`, or the campaign folder itself.
pub fn folder_heading(mut path: &str) -> String {
    path = path.trim_matches('/');
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.trim_start_matches('/');
    }
    match path {
        "" | "." => "Campaign folder".to_owned(),
        path => format!("{path}/"),
    }
}

#[test]
fn counts_use_separators_and_hide_zero() {
    let entries = [0, 1, 2108].map(|n| count(n, "entry", "entries"));
    assert_eq!(entries, ["", "1 entry", "2,108 entries"]);
    assert_eq!(count(1234567, "", ""), "1,234,567");
    assert_eq!(chosen_count(999, 1000, ""), "999 of 1,000 chosen");
    assert_eq!(
        chosen_count(0, 2310, "entries"),
        "0 of 2,310 entries chosen"
    );
}

#[test]
fn bloodied_is_half_or_less_and_zero_stands_alone() {
    use HpState::*;
    for (hp, max, state) in [
        (None, Some(10), Unknown),
        (Some(10), None, Unknown),
        (Some(10), Some(10), Healthy),
        (Some(9), Some(10), Damaged),
        (Some(5), Some(10), Bloodied),
        (Some(6), Some(11), Damaged),
        (Some(0), None, Zero),
    ] {
        assert_eq!(hp_state(hp, max), state, "{hp:?} of {max:?}");
    }
}
