use super::{Entry, Value, formats, layout, list_formats, patch_fields};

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
    }
    let saved = edit(&original, "splat_stats", |s| {
        s["dexterity"]["value"] = 16.into()
    });
    assert_eq!(
        saved,
        original.replace("| Dex | 15 | +2", "| Dex | 16 | +3")
    );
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
fn a_package_and_a_rule_change_only_their_own_lines() {
    let id = "00000000-0000-0000-0000-000000000002";
    let other = "00000000-0000-0000-0000-000000000003";
    let slot = "dnd2024:rules/combat_initiative";
    let text = fixture("campaign")
        .replace("Keep this prose.", &format!("- [x] Ask players ^{id}"))
        .replace(
            "## Packages",
            &format!("## Packages\n\nA ^{id}\n- [x] Core ^{id}"),
        );
    let text = format!(
        "{text}| Combat initiative | Campaign initiative %% splat rule={slot} id={id} %% |\n"
    );
    let packages = "splat_packages";
    assert_eq!(
        edit(&text, packages, |p| p.as_sequence_mut().unwrap().clear()),
        text.replace("[x] Core", "[ ] Core")
    );
    assert_eq!(
        edit(&text, packages, |p| p[0]["name"] = "New Core".into()),
        text.replace("[x] Core", "[x] New Core")
    );
    assert_eq!(
        edit(&text, "splat_rule_choices", |rules| rules[slot]["id"] =
            other.into()),
        text.replace(&format!("id={id}"), &format!("id={other}"))
    );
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
}
#[test]
fn fmt_f1_flat_scalar_edit_preserves_position_comment_and_all_noise() {
    let suffix = "\ntags:\n- dnd\n# after\n---\n\n# Rook\n\n%% keep %%\nCafé prose.  \n\n\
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
