use serde::{Deserialize, Serialize};
use std::ops::Range;

pub const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamagePart {
    pub dice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct When {
    pub text: String,
    pub instead: bool,
}

pub fn resolve(parts: &[DamagePart], holds: impl Fn(&When) -> bool) -> Vec<DamagePart> {
    let true_of = |part: &&DamagePart, instead: bool| {
        part.when
            .as_ref()
            .is_some_and(|when| when.instead == instead && holds(when))
    };
    let replaced = parts.iter().any(|part| true_of(&part, true));
    parts
        .iter()
        .filter(|part| match &part.when {
            None => !replaced,
            Some(when) => true_of(part, when.instead),
        })
        .map(|part| DamagePart {
            when: None,
            ..part.clone()
        })
        .collect()
}

pub fn conditions(parts: &[DamagePart]) -> Vec<&When> {
    parts.iter().filter_map(|part| part.when.as_ref()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum D20 {
    Attack,
    Check,
    Save,
    Skill,
    DeathSave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnSave {
    Half,
    NoDamage,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RollLink {
    D20 {
        what: D20,
        bonus: i64,
        label: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        damage: Vec<DamagePart>,
    },
    Damage {
        label: String,
        parts: Vec<DamagePart>,
    },
    Dice {
        label: String,
        dice: String,
    },
    SaveDc {
        label: String,
        ability: String,
        dc: i64,
        success: OnSave,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        damage: Vec<DamagePart>,
    },
}

const ROLL_LINK: &str = "splat-roll:";

impl RollLink {
    pub fn save_fact(&self) -> Option<&'static str> {
        match self {
            Self::SaveDc {
                success: OnSave::Half,
                ..
            } => Some("half on a success"),
            Self::SaveDc {
                success: OnSave::NoDamage,
                ..
            } => Some("no damage on a success"),
            _ => None,
        }
    }

    pub fn d20(what: D20, bonus: i64, label: impl Into<String>) -> Self {
        Self::D20 {
            what,
            bonus,
            label: label.into(),
            damage: Vec::new(),
        }
    }

    /// One printed part of an action's damage, as a roll of its own.
    pub fn damage(label: &str, part: &DamagePart) -> Self {
        Self::Damage {
            label: label.to_owned(),
            parts: vec![DamagePart {
                when: None,
                dice: part.dice.replace('−', "-"),
                ..part.clone()
            }],
        }
    }

    pub fn markdown(&self, shown: &str) -> String {
        format!("[{shown}](<{}>)", self.destination())
    }

    pub fn destination(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_default();
        let mut out = String::from(ROLL_LINK);
        for c in json.chars() {
            match c {
                '%' => out.push_str("%25"),
                '<' => out.push_str("%3C"),
                '>' => out.push_str("%3E"),
                '\\' => out.push_str("%5C"),
                '&' => out.push_str("%26"),
                '\n' | '\r' => out.push(' '),
                c => out.push(c),
            }
        }
        out
    }

    pub fn from_destination(destination: &str) -> Option<Self> {
        let encoded = destination.strip_prefix(ROLL_LINK)?;
        serde_json::from_str(&super::links::percent_decoded(encoded)?).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub link: RollLink,
    /// Which of the link's damage parts these words print.
    pub part: usize,
}

pub fn plain_dice(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '\u{2212}' | '\u{2013}') {
                '-'
            } else {
                c
            }
        })
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn digits(text: &str) -> usize {
    text.find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len())
}

pub(super) fn signed_number(text: &str) -> Option<(i64, usize)> {
    let sign = text.chars().next().filter(|c| "+-−".contains(*c))?;
    let negative = sign != '+';
    let start = sign.len_utf8();
    let length = digits(&text[start..]);
    let value: i64 = text[start..start + length].parse().ok()?;
    Some((if negative { -value } else { value }, start + length))
}

/// The length of the die that `text` starts with: `d6`.
fn die(text: &str) -> Option<usize> {
    let sides = text.strip_prefix('d')?;
    let length = digits(sides);
    let word = sides[length..].starts_with(|c: char| c.is_ascii_alphabetic());
    (length > 0 && !word).then_some('d'.len_utf8() + length)
}

/// The end of the dice that start at `at`: `8d6`, `2d8 + 5` or `2d6 + 1d4`. None also for dice
/// with a part that no roll here can have, such as `6d6 × 10`: a part of them is a wrong roll.
pub(crate) fn dice_at(text: &str, at: usize) -> Option<usize> {
    let at = at + digits(text.get(at..)?);
    let mut end = at + die(&text[at..])?;
    loop {
        let rest = text[end..].trim_start_matches(' ');
        if rest.starts_with('×') {
            return None;
        }
        let Some(term) = rest.strip_prefix(['+', '-', '−', '–']) else {
            return Some(end);
        };
        let term = term.trim_start_matches(' ');
        let count = digits(term);
        let after = &term[count..];
        let sides = die(after);
        if count == 0 {
            return sides.is_none().then_some(end);
        }
        if sides.is_none() && after.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        end = text.len() - after.len() + sides.unwrap_or_default();
    }
}

fn word_before(text: &str, at: usize) -> &str {
    let head = text[..at].trim_end_matches(['*', '_', ' ']);
    head.rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or_default()
}

pub fn ability(word: &str) -> Option<&'static str> {
    ABILITIES
        .into_iter()
        .find(|ability| ability.eq_ignore_ascii_case(word))
}

pub(crate) fn damage_kind(after: &str) -> Option<Option<String>> {
    let rest = after.trim_start();
    if rest.starts_with("damage") {
        return Some(None);
    }
    let word = |text: &str| -> String { text.chars().take_while(|c| c.is_alphabetic()).collect() };
    let mut kinds = Vec::new();
    let mut tail = rest;
    loop {
        let kind = word(tail);
        if kind.is_empty() {
            return None;
        }
        kinds.push(super::stat_blocks::capital(&kind.to_ascii_lowercase()));
        tail = tail[kind.len()..].trim_start();
        if tail.starts_with("damage") {
            break;
        }
        // The next type of a choice: `Acid, Cold, Fire, or Thunder`.
        tail = [", or ", ", ", "or "]
            .iter()
            .find_map(|joint| tail.strip_prefix(joint))?;
    }
    Some(Some(match kinds.as_slice() {
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [head @ .., last] => format!("{}, or {last}", head.join(", ")),
        [] => return None,
    }))
}

fn condition(text: &str, before: Option<usize>, start: usize, end: usize) -> Option<When> {
    let sentence = sentence_end(text, end);
    let clause = &text[end..sentence];
    let clause = &clause[..clause.find([',', ';', '\u{2014}']).unwrap_or(clause.len())];
    let at = clause.find(" if ")?;
    let words = clause[at + 1..].trim().trim_end_matches('.');
    // From the group before, or else from the start of the sentence.
    let sentence_start = text[..start].rfind(". ").map_or(0, |at| at + 2);
    let from = before
        .filter(|before| *before >= sentence_start && *before <= start)
        .unwrap_or(sentence_start);
    let instead = text[from..start]
        .split(|c: char| !c.is_alphabetic())
        .any(|word| word == "or");
    Some(When {
        text: words.to_owned(),
        instead,
    })
}

pub(super) fn on_save(text: &str, damage: &[DamagePart]) -> OnSave {
    if damage.is_empty() {
        return OnSave::Unknown;
    }
    let plain = text.replace(['*', '_'], "").to_ascii_lowercase();
    if half_on_success(&plain) {
        return OnSave::Half;
    }
    // An unrecognized qualification can override the usual “save or take” rule.
    if plain
        .split(|c: char| !c.is_alphabetic())
        .any(|word| matches!(word, "half" | "halve" | "halved" | "halves" | "halving"))
    {
        return OnSave::Unknown;
    }
    let first = plain.split(['.', ';', '\n']).next().unwrap_or_default();
    if first.contains("saving throw or take ")
        || first.contains("saving throw or suffer ")
        || plain.split(['.', ';', '\n']).any(|clause| {
            matches!(
                clause.trim(),
                "success: no damage"
                    | "success: no effect"
                    | "on a successful save, the target takes no damage"
                    | "on a successful save, a creature takes no damage"
                    | "on a successful save, it takes no damage"
            )
        })
    {
        OnSave::NoDamage
    } else {
        OnSave::Unknown
    }
}

fn half_on_success(plain: &str) -> bool {
    let target_takes = |words: &str| {
        matches!(
            words,
            "it takes"
                | "a target takes"
                | "the target takes"
                | "a creature takes"
                | "the creature takes"
        )
    };
    plain.split(['.', ';', '\n']).any(|clause| {
        let clause = clause.trim();
        [
            "half damage",
            "half as much damage",
            "half the initial damage",
            "half that damage",
            "half as much",
            "half",
        ]
        .iter()
        .any(|words| {
            let Some((before, after)) = clause.split_once(words) else {
                return false;
            };
            let before = before.trim_end();
            let after = after.trim();
            let success = [
                "success:",
                "successful save:",
                "on a successful save,",
                "on success,",
            ]
            .into_iter()
            .find_map(|label| before.strip_prefix(label));
            if let Some(who) = success {
                if !who.is_empty() && !target_takes(who.trim_start()) {
                    return false;
                }
                after.is_empty() || after == "only" || after.starts_with(", and ")
            } else {
                (before.is_empty()
                    || before.ends_with(" or")
                    || before.ends_with(" damage,")
                    || before.ends_with(" damage, taking")
                    || target_takes(before))
                    && matches!(
                        after,
                        "on a successful save"
                            | "on a successful one"
                            | "on a success"
                            | "on success"
                    )
            }
        })
    })
}

/// The damage that starts in this part of the text.
fn damage_in(groups: &[(Range<usize>, DamagePart, bool)], part: Range<usize>) -> Vec<DamagePart> {
    let damage = groups.iter().filter(|(.., damage)| *damage);
    let inside = damage.filter(|(group, ..)| part.contains(&group.start));
    inside.map(|(_, damage, _)| damage.clone()).collect()
}

fn save_damage(
    text: &str,
    groups: &[(Range<usize>, DamagePart, bool)],
    dc: usize,
) -> Vec<DamagePart> {
    let within = |part| damage_in(groups, part);
    let Some(label) = text[dc..].find("Failure:").map(|at| dc + at) else {
        // Damage before the DC in that sentence is the hit's, not the save's.
        return within(dc..sentence_end(text, dc));
    };
    let start = label + "Failure:".len();
    let first_end = sentence_end(text, start);
    let first = within(start..first_end);
    if !first.is_empty() {
        return first;
    }
    // `If the target has N Hit Points or fewer, …. Otherwise, the target takes …`.
    let clause_end = ["Success:", "Failure or Success:"]
        .iter()
        .filter_map(|label| text[start..].find(label))
        .min()
        .map_or(text.len(), |at| start + at);
    let opening = &text[start..first_end];
    let limit = opening.find(" Hit Points or fewer").and_then(|at| {
        let number = opening[..at].rsplit(' ').next()?;
        number.parse::<i64>().ok()
    });
    let Some(limit) = limit else {
        return Vec::new();
    };
    let mut at = first_end;
    while at < clause_end {
        let end = sentence_end(text, at).min(clause_end);
        if text[at..end].to_lowercase().contains("otherwise") {
            return within(at..end)
                .into_iter()
                .map(|part| DamagePart {
                    when: Some(When {
                        text: format!("if the target has more than {limit} Hit Points"),
                        instead: false,
                    }),
                    ..part
                })
                .collect();
        }
        if end <= at {
            break;
        }
        at = end;
    }
    Vec::new()
}

fn sentence_end(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    for at in from..bytes.len() {
        match bytes[at] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'.' if depth <= 0
                && bytes
                    .get(at + 1)
                    .is_none_or(|next| next.is_ascii_whitespace()) =>
            {
                return at + 1;
            }
            _ => {}
        }
    }
    text.len()
}

