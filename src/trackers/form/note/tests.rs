#![allow(
    clippy::disallowed_methods,
    reason = "the test writes a rule in a temporary folder"
)]
use super::*;
use std::fs;

/// The fixture knows the boundaries independently of the writer. Even a refusal must leave
/// the exact note on disk. A successful change must be reversible through a fresh read.
#[test]
fn one_tracker_and_its_undo_keep_the_rest_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Rule.md");
    let read = || fs::read_to_string(&file).unwrap();
    let parse = |text: &str| Entry::parse("Rule.md", text).unwrap();
    let open = |key| Members::read(file.clone(), read(), parse(&read()), key);
    let template =
        splat_encounters_ui::encounter_settings::house_rule_note_text(Uuid::nil(), "Rule");
    let (start, body) = template.split_once("> trackers:\n").unwrap();
    let end = &body[body.find("> ```").unwrap()..];
    let mut total = 0;
    let mut refused = 0;
    let mut failures = Vec::new();
    for (case, block) in [
        ("plain", "name: Watch\n    start: 2"),
        (
            "comments",
            "name: Watch # title\n    # origin\n    start: 2",
        ),
        ("quoted", "name: 'Watch # one'\n    start: 2"),
        (
            "literal",
            "name: Watch\n    description: |\n      First\n      #second",
        ),
        (
            "alarm",
            "name: Watch\n    marks:\n    - at: 3\n      say: |-\n        Send guards.\n        #alarm",
        ),
        (
            "folded",
            "name: Watch\n    description: >\n      First\n      second",
        ),
        ("unknown", "name: Watch\n    custom: {note: 'keep # me'}"),
        ("flow", "{name: Watch, start: 2}"),
    ] {
        for separate in [false, true] {
            let head = if separate {
                start.replace("path=splat_members ", "path=splat_members/trackers ")
            } else {
                format!("{start}> trackers:\n")
            };
            for (left, right) in [(false, true), (true, true), (true, false), (false, false)] {
                let first = if left { ">   a: {name: First}\n" } else { "" };
                let last = if right { ">   b: {name: Last}\n" } else { "" };
                let before = if case == "comments" {
                    ">   # above\n"
                } else {
                    ""
                };
                let below = if case == "comments" {
                    ">   # below\n"
                } else {
                    ""
                };
                let sep = if case == "flow" { " " } else { "\n>     " };
                let row = format!(">   watch:{sep}{}\n", block.replace('\n', "\n> "));
                for eol in ["\n", "\r\n"] {
                    let lines = |s: String| s.replace('\n', eol);
                    let prefix = lines(format!("{head}{first}{before}"));
                    let suffix = lines(format!("{below}{last}{end}"));
                    let original = format!("{prefix}{}{suffix}", lines(row.clone()));
                    for act in ["create", "edit", "rename", "delete"] {
                        total += 1;
                        fs::write(&file, &original).unwrap();
                        let key = if act == "create" { "fresh" } else { "watch" };
                        let mut expected = (*parse(&original).fields).clone();
                        let group = expected["splat_members"]["trackers"]
                            .as_mapping_mut()
                            .unwrap();
                        let mut perform = || -> Result<_, String> {
                            let members = open(key)?;
                            let old = members.piece.clone();
                            let piece = match act {
                                "create" => {
                                    let value = mapping([("name", "Fresh".into())]);
                                    group.insert(key.into(), value.clone());
                                    Some(members.add(key, value)?)
                                }
                                "delete" => {
                                    group.remove(key);
                                    None
                                }
                                _ => {
                                    let (field, value): (&str, Value) = if act == "edit" {
                                        ("start", 7.into())
                                    } else {
                                        ("name", "Alarm".into())
                                    };
                                    group[key][field] = value.clone();
                                    Some(old.as_ref().unwrap().edit(&[(field, Some(value))])?)
                                }
                            };
                            members.write(key, piece.as_ref())?;
                            Ok(old)
                        };
                        let ok = match perform() {
                            Err(_) => {
                                refused += 1;
                                case != "plain" && read() == original
                            }
                            Ok(old) => {
                                let written = read();
                                let outside = if act == "create" {
                                    written.replacen(
                                        &lines(">   fresh:\n>     name: Fresh\n".into()),
                                        "",
                                        1,
                                    ) == original
                                } else {
                                    written.starts_with(&prefix) && written.ends_with(&suffix)
                                };
                                let undo = open(key).and_then(|m| m.write(key, old.as_ref()));
                                outside
                                    && *parse(&written).fields == expected
                                    && undo.is_ok()
                                    && read() == original
                            }
                        };
                        if !ok {
                            failures.push((case, separate, left, right, eol, act));
                        }
                    }
                }
            }
        }
    }
    eprintln!("{total} cases, {refused} refused");
    assert!(
        failures.is_empty(),
        "{} failures, first: {:?}",
        failures.len(),
        failures.first()
    );
}

/// The DM writes blank lines and comments between trackers. Two go, in each order, and come back.
#[test]
fn trackers_between_blank_lines_and_comments_go_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Rule.md");
    let read = || fs::read_to_string(&file).unwrap();
    let open = |key| Members::read(file.clone(), read(), Entry::parse("Rule.md", &read())?, key);
    let write = |key, piece: Option<&Piece>| open(key).and_then(|note| note.write(key, piece));
    let template =
        splat_encounters_ui::encounter_settings::house_rule_note_text(Uuid::nil(), "Rule");
    let (start, body) = template.split_once("> trackers:\n").unwrap();
    let end = &body[body.find("> ```").unwrap()..];
    for between in [">\n", "> \n", ">\n>\n", ">   # Next\n", ">\n>   # Next\n"] {
        for after in ["", ">\n> day_marks:\n>   feast: {name: Feast, day: 4}\n"] {
            let row = |key| format!(">   {key}:\n>     name: Watch {key}\n");
            let rows = ["a", "b", "c"].map(row).join(between);
            let note = format!("{start}> trackers:\n{rows}{after}{end}");
            for (first, second) in ["ab", "ba", "ac", "ca", "bc", "cb"].map(|two| two.split_at(1)) {
                let case = format!("{between:?}, {after:?}, {first} then {second}");
                fs::write(&file, &note).unwrap();
                let mut gone = Vec::new();
                for key in [first, second] {
                    let before = read();
                    let piece = open(key).unwrap().piece;
                    match write(key, None) {
                        Ok(()) => gone.push((key, piece)),
                        // The comment above the last tracker would be left alone.
                        Err(why) => {
                            assert!(between.contains('#') && read() == before, "{case}: {why}")
                        }
                    }
                }
                assert!(between.contains('#') || gone.len() == 2, "{case}");
                for (key, piece) in gone.iter().rev() {
                    write(key, piece.as_ref()).unwrap_or_else(|why| panic!("{case}: {why}"));
                }
                let lines = |text: &str| {
                    text.lines()
                        .map(str::trim_end)
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                assert_eq!(lines(&read()), lines(&note), "{case}");
            }
        }
    }
}
