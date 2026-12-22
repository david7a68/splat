//! A sheet's labelled fact: `Coins: 12 cp · 40 sp`.
use std::fmt::Display;

/// The label and its values. An empty value is left out; with none left the fact is `—`.
pub fn words(label: &str, values: impl IntoIterator<Item = impl Display>) -> String {
    let values = values.into_iter().map(|value| {
        let words = value.to_string();
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    let values: Vec<String> = values.filter(|value| !value.is_empty()).collect();
    match values.is_empty() {
        true => format!("{label}: —"),
        false => format!("{label}: {}", values.join(" · ")),
    }
}

#[test]
fn a_fact_leaves_out_an_empty_value() {
    assert_eq!(
        words("Coins", ["12 cp", "", " 40   sp "]),
        "Coins: 12 cp · 40 sp"
    );
    assert_eq!(words("Resistance", [" "]), "Resistance: —");
}
