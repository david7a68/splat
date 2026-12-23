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

#[test]
fn editing_a_list_does_not_move_its_comment_to_another_field() {
    let raw = "  food:\n    name: Rations\n    quick:\n    - {label: Buy, add: 1}\n    # Eat at camp\n    - {label: Eat, add: -1}\n    goal: 10\n";
    let value = serde_yaml_ng::from_str::<Value>(raw).unwrap()["food"].clone();
    let piece = Piece {
        value,
        raw: raw.into(),
        place: Place::default(),
    };
    let mut buttons = piece.value["quick"].clone();
    buttons[0]["label"] = "Find".into();
    assert_eq!(
        piece.edit(&[("quick", Some(buttons))]).err().as_deref(),
        Some(UNSAFE)
    );
    let edited = piece.edit(&[("goal", Some(11.into()))]).unwrap();
    assert_eq!(edited.raw, raw.replace("goal: 10", "goal: 11"));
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
    let row = |key| format!(">   {key}:\n>     name: Watch {key}\n");
    let between =
        |comment: &str| format!("{start}> trackers:\n{}{comment}{}{end}", row("a"), row("b"));
    fs::write(&file, between("")).unwrap();
    let a = open("a").unwrap().piece.unwrap();
    write("a", None).unwrap();
    let changed = read().replace(&row("b"), &format!(">   # B resets at dawn\n{}", row("b")));
    fs::write(&file, &changed).unwrap();
    let moved = write("a", Some(&a))
        .err()
        .is_none_or(|e| !e.contains(UNSAFE))
        || read() != changed;
    let mut wrong = Vec::new();
    for between in [">\n", "> \n", ">\n>\n", ">   # Next\n", ">\n>   # Next\n"] {
        let comments = between.contains('#');
        for after in ["", ">\n> day_marks:\n>   feast: {name: Feast, day: 4}\n"] {
            let rows = ["a", "b", "c"].map(row).join(between);
            let note = format!("{start}> trackers:\n{rows}{after}{end}");
            for (first, second) in ["ab", "ba", "ac", "ca", "bc", "cb"].map(|two| two.split_at(1)) {
                for reverse in [true, false] {
                    let case =
                        format!("{between:?}, {after:?}, {first} then {second}, reverse {reverse}");
                    fs::write(&file, &note).unwrap();
                    let mut gone = Vec::new();
                    for key in [first, second] {
                        let before = read();
                        let piece = open(key).unwrap().piece.unwrap();
                        let deleted = write(key, None);
                        if comments && key == "c" {
                            assert!(deleted.unwrap_err().contains(UNSAFE), "{case}");
                            assert_eq!(read(), before, "{case}");
                        } else {
                            deleted.unwrap_or_else(|why| panic!("{case}: {why}"));
                            assert!(open(key).unwrap().piece.is_none(), "{case}");
                            gone.push((key, piece));
                        }
                    }
                    if reverse {
                        gone.reverse();
                    }
                    for (key, piece) in &gone {
                        let before = read();
                        let undo = write(key, Some(piece));
                        if comments && !reverse && gone.len() == 2 && *key == "a" {
                            if undo.err().is_none_or(|e| !e.contains(UNSAFE)) || read() != before {
                                wrong.push(case.clone());
                                break;
                            }
                            continue;
                        }
                        undo.unwrap_or_else(|why| panic!("{case}: {why}"));
                        assert_eq!(open(key).unwrap().piece.unwrap().raw, piece.raw, "{case}");
                    }
                    let lines = |text: &str| {
                        text.lines()
                            .map(str::trim_end)
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    if reverse || gone.len() == 1 {
                        assert_eq!(lines(&read()), lines(&note), "{case}");
                    } else if !comments {
                        assert_eq!(
                            *Entry::parse("Rule.md", &read()).unwrap().fields,
                            *Entry::parse("Rule.md", &note).unwrap().fields,
                            "{case}"
                        );
                    }
                }
            }
        }
    }
    assert!(
        !moved && wrong.is_empty(),
        "moved the new comment: {moved}, misplaced an Undo: {wrong:?}"
    );
}