/// An action can be an item of a list: `1. **Fear Ray.** *Wisdom Saving Throw:*`. The number of
/// the item, then its words.
pub fn numbered(paragraph: &str) -> (&str, &str) {
    let digits = paragraph.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = paragraph.len() - digits.len();
    match digits.strip_prefix(". ") {
        Some(words) if number > 0 => (&paragraph[..number + ". ".len()], words),
        _ => ("", paragraph),
    }
}

/// Where an action is printed in the visible stat block. The first list item keeps
/// the paragraph's place in a saved fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActionPlace {
    pub paragraph: usize,
    pub item: usize,
}

impl ActionPlace {
    pub fn in_body(body: &str) -> impl Iterator<Item = (Self, &str)> {
        paragraphs(body).map(|(paragraph, item, words)| (Self { paragraph, item }, words))
    }

    pub fn source(self) -> String {
        match self.item {
            0 => format!("action {}", self.paragraph),
            item => format!("action {}.{item}", self.paragraph),
        }
    }
}

/// The paragraphs of a stat block: the place of each, the item in it, and its words. The items of a
/// list are paragraphs of their own when each has a name and one of them rolls: `- **Toll.** …`.
pub fn paragraphs(text: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    let all = text.split("\n\n").map(str::trim).enumerate();
    all.flat_map(|(place, words)| {
        let items = named_items(words).unwrap_or_else(|| vec![words]);
        let items = items.into_iter().enumerate();
        items.map(move |(item, words)| (place, item, words))
    })
}

