use super::{Entry, Value, formats, layout, list_formats, map, patch_fields, stat_blocks};

fn fixture(kind: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/writer");
    std::fs::read_to_string(root.join(format!("{kind}.md"))).unwrap()
}
fn parse(text: &str) -> Entry {
    Entry::parse("Note.md", text).unwrap()
}
fn edit(text: &str, key: &str, change: impl FnOnce(&mut Value)) -> String {
    let mut value = parse(text).fields[key].clone();
    change(&mut value);
    formats::patch_model(text, &[(key, Some(value))]).unwrap()
}

#[test]
fn a_model_edit_replaces_only_the_owned_words() {
    for (kind, key, path, old, new, value) in [
        (
            "creature",
            "splat_stats",
            "max_hp/value",
            "Hit Points | 12",
            "Hit Points | 23",
            23.into(),
        ),
        (
            "creature",
            "splat_stats",
            "speed",
            "Speed |  |",
            "Speed |  22|",
            serde_yaml_ng::from_str("{value: 22, unit: ft}").unwrap(),
        ),
        (
            "spell",
            "splat_spell",
            "level",
            "Level | 1",
            "Level | 4",
            4.into(),
        ),
        (
            "item",
            "splat_item",
            "category",
            "Type | Gear",
            "Type | Tool",
            "tool".into(),
        ),
        (
            "world",
            "splat_world",
            "type",
            "splat_type: npc",
            "splat_type: place",
            "place".into(),
        ),
        (
            "encounter",
            "splat_encounter",
            "roster/0/overrides/max_hp/add",
            "HP +5",
            "HP +9",
            9.into(),
        ),
        (
            "encounter_group",
            "splat_encounter_group",
            "members/0/count",
            "| 1 | [goblin",
            "| 3 | [goblin",
            3.into(),
        ),
    ] {
        let source = fixture(kind).replace(
            "Keep this prose.",
            "Keep this prose. %% Café %%\n\n```yaml\nsplat_type: npc\n```",
        );
        let expected = source.replacen(old, new, 1);
        assert_ne!(source, expected);
        let saved = edit(&source.replace('\n', "\r\n"), key, |mut field| {
            for part in path.split('/') {
                field = match part.parse::<usize>() {
                    Ok(at) => &mut field[at],
                    _ => &mut field[part],
                };
            }
            *field = value;
        });
        assert_eq!(saved, expected, "{kind}");
    }
}

#[test]
fn stat_edits_keep_formulas_custom_rows_aliases_and_other_headings() {
    let original = fixture("creature")
        .replace(
            "| Hit Points | 12 |",
            "| **HP** | 22 (4d8 + 4) |\n| Custom | [[Note|Name]] and \\| pipe |",
        )
        .replace("| Dex |  |  |  |", "| Dex | 15 | +2 | +4 |")
        .replace(
            "## Stat block",
            "### Stat block\n\n| Stat | Value |\n| --- | --- |\n| HP | 999 |\n\n## Stat block",
        );
    for duplicate in ["", "\n| Hit Points | 999 |"] {
        let text = original.replace("4d8 + 4) |", &format!("4d8 + 4) |{duplicate}"));
        let saved = edit(&text, "splat_stats", |s| s["max_hp"]["value"] = 23.into());
        assert_eq!(saved, text.replace("| **HP** | 22", "| **HP** | 23"));
        let mut lines = text.lines();
        let second = lines.position(|line| line == "| Hit Points | 999 |");
        let entry = parse(&text);
        let flagged = entry.flags.first().map(|flag| flag.line - 1);
        assert_eq!(flagged, second, "a second row has a warning");
    }
    let saved = edit(&original, "splat_stats", |s| {
        s["dexterity"]["value"] = 16.into()
    });
    assert_eq!(
        saved,
        original.replace("| Dex | 15 | +2", "| Dex | 16 | +3")
    );
    // The DM's words after a number stay, also where the number changes.
    let words = |initiative: &str, dex: &str| {
        let initiative = format!("| Initiative | {initiative} |\n| Speed |");
        let text = original.replace("| Initiative |  |\n| Speed |", &initiative);
        text.replace("| Dex | 15 | +2 | +4 |", &format!("| Dex | {dex} |"))
    };
    let before = words(
        "+0\t(10) Advantage in the forest",
        "15 | +3 with the ring | +4 (cloak)",
    );
    let saved = edit(&before, "splat_stats", |s| {
        s["initiative"]["value"] = 3.into();
        s["dexterity"]["value"] = 18.into();
    });
    let after = words(
        "+3 (13) Advantage in the forest",
        "18 | +4 with the ring | +4 (cloak)",
    );
    assert_eq!(saved, after);
    let text = words(
        "+0 (10) with advantage",
        "15 | +3 with the ring | +4 (cloak)",
    );
    let saved = edit(&text, "splat_stats", |s| s["max_hp"]["value"] = 23.into());
    assert_eq!(saved, text.replace("| **HP** | 22", "| **HP** | 23"));
    // So do the words of a cell that Splat cannot read, or the note stays as it is.
    let cells = |initiative: &str, hp: &str, challenge: &str| {
        words(initiative, "15 | +2 | +4")
            .replace("| **HP** | 22 (4d8 + 4) |", &format!("| **HP** | {hp} |"))
            .replace("| Challenge |  |", &format!("| Challenge | {challenge} |"))
    };
    let new = "6 (XP 2300; PB +3)";
    for (before, after) in [
        (
            cells("+2, with advantage", "22, (4d8 + 4)", "1/2, see below"),
            Some(cells(
                "+3 (13) with advantage",
                "23 (4d8 + 4)",
                "6 see below (XP 2300; PB +3)",
            )),
        ),
        (
            cells("==+2== at night", "about 22", "Ask Sam"),
            Some(cells(
                "+3 (13) ==+2== at night",
                "23 about 22",
                "6 Ask Sam (XP 2300; PB +3)",
            )),
        ),
        (
            cells("+2 [^1]", "**10** [^1]", "1/4(XP 50; PB +2)"),
            Some(cells("+3 (13) [^1]", "23 **10** [^1]", new)),
        ),
        (
            cells("= {x: 2} # ring", "= {x: {y: 2}} # from {ring}", "2-3"),
            Some(cells(
                "+3 (13) # ring",
                "23 # from {ring}",
                "6 2-3 (XP 2300; PB +3)",
            )),
        ),
        (
            cells("—", "= {x: 1, x: 2}", "—"),
            Some(cells("+3 (13)", "23", new)),
        ),
        (cells("+2", "22/30", "—"), None),
    ] {
        let entry = parse(&before);
        let [mut stats, mut creature] =
            ["splat_stats", "splat_creature"].map(|key| match &entry.fields[key] {
                Value::Mapping(fields) => fields.clone(),
                _ => unreachable!(),
            });
        for (key, n) in [("initiative", 3), ("max_hp", 23)] {
            stats.insert(
                key.into(),
                serde_yaml_ng::from_str(&format!("value: {n}")).unwrap(),
            );
        }
        creature.insert("cr_text".into(), "6".into());
        let changes = [("splat_stats", stats), ("splat_creature", creature)];
        let changes = changes.map(|(key, fields)| (key, Some(fields.into())));
        assert_eq!(formats::patch_model(&before, &changes).ok(), after);
    }
    // In every shape of a cell the words stay, or the edit is refused and the note stays.
    let rows = [
        ("Armor Class", "armor_class"),
        ("Hit Points", "max_hp"),
        ("Initiative", "initiative"),
        ("Challenge", "cr_text"),
    ];
    let numbers = [
        "12",
        "+2",
        "**12**",
        "==12==",
        "= {x: 2}",
        "—",
        "",
        "1/4",
        "1/4 (XP 50; PB +2)",
        "about",
    ];
    let words = [
        "[^1]",
        "# ring",
        "(ring)",
        "[[XP ring]]",
        "%% ring %%",
        "(ring, or 9 at night)",
        "/30",
    ];
    let mut refused = 0;
    for (label, key) in rows {
        for number in numbers {
            for (between, words) in ["", " ", ", "]
                .into_iter()
                .flat_map(|b| words.map(|w| (b, w)))
            {
                let cell = format!("{number}{between}{words}");
                let row = format!("| {label} | {cell} |");
                let lines = fixture("creature");
                let lines = lines.lines().map(|line| match line {
                    _ if line.starts_with(&format!("| {label} |")) => row.clone(),
                    _ => line.to_owned(),
                });
                let text = lines.collect::<Vec<_>>().join("\n");
                assert!(text.contains(&row), "{label}");
                let entry = parse(&text);
                let (root, value) = match key {
                    "cr_text" => ("splat_creature", "6".into()),
                    _ => (
                        "splat_stats",
                        serde_yaml_ng::from_str("{value: 17}").unwrap(),
                    ),
                };
                let mut fields = entry.fields[root].clone();
                fields[key] = value;
                let Ok(saved) = formats::patch_model(&text, &[(root, Some(fields))]) else {
                    refused += 1;
                    continue;
                };
                let new = saved
                    .lines()
                    .find(|line| line.starts_with(&format!("| {label} |")));
                let new = new.unwrap();
                let kept = new.contains(words.trim_matches(['(', ')']));
                assert!(kept, "{row} became {new}");
                assert_eq!(number.contains("about"), new.contains("about"), "{new}");
            }
        }
    }
    assert!(refused <= 112, "{refused} edits are refused");
    for unsafe_value in [
        "22 | extra\n| HP | 999",
        "trailing\\",
        "[[unclosed",
        "`open",
    ] {
        assert!(layout::replacement(unsafe_value).is_err());
    }
    assert_eq!(
        layout::replacement("left | right").unwrap(),
        "left \\| right"
    );
}

