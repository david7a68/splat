//! The words and the presses of the creature filter (`kit::creature_filter`).
use splat::content::creature_filter::{Facet, Filter};

/// The words for a challenge rating: 0.25 is `1/4`.
pub fn challenge_words(value: f64) -> String {
    match value {
        0.125 => "1/8".to_owned(),
        0.25 => "1/4".to_owned(),
        0.5 => "1/2".to_owned(),
        _ => value.to_string(),
    }
}

/// The words of a challenge range's chip: `CR 1 to 5`.
pub fn range_words((low, high): (Option<f64>, Option<f64>)) -> String {
    match (low.map(challenge_words), high.map(challenge_words)) {
        (Some(low), Some(high)) if low == high => format!("CR {low}"),
        (Some(low), Some(high)) => format!("CR {low} to {high}"),
        (Some(low), None) => format!("CR {low} or more"),
        (None, Some(high)) => format!("CR {high} or less"),
        (None, None) => String::new(),
    }
}

fn counted(word: &str, count: usize) -> String {
    match count {
        0 => word.to_owned(),
        count => format!("{word} ({count})"),
    }
}

pub fn filter_word(count: usize) -> String {
    counted("Filter", count)
}

/// A fact's row in the Filter menu, with how many of its values are chosen.
pub fn facet_word(filter: &Filter, facet: Facet) -> String {
    let chosen = match facet {
        Facet::Challenge => usize::from(filter.challenge != (None, None)),
        _ => filter.chosen.get(&facet).map_or(0, |values| values.len()),
    };
    counted(facet.label(), chosen)
}

/// The chosen values, each as its chip shows it: `Habitat: Underdark`.
pub fn chips(filter: &Filter) -> Vec<(Facet, String, String)> {
    let chosen = filter.chosen.iter();
    let each = chosen.flat_map(|(facet, values)| values.iter().map(move |value| (*facet, value)));
    each.map(|(facet, value)| (facet, value.clone(), format!("{}: {value}", facet.label())))
        .collect()
}

/// A press on a rating in the lowest or highest row: a second press on it removes the bound.
pub fn choose_bound(filter: &mut Filter, high: bool, number: f64) {
    let (lowest, highest) = &mut filter.challenge;
    let bound = if high { highest } else { lowest };
    *bound = (*bound != Some(number)).then_some(number);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_ranges_read_as_words() {
        assert_eq!(range_words((Some(0.25), Some(0.25))), "CR 1/4");
        assert_eq!(range_words((Some(1.0), Some(5.0))), "CR 1 to 5");
        assert_eq!(range_words((Some(0.125), None)), "CR 1/8 or more");
        assert_eq!(range_words((None, Some(2.0))), "CR 2 or less");
    }
}
