//! A player character's inspiration, as the campaign's rules define it.
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

pub const CHOICE: &str = "splat:inspiration";

pub const REROLL_CONTRACT: &str = "dnd2024:glossary_heroic_inspiration";

pub const ADVANTAGE_CONTRACT: &str = "dnd2014:inspiration";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inspiration {
    Reroll,
    Advantage,
}

const D20_TESTS: [&str; 3] = ["attack_roll", "saving_throw", "ability_check"];

fn text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).map(str::trim)
}

fn number(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn flag(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

impl Inspiration {
    pub fn from_rule(rule: &Value) -> Option<Result<Self, String>> {
        let contract = text(rule.get("implementation"))?;
        if contract != REROLL_CONTRACT && contract != ADVANTAGE_CONTRACT {
            return None;
        }
        Some(Self::read(contract, rule.get("parameters")))
    }

    fn read(contract: &str, parameters: Option<&Value>) -> Result<Self, String> {
        let parameters = parameters.ok_or("The inspiration rule has no parameters.")?;
        if text(parameters.get("eligible")).is_some_and(|who| who != "player_character") {
            return Err("Only inspiration for player characters is supported.".into());
        }
        let expend = parameters
            .get("expend")
            .ok_or("The inspiration rule does not say how it is expended.")?;
        let timing = text(expend.get("timing"));
        if contract == REROLL_CONTRACT {
            if timing != Some("immediately_after_rolling_any_die")
                || number(expend.get("reroll_count")) != Some(1)
                || flag(expend.get("must_use_new_result")) != Some(true)
            {
                return Err("Only a reroll of one die, using the new roll, is supported.".into());
            }
            return Ok(Self::Reroll);
        }
        let tests: Vec<&str> = expend["applies_to"]
            .as_sequence()
            .map(|tests| tests.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if timing != Some("when_making_d20_test")
            || text(expend.get("grants")) != Some("advantage")
            || tests.is_empty()
            || tests.iter().any(|test| !D20_TESTS.contains(test))
        {
            return Err(
                "Only advantage on attack rolls, saving throws or ability checks is supported."
                    .into(),
            );
        }
        Ok(Self::Advantage)
    }

    pub fn effect(self) -> &'static str {
        match self {
            Self::Reroll => "reroll one die after the roll",
            Self::Advantage => "advantage on a d20 test",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Entry;

    fn rule(yaml: &str) -> Value {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    #[test]
    fn the_srd_521_rule_rerolls_one_die() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../builtin/dnd2024-definitions/glossary/heroic_inspiration.md"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let entry = Entry::parse("heroic_inspiration.md", &text).unwrap();
        assert_eq!(
            Inspiration::from_rule(&entry.fields["splat_rule"]),
            Some(Ok(Inspiration::Reroll))
        );
    }

    #[test]
    fn an_srd_51_rule_gives_advantage() {
        let srd51 = rule(
            "implementation: dnd2014:inspiration\nparameters:\n  eligible: player_character\n  capacity: 1\n  expend:\n    timing: when_making_d20_test\n    grants: advantage\n    applies_to: [attack_roll, saving_throw, ability_check]\n",
        );
        assert_eq!(
            Inspiration::from_rule(&srd51),
            Some(Ok(Inspiration::Advantage))
        );
    }

    #[test]
    fn other_rules_are_not_inspiration_and_bad_parameters_are_refused() {
        assert_eq!(
            Inspiration::from_rule(&rule("implementation: splat:manual_initiative")),
            None
        );
        for yaml in [
            "implementation: dnd2024:glossary_heroic_inspiration\nparameters: {expend: {timing: immediately_after_rolling_any_die, reroll_count: 2, must_use_new_result: true}}",
            "implementation: dnd2014:inspiration\nparameters: {expend: {timing: when_making_d20_test, grants: bonus_d6, applies_to: [attack_roll]}}",
            "implementation: dnd2014:inspiration\nparameters: {eligible: anyone, expend: {timing: when_making_d20_test, grants: advantage, applies_to: [attack_roll]}}",
            "implementation: dnd2014:inspiration\nparameters: {expend: {timing: at_dawn}}",
            "implementation: dnd2014:inspiration",
        ] {
            assert!(
                matches!(Inspiration::from_rule(&rule(yaml)), Some(Err(_))),
                "{yaml}"
            );
        }
    }
}