#[test]
fn bad_values_are_flagged_where_they_were_written() {
    for (kind, from, to) in [
        ("creature", "Hit Points | 12", "Hit Points | many"),
        ("creature", "Hit Points | 12", "Hit Points | = {x: 1, x: 2}"),
        (
            "creature",
            "Challenge |  |",
            "Challenge | 3 (XP 200; PB +2) |",
        ),
        (
            "creature",
            "Challenge |  |",
            "Challenge | 5 (XP 1800; PB +2) |",
        ),
        ("spell", "Level | 1", "Level | 12"),
        ("item", "Rarity |  ", "Rarity | peculiar "),
        ("encounter", "HP +5", "HP many"),
        ("world", "splat_type: npc", "splat_type: 22"),
    ] {
        let text = fixture(kind).replace(from, to);
        let line = text.lines().position(|s| s.contains(to)).unwrap() + 1;
        let entry = parse(&text);
        assert!(
            entry.flags.iter().any(|f| f.line == line),
            "{kind}: {:?}",
            entry.flags
        );
    }
    // A Description heading in the DM's personal notes is not the spell's, whatever the state of
    // the checksum line.
    for checksum in [
        "<!-- splat-generated-sha256:0 -->\n",
        "<!- damaged -->\n",
        "",
    ] {
        let personal = "## Personal notes\n\n## Description\n\nMine.\n";
        let text = fixture("spell").replace("## Description\n\nKeep this prose.\n", "");
        let entry = parse(&format!("{text}\n{checksum}\n{personal}"));
        let missing = |flag: &layout::Flag| flag.message.contains("Add a Description heading");
        let told = entry.flags.iter().any(missing);
        assert!(told, "{checksum:?}: {:?}", entry.flags);
        assert_eq!(entry.spell().unwrap().description, "", "{checksum:?}");
    }
    let text = fixture("creature").replace("Challenge |  |", "Challenge | 5 |");
    assert_eq!(
        parse(&text).fields["splat_creature"]["cr_text"],
        "5 (XP 1800; PB +3)"
    );
    for (key, folder) in [
        ("splat_run_storage", "splat_run_folder"),
        ("splat_session_storage", "splat_session_folder"),
        ("splat_run_folder", "splat_run_folder"),
        ("splat_session_folder", "splat_session_folder"),
        ("splat_encounter_folder", "splat_encounter_folder"),
        ("splat_group_folder", "splat_group_folder"),
    ] {
        let row = if key == folder {
            format!("  {key}: Games")
        } else {
            format!("  {key}:\n    directory: Games")
        };
        let plain = format!("memo: |\n{row}\n{folder}: Home\n# {key}: Example\n");
        let text = fixture("campaign").replacen("---\n", &format!("---\n{plain}"), 1);
        let text = format!("{text}\n{row}\n");
        assert!(parse(&text).flags.is_empty());
        let check = |properties: &str, line| {
            let nested = text.replacen(&format!("memo: |\n{row}"), properties, 1);
            let entry = parse(&nested);
            assert_eq!(entry.fields[folder], "Home");
            let [flag] = entry.flags.as_slice() else {
                panic!("name the misplaced {key} on line {line}: {:?}", entry.flags);
            };
            assert_eq!(flag.line, line, "{properties}");
            assert!(flag.message.contains(key) && flag.message.contains(folder));
            nested
        };
        let nested = check(&format!("memo:\n{row}"), 3);
        check(
            &format!("splat_in_play:\n- id: 00000000-0000-0000-0000-000000000002\n{row}"),
            4,
        );
        check(&format!("memo:\n  earlier:\n    title: Winter\n{row}"), 5);
        check(
            &format!("memo:\n  - |\n    {key}: Example\n  - '{key}: Example'\n  - '{key}': Games"),
            6,
        );
        check(
            &format!("memo: [{{title: Winter}}, {{title: Spring, {key}: Games}}]"),
            2,
        );
        if key == folder {
            let payload = text.replacen("memo: |", "splat_payload:", 1);
            let direct = payload.replacen(&format!("{folder}: Home\n"), "", 1);
            let entry = parse(&direct);
            assert_eq!(entry.fields[folder], "Games");
            assert!(entry.flags.is_empty(), "read {folder}: {:?}", entry.flags);

            let direct = direct.replacen("Games", "Games # location\n  extra: pad", 1);
            let saved = edit(&direct, folder, |v| *v = "Quay".into());
            assert_eq!(saved, direct.replacen("Games", "Quay", 1), "{folder}");
            assert!(parse(&saved).flags.is_empty());
            let change = [
                ("splat_name", Some("Haven".into())),
                (folder, Some("Quay".into())),
            ];
            let batch = formats::patch_model(&direct, &change).unwrap();
            assert_eq!(batch, saved.replacen("Fixture", "Haven", 1));
            assert_eq!(formats::patch_model(&batch, &change).unwrap(), batch);

            let bare = payload.replacen(&format!("{folder}: Home\n"), "", 1);
            let cleared = formats::patch_model(&bare, &[(folder, None)]).unwrap();
            assert!(!parse(&cleared).fields.contains_key(folder));
            assert!(cleared.contains("Keep this prose."));

            let fenced = format!(
                "{}\n<!-- splat:yaml path=splat_payload -->\n\n```yaml\n{folder}: Games # location\nextra: pad\n```\n",
                fixture("campaign")
            );
            let saved = edit(&fenced, folder, |v| *v = "Quay".into());
            assert_eq!(saved, fenced.replacen("Games", "Quay", 1));
            assert!(parse(&saved).flags.is_empty());

            let duplicate = parse(&payload);
            assert_eq!(duplicate.fields[folder], "Home");
            let [flag] = duplicate.flags.as_slice() else {
                panic!("only the duplicate warning: {:?}", duplicate.flags);
            };
            assert!(flag.message.contains("Duplicate payload field") && flag.message.contains(key));
            assert_eq!(flag.line, 3, "{folder}");
            let saved = edit(&payload, folder, |v| *v = "Quay".into());
            assert_eq!(saved, payload.replacen("Home", "Quay", 1));
            let why = formats::patch_model(&payload, &[(folder, None)]).unwrap_err();
            assert!(why.contains(folder) && why.contains("twice"), "{why}");
            let fenced = fenced.replacen("---\n", &format!("---\n{folder}: Home\n"), 1);
            let line = fenced
                .lines()
                .position(|line| line.ends_with("# location"))
                .unwrap();
            let entry = parse(&fenced);
            assert_eq!(entry.fields[folder], "Home");
            assert_eq!(entry.flags[0].line, line + 1);
            let saved = edit(&fenced, folder, |v| *v = "Quay".into());
            assert_eq!(saved, fenced.replacen("Home", "Quay", 1));
            check(&format!("splat_payload:\n  memo:\n  {row}"), 4);
            check(&format!("memo:\n  splat_payload:\n  {row}"), 4);
        } else {
            check(&format!("splat_payload:\n{row}"), 3);
            let old = check(&format!("{key}: Games"), 2);
            let report = super::validate(&[parse(&old)]);
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|w| w.message.contains(&format!("Unknown field {key}")))
            );
        }
        let report = super::validate(&[parse(&text)]);
        assert!(
            report.warnings.iter().all(|w| !w.message.contains(folder)),
            "{:?}",
            report.warnings
        );
        let rename = [("splat_name", Some("Changed".into()))];
        let after = formats::patch_model(&nested, &rename).unwrap();
        assert_eq!(
            after,
            nested.replace("splat_name: Fixture", "splat_name: Changed")
        );
    }
    let other = fixture("campaign").replacen("---\n", "---\nsplat_odd_folder: Games\n", 1);
    let report = super::validate(&[parse(&other)]);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.message.contains("splat_odd_folder"))
    );
    for key in [
        "splat_weigh_for_characters",
        "splat_weigh_for_level",
        "splat_dndbeyond_campaign_id",
        "splat_dndbeyond_campaign_name",
    ] {
        let root = fixture("campaign").replacen("---\n", &format!("---\n{key}: 4\n"), 1);
        let row = format!("'{key}': 2 # duplicate");
        let front = format!("splat_payload:\n  memo: |\n    {key}: 1\n  {row}\n");
        let marked = format!(
            "{root}\n> <!-- splat:yaml path=splat_payload -->\n>\n> ```yaml\n> other: {{{key}: 1}}\n> {row}\n> ```\n"
        );
        for text in [root.replacen("---\n", &format!("---\n{front}"), 1), marked] {
            let entry = parse(&text);
            assert_eq!(entry.fields[key], 4);
            let [flag] = entry.flags.as_slice() else {
                panic!("expected one warning for {key}: {:?}", entry.flags);
            };
            assert!(flag.message.contains("Duplicate payload field") && flag.message.contains(key));
            assert_eq!(
                flag.line,
                text.lines().position(|l| l.ends_with(&row)).unwrap() + 1
            );
            let saved = edit(&text, key, |v| *v = 6.into());
            assert_eq!(
                saved,
                text.replace(&format!("{key}: 4"), &format!("{key}: 6"))
            );
            assert!(formats::patch_model(&text, &[(key, None)]).is_err());
            let why = formats::patch_model(&saved, &[(key, None)]).unwrap_err();
            assert!(why.contains(key) && why.contains("twice"), "{why}");
        }
    }
}

