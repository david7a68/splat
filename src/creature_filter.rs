//! The words and the presses of the creature filter (`kit::creature_filter`).
use splat::content::creature_filter::{Facet, Filter};

pub fn challenge_words(value: f64) -> String {
    match value {
        0.125 => "1/8".to_owned(),
        0.25 => "1/4".to_owned(),
        0.5 => "1/2".to_owned(),
        _ => value.to_string(),
    }
}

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

/// A press on a rating: the first one chooses it, and one on another makes the range between them.
/// The next press starts again, and a press on the only one removes it.
pub fn choose_challenge(filter: &mut Filter, number: f64) {
    let (low, high) = match filter.challenge {
        (Some(only), Some(high)) if only == high && only == number => (None, None),
        (Some(only), Some(high)) if only == high => {
            (Some(only.min(number)), Some(only.max(number)))
        }
        _ => (Some(number), Some(number)),
    };
    filter.challenge = (low, high);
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

    #[test]
    fn a_press_chooses_one_rating_and_the_next_a_range() {
        let mut filter = Filter::default();
        for (press, range) in [
            (3.0, (Some(3.0), Some(3.0))),
            (0.5, (Some(0.5), Some(3.0))),
            (5.0, (Some(5.0), Some(5.0))),
            (5.0, (None, None)),
        ] {
            choose_challenge(&mut filter, press);
            assert_eq!(filter.challenge, range);
        }
    }
}