fn named_items(paragraph: &str) -> Option<Vec<&str>> {
    let marked = |line: &str| super::written::bullet(line).is_some();
    if !marked(paragraph) {
        return None;
    }
    let lines = paragraph.match_indices('\n').map(|(at, _)| at + 1);
    let starts = lines.filter(|at| marked(&paragraph[*at..]));
    let starts: Vec<_> = [0].into_iter().chain(starts).collect();
    let ends = starts.iter().skip(1).copied().chain([paragraph.len()]);
    let items = starts.iter().zip(ends);
    let items: Vec<_> = items
        .map(|(start, end)| paragraph[start + 2..end].trim())
        .collect();
    let named = |item: &str| {
        let bold = item
            .strip_prefix("**")
            .map(|name| name.trim_start_matches('*'));
        let name = bold.and_then(|name| name.split_once("**"));
        name.is_some_and(|(name, rest)| name.trim_end().ends_with('.') || rest.starts_with('.'))
    };
    let rolls = |item: &str| !find(&item.replace(['*', '_'], ""), "").is_empty();
    (items.iter().all(|item| named(item)) && items.iter().any(|item| rolls(item))).then_some(items)
}

pub fn find(text: &str, label: &str) -> Vec<Span> {
    let mut groups: Vec<(Range<usize>, DamagePart, bool)> = Vec::new();
    // Damage groups first: an average, then its dice in brackets.
    let mut at = 0;
    while let Some(open) = text[at..].find(" (").map(|i| at + i + 1) {
        at = open + 1;
        let average_start = text[..open - 1]
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .len();
        if average_start == open - 1 {
            continue;
        }
        let Some(end) = dice_at(text, open + 1) else {
            continue;
        };
        if text.as_bytes().get(end) != Some(&b')') {
            continue;
        }
        let dice = plain_dice(&text[open + 1..end]);
        let kind = damage_kind(&text[end + 1..]);
        let damage = kind.is_some();
        let when = damage
            .then(|| {
                condition(
                    text,
                    groups.last().map(|(range, ..)| range.end),
                    average_start,
                    end + 1,
                )
            })
            .flatten();
        groups.push((
            average_start..end + 1,
            DamagePart {
                dice,
                kind: kind.flatten(),
                when,
            },
            damage,
        ));
        at = end + 1;
    }
    // Flat damage, with no dice to roll: `Hit: 1 Piercing damage`.
    for marker in ["Hit:", "Failure:"] {
        for (index, _) in text.match_indices(marker) {
            let rest = &text[index + marker.len()..];
            let start = index + marker.len() + (rest.len() - rest.trim_start().len());
            let length = digits(&text[start..]);
            let end = start + length;
            if length == 0
                || !text[end..].starts_with(' ')
                || groups.iter().any(|(group, ..)| group.contains(&start))
            {
                continue;
            }
            if let Some(kind) = damage_kind(&text[end..]) {
                groups.push((
                    start..end,
                    DamagePart {
                        dice: text[start..end].to_owned(),
                        kind,
                        when: None,
                    },
                    true,
                ));
            }
        }
    }
    groups.sort_by_key(|(range, ..)| range.start);
    let damage_in = |part| damage_in(&groups, part);
    let mut spans = Vec::new();
    for (range, part, damage) in &groups {
        let sentence =
            text[..range.start].rfind(". ").map_or(0, |at| at + 2)..sentence_end(text, range.start);
        spans.push(Span {
            range: range.clone(),
            part: damage_in(sentence.start..range.start).len(),
            link: if *damage {
                RollLink::Damage {
                    label: label.to_owned(),
                    parts: damage_in(sentence),
                }
            } else {
                RollLink::Dice {
                    label: label.to_owned(),
                    dice: part.dice.clone(),
                }
            },
        });
    }
    let mut attack = |start: usize, until: Option<usize>| {
        if let Some((bonus, n)) = signed_number(&text[start..])
            && until.is_none_or(|at| at == start + n)
        {
            let end = start + n;
            let hit = text[end..].find("Hit:").map_or(end, |at| end + at);
            spans.push(Span {
                range: start..end,
                part: 0,
                link: RollLink::D20 {
                    what: D20::Attack,
                    bonus,
                    label: label.into(),
                    damage: damage_in(hit..sentence_end(text, hit)),
                },
            });
        }
    };
    for (i, marker) in text.match_indices("Attack Roll:") {
        attack(
            text.len() - text[i + marker.len()..].trim_start().len(),
            None,
        );
    }
    for (i, _) in text.match_indices(" to hit") {
        if let Some(start) = text[..i].rfind(['+', '-', '−']) {
            attack(start, Some(i));
        }
    }
    // A save names the ability either before or after its DC.
    let saves: Vec<_> = text
        .match_indices("DC ")
        .filter_map(|(at, _)| {
            let raw = &text[at + 3..];
            let n = digits(raw);
            let dc = raw[..n].parse().ok()?;
            let before = text[..at].trim_end_matches(['*', '_', ':', ' ']);
            let preceding = before
                .strip_suffix("Saving Throw")
                .and_then(|head| ability(word_before(head, head.len())));
            let ability = preceding.or_else(|| {
                let after = raw[n..].trim_start();
                let word = after.split(|c: char| !c.is_alphabetic()).next()?;
                after[word.len()..]
                    .trim_start()
                    .strip_prefix("saving throw")?;
                ability(word)
            })?;
            Some((at..at + 3 + n, ability, dc))
        })
        .collect();
    for (at, (range, ability, dc)) in saves.iter().enumerate() {
        let end = saves
            .get(at + 1)
            .map_or(text.len(), |(next, ..)| next.start);
        let damage = save_damage(&text[..end], &groups, range.end);
        spans.push(Span {
            range: range.clone(),
            part: 0,
            link: RollLink::SaveDc {
                label: label.to_owned(),
                ability: (*ability).to_owned(),
                dc: *dc,
                success: on_save(&text[range.end..end], &damage),
                damage,
            },
        });
    }
    // Any other dice, such as `1d4` or `regains 2d8 + 5`.
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let starts = bytes[at].is_ascii_digit() || bytes[at] == b'd';
        let boundary = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
        if starts
            && boundary
            && !spans.iter().any(|span| span.range.contains(&at))
            && let Some(end) = dice_at(text, at)
            && !spans.iter().any(|span| span.range.contains(&(end - 1)))
        {
            spans.push(Span {
                range: at..end,
                part: 0,
                link: RollLink::Dice {
                    label: label.to_owned(),
                    dice: plain_dice(&text[at..end]),
                },
            });
            at = end;
            continue;
        }
        at += 1;
    }
    spans.sort_by_key(|span| span.range.start);
    spans
}