#[test]
fn campaign_settings_stay_in_the_payload_that_supplied_them() {
    let root = fixture("campaign");
    let validate = |rows: &str| {
        let text = root.replacen("---\n", &format!("---\n{rows}"), 1);
        let report = super::validate(&[parse(&text)]);
        assert!(report.errors.is_empty(), "{report:?}");
        report.warnings
    };
    assert!(validate("").is_empty());
    for (part, other, most) in [("characters", "level", 10), ("level", "characters", 20)] {
        let key = format!("splat_weigh_for_{part}");
        let base = format!("splat_weigh_for_{other}: 1\n");
        let with = |value: &str| format!("{base}splat_payload:\n  {key}: {value}\n");
        assert!(validate(&with(&most.to_string())).is_empty());
        let over = (most + 1).to_string();
        for value in ["", "0", &over, "four", "2.5", "null"] {
            let (rows, problem) = if value.is_empty() {
                (base.clone(), "missing")
            } else {
                (with(value), "invalid")
            };
            let warnings = validate(&rows);
            let [warning] = warnings.as_slice() else {
                panic!("expected one warning for {rows:?}, got {warnings:?}");
            };
            assert_eq!(warning.path, "Note.md");
            assert!(
                warning.message.contains(&format!("“{key}” is {problem}")),
                "{warning:?}"
            );
            assert!(
                warning.message.contains(&format!("1 to {most}")),
                "{warning:?}"
            );
        }
    }
    let party = "splat_weigh_for_characters: 4\nsplat_weigh_for_level: 3\n";
    let data = format!("{party}memo: 'Friday' # the guests\n");
    let indented = data.lines().map(|l| format!("  {l}\n")).collect::<String>();
    let front = root.replacen("---\n", &format!("---\nsplat_payload:\n{indented}"), 1);
    let marked = format!("{root}\n<!-- splat:yaml path=splat_payload -->\n\n```yaml\n{data}```\n");
    for text in [front, marked]
        .into_iter()
        .flat_map(|text| [text.replace(" # the guests", ""), text])
    {
        let changes = [
            ("splat_weigh_for_characters", Some(5.into())),
            ("splat_weigh_for_level", Some(6.into())),
        ];
        let saved = formats::patch_model(&text, &changes).unwrap();
        let expected = text
            .replace("characters: 4", "characters: 5")
            .replace("level: 3", "level: 6");
        assert_eq!(saved, expected);
        let report = super::validate(&[parse(&saved)]);
        assert!(
            report
                .warnings
                .iter()
                .all(|w| !w.message.contains("splat_weigh_for")),
            "{report:?}"
        );
        let remove = changes.map(|(key, _)| (key, None));
        let cleared = formats::patch_model(&saved, &remove).unwrap();
        let kept: String = text
            .split_inclusive('\n')
            .filter(|l| !l.contains("splat_weigh_for"))
            .collect();
        assert_eq!(cleared, kept);
        let comment = text.replace("level: 3", "level: 3 # until spring");
        let why = formats::patch_model(&comment, &remove).unwrap_err();
        assert!(why.contains("# until spring"), "{why}");
        // Removing both top-level copies would reveal both old values in the payload.
        let both = saved.replacen("---\n", &format!("---\n{party}"), 1);
        let why = formats::patch_model(&both, &remove).unwrap_err();
        for (key, _) in remove {
            assert!(why.contains(key) && why.contains("twice"), "{why}");
        }
    }
}

