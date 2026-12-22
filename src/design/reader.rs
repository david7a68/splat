//! Words of a stat block.

/// The title of a named paragraph: `Rend.`, `Acid Breath (Recharge 5–6).`: title case, a few
/// words and a qualifier in brackets. A sentence is no title.
pub fn run_in_title(line: &str) -> Option<&str> {
    let mut depth = 0;
    let end = line.char_indices().find(|&(_, c)| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == '.' && depth == 0
    });
    let (title, rest) = line.split_at(end?.0);
    (rest == "." || rest.starts_with(". "))
        .then_some(title)
        .filter(|title| title_words(title))
}

fn title_words(title: &str) -> bool {
    const SMALL: [&str; 14] = [
        "a", "an", "and", "at", "by", "for", "from", "in", "of", "on", "or", "the", "to", "with",
    ];
    let name = match title.split_once(" (") {
        Some((name, qualifier)) if qualifier.ends_with(')') => name,
        Some(_) => return false,
        None => title,
    };
    let words: Vec<&str> = name.split_whitespace().collect();
    (1..=7).contains(&words.len())
        && words[0].starts_with(char::is_uppercase)
        && !SMALL.contains(&words[words.len() - 1])
        && words.iter().all(|word| {
            let capital = word.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit());
            let plain = |c: char| c.is_alphanumeric() || "'\u{2019}-/".contains(c);
            (capital || SMALL.contains(word)) && word.chars().all(plain)
        })
}

pub fn human_label(value: &str) -> String {
    let value = value.replace('_', " ");
    let mut chars = value.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}
