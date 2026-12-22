//! Class reading layout.
use super::view::Links;
use splat::content::{Entry, Reference};

fn category(entry: &Entry) -> Option<&str> {
    entry.fields.get("splat_rule_group")?["category"].as_str()
}

pub fn lists_features(entry: &Entry) -> bool {
    matches!(category(entry), Some("class" | "subclass"))
}

pub struct Feature {
    pub level: Option<u32>,
    pub name: String,
    pub target: Option<usize>,
}

pub fn features(entry: &Entry, links: &dyn Links) -> Vec<Feature> {
    let group = entry.fields.get("splat_rule_group");
    let rule = entry.fields.get("splat_rule");
    let members = group.and_then(|group| group["members"].as_sequence());
    let granted = rule.and_then(|rule| rule["parameters"]["feature_grants"].as_sequence());
    let granted = granted
        .into_iter()
        .flatten()
        .map(|grant| &grant["definition"]);
    let mut seen = std::collections::BTreeSet::new();
    let mut features = Vec::new();
    for member in members.into_iter().flatten().chain(granted) {
        let (key, id) = (member["key"].as_str(), member["id"].as_str());
        if !seen.insert(key.or(id)) {
            continue;
        }
        let reference = match key {
            Some(key) => Some(Reference::Key(key.to_owned())),
            None => id.and_then(|id| Some(Reference::Id(id.parse().ok()?))),
        };
        let target = reference.and_then(|reference| links.find(&reference));
        let name = target.as_ref().map_or_else(
            || key.or(id).unwrap_or("Unresolved feature"),
            |(_, name)| name.as_str(),
        );
        let level = name
            .strip_prefix("Level ")
            .and_then(|name| name.split_once(": "));
        let level = level.and_then(|(level, name)| Some((level.parse().ok()?, name)));
        features.push(Feature {
            level: level.map(|(level, _)| level),
            name: level.map_or(name, |(_, name)| name).to_owned(),
            target: target.map(|(at, _)| at),
        });
    }
    features.sort_by_key(|feature| (feature.level.unwrap_or(u32::MAX), feature.name.clone()));
    features
}

pub fn related(entry: &Entry, links: &dyn Links) -> Vec<(usize, String)> {
    let rule = entry.fields.get("splat_rule");
    let Some(class) = rule.and_then(|rule| rule["parameters"]["class"].as_str()) else {
        return Vec::new();
    };
    let keys = [
        format!("dnd2024:tables/{class}_progression"),
        format!("dnd2024:rules/{class}_{class}_spell_list"),
    ];
    let found = keys
        .into_iter()
        .filter_map(|key| links.find(&Reference::Key(key)));
    found.collect()
}