#[test]
fn roster_machine_comments_do_not_take_the_note() {
    let original = fixture("encounter");
    let changed = edit(&original, "splat_encounter", |model| {
        model["roster"][0]["controller"]["role"] = "player".into();
    });
    assert_eq!(
        changed,
        original.replace("| enemies |", "| enemies (player) |")
    );
    // A signed adjustment still adds. A fixed negative bonus needs its own spelling.
    let minus = original.replace("HP +5", "Initiative -1");
    let read = |text| {
        parse(text).fields["splat_encounter"]["roster"][0]["overrides"]["initiative_bonus"].clone()
    };
    assert_eq!(read(&minus)["add"].as_i64(), Some(-1));
    let fixed = edit(&minus, "splat_encounter", |model| {
        model["roster"][0]["overrides"]["initiative_bonus"] =
            serde_yaml_ng::from_str("{set: -1}").unwrap();
    });
    assert_eq!(read(&fixed)["set"].as_i64(), Some(-1));
    assert_eq!(fixed, minus.replace("Initiative -1", "Initiative =-1"));
    for note in [
        "%% splat slot=actor_one %% Watch the door",
        "Watch %% splat slot=actor_one %% the door",
        "Watch the door %% splat slot=actor_one %%",
    ] {
        let text = fixture("encounter").replace("%% splat slot=actor_one %%", note);
        let entry = parse(&text);
        let slot = &entry.fields["splat_encounter"]["roster"][0];
        assert_eq!(slot["overrides"]["note"], "Watch the door");
        assert_eq!(slot["key"], "actor_one");
    }

    let id = "963efc70-78b0-4086-a5eb-da2898cc3b85";
    let group = fixture("encounter_group");
    let key = "splat_encounter_group";
    for note in [
        format!("Watch %% splat npc={id} %% the door"),
        format!("%% splat npc={id} %% Watch the door"),
        format!("Watch the door %% splat npc={id} %%"),
    ] {
        let text = group.replace("|  |  |  |", &format!("| Rook |  | {note} |"));
        let entry = parse(&text);
        let member = &entry.fields[key]["members"][0];
        assert_eq!(member["overrides"]["note"], "Watch the door");
        assert_eq!(member["npc_id"], id);
        let changed = edit(&text, key, |value| {
            value["members"][0]["overrides"]["name"] = "Raven".into();
        });
        assert_eq!(changed, text.replace("Rook", "Raven"));
        let broken = parse(&text.replace(id, "mistyped"));
        assert_eq!(broken.flags[0].cause(), Some("Invalid NPC id"));
    }
}

#[test]
fn a_group_can_grow_and_shrink_without_a_final_newline() {
    let text = fixture("encounter_group");
    let key = "splat_encounter_group";
    let added = edit(text.trim_end(), key, |group| {
        let mut member = group["members"][0].clone();
        member["count"] = 3.into();
        group["members"].as_sequence_mut().unwrap().push(member);
    });
    let removed = edit(&added, key, |group| {
        group["members"].as_sequence_mut().unwrap().remove(0);
    });
    assert_eq!(
        removed.trim_end(),
        text.replace("| 1 |", "| 3 |").trim_end()
    );
}

#[test]
fn a_rule_changes_only_its_own_line() {
    let id = "00000000-0000-0000-0000-000000000002";
    let other = "00000000-0000-0000-0000-000000000003";
    let slot = "dnd2024:rules/combat_initiative";
    let text = format!(
        "{}| Combat initiative | Campaign initiative %% splat rule={slot} id={id} %% |\n",
        fixture("campaign")
    );
    assert_eq!(
        edit(&text, "splat_rule_choices", |rules| rules[slot]["id"] =
            other.into()),
        text.replace(&format!("id={id}"), &format!("id={other}"))
    );
    let choice = parse(&text).fields["splat_rule_choices"].clone();
    let campaign = fixture("campaign");
    let saved = formats::patch_model(
        campaign.trim_end(),
        &[("splat_rule_choices", Some(choice.clone()))],
    )
    .expect("the first choice starts below the separator");
    assert!(saved.starts_with(&format!("{campaign}| ")), "{saved}");
    assert_eq!(parse(&saved).fields["splat_rule_choices"], choice);
}

