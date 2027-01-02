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

/// A picker with no results, when the next step is to change the words.
pub fn no_matches(things: &str) -> String {
    format!(no_matches!("{}"), things)
}

/// A search on a page with no results. `kit::NoMatches` shows it with what the DM can do.
pub fn none_match(things: &str, words: &str) -> String {
    format!("No {things} match “{}”.", words.trim())
}

pub fn temp_hp_text(temp: impl std::fmt::Display) -> String {
    format!("+{temp} temp")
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

/// A count awaiting confirmation. Rejected words block submission and leave the last number for Escape.
#[derive(Clone)]
pub struct PendingCount {
    accepted: i64,
    rejected: Option<String>,
}

impl Default for PendingCount {
    fn default() -> Self {
        Self::new(1)
    }
}

impl PendingCount {
    pub fn new(accepted: i64) -> Self {
        Self {
            accepted,
            rejected: None,
        }
    }

    pub fn review(&mut self, next: &Result<i64, String>) {
        if let Ok(n) = next {
            self.accepted = *n;
        }
        self.rejected = next.as_ref().err().cloned();
    }

    pub fn current(&self) -> Option<i64> {
        self.rejected.is_none().then_some(self.accepted)
    }

    /// The value to restore and the words to show in its place.
    pub fn field(&self) -> (i64, Option<&str>) {
        (self.accepted, self.rejected.as_deref())
    }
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

pub fn or_unknown(value: Option<i64>) -> String {
    value.map_or_else(|| "?".to_owned(), |value| value.to_string())
}

/// `1st`, `12th`, `21st`.
pub fn ordinal(value: i64) -> String {
    let end = match (value % 100, value % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{value}{end}")
}

/// A value, with a true minus sign: `3`, `−1`.
pub fn whole(value: i64) -> String {
    match value < 0 {
        true => signed(value),
        false => value.to_string(),
    }
}

/// A whole number with commas and a true minus sign: `2,310`, `−1,000`.
pub fn grouped_number(number: impl ToString) -> String {
    let text = number.to_string();
    let digits = text.trim_start_matches('-');
    let mut out = String::from(if digits.len() < text.len() { "−" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1,204 of 2,310 entries chosen`: the one form of a count of chosen things.
pub fn chosen_count(chosen: usize, total: usize, unit: &str) -> String {
    let (chosen, total) = (grouped_number(chosen), grouped_number(total));
    let space = if unit.is_empty() { "" } else { " " };
    format!("{chosen} of {total}{space}{unit} chosen")
}

/// The first words of a text that has no name of its own, to name it in a list.
pub fn short_name(words: &str, unnamed: &str) -> String {
    let mut lines = words.lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty()).unwrap_or(unnamed);
    start_of(&line.replace("[[", "").replace("]]", ""), 40)
}

/// The start of a text, with an ellipsis when it goes on.
pub fn start_of(words: &str, most: usize) -> String {
    match words.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words.to_owned(),
    }
}

/// The parts that have words, with ` · ` between them.
pub fn joined<T: std::borrow::Borrow<str>>(parts: impl IntoIterator<Item = T>) -> String {
    let parts = parts.into_iter().filter(|part| !part.borrow().is_empty());
    parts.collect::<Vec<_>>().join(" · ")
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

/// When an action was done: a later one is larger. The default is older than all.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ResultOrder(u64);

thread_local! {
    static LATEST: std::cell::Cell<ResultOrder> = const { std::cell::Cell::new(ResultOrder(0)) };
    /// The newest act with an Undo, and whether that Undo still has to come.
    static WITH_UNDO: std::cell::Cell<(ResultOrder, bool)> =
        const { std::cell::Cell::new((ResultOrder(0), false)) };
    /// The place just before the last letter of the DM, while they made no act after it.
    static TYPING: std::cell::Cell<Option<ResultOrder>> = const { std::cell::Cell::new(None) };
    static INPUT: std::cell::Cell<ResultOrder> = const { std::cell::Cell::new(ResultOrder(0)) };
}

/// Each act says whether Ctrl+Z can take it back. A field ends its own edits only for an act that
/// can, so an act that forgets this sends the key to an older act.
pub enum HasUndo {
    Now,
    /// It comes with the reply to a write.
    Later,
    /// Why there is nothing to take back.
    No(&'static str),
}

impl ResultOrder {
    /// Order a message without changing the keyboard history.
    pub fn issue() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    /// Reserve a step when the DM acts. An answer to a delayed write uses that same step.
    pub fn step(undo: HasUndo) -> Self {
        let id = Self::issue();
        LATEST.set(id);
        match undo {
            HasUndo::Now => id.has_undo(false),
            HasUndo::Later => id.has_undo(true),
            HasUndo::No(_) => {}
        }
        id
    }

    /// The DM types letters in a field or a note.
    pub fn letter() -> Self {
        TYPING.set(Some(Self::issue()));
        Self::issue()
    }

    /// The DM pressed a key, pressed the pointer, scrolled or dropped a file. `can_act`: the next
    /// act can be of this input. After the wheel or a move of the caret it is one of Splat.
    pub fn input(can_act: bool) {
        if can_act {
            TYPING.set(None);
        }
        INPUT.set(Self::issue());
    }

    /// Whether the DM pressed or scrolled after this act, other than for Undo and Redo.
    pub fn input_since(self) -> bool {
        INPUT.get() > self
    }

    /// Where the keys meet this act. The DM made it, or Splat made it by itself while they typed:
    /// then it stands before the last letter.
    pub(super) fn place(self) -> Self {
        TYPING.get().map_or(self, |before| before.min(self))
    }

    /// The order as a word that the context of a field can hold, and back.
    pub fn word(self) -> String {
        self.0.to_string()
    }

    pub fn number(self) -> u64 {
        self.0
    }

    pub fn of_word(word: &str) -> Option<Self> {
        word.parse().ok().map(Self)
    }

    pub fn latest() -> Self {
        LATEST.get()
    }

    pub(super) fn has_undo(self, later: bool) {
        if self >= WITH_UNDO.get().0 {
            WITH_UNDO.set((self, later));
        }
    }

    /// The newest act with an Undo. A roll moves `latest` and not this.
    pub fn latest_with_undo() -> Self {
        WITH_UNDO.get().0
    }

    /// The Undo of the newest act with one still has to come.
    #[cfg(any(test, feature = "test-support"))]
    pub fn undo_comes_later() -> bool {
        WITH_UNDO.get().1
    }
}

pub const RELOAD_DRAFT: &str = "Use disk version";

/// The one command that reads every file again.
pub const RELOAD: &str = "Choose Reload from disk in Settings";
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
