pub fn list_line(line: &str) -> bool {
    let line = line.trim().trim_end_matches('\\').trim_end();
    line.split_once(':').is_some_and(|(label, spells)| {
        how_often(plain_label(label)) && !spells.trim_matches(['*', '_', ' ']).is_empty()
    })
}

pub fn lines(paragraph: &str) -> Option<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    for line in paragraph.lines() {
        if list_line(line) {
            lines.push(line.to_owned());
            continue;
        }
        let last = lines.last_mut()?;
        let open = last.trim_end().trim_end_matches('\\').trim_end();
        if !open.ends_with(',') || line.trim().is_empty() {
            return None;
        }
        let joined = format!("{open} {}", line.trim());
        *last = joined;
    }
    (!lines.is_empty()).then_some(lines)
}

fn how_often(label: &str) -> bool {
    let lower = label.to_lowercase();
    let digits = lower.len() - lower.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let after = &lower[digits..];
    lower.starts_with("at will")
        || lower.starts_with("cantrip")
        || (digits > 0 && after.starts_with("/day"))
        || (digits > 0
            && ["st level", "nd level", "rd level", "th level"]
                .iter()
                .any(|ordinal| after.starts_with(ordinal)))
}

pub fn plain_label(label: &str) -> &str {
    label.trim().trim_matches(['*', '_']).trim()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allowance {
    PerDay { uses: u32, each: bool },
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item<'a> {
    pub name: &'a str,
    pub note: Option<&'a str>,
    pub level: Option<u32>,
    pub printed: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListLine<'a> {
    pub label: &'a str,
    pub allowance: Allowance,
    pub items: Vec<Item<'a>>,
}

pub fn read(line: &str) -> Option<ListLine<'_>> {
    if !list_line(line) {
        return None;
    }
    let line = line.trim().trim_end_matches('\\').trim_end();
    let (label, spells) = line.split_once(':')?;
    let label = plain_label(label);
    let items = list_items(spells).into_iter().filter_map(item).collect();
    Some(ListLine {
        label,
        allowance: allowance(label),
        items,
    })
}

pub fn item(printed: &str) -> Option<Item<'_>> {
    let (name, note, level) = item_parts(printed);
    (!name.is_empty()).then_some(Item {
        name,
        note,
        level,
        printed,
    })
}

fn allowance(label: &str) -> Allowance {
    let lower = label.to_lowercase();
    let head = lower.split(" (").next().unwrap_or(&lower);
    let Some((uses, rest)) = head.split_once("/day") else {
        return Allowance::Other;
    };
    let Some(uses) = uses
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=9).contains(n))
    else {
        return Allowance::Other;
    };
    match rest.trim() {
        "each" => Allowance::PerDay { uses, each: true },
        "" => Allowance::PerDay { uses, each: false },
        _ => Allowance::Other,
    }
}

pub fn list_items(spells: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let (mut depth, mut start) = (0_usize, 0);
    for (at, c) in spells.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(&spells[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    items.push(&spells[start..]);
    items
}

pub fn item_name(item: &str) -> (&str, Option<u32>) {
    let (name, _, level) = item_parts(item);
    (name, level)
}

fn item_parts(item: &str) -> (&str, Option<&str>, Option<u32>) {
    let item = item
        .trim()
        .trim_end_matches('\\')
        .trim()
        .trim_matches(['*', '_'])
        .trim();
    let item = item.strip_prefix("and ").unwrap_or(item);
    let (name, rest) = match item.split_once(" (") {
        Some((name, rest)) => (name, Some(rest)),
        None => (item, None),
    };
    let note = rest.map(|rest| rest.strip_suffix(')').unwrap_or(rest).trim());
    let level = note.and_then(|note| {
        note.to_lowercase()
            .split_once("level ")
            .and_then(|(_, after)| {
                after
                    .split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse()
                    .ok()
            })
    });
    (
        unlinked(name.trim().trim_matches(['*', '_']).trim()),
        note,
        level,
    )
}

fn unlinked(name: &str) -> &str {
    if let Some(inner) = name.strip_prefix("[[").and_then(|n| n.strip_suffix("]]")) {
        return inner.rsplit('|').next().unwrap_or(inner).trim();
    }
    if let Some(rest) = name.strip_prefix('[')
        && let Some((shown, _)) = rest.split_once("](")
        && name.ends_with(')')
    {
        return shown.trim();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_line_reads_its_allowance_items_and_notes() {
        let line = read("2/Day Each: Fly (self only, outdoors), [[Shield]]").unwrap();
        assert_eq!(
            line.allowance,
            Allowance::PerDay {
                uses: 2,
                each: true
            }
        );
        let names: Vec<_> = line.items.iter().map(|item| item.name).collect();
        assert_eq!(names, ["Fly", "Shield"]);
        assert_eq!(line.items[0].note, Some("self only, outdoors"));
        let elder = read("1/Day Each (Elder Only): Fly").unwrap();
        assert_eq!(
            elder.allowance,
            Allowance::PerDay {
                uses: 1,
                each: true
            }
        );
        assert_eq!(
            read("**At Will:** Light").unwrap().allowance,
            Allowance::Other
        );
        assert_eq!(
            read("1/Day: [Fly](spells/fly.md), and Levitate")
                .unwrap()
                .items[1]
                .name,
            "Levitate"
        );
        assert_eq!(read("Environments: Forest"), None);
        assert_eq!(
            lines("1/Day Each: Fly, Levitate,\nShield").unwrap(),
            ["1/Day Each: Fly, Levitate, Shield"]
        );
        assert_eq!(lines("At Will: Light\nThe mage smiles."), None);
    }
}