#[test]
fn an_act_on_a_package_changes_only_its_task_and_its_undo_wants_the_words_it_left() {
    use list_formats::{Take, swap_package_row, take_package, two_tasks};
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let entry = |n: u128, name: &str, kind: &str| {
        let mut entry = parse(&fixture("creature"));
        (entry.id, entry.name, entry.path) = (id(n), name.into(), format!("{name}.md"));
        (entry.kind, entry.key) = (kind.into(), None);
        entry
    };
    let entries = [
        entry(1, "Marches", "package"),
        entry(2, "Ash", "creature"),
        entry(3, "Wolf", "creature"),
    ];
    let entries = formats::Readable::new(&entries);
    let names = super::package_names::PackageNames {
        known: entries.clone(),
        ..Default::default()
    };
    let task = format!("Marches ^{}", id(1));
    let (ash, wolf) = (id(2), id(3));
    let new = |name: &str, id| format!("[[{name}|{name}]] %% splat id={id} %%");
    let (new_ash, new_wolf) = (new("Ash", ash), new("Wolf", wolf));
    let own = |_| true;
    let (one, other, both) = ([ash], [wolf], [ash, wolf]);
    let only = |entries| Take::Only { entries, own: &own };
    let ticked = |words: &str| format!("- [x] {task}\n  - Only: {words}\n");
    let clear = |words: &str| format!("- [ ] {task}\n  - Only: {words}\n");
    let whole = format!("- [x] {task}\n");
    let note = "  %% Mine %%\n";
    let rows = [
        // A new task, and an act that has nothing to do.
        ("".into(), Take::All, whole.clone()),
        ("".into(), only(&one), ticked(&new_ash)),
        ("".into(), Take::Nothing, "".into()),
        // The label, the ID, the links and the lines of the DM stay.
        (
            format!("* [x] My rules ^{}\n", id(1)),
            Take::Nothing,
            format!("* [ ] My rules ^{}\n", id(1)),
        ),
        (
            "- [ ] [[Marches]]\n".into(),
            Take::All,
            "- [x] [[Marches]]\n".into(),
        ),
        (
            ticked("[[Ash|the ash]],[[Gone]]"),
            only(&both),
            ticked(&format!("[[Ash|the ash]], [[Gone]], {new_wolf}")),
        ),
        (
            ticked("[[Ash|the ash]],[[Gone]]"),
            only(&one),
            ticked("[[Ash|the ash]],[[Gone]]"),
        ),
        (
            ticked("[[Ash]], [[Wolf]]"),
            only(&other),
            ticked("[[Wolf]]"),
        ),
        (ticked("[[Wolf]]"), only(&[]), clear("[[Wolf]]")),
        (
            clear("[[Ash]], [[Wolf|dog]]"),
            Take::Also(wolf),
            ticked("[[Wolf|dog]]"),
        ),
        (
            ticked("[[Ash]]"),
            Take::Also(wolf),
            ticked(&format!("[[Ash]], {new_wolf}")),
        ),
        (whole.clone(), Take::Also(wolf), whole.clone()),
        (
            format!("- [x] {task}\n{note}  - Only: [[Ash]]\n"),
            Take::All,
            format!("- [x] {task}\n{note}"),
        ),
    ];
    let package = (Some(id(1)), "Marches");
    let swap = |now: &str, row: [&String; 2]| {
        swap_package_row(now, package, row.map(String::as_str), &names).unwrap()
    };
    let campaign = |row: &str, more: &str| {
        let text = fixture("campaign");
        text.replace("## Packages\n\n", &format!("## Packages\n\n{row}{more}"))
    };
    for (row, take, wanted) in &rows {
        let text = campaign(row, "");
        let taken = take_package(&text, package, *take, &entries, &names).unwrap();
        let [before, after] = &taken.row;
        assert!(taken.text.contains(wanted.as_str()), "{}", taken.text);
        if !row.is_empty() {
            assert_eq!(taken.text, campaign(wanted, ""));
            assert_eq!((before, after), (row, wanted));
        }
        if before == after {
            continue;
        }
        // Another line of the file can change. The line of the package cannot.
        let now = taken.text.clone() + "\nWe meet on Sunday.\n";
        let undone = swap(&now, [after, before]).unwrap();
        assert_eq!(undone, text.clone() + "\nWe meet on Sunday.\n");
        assert!(swap(&undone, [before, after]).unwrap().contains(after));
        let outside = [
            now.replace(&task, &format!("{task} "))
                .replace("My rules", "Our rules"),
            now.replace(after, &format!("{after}  - Only: [[Ash|mine]]\n")),
        ];
        for outside in outside
            .iter()
            .filter(|text| **text != now && !after.is_empty())
        {
            assert_eq!(swap(outside, [after, before]), None, "{outside}");
        }
    }
    // The page reads no choice in a name beside the line with the ID, and an act changes only that line.
    let named = "- [ ] [[Marches]]\n";
    let off = format!("- [ ] {task}\n");
    let acts = [
        (whole.clone(), Take::Nothing, off.clone()),
        (
            ticked("[[Ash]]"),
            Take::Also(wolf),
            ticked(&format!("[[Ash]], {new_wolf}")),
        ),
        (
            ticked("[[Ash]], [[Wolf]]"),
            only(&other),
            ticked("[[Wolf]]"),
        ),
    ];
    let orders = |row: &str| [campaign(row, named), campaign(named, row)];
    for (row, take, wanted) in &acts {
        for (beside, changed) in orders(row).into_iter().zip(orders(wanted)) {
            let taken = take_package(&beside, package, *take, &entries, &names).unwrap();
            assert_eq!(taken.text, changed);
            assert_eq!(swap(&taken.text, [wanted, row]), Some(beside));
        }
    }
    // Two lines with the ID, or two with the name, are for the DM to sort out.
    for (first, second) in [(&*whole, &*off), ("- [x] Marches\n", named)] {
        let two = campaign(first, second);
        let error = take_package(&two, package, Take::Nothing, &entries, &names).err();
        assert_eq!(error, Some(two_tasks("Marches")), "{first}{second}");
        let undo = swap_package_row(&two, package, [first, ""], &names).err();
        assert_eq!(undo, Some(two_tasks("Marches")), "{first}{second}");
    }

    // A new task has its own line, also with a heading directly below the last one.
    let head = "# Mine\n\n## Packages\n\n- [x] Other ^00000000-0000-0000-0000-000000000009\n";
    for rest in ["## Rule choices\n", "\n## Rule choices\n", ""] {
        let text = format!("{head}{rest}");
        let taken = take_package(&text, package, Take::All, &entries, &names).unwrap();
        assert_eq!(taken.text, format!("{head}{whole}{rest}"));
        assert_eq!(swap(&taken.text, [&whole, &String::new()]), Some(text));
    }
}