/// The dice in rules text, each as its own roll: `8d6` in `takes 8d6 Fire damage`. A `d20` with no
/// number before it is the name of a die.
pub fn loose(text: &str, label: &str) -> Vec<(Range<usize>, RollLink)> {
    let counted = |words: &str| {
        let die = words.find('d');
        die.is_some_and(|at| at > 0 && words.as_bytes()[at - 1].is_ascii_digit())
    };
    let rolls = find(text, label).into_iter().filter_map(|span| {
        let link = match &span.link {
            RollLink::Damage { label, parts } => RollLink::damage(label, &parts[span.part]),
            RollLink::Dice { .. } => span.link.clone(),
            RollLink::D20 { .. } | RollLink::SaveDc { .. } => return None,
        };
        counted(&text[span.range.clone()]).then_some((span.range, link))
    });
    rolls.collect()
}

pub fn skills(text: &str) -> Vec<(Range<usize>, String, i64)> {
    let mut out = Vec::new();
    let mut start = 0;
    for part in text.split([',', ';']) {
        let trimmed = part.trim_end();
        if let Some(sign) = trimmed.rfind(['+', '-', '\u{2212}'])
            && let Some((bonus, length)) = signed_number(&trimmed[sign..])
            && sign + length == trimmed.len()
        {
            let name = trimmed[..sign].trim();
            if !name.is_empty() {
                out.push((start + sign..start + trimmed.len(), name.to_owned(), bonus));
            }
        }
        start += part.len() + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(dice: &str, kind: &str) -> DamagePart {
        DamagePart {
            dice: dice.into(),
            kind: Some(kind.into()),
            when: None,
        }
    }

    fn hit_damage(text: &str) -> Vec<DamagePart> {
        find(text, "x")
            .into_iter()
            .find_map(|span| match span.link {
                RollLink::D20 { damage, .. } => Some(damage),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_conditional_part_says_its_condition_and_whether_it_replaces_or_adds() {
        let or = hit_damage(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied.",
        );
        assert_eq!(or[0].when, None);
        assert_eq!(
            or[1].when,
            Some(When {
                text: "if the target is Bloodied".into(),
                instead: true
            })
        );
        let plus = hit_damage(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 5 (1d6 + 2) Slashing damage, plus 2 (1d4) Slashing damage if the attack roll had Advantage.",
        );
        assert_eq!(
            plus[1].when,
            Some(When {
                text: "if the attack roll had Advantage".into(),
                instead: false
            })
        );
        let plain = hit_damage(
            "Melee Attack Roll: +4, reach 10 ft. Hit: 9 (2d6 + 2) Bludgeoning damage plus 3 (1d6) Fire damage.",
        );
        assert!(plain.iter().all(|part| part.when.is_none()));
    }

    fn save_parts(text: &str) -> Vec<DamagePart> {
        find(text, "x")
            .into_iter()
            .find_map(|span| match span.link {
                RollLink::SaveDc { damage, .. } => Some(damage),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_save_takes_only_the_damage_of_its_failure() {
        // Later damage is another effect, at another time.
        let engulf = "Engulf. Dexterity Saving Throw: DC 12, each creature whose space the cube enters. Failure: 10 (3d6) Acid damage, and the target is engulfed. An engulfed target is suffocating and takes 10 (3d6) Acid damage at the start of each of the cube's turns. Success: Half damage.";
        assert_eq!(save_parts(engulf), vec![part("3d6", "Acid")]);
        let swallow = "Swallow. Strength Saving Throw: DC 19, one creature. Failure: The target is swallowed. A swallowed creature takes 17 (5d6) Acid damage at the start of each of the worm's turns.";
        assert_eq!(save_parts(swallow), vec![]);
        let two = "Death Throes. Dexterity Saving Throw: DC 20, each creature. Failure: 31 (9d6) Fire damage plus 31 (9d6) Force damage. Success: Half damage.";
        assert_eq!(
            save_parts(two),
            vec![part("9d6", "Fire"), part("9d6", "Force")]
        );
        // An attack's hit is not its rider save's damage.
        let rider = "Claw. Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Slashing damage. If the target is a creature, it is subjected to the following effect. Constitution Saving Throw: DC 10. Failure: The target has the Paralyzed condition until the end of its next turn.";
        assert_eq!(save_parts(rider), vec![]);
        // Damage unless the target has few Hit Points.
        let glare = "Death Glare. Wisdom Saving Throw: DC 11, one Frightened creature. Failure: If the target has 20 Hit Points or fewer, it drops to 0 Hit Points. Otherwise, the target takes 13 (3d8) Psychic damage.";
        let parts = save_parts(glare);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].dice, "3d8");
        assert_eq!(
            parts[0].when,
            Some(When {
                text: "if the target has more than 20 Hit Points".into(),
                instead: false
            })
        );
        // The older wording: the damage after the DC, in its sentence.
        let old = "Bite. Melee Weapon Attack: +5 to hit. Hit: 7 (1d8 + 3) piercing damage, and the target must make a DC 11 Constitution saving throw, taking 9 (2d8) poison damage on a failed save.";
        assert_eq!(save_parts(old), vec![part("2d8", "Poison")]);
        // An older rider save with no damage of its own does not take the hit's.
        let petrify = "Bite. Melee Weapon Attack: +3 to hit. Hit: 3 (1d4 + 1) piercing damage, and the target must succeed on a DC 11 Constitution saving throw against being magically petrified.";
        assert_eq!(save_parts(petrify), vec![]);
    }

    #[test]
    fn resolve_rolls_the_parts_whose_conditions_hold() {
        let or = hit_damage(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied.",
        );
        assert_eq!(resolve(&or, |_| false), vec![part("1d4+2", "Piercing")]);
        assert_eq!(resolve(&or, |_| true), vec![part("1d8+2", "Piercing")]);
        let plus = hit_damage(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 5 (1d6 + 2) Slashing damage, plus 2 (1d4) Slashing damage if the attack roll had Advantage.",
        );
        assert_eq!(resolve(&plus, |_| false), vec![part("1d6+2", "Slashing")]);
        assert_eq!(
            resolve(&plus, |_| true),
            vec![part("1d6+2", "Slashing"), part("1d4", "Slashing")]
        );
    }

    #[test]
    fn book_minus_signs_older_to_hit_and_plain_dice_are_rollable() {
        let text = "Bite. Melee Weapon Attack: +5 to hit, reach 5 ft. Hit: 1 (1d4 \u{2212} 1) piercing damage. It regains 2d8 + 5 Hit Points, and rolls a d20.";
        let spans = find(text, "Bite");
        let shown: Vec<&str> = spans.iter().map(|s| &text[s.range.clone()]).collect();
        assert_eq!(shown, ["+5", "1 (1d4 \u{2212} 1)", "2d8 + 5", "d20"]);
        assert!(matches!(
            &spans[1].link,
            RollLink::Damage { parts, .. } if parts == &[part("1d4-1", "Piercing")]
        ));
        assert!(matches!(&spans[2].link, RollLink::Dice { dice, .. } if dice == "2d8+5"));
        assert_eq!(hit_damage(text), [part("1d4-1", "Piercing")]);
        let spells = "Spellcasting. The mage is a 9th-level spellcaster (spell save DC 14, +6 to hit with spell attacks).";
        assert!(hit_damage(spells).is_empty());
        // Words that hold a d are not dice.
        assert!(find("The dragon's 3rd head and d6x", "x").is_empty());
    }

    #[test]
    fn dice_are_read_whole_or_not_at_all() {
        let rolls = |text: &str| -> Vec<String> {
            let rolls = loose(text, "Spell").into_iter();
            let rolls = rolls.map(|(at, link)| match link {
                RollLink::Dice { dice, .. } => format!("{} = {dice}", &text[at]),
                RollLink::Damage { parts, .. } => format!("{} = {}", &text[at], parts[0].dice),
                other => panic!("{other:?}"),
            });
            rolls.collect()
        };
        for (text, roll) in [
            ("It regains 2d6 + 1d4 Hit Points.", "2d6 + 1d4 = 2d6+1d4"),
            (
                "Roll 1d8 + 2d4 \u{2212} 1, then rest.",
                "1d8 + 2d4 \u{2212} 1 = 1d8+2d4-1",
            ),
            (
                "Hit: 12 (2d6 + 1d4 + 3) Fire damage.",
                "12 (2d6 + 1d4 + 3) = 2d6+1d4+3",
            ),
            ("It takes 2d8 + 5 Fire damage.", "2d8 + 5 = 2d8+5"),
            (
                "Hit: 1 (1d4 \u{2013} 1) Piercing damage.",
                "1 (1d4 \u{2013} 1) = 1d4-1",
            ),
            ("Roll 1d6 - the lowest wins.", "1d6 = 1d6"),
        ] {
            assert_eq!(rolls(text), [roll], "{text}");
        }
        for text in ["Fly 6d6 × 10 feet.", "Roll 2d6 + d4.", "Roll 2d6 + 1dX."] {
            assert_eq!(rolls(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn links_survive_markdown_and_come_back_whole() {
        let link = RollLink::Dice {
            label: "Odd <name> & 50% \\ (1)".into(),
            dice: "1d4".into(),
        };
        let markdown = link.markdown("1d4");
        let parser = pulldown_cmark::Parser::new(&markdown);
        let destination = parser
            .filter_map(|event| match event {
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) => {
                    Some(dest_url.to_string())
                }
                _ => None,
            })
            .next()
            .unwrap();
        assert_eq!(RollLink::from_destination(&destination), Some(link));
    }

    #[test]
    fn each_attack_and_save_spelling_links_the_damage() {
        for words in ["Attack Roll: +4", " +4 to hit"] {
            let links = find(&format!("{words}. Hit: 4 (1d6 + 1) Fire damage."), "Claw");
            assert!(
                matches!(&links[0].link,RollLink::D20{bonus:4,damage,..}if damage==&[part("1d6+1","Fire")])
            );
        }
        for words in [
            "Dexterity Saving Throw: DC 14",
            "DC 14 Dexterity saving throw",
        ] {
            let links = find(
                &format!("{words}. Failure: 4 (1d6 + 1) Fire damage."),
                "Flame",
            );
            assert!(
                matches!(&links[0].link,RollLink::SaveDc{dc:14,damage,..}if damage==&[part("1d6+1","Fire")])
            );
        }
    }
    #[test]
    fn skills_give_each_bonus_its_place() {
        let text = "Stealth +6, Survival \u{2212}1";
        let found = skills(text);
        assert_eq!(found[0].1, "Stealth");
        assert_eq!(found[0].2, 6);
        assert_eq!(&text[found[0].0.clone()], "+6");
        assert_eq!(found[1].2, -1);
        assert_eq!(&text[found[1].0.clone()], "\u{2212}1");
    }
}
