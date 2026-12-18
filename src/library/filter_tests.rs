use super::model::{EmptyList, ListHeading};
use super::{Campaigns, Entry, Library, Loaded, Note, Owner, Scope, Section, Uuid};
use splat::content::creature_filter::{Facet, Filter, Filtered};

fn library() -> Library {
    let note = |name: &str, kind, heading, rows: String| {
        let id = Uuid::new_v4();
        let field = if kind == "creature" { "Stat" } else { "Field" };
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n---\n\n# {name}\n\n\
             ## {heading}\n\n| {field} | Value |\n| --- | --- |\n{rows}\n"
        );
        let entry = Entry::parse(&format!("{name}.md"), &text).expect("the fixture parses");
        Note::from_entry(entry, text, Owner::Builtin)
    };
    let creatures = [
        ("Ash Drake", 16, "Fire"),
        ("Cinder Drake", 17, "Fire"),
        ("Frost Drake", 20, "Cold"),
        ("Ember Drake", 21, "Fire"),
    ]
    .map(|(name, cr, immune)| {
        let rows = format!("| Challenge | {cr} |\n| Immunities | {immune} |");
        note(name, "creature", "Stat block", rows)
    });
    let spells = [
        ("Lesser Ward", 2, "Ranger"),
        ("Ranger Ward", 3, "Ranger"),
        ("Wizard Ward", 3, "Wizard"),
    ]
    .map(|(name, level, class)| {
        let rows = format!("| Level | {level} |\n| Classes | {class} |");
        note(name, "spell", "Spell", rows)
    });
    let items = [("Crown", "Legendary"), ("Lantern", "Common")].map(|(name, rarity)| {
        let rows = format!("| Type | Wondrous Item |\n| Rarity | {rarity} |");
        note(name, "item", "Item", rows)
    });
    Library {
        loaded: Some(Loaded::fixture(
            creatures.into_iter().chain(spells).chain(items).collect(),
        )),
        ..Library::default()
    }
}

fn filter(facts: &[(Facet, &str)]) -> Filter {
    let mut filter = Filter::default();
    for &(facet, value) in facts {
        filter.toggle(facet, value);
    }
    filter
}

#[test]
fn section_filters_keep_the_expected_files() {
    use Facet::{Rarity, SpellClass, SpellLevel};
    use Section::{Creatures, Items, Spells};
    let temp = tempfile::tempdir().unwrap();
    let campaigns = Campaigns::at(temp.path().join("settings.json"));
    let mut library = library();
    let cr = Filter {
        challenge: (Some(17.), Some(20.)),
        ..Filter::default()
    };
    let rangers = filter(&[(SpellLevel, "3"), (SpellClass, "Ranger")]);
    let level_three = filter(&[(SpellLevel, "3")]);
    let legendary = filter(&[(Rarity, "Legendary")]);
    let cases: [(Section, Filter, &str, &[&str]); 5] = [
        (Creatures, cr, "", &["Cinder Drake.md", "Frost Drake.md"]),
        (Spells, rangers, "", &["Ranger Ward.md"]),
        (
            Spells,
            level_three,
            "",
            &["Ranger Ward.md", "Wizard Ward.md"],
        ),
        (Items, legendary, "", &["Crown.md"]),
        (
            Creatures,
            Filter::default(),
            "immune:fire cr:17+",
            &["Cinder Drake.md", "Ember Drake.md"],
        ),
    ];
    for (section, filter, search, expected) in cases {
        library.choose_section(section, None);
        library.set_search(search);
        library.set_filter(filter);
        let view = library.list_view(&campaigns, None, false, 1200.).unwrap();
        let heading = if search.is_empty() {
            "Matches"
        } else {
            "Search results"
        };
        assert!(matches!(view.heading, Some(ListHeading::Count(words)) if words == heading));
        assert!(view.empty.is_none());
        let mut files: Vec<_> = (0..view.rows)
            .map(|row| library.row_file(row).expect("a file for each row").1)
            .collect();
        files.sort_unstable();
        assert_eq!(files.as_slice(), expected, "{section:?} {search:?}");
    }
}

#[test]
fn section_filters_explain_empty_results_and_when_to_widen() {
    use Facet::{Rarity, SpellLevel};
    use Filtered::{Item, Spell};
    use Section::{Creatures, Spells};
    let temp = tempfile::tempdir().unwrap();
    let campaigns = Campaigns::at(temp.path().join("settings.json"));
    let wrong_section = &[(SpellLevel, "3")][..];
    let mixed = &[(SpellLevel, "3"), (Rarity, "Legendary")][..];
    let no_match = &[(SpellLevel, "9")][..];
    let wrong_kind = "These filters are for spells. Search all kinds or remove the filters.";
    let mixed_kinds =
        "These filters are for spells and items, and no entry is both. Remove a filter.";
    let nowhere = "No entries match these filters. Remove a filter.";
    let in_scope =
        "No entries match these filters in Available here. Remove a filter, or search all sources.";
    let spell = &[Spell][..];
    let both = &[Spell, Item][..];
    let mut library = library();
    library.set_search("Ward");
    for (scope, section, facts, words, wider, incompatible) in [
        (
            Scope::Uses,
            Creatures,
            wrong_section,
            wrong_kind,
            false,
            spell,
        ),
        (Scope::Uses, Spells, mixed, mixed_kinds, false, both),
        (Scope::All, Section::All, mixed, mixed_kinds, false, both),
        (Scope::Uses, Spells, no_match, in_scope, true, &[]),
        (Scope::All, Spells, no_match, nowhere, false, &[]),
    ] {
        library.choose_scope(scope);
        library.choose_section(section, None);
        library.set_filter(filter(facts));
        let view = library.list_view(&campaigns, None, false, 1200.).unwrap();
        assert!(matches!(
            view.heading,
            Some(ListHeading::Count("Search results"))
        ));
        assert_eq!(view.rows, 0, "{scope:?} {section:?}");
        let Some(EmptyList::Words {
            words: actual,
            wider: can_widen,
            incompatible: kinds,
        }) = view.empty
        else {
            panic!("the empty result needs a reason for {scope:?} {section:?}");
        };
        assert_eq!(
            (actual.as_str(), can_widen, kinds.as_slice()),
            (words, wider, incompatible),
            "{scope:?} {section:?} {facts:?}"
        );
    }
}