#[test]
fn visible_links_win_and_ambiguous_links_fail() {
    let mut goblin = parse(&fixture("creature"));
    goblin.path = "Goblin.md".into();
    goblin.name = "Goblin".into();
    let mut other = goblin.clone();
    other.id = uuid::Uuid::new_v4();
    let both = formats::Readable::new([&goblin, &other]);
    assert!(both.resolve("[[Goblin]]", |_| true).is_err());
    let text = fixture("encounter").replace(
        "[goblin warrior](splat:dnd2024:creatures/goblin_warrior)",
        &format!("[[Goblin]] %% splat id={} %%", other.id),
    );
    let mut entry = parse(&text);
    list_formats::resolve(&mut entry, &formats::Readable::new([&goblin]), &text);
    assert_eq!(
        entry.fields["splat_encounter"]["roster"][0]["creature"]["id"],
        goblin.id.to_string()
    );

    // Package choices carry the key alone. An old draft must not put a former
    // label back when the DM has changed it outside Splat.
    let text = fixture("campaign").replace(
        "## Packages",
        "## Packages\n\n- [x] Book\n  - Only: [The spy](splat:dnd2024:creatures/goblin_warrior)",
    );
    let campaign = parse(&text);
    let item = &campaign.fields["splat_packages"][0]["selection"]["entries"][0];
    assert_eq!(item["key"], "dnd2024:creatures/goblin_warrior");
    assert!(item.get("link").is_none(), "{item:?}");

    // Two rows can link to the same creature under different names.
    let sample = "[goblin warrior](splat:dnd2024:creatures/goblin_warrior)";
    let key = "book:creatures/warden";
    for (kind, field) in [
        ("encounter", "splat_encounter"),
        ("encounter_group", "splat_encounter_group"),
    ] {
        let bar = "\\|";
        let note = |first: Option<&str>, last: &str| {
            let text = fixture(kind);
            let line = text.lines().find(|line| line.contains(sample)).unwrap();
            let mut rows = line.replace(sample, last);
            if let Some(first) = first {
                let row = line
                    .replace(sample, first)
                    .replace("actor_one", "actor_first");
                rows = format!("{row}\n{rows}");
            }
            text.replace(line, &rows)
        };
        let remove_first = |text: &str| {
            edit(text, field, |value| {
                let rows = match kind {
                    "encounter" => &mut value["roster"],
                    _ => &mut value["members"],
                };
                rows.as_sequence_mut().unwrap().remove(0);
            })
        };
        let named = format!("[The doorman](splat:{key})");
        let another = format!("[First](splat:{key})");
        assert_eq!(
            remove_first(&note(Some(&another), &named)),
            note(None, &named)
        );
        let write = |text: &str, entry: &Entry| {
            list_formats::write_resolved(text, &formats::Readable::new([entry])).unwrap()
        };
        let id = format!(" %% splat id={} %%", goblin.id);
        let mut warden = goblin.clone();
        warden.name = "Frost Warden".into();
        warden.key = Some(key.into());
        let wiki = note(None, &format!("[[Frost Warden{bar}The doorman]]"));
        let alias = note(None, &format!("[[Frost Warden{bar}warden]]"));
        let lower = note(None, &format!("[frost warden](splat:{key})"));
        assert_eq!(
            write(&lower, &warden),
            note(None, &format!("[Frost Warden](splat:{key})"))
        );
        let saved = write(&alias, &warden);
        assert_eq!(saved, note(None, &format!("[warden](splat:{key}){id}")));
        assert_eq!(write(&saved, &warden), saved);
        assert_eq!(write(&wiki, &warden), note(None, &format!("{named}{id}")));
        // The group editor resolves the link before it edits the member.
        if kind == "encounter_group" {
            let mut group = parse(&wiki);
            list_formats::resolve(&mut group, &formats::Readable::new([&warden]), &wiki);
            let updated =
                formats::patch_model(&wiki, &[(field, Some(group.fields[field].clone()))]).unwrap();
            assert_eq!(write(&updated, &warden), note(None, &named));
        }
        for (stem, name, alias, custom) in [
            ("Guard", "Guard", None, None),
            ("Guard", "Guard", Some("Guard"), None),
            ("Guard- East", "Guard: East", Some("Guard: East"), None),
            ("Guard", "Guard", Some("The doorman"), Some("The doorman")),
        ] {
            let path = format!("Old/{stem}");
            let suffix = alias.map_or(String::new(), |name| format!("{bar}{name}"));
            let old = format!("[[{path}{suffix}]]{id}");
            let first = format!("[[{path}{bar}First]]{id}");
            for (to, title, package) in [
                (path.as_str(), name, false),
                ("New/Guard", name, false),
                (path.as_str(), "Captain", false),
                ("Frost Warden", "Frost Warden", true),
            ] {
                let mut target = goblin.clone();
                target.path = format!("{to}.md");
                target.name = title.into();
                target.key = package.then(|| key.into());
                let label = custom.unwrap_or(title);
                let new = if package {
                    format!("[{label}](splat:{key}){id}")
                } else {
                    format!("[[{to}{bar}{label}]]{id}")
                };
                for text in [note(None, &old), remove_first(&note(Some(&first), &old))] {
                    let written = write(&text, &target);
                    assert_eq!(written, note(None, &new), "{kind} {old} to {to}");
                    assert_eq!(write(&written, &target), written);
                }
            }
        }
    }
}
#[test]
fn fmt_f1_flat_scalar_edit_preserves_position_comment_and_all_noise() {
    let suffix = "\ntags:\n- dnd\n# after\ndescription: |\n  Last line\n---\n\n# Rook\n\n%% keep %%\nCafé prose.  \n\n\
                  ```yaml\nsplat_status: alive\n```\n";
    for newline in ["\n", "\r\n"] {
        for mark in ["", "\u{feff}"] {
            for (key, comment) in [
                ("splat_status: ", " # keep"),
                ("'splat_status':  ", "   # keep"),
            ] {
                let prefix = format!(
                    "{mark}---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\n\
                     splat_kind: world\nsplat_name: Rook\n# before\nsplat_world: {{type: npc}}\n{key}"
                );
                let note_with = |status| format!("{prefix}{status}{comment}{suffix}");
                let mut edited = note_with("alive").replace('\n', newline);
                for status in ["dead", "missing", "here", "away", "alive"] {
                    edited =
                        patch_fields(&edited, &[("splat_status", Some(status.into()))]).unwrap();
                    assert_eq!(edited, note_with(status), "{newline:?}, {mark:?}, {key:?}");
                }
            }
        }
    }
}

#[test]
fn a_data_edit_ends_at_the_closing_line_that_the_parser_found() {
    let slots = "splat_encounter:\n  slots: {actor_one: {initial: {temp_hp: 4}}}";
    let payload = "splat_initial:\n  temp_hp: 4";
    for (place, data, line) in [
        (
            "encounter splat_list_data splat_encounter/limits/turns",
            slots,
            "    turns: 9",
        ),
        (
            "creature splat_initial splat_initial/temp_hp",
            "temp_hp: 4",
            "temp_hp: 9",
        ),
        (
            "creature splat_payload splat_initial/temp_hp",
            payload,
            "  temp_hp: 9",
        ),
        (
            "creature splat_stats_extras splat_stats/max_hp/unit",
            "max_hp:\n  unit: hp",
            "  unit: 9",
        ),
    ] {
        let place: Vec<_> = place.split(' ').collect();
        let (kind, block) = (place[0], place[1]);
        let (key, path) = place[2].split_once('/').unwrap();
        for (quote, close) in [
            ("> ", "> ```"),
            ("> ", ">```"),
            ("> ", ">  ```"),
            (">", ">```"),
            ("", "```"),
        ] {
            for later in [
                "",
                "\n## Later\n\nWords A.\n\n> [!note]\n> ```\n> x\n> ```\n\nWords B.\n",
                "\nWords A.\n\n```\nmap key\n```\n\nWords B.\n",
            ] {
                let mut text = fixture(kind) + "\n";
                let marker = format!("<!-- splat:yaml path={block} -->\n\n```yaml\n{data}");
                for line in marker.lines() {
                    text += &format!("{quote}{line}\n");
                }
                text += &format!("{close}\n{later}");
                let saved = edit(&text, key, |field| {
                    *path.split('/').fold(field, |field, part| &mut field[part]) = 9.into();
                });
                let written = if quote.is_empty() { "" } else { "> " };
                assert!(saved.contains(&format!("\n{written}{line}\n")), "{saved}");
                assert!(saved.ends_with(&format!("\n{close}\n{later}")), "{saved}");
                assert!(saved.contains("Keep this prose."), "{saved}");
                // Under a code block with no end, the data is not data: no second copy.
                let hidden =
                    text.replacen(&format!("{quote}<!--"), &format!("```\n{quote}<!--"), 1);
                let value = parse(&saved).fields[key].clone();
                let result = formats::patch_model(&hidden, &[(key, Some(value))]);
                assert!(result.is_err(), "{result:?}");
            }
        }
    }
}

#[test]
fn a_hint_that_touches_the_stat_table_leaves_the_table_readable() {
    let hint = "%% splat shape=size_literal %%";
    let text = fixture("creature")
        .replace("| Stat | Value |", &format!("{hint}\n| Stat | Value |"))
        .replace("| Challenge |  |", &format!("| Challenge |  |\n{hint}"));
    let entry = parse(&text);
    let reading = stat_blocks::reading_body(&entry, &entry.body);
    assert!(
        reading.contains("Keep this prose.") && !reading.contains("| Size |"),
        "{reading}"
    );
}

