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
                                    Some(old.as_ref().unwrap().edit(key, &[(field, Some(value))])?)
                                }
                            };
                            members.write(key, piece.as_ref())?;
                            Ok(old)
                        };
                        let ok = match perform() {
                            Err(_) => {
                                refused += 1;
                                case == "comments" && read() == original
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
                                case != "comments"
                                    && outside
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

/// Even a comment on another tracker stops every change, including an older Undo.
#[test]
fn comments_leave_the_whole_block_to_the_note() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Rule.md");
    let read = || fs::read_to_string(&file).unwrap();
    let open = |key| {
        Members::read(
            file.clone(),
            read(),
            Entry::parse("Rule.md", &read()).unwrap(),
            key,
        )
        .unwrap()
    };
    let template =
        splat_encounters_ui::encounter_settings::house_rule_note_text(Uuid::nil(), "Rule");
    let (start, body) = template.split_once("> trackers:\n").unwrap();
    let end = &body[body.find("> ```").unwrap()..];
    let rows = [
        "> trackers:",
        ">   food:",
        ">     name: Rations",
        ">     quick:",
        ">     - {label: Buy, add: 1}",
        ">",
        ">     - {label: Eat, add: -1}",
        ">     goal: 10",
        ">   fire: {name: Torches}",
    ];
    let food = "food";
    let original = format!("{start}{}\n{end}", rows.join("\n"));
    fs::write(&file, &original).unwrap();
    let member = open(food).piece.unwrap();
    let mut buttons = member.value["quick"].clone();
    buttons[0]["label"] = "Find".into();
    let edited = member.edit(food, &[("quick", Some(buttons))]).unwrap();
    open(food).write(food, Some(&edited)).unwrap();
    assert_eq!(open(food).piece.unwrap().value, edited.value);
    assert_eq!(
        read(),
        format!(
            "{start}> trackers:\n>   food:\n>     name: Rations\n>     quick:\n>     - label: Find\n>       add: 1\n>     - label: Eat\n>       add: -1\n>     goal: 10\n>   fire: {{name: Torches}}\n{end}"
        )
    );
    open(food).write(food, Some(&member)).unwrap();
    assert_eq!(read(), original);
    let comments = (0..=rows.len()).map(|at| {
        let mut lines = rows.to_vec();
        lines.insert(at, ">   # Eat at camp");
        format!("{start}{}\n{end}", lines.join("\n"))
    });
    for note in comments.chain([
        original.replace("name: Rations", "name: \"Rations\"# Eat at camp"),
        original.replace("Torches}", "Torches}# Burn at night"),
        // This text keeps its last line breaks, also the one that a removed comment leaves.
        original.replace(
            "goal: 10",
            "say: |+\n>       Eat.\n>\n>     # In camp\n>\n>     goal: 10",
        ),
    ]) {
        for (key, replacement) in [
            (food, None),
            (food, Some(&edited)),
            ("fire", None),
            (food, Some(&member)),
        ] {
            fs::write(&file, &note).unwrap();
            let why = open(key).write(key, replacement).unwrap_err();
            assert!(why.contains("Rule.md") && why.contains("comments"), "{why}");
            assert_eq!(read(), note);
        }
        assert!(open("new").insert("new", &member.value).unwrap().is_err());
        assert_eq!(read(), note);
        let gone = note.replace(">   fire: {name: Torches}", ">   ");
        fs::write(&file, &gone).unwrap();
        let fire = Piece::new("fire", mapping([("name", "Torches".into())]), ">   ").unwrap();
        assert!(open("fire").write("fire", Some(&fire)).is_err());
        assert_eq!(read(), gone);
    }
}

#[test]
fn trackers_between_blank_lines_go_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Rule.md");
    let read = || fs::read_to_string(&file).unwrap();
    let parse = |text: &str| Entry::parse("Rule.md", text).unwrap();
    let open = |key| Members::read(file.clone(), read(), parse(&read()), key).unwrap();
    let template =
        splat_encounters_ui::encounter_settings::house_rule_note_text(Uuid::nil(), "Rule");
    let (start, body) = template.split_once("> trackers:\n").unwrap();
    let end = &body[body.find("> ```").unwrap()..];
    for between in ["", ">\n", "> \n", ">\n> \n"] {
        for after in ["", ">\n> day_marks:\n>   feast: {name: Feast, day: 4}\n"] {
            let rows = ["a", "b", "c"]
                .map(|key| format!(">   {key}:\n>     name: Watch {key}\n"))
                .join(between);
            let note = format!("{start}> trackers:\n{rows}{after}{end}");
            for (first, second) in ["ab", "ba", "ac", "ca", "bc", "cb"].map(|two| two.split_at(1)) {
                for reverse in [true, false] {
                    fs::write(&file, &note).unwrap();
                    let mut gone = Vec::new();
                    for key in [first, second] {
                        let members = open(key);
                        members.write(key, None).unwrap();
                        assert!(open(key).piece.is_none());
                        gone.push((key, members.piece.unwrap()));
                    }
                    if reverse {
                        gone.reverse();
                    }
                    for (key, piece) in gone {
                        open(key).write(key, Some(&piece)).unwrap();
                        assert_eq!(open(key).piece.unwrap().raw, piece.raw);
                    }
                    assert_eq!(*parse(&read()).fields, *parse(&note).fields);
                    if reverse || first < second || (first, second) == ("c", "a") {
                        assert_eq!(read(), note, "{first} {second} reverse {reverse}");
                    }
                }
            }
        }
    }
}