#[test]
fn a_new_spell_hint_starts_below_the_last_table() {
    let spell = fixture("spell").replace("| Range |  |", "| Range | 60 feet |");
    let table = spell.split_once("## Description").unwrap().0.trim_end();
    for ending in ["", "\n"] {
        let saved = edit(&format!("{table}{ending}"), "splat_spell", |spell| {
            let fields = spell.as_mapping_mut().unwrap();
            fields.remove("range");
            fields.insert("range_text".into(), "Self".into());
        });
        assert!(
            saved.contains("| Duration |  |\n\n%% splat shape=range_text %%"),
            "{saved}"
        );
        assert_eq!(parse(&saved).fields["splat_spell"]["range_text"], "Self");
    }
    let short = table.split_once("\n| Range |").unwrap().0;
    let saved = edit(short, "splat_spell", |spell| {
        spell["range_text"] = "Self".into();
        spell["duration"] = "Instantaneous".into();
    });
    assert!(
        saved.contains("| Casting Time |  |\n| Range | Self |\n| Duration | Instantaneous |\n\n%% splat shape=range_text %%"),
        "{saved}"
    );
}

#[test]
fn added_spell_range_keeps_the_written_range_and_import_coverage() {
    use super::character::{Import, rule_fingerprint};

    let original = fixture("spell")
        .replace("| Range |  |", "| Range | 60 feet (5-foot Cube) |")
        .replace("| Casting Time |  |", "| Casting Time | 1 action |")
        .replace(
            "## Description",
            "%% splat shape=range_text,casting_time %%\n\n%% Keep this comment. %%\n\n## Description",
        );
    let mut fields = (*parse(&original).fields).clone();
    let mut spell = fields["splat_spell"].clone();
    spell["range"] = map([("feet", 60.into()), ("origin", "Ranged".into())]);
    fields.insert("splat_spell".into(), spell.clone());
    let report = Import {
        version: Import::VERSION,
        gaps: vec![],
        engine_gaps: vec![],
        required_inputs: vec![],
        rule_fingerprint: rule_fingerprint(&fields).unwrap(),
    };
    let result = formats::patch_model(
        &original,
        &[
            ("splat_spell", Some(spell.clone())),
            (
                "splat_import",
                Some(serde_yaml_ng::to_value(report).unwrap()),
            ),
        ],
    );
    let saved = result.expect("the range and its import coverage save together");
    assert_eq!(parse(&saved).fields["splat_spell"], spell);
    assert!(saved.contains("| Range | 60 feet |"));
    assert!(saved.contains("| Range Text | 60 feet (5-foot Cube) |"));
    assert!(saved.contains("%% splat shape=casting_time %%\n\n%% Keep this comment. %%"));
    assert!(saved.contains("Keep this prose."));
}

#[test]
fn a_row_that_the_dm_adds_to_an_item_stays_readable() {
    let rows = "| Strength | 15 |\n| Resistances | Fire |\n| Languages | Elvish |";
    let text = fixture("item").replace("| Attunement |  |", &format!("| Attunement |  |\n{rows}"));
    let entry = parse(&text);
    let reading = stat_blocks::reading_body(&entry, &entry.body);
    assert!(reading.contains(rows), "{reading}");
}

#[test]
fn a_creature_without_a_stat_block_takes_an_edit() {
    let front = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: creature\nsplat_name: Moss Hound # home\n---\n";
    let stats = map([("max_hp", map([("value", 20.into())]))]);
    for body in [
        "\n# Moss Hound\n\nKeep this prose.\n",
        "Keep this prose.",
        "\n# Moss Hound\n\n## Stat block\n\nKeep this prose.\n",
        "",
    ] {
        let text = format!("{front}{body}");
        let edit = |change| formats::patch_model(&text, &[change]).unwrap();
        let named = edit(("splat_name", Some("Fen Hound".into())));
        assert_eq!(named, text.replacen("Moss Hound", "Fen Hound", 1));
        let saved = edit(("splat_stats", Some(stats.clone())));
        assert_eq!(parse(&saved).stat("max_hp"), Some(20), "{saved}");
        for words in body.split("\n\n") {
            assert!(saved.starts_with(front) && saved.contains(words), "{saved}");
        }
    }
}

#[test]
fn copied_roster_rows_get_their_own_slot_and_a_party_member_stays_once() {
    let row = "| enemies | 1 | [goblin warrior](splat:dnd2024:creatures/goblin_warrior) |  | HP +5 |  %% splat slot=actor_one %% |";
    for (kept, rows) in [
        ("initial: {temp_hp: 9}", 2),
        ("party_slot: lead", 1),
        ("npc_id: 963efc70-78b0-4086-a5eb-da2898cc3b85", 2),
    ] {
        let text = fixture("encounter").replace(row, &format!("{row}\n{row}"));
        let text = format!(
            "{text}\n<!-- splat:yaml path=splat_list_data -->\n\n```yaml\nsplat_encounter: {{slots: {{actor_one: {{{kept}}}}}}}\n```\n"
        );
        let entry = parse(&text);
        let roster = entry.fields["splat_encounter"]["roster"]
            .as_sequence()
            .unwrap();
        assert_eq!(roster.len(), rows);
        if rows == 1 {
            assert_eq!(
                entry.flags[0].cause(),
                Some("This party member is already in the roster")
            );
            continue;
        }
        if kept.starts_with("npc_id") {
            assert_ne!(roster[0]["key"], roster[1]["key"]);
            assert_eq!(roster[0]["npc_id"], kept.trim_start_matches("npc_id: "));
            assert_eq!(roster[1]["npc_id"], roster[0]["npc_id"]);
            continue;
        }
        assert_eq!(roster[0]["initial"]["temp_hp"], 9);
        assert!(roster[1]["initial"].is_null());
        let saved = edit(&text, "splat_encounter", |model| {
            model["roster"][1]["count"] = 3.into()
        });
        assert_eq!(saved.matches("slot=actor_one ").count(), 1);
        assert_eq!(
            parse(&saved).fields["splat_encounter"]["roster"][0],
            roster[0]
        );
    }
}

#[test]
fn an_alias_has_no_blank_ends_and_a_blank_one_is_no_name() {
    let head = "splat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: world";
    for (aliases, names) in [
        (
            "aliases: ['Reed Marsh ', '', ' ', Fen]",
            vec!["Reed Marsh", "Fen"],
        ),
        ("aliases: ' Reed Marsh'", vec!["Reed Marsh"]),
        ("alias: 'Reed Marsh '", vec!["Reed Marsh"]),
        ("aliases: ['']", vec![]),
    ] {
        let entry = parse(&format!("---\n{head}\nsplat_name: Bank\n{aliases}\n---\n"));
        assert_eq!(formats::aliases(&entry), names, "{aliases}");
    }
}

#[test]
fn names_that_no_longer_match_are_flagged_or_found_by_their_id() {
    let mut target = parse(&fixture("creature"));
    target.name = "Goblin".into();
    let mut twin = target.clone();
    twin.id = uuid::Uuid::new_v4();
    let link = "[goblin warrior](splat:dnd2024:creatures/goblin_warrior)";
    for kind in ["encounter", "encounter_group"] {
        for (name, notes, flags) in [
            ("[[Goblin]]", vec![&target], 0),
            ("[[Goblin]]", vec![&target, &twin], 1),
            ("Nobody", vec![&target], 1),
        ] {
            let text = fixture(kind).replace(link, name);
            let mut entry = parse(&text);
            list_formats::resolve(&mut entry, &formats::Readable::new(notes), &text);
            assert_eq!(entry.flags.len(), flags, "{kind} {name}: {:?}", entry.flags);
            for flag in &entry.flags {
                assert!(text.lines().nth(flag.line - 1).unwrap().contains(name));
            }
        }
    }
    let mut rule = parse(&fixture("rule"));
    rule.name = "New name".into();
    let slot = "dnd2024:rules/combat_initiative";
    let text = format!(
        "{}| Combat initiative | Old name %% splat rule={slot} id={} %% |\n",
        fixture("campaign"),
        rule.id
    );
    for (notes, flags) in [(vec![&rule], 0), (vec![], 1)] {
        let mut entry = parse(&text);
        list_formats::resolve(&mut entry, &formats::Readable::new(notes), &text);
        assert_eq!(entry.flags.len(), flags, "{:?}", entry.flags);
        let choice = &entry.fields["splat_rule_choices"][slot]["id"];
        assert_eq!(
            choice.as_str(),
            (flags == 0).then(|| rule.id.to_string()).as_deref()
        );
    }
}

#[test]
fn each_writer_of_a_note_keeps_the_comments_of_its_data() {
    for quote in ["> ", ">", ""] {
        for block in ["splat_initial", "splat_payload"] {
            let inside = block == "splat_payload";
            let data = if inside {
                "splat_initial: # c1\n  temp_hp: 4 # c2\n\n  # c3\n  hp: 3"
            } else {
                "temp_hp: 4 # c2\n\n# c3\nhp: 3"
            };
            let mut text = fixture("creature") + "\n";
            for line in format!("<!-- splat:yaml path={block} -->\n\n```yaml\n{data}\n```").lines()
            {
                text += format!("{quote}{line}\n").trim_end_matches(' ');
            }
            for text in [text.clone(), text.replace('\n', "\r\n")] {
                let saved = edit(&text, "splat_initial", |field| field["temp_hp"] = 9.into());
                // A line that Splat writes in a quote starts with `> `.
                let gap = if quote == ">" && !inside { " " } else { "" };
                let pad = if inside { "  " } else { "" };
                let was = format!("{quote}{pad}temp_hp: 4");
                let now = format!("{quote}{gap}{pad}temp_hp: 9");
                let then = text.replace(&was, &now).replace('\r', "");
                assert_eq!(saved, then);
                let bare = map([("hp", 3.into())]);
                let change = [("splat_initial", Some(bare))];
                let why = formats::patch_model(&text, &change).unwrap_err();
                assert!(why.contains("“# c2”"), "{why}");
            }
        }
    }
}

/// Forms of a property against a new value, a list, no value and the same value. No path loses a
/// comment, and a line of a text that starts with `#` is none.
#[test]
fn a_property_keeps_its_comment_or_stops() {
    const REFUSED: Option<&str> = None;
    const TEXT: [Option<&str>; 3] = [Some("a: two"), Some("a:\n- x"), Some("")];
    for (line, then) in [
        (
            "a: one # c",
            [Some("a: two # c"), Some("a: # c\n- x"), REFUSED],
        ),
        (
            "a:\tone # c",
            [Some("a:\ttwo # c"), Some("a: # c\n- x"), REFUSED],
        ),
        (
            "a: \tone\t# c",
            [Some("a: \ttwo\t# c"), Some("a:\t# c\n- x"), REFUSED],
        ),
        (
            "a:  one  # c",
            [Some("a:  two  # c"), Some("a:  # c\n- x"), REFUSED],
        ),
        (
            "a:\t'o # e' # c",
            [Some("a:\ttwo # c"), Some("a: # c\n- x"), REFUSED],
        ),
        ("a: 'o # e'", [Some("a: two"), Some("a:\n- x"), Some("")]),
        ("a: # c", [Some("a: two # c"), Some("a: # c\n- x"), REFUSED]),
        (
            "a:\t# c",
            [Some("a:\ttwo # c"), Some("a:\t# c\n- x"), REFUSED],
        ),
        (
            "a: [x, y] # c",
            [Some("a: two # c"), Some("a: # c\n- x"), REFUSED],
        ),
        ("a: *old # c", [REFUSED; 3]),
        ("a: *old", [Some("a: two"), Some("a:\n- x"), Some("")]),
        ("a: \"o # e\n  f\" # c", [REFUSED; 3]),
        ("a: |\n  Ana\n  #tavern", TEXT),
        ("a: >\n  #inn\n\n  Ana\n  #tavern", TEXT),
        ("a: \"Ana\n  #tavern\n  #inn\"", TEXT),
        ("a: 'Ana\n  #tavern'", TEXT),
        ("a: Ana\n  goes home", TEXT),
        ("a:\n- |\n  Ana\n  #tavern", TEXT),
        (
            "a: |\n  Ana\n  #tavern\n\n# c\n  # d",
            [
                Some("a: two\n\n# c\n  # d"),
                Some("a:\n- x\n\n# c\n  # d"),
                Some("\n# c\n  # d"),
            ],
        ),
        // The alias has no meaning without the line above, so nothing says that this is a text.
        (
            "a:\n  by: *old\n  say: |\n    Ana\n    #tavern",
            [REFUSED; 3],
        ),
    ] {
        for end in ["\n", "\r\n"] {
            let note = |line: &str| {
                let line = if line.is_empty() {
                    String::new()
                } else {
                    format!("{line}\n")
                };
                format!("---\nname: &old kept # own\n{line}z: 1 # last\n---\nWords # here.\n")
            };
            let old = note(line).replace('\n', end);
            if line.contains('#') {
                let front = crate::split_note(&old).unwrap().0;
                let front = front.trim_end().trim_end_matches("---");
                let same: Value = serde_yaml_ng::from_str(front).unwrap();
                let got = patch_fields(&old, &[("a", same.get("a").cloned())]);
                assert_eq!(got.as_deref(), Ok(&*note(line)), "the same value again");
            }
            let list = Value::Sequence(vec!["x".into()]);
            // The text above the last property is the last one then. Its value stays.
            for rows in ["a:\n- x\n- y\n", "a:\n- x\n\n- y\n"] {
                let old = format!("---\n{line}\n{rows}---\n").replacen("a:", "hook:", 1);
                let old = old.replace("*old", "old").replace('\n', end);
                let then = old.replace("\r\n", "\n").replace(rows, "");
                let note = |text: &str| {
                    text.replacen("hook:", "splat_schema: 2\nsplat_id: 00000000-0000-4000-8000-000000000001\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nhook:", 1)
                };
                assert_eq!(
                    formats::patch_model(&note(&old), &[("a", None)]),
                    Ok(note(&then)),
                    "{old:?}"
                );
                assert_eq!(patch_fields(&old, &[("a", None)]), Ok(then), "{old:?}");
            }
            for (value, then) in [Some("two".into()), Some(list), None].into_iter().zip(then) {
                let got = patch_fields(&old, &[("a", value)]);
                match then {
                    Some(then) => assert_eq!(got.as_deref(), Ok(&*note(then)), "{old:?}"),
                    None => {
                        let why = got.expect_err(&old);
                        assert!(why.starts_with("a has a comment"), "{old:?}: {why}");
                    }
                }
            }
        }
    }
}
