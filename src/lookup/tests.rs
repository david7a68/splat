#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
use crate::note_draft::headings::LinkHeading;
use crate::npc_generator::Part;

fn world_file(id: Uuid, name: &str, world: &str, body: &str) -> String {
    let mut fields =
        format!("splat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n");
    for line in world.lines().map(str::trim_start) {
        let own = if line.starts_with("aliases") {
            ""
        } else {
            "splat_"
        };
        fields += &format!("{own}{line}\n");
    }
    format!("---\n{fields}---\n\n{body}")
}

fn new_world(name: &str, world: &str, body: &str) -> String {
    world_file(Uuid::new_v4(), name, world, body)
}

fn creature(name: &str, extra: &str) -> String {
    let id = Uuid::new_v4();
    let fields = format!(
        "splat_id: {id}\nsplat_kind: creature\n{extra}splat_name: {name}\nsplat_creature: {{}}\n"
    );
    splat::content::formats::fixture("Fixture.md", &fields, "").unwrap()
}

fn session(id: Uuid, title: &str, words: &str) -> String {
    format!(
        "---\nsession_id: {id}\nsession_title: {title}\nsession_date: 2026-01-01\nsession_number: 1\n---\n\n## What happened\n\n{words}\n"
    )
}

fn put(root: &std::path::Path, path: &str, text: &str) {
    let file = root.join(path);
    splat_campaign::file_batch::outside::create(file, text).unwrap();
}

fn campaign_with(notes: &[(&str, &str)]) -> (tempfile::TempDir, Campaign) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in notes {
        put(dir.path(), path, text);
    }
    let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
    (dir, campaign)
}

fn load(campaign: &Campaign) -> ContentIndex {
    ContentIndex::load(&[], Some(campaign)).unwrap()
}

fn package() -> (tempfile::TempDir, Vec<Module>) {
    let dir = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4();
    let fields = format!(
        "splat_id: {id}\nsplat_kind: package\nsplat_name: Fen Book\nsplat_namespace: fen_book\n"
    );
    let text = splat::content::formats::fixture("Package.md", &fields, "\n# Fen Book\n").unwrap();
    put(dir.path(), "Package.md", &text);
    let module = Module {
        id,
        name: "Fen Book".into(),
        path: dir.path().to_owned(),
    };
    (dir, vec![module])
}

fn lookup_in(index: ContentIndex, campaign: &Campaign) -> Lookup {
    Lookup {
        open: true,
        index: Some(Arc::new(index)),
        campaign: Some(campaign.clone()),
        ..Default::default()
    }
}

fn paths(index: &ContentIndex, found: impl IntoIterator<Item = usize>) -> Vec<String> {
    let path = |at: usize| index.items[at].entry.path.clone();
    found.into_iter().map(path).collect()
}

fn names(index: &ContentIndex, found: impl IntoIterator<Item = usize>) -> Vec<String> {
    let name = |at: usize| index.items[at].entry.name.clone();
    found.into_iter().map(name).collect()
}

/// All that the pages read of an index, by path: a followed index keeps other positions.
fn facts(index: &ContentIndex, words: &[&str]) -> BTreeMap<String, String> {
    let path = |at: usize| index.items[at].entry.path.as_str();
    let sorted = |found: &[usize]| {
        let mut found = paths(index, found.iter().copied());
        found.sort();
        found
    };
    let mut all = BTreeMap::new();
    let checks = &index.world_checks;
    for (at, item) in index.items.iter().enumerate() {
        if item.is_builtin() {
            continue;
        }
        let id = item.entry.id;
        let key = format!("{:?} {} {}", item.folder, item.entry.path, item.entry.name);
        let lines = index.lines_about(id);
        let mut lines: Vec<_> = lines
            .map(|mention| (path(mention.source), mention.line))
            .collect();
        lines.sort();
        let found = [&checks.questions, &checks.resolved, &checks.loose_dates].map(|found| {
            let found = found.on(at).iter();
            let found = found.map(|line| (line.words.clone(), line.open_box.clone()));
            found.collect::<Vec<_>>()
        });
        let related = world::related::related_facts(item, index);
        let related = related.relationships.into_iter();
        let related: Vec<_> = related.map(|page| (page.name, page.detail)).collect();
        let groups = index.groups_of(&item.entry).iter().map(|group| &group.0);
        let near = (
            index.place_of(id).map(path),
            sorted(&index.inside(&item.entry)),
            sorted(index.residents(id)),
            sorted(index.members(id)),
            sorted(&index.history_of(id)),
            groups.collect::<Vec<_>>(),
        );
        let words = (
            &*item.entry.fields,
            &item.entry.flags,
            &*item.entry.body,
            index.result_detail(at),
            index.shared_folder(at),
            item.headings(),
            index.place_loop_words(id),
            index.duplicate_copies(item).map(<[_]>::len),
        );
        let own = (
            index.note_faults().of_note(at),
            checks.no_summary.contains(&at),
            checks.alone.contains(&at),
            index.world_facets_of(at),
            index.usable_in_play(item),
            index.stories.targets(at).map(path).collect::<Vec<_>>(),
        );
        all.insert(
            key,
            format!("{words:#?}\n{lines:?}\n{near:?}\n{related:?}\n{found:?}\n{own:?}"),
        );
    }
    let groups = index
        .world_groups(index.world_pages().iter().copied())
        .into_iter();
    let groups = groups.map(|(key, rows)| {
        let rows = rows.into_iter().map(|(at, depth)| (path(at), depth));
        (key, rows.collect::<Vec<_>>())
    });
    all.insert(
        "groups".into(),
        format!("{:#?}", groups.collect::<Vec<_>>()),
    );
    all.insert("choices".into(), format!("{:?}", index.world_choices));
    all.insert(
        "field uses".into(),
        format!("{:?}", index.field_uses.counts()),
    );
    let lists = &index.world_lists;
    for (name, choices) in [
        ("members", &lists.members),
        ("parents", &lists.parents),
        ("places", &lists.places),
        ("groups offered", &lists.groups),
    ] {
        let matches = choices.list.find("", &[]);
        let offered = choices.list.rows(&matches, 0..matches.len());
        all.insert(name.into(), format!("{offered:?}"));
    }
    for op in [filters::Op::In, filters::Op::Type, filters::Op::Mentions] {
        let matches = index.filter_options(op, "");
        let offered = matches.rows(index, 0..matches.len());
        for (position, row) in offered.iter().enumerate() {
            assert_eq!(matches.position(index, row.key), Some(position));
        }
        let labels = offered.iter().map(|row| &row.words).collect::<Vec<_>>();
        all.insert(format!("filter {op:?}"), format!("{labels:?}"));
    }
    let types = lists.custom_types();
    let matches = types.find("", &[]);
    let offered = types.rows(&matches, 0..matches.len());
    let folder = index.type_folder(&world::WorldType::from_words("district"));
    let own = world::is_own_template(index, "district");
    let parts = (lists.places.list.first_len(), lists.groups.list.first_len());
    all.insert(
        "types".into(),
        format!("{offered:?} {folder:?} {own} {parts:?}"),
    );
    let sources = |on: &world::checks::Pages| sorted(&on.iter().copied().collect::<Vec<_>>());
    let wanted = checks
        .requests()
        .iter()
        .map(|((count, name), on)| (name, count.0, sources(on)));
    all.insert("wanted".into(), format!("{:?}", wanted.collect::<Vec<_>>()));
    let shared = |rows: &world::checks::Shared| {
        let rows = rows.iter().map(|(name, on)| (name.clone(), sources(on)));
        rows.collect::<Vec<_>>()
    };
    let twice = (shared(&checks.shared_names), shared(&checks.repeated));
    let copies: Vec<_> = index.duplicate_world.keys().collect();
    let counts = (checks.problems(), twice, copies);
    all.insert("checks".into(), format!("{counts:#?}"));
    let mut errors: Vec<_> = index.errors.iter().map(String::as_str).collect();
    errors.sort();
    all.insert("errors".into(), errors.join("\n"));
    let faults = paths(index, index.notes_to_fix().iter().copied());
    all.insert("faults".into(), format!("{faults:?}"));
    for words in words {
        let mut found = paths(index, index.search(words));
        found.push(format!("names {}", index.names_exactly(words)));
        found.extend(index.place_suggestions(words).map(str::to_owned));
        let spelled = index.spelling.contains(words);
        all.insert(format!("search {words}"), format!("{found:#?} {spelled}"));
    }
    all
}

#[test]
fn one_world_edit_visits_only_its_facts_with_the_old_index_open() {
    use creature_filter::{FACT_NOTES, FACT_VISITS, Facet, Filter};
    use splat::content::work::{EntryWork, entry_work_done, folders_walked};
    use world::checks::CHECK_VISITS;

    let mut required = Vec::new();
    let work = [128, 20_000].map(|count| {
        let (dir, campaign) = campaign_with(&[]);
        let middle = count / 2;
        let shared = "Visit [[Keeper 0]].\n\nAsk [[Keeper 0]] about the quay.\n\nFind [[Lost Ferry]].\n\nAsk [[Lost Ferry]].\n\nThe ferryman always rings the brass bell before the crossing.\n";
        let note = |n: usize, status: &str, tag: &str| {
            let kind = if n.is_multiple_of(2) {
                "npc"
            } else {
                "location"
            };
            let mut fields = format!("type: {kind}\nstatus: {status}\ntags: [coast, {tag}]");
            if n == middle + 1 {
                fields += &format!("\nrequires: [{}]", Uuid::from_u128(2));
            }
            world_file(
                Uuid::from_u128(n as u128 + 1),
                &format!("Keeper {n}"),
                &fields,
                shared,
            )
            .replace("splat_tags:", "tags:")
        };
        for n in 0..count {
            let text = note(n, "Missing", &format!("quay{n}"));
            put(dir.path(), &format!("Keeper {n}.md"), &text);
        }
        let before = load(&campaign);
        let path = format!("Keeper {middle}.md");
        let at = before.at_path(&path).unwrap();
        // Keep a broad result open while its status and one tag change.
        let mut missing = Filter::default();
        missing.toggle(Facet::WorldStatus, "Missing");
        let original = before.world_found("", &missing).0;
        assert_eq!(original.len(), count as u64);
        assert!(original.contains(number(at)));
        put(dir.path(), &path, &note(middle, "Found", "bridge"));
        let walks = folders_walked();
        let notes = FACT_NOTES.get();
        let visits = FACT_VISITS.get();
        let changed = [path.clone()].into();
        let follow = |index: &ContentIndex| {
            let rows = MENTIONS_VISITED.get();
            let checks = CHECK_VISITS.get();
            let next = index.followed(&changed).unwrap();
            assert_eq!(folders_walked(), walks);
            assert_eq!(next.last_full_read, index.last_full_read);
            let mentions = MENTIONS_VISITED.get() - rows;
            (next, (mentions, CHECK_VISITS.get() - checks))
        };
        let (after, status) = follow(&before);
        let visits = FACT_VISITS.get() - visits;
        assert_eq!(folders_walked(), walks);
        assert_eq!(after.last_full_read, before.last_full_read);
        assert_eq!(FACT_NOTES.get() - notes, 1);
        assert_eq!(
            after.changed_since(before.generation()),
            Some([at].as_slice())
        );

        let check = |index: &ContentIndex, facet, value: &str, expected, includes| {
            let choices = &index.world_choices[&facet];
            let counted = choices.iter().find(|(word, _)| word == value);
            assert_eq!(
                counted.map(|(_, n)| *n),
                (expected > 0).then_some(expected),
                "{value}"
            );
            let mut filter = Filter::default();
            filter.toggle(facet, value);
            let visits = FACT_VISITS.get();
            let places = matching::POSTINGS_READ.get();
            let (found, _) = index.world_found("", &filter);
            assert_eq!(found.len(), expected as u64, "{value}");
            assert_eq!(found.contains(number(at)), includes, "{value}");
            if facet == Facet::WorldType {
                let words = format!("type:{value} ke");
                assert_eq!(index.world_found(&words, &Filter::default()).0, found);
            }
            let cost = (matching::POSTINGS_READ.get() - places, FACT_VISITS.get() - visits);
            assert_eq!(cost, (0, 0), "positions and facts read for {value} at {count}");
        };
        assert_eq!(before.world_found("", &missing).0, original);
        for (index, changed) in [(&before, false), (&after, true)] {
            let n = usize::from(changed);
            let tags = index.field_uses.get(world::InlineField::Tags).unwrap();
            let all = tags.matching("");
            assert_eq!(all.len(), count + 1);
            assert_eq!(all.words(0), if changed { "bridge" } else { "coast" });
            assert_eq!(tags.matching("uay").len(), count - n);
            assert_eq!(tags.matching("quay").len(), count - n);
            assert_eq!(all.position(&format!("quay{middle}")).is_none(), changed);
            assert_eq!(all.position("bridge").is_some(), changed);
            assert!(all.position("coast").is_some());
            check(index, Facet::WorldType, "NPC", count / 2, true);
            check(index, Facet::WorldType, "Location", count / 2, false);
            check(index, Facet::WorldStatus, "Missing", count - n, !changed);
            check(index, Facet::WorldStatus, "Found", n, changed);
            check(index, Facet::WorldTag, "Coast", count, true);
            check(
                index,
                Facet::WorldTag,
                &format!("Quay{middle}"),
                1 - n,
                !changed,
            );
            check(index, Facet::WorldTag, "Bridge", n, changed);
        }

        // Every other page names the same note twice. Change the lines, remove both, then restore.
        let target = Uuid::from_u128(1);
        let body = note(middle, "Found", "bridge");
        let edit = |index: &ContentIndex, text| {
            put(dir.path(), &path, &body.replace(shared, text));
            follow(index)
        };
        let (one, moved_line) = edit(&after, "At the quay.\n\nAsk [[Keeper 0]].\n\nFind [[Lost Ferry]].\n");
        let (none, removed) = edit(&one, "At the quay.\n");
        let (again, added) = edit(&none, shared);
        for (index, expected) in [
            (&before, &[0, 1][..]),
            (&after, &[0, 1]),
            (&one, &[1]),
            (&none, &[]),
            (&again, &[0, 1]),
        ] {
            let sources = index.mentions_of(target);
            assert!(sources.is_sorted());
            assert_eq!(sources.len(), count - 1 - usize::from(expected.is_empty()));
            assert_eq!(sources.contains(&at), !expected.is_empty());
            let mut lines = Vec::new();
            for mention in index.lines_about(target) {
                if mention.source == at {
                    lines.push(mention.line.unwrap());
                }
            }
            assert_eq!(lines, expected);

            let checks = &index.world_checks;
            let occurrences = 2 * (count - 1) + expected.len();
            let requests = &checks.requests()[&(std::cmp::Reverse(occurrences), "Lost Ferry".into())];
            assert_eq!(requests.len(), count - usize::from(expected.is_empty()));
            assert_eq!(requests.contains(&at), !expected.is_empty());
            let sentence = "the ferryman always rings the brass bell before the crossing";
            let repeated = &checks.repeated[sentence];
            assert_eq!(repeated.len(), count - usize::from(expected.len() != 2));
            assert_eq!(repeated.contains(&at), expected.len() == 2);
        }

        // Both type lists were read above. Moving a note must refresh both, in this snapshot only.
        let typed = note(middle, "Found", "bridge").replace("type: npc", "type: location");
        put(dir.path(), &path, &typed);
        let names = matching::NAMES_TESTED.get();
        let notes = FACT_NOTES.get();
        let moved = after.followed(&changed).unwrap();
        let tested = matching::NAMES_TESTED.get() - names;
        eprintln!("picker labels read for one type change at {count} notes: {tested}");
        assert!(
            tested < 128,
            "picker labels read for one type change at {count} notes: {tested}"
        );
        assert_eq!(folders_walked(), walks);
        assert_eq!(moved.last_full_read, after.last_full_read);
        assert_eq!(FACT_NOTES.get() - notes, 1);
        assert!(Arc::ptr_eq(&after.tables, &moved.tables));
        assert!(Arc::ptr_eq(&after.mention_matcher, &moved.mention_matcher));
        assert_eq!(moved.changed_since(after.generation()), None);

        let typed = format!("keeper {middle}");
        let exact = format!("Keeper {middle}");
        assert!(!after.place_suggestions(&typed).any(|name| name == exact));
        assert_eq!(moved.place_suggestions(&typed).next(), Some(exact.as_str()));
        for words in ["k", "ke", "keeper"] {
            matching::POSTINGS_READ.set(0);
            let rows = entry_work_done()[EntryWork::SearchRow as usize];
            let suggestions = moved.place_suggestions(words).take(5);
            let expected = (1..10).step_by(2).map(|n| format!("Keeper {n}"));
            assert!(suggestions.eq(expected));
            let reads = matching::POSTINGS_READ.get();
            assert!(
                reads <= 16,
                "{reads} postings read for five suggestions in {count} notes"
            );
            assert_eq!(
                entry_work_done()[EntryWork::SearchRow as usize] - rows,
                5,
                "rows read for five suggestions of {words:?} in {count} notes"
            );
        }
        check(&after, Facet::WorldType, "NPC", count / 2, true);
        check(&after, Facet::WorldType, "Location", count / 2, false);
        check(&moved, Facet::WorldType, "NPC", count / 2 - 1, false);
        check(&moved, Facet::WorldType, "Location", count / 2 + 1, true);

        // Enter on Create in the link picker writes a plain file. Hold the earlier
        // snapshot, including the lists and the private text index, across the addition.
        moved.link_words();
        moved.note_faults();
        let path = "Notes/Oren Vale.md";
        put(dir.path(), path, "# Oren Vale\n");
        let rows = TABLE_ROWS.get();
        let names = matching::NAMES_TESTED.get();
        let checks = CHECK_VISITS.get();
        let facts = FACT_NOTES.get();
        let next = moved.followed(&[path.to_owned()].into()).unwrap();
        let work = (
            TABLE_ROWS.get() - rows,
            matching::NAMES_TESTED.get() - names,
            CHECK_VISITS.get() - checks,
        );
        assert_eq!(FACT_NOTES.get() - facts, 1);
        assert_eq!(folders_walked(), walks);
        assert_eq!(next.last_full_read, moved.last_full_read);
        let new = next.at_path(path).unwrap();
        assert_eq!(new, moved.items.len());
        assert_eq!(next.changed_since(moved.generation()), None);
        assert_eq!(next.added_since(moved.generation()), Some(new));
        assert_eq!(next.added_since(after.generation()), None);
        assert!(Arc::ptr_eq(&next.mention_matcher, &moved.mention_matcher));
        assert!(Arc::ptr_eq(&next.world_lists, &moved.world_lists));
        assert_eq!(next.world_pages().len(), count + 1);
        assert_eq!(next.mentions_of(target), moved.mentions_of(target));
        let op = filters::Op::Mentions;
        assert_eq!(next.filter_target(op, "Oren Vale"), Some(new));
        assert_eq!(moved.filter_target(op, "Oren Vale"), None);
        assert_eq!(moved.world_pages().len(), count);
        assert_eq!(moved.at_path(path), None);
        assert_eq!(next.at_path(&format!("Keeper {middle}.md")), Some(at));

        let with_new = next;
        // A status edit keeps the requirement on Keeper 1.
        let n = middle + 1;
        let path = format!("Keeper {n}.md");
        let at = with_new.at_path(&path).unwrap();
        let text = note(n, "Returned", &format!("quay{n}"));
        put(dir.path(), &path, &text);
        let read = || entry_work_done()[EntryWork::FolderNote as usize];
        let start = (folders_walked(), read(), FACT_NOTES.get());
        let next = with_new.followed(&[path].into()).unwrap();
        required.push((
            folders_walked() - start.0,
            read() - start.1,
            FACT_NOTES.get() - start.2,
            next.last_full_read != with_new.last_full_read,
        ));
        assert_eq!(next.items[at].entry.fields["splat_world"]["status"], "Returned");
        assert_eq!(with_new.items[at].entry.fields["splat_world"]["status"], "Missing");
        (visits, [status, moved_line, removed, added], work)
    });
    let made = work.map(|(_, _, work)| work);
    eprintln!(
        "table rows, picker labels and World checks for one plain addition at 128 and 20,000: {made:?}"
    );
    assert!(
        made.iter()
            .all(|&(rows, labels, checks)| rows == 1 && labels < 128 && (1..128).contains(&checks)),
        "work for one plain addition: {made:?}"
    );
    eprintln!(
        "status with a literal requirement at 128 and 20,000 (folders, files, fact edits, full read): {required:?}"
    );
    assert_eq!(required, [(0, 0, 1, false); 2]);
    let mentions = work.map(|(_, edits, _)| edits.map(|(mentions, _)| mentions));
    eprintln!(
        "mention rows for status, text, removal and addition at 128 and 20,000: {mentions:?}"
    );
    assert!(
        mentions.iter().flatten().all(|n| (1..128).contains(n)),
        "mention rows visited: {mentions:?}"
    );
    let checks = work.map(|(_, edits, _)| edits.map(|(_, checks)| checks));
    eprintln!("check rows for status, text, removal and addition at 128 and 20,000: {checks:?}");
    assert!(
        checks.iter().flatten().all(|n| (1..128).contains(n)),
        "World check rows visited: {checks:?}"
    );
    let work = work.map(|(visits, _, _)| visits);
    eprintln!("fact visits at 128 and 20,000: {work:?}");
    assert!(
        work.iter().all(|&n| (1..128).contains(&n)),
        "fact rows visited: {work:?}"
    );
}

const GEMS: &str = "<!-- splat:rolls key=gems dice=1d2 -->\n\n| d2 | Gem |\n|---|---|\n| 1 | Ruby |\n| 2 | Opal |\n";
const STONE: &str = "Items/Sunstone.md";

fn sunstone_text(id: Uuid, rarity: &str) -> String {
    sunstone_with(id, rarity, "")
}

fn sunstone_with(id: Uuid, rarity: &str, body: &str) -> String {
    let fields = format!(
        "splat_id: {id}\nsplat_kind: item\nsplat_name: Sunstone\nsplat_item: {{category: wondrous_item, rarity: {rarity}}}\n"
    );
    splat::content::formats::fixture(STONE, &fields, body).unwrap()
}

#[test]
fn a_marked_table_edit_reuses_the_items_and_unrelated_notes() {
    use splat_campaign::roll_table::TABLE_BODIES;
    let counts = || (LOOT_CANDIDATES.replace(0), TABLE_BODIES.replace(0));
    let mut item_work = Vec::new();
    let work = [128, 20_000].map(|count| {
        let (dir, campaign) = campaign_with(&[]);
        let path = "Lore/Gem prices.md";
        let id = Uuid::new_v4();
        let save = |body: &str| {
            put(
                dir.path(),
                path,
                &world_file(id, "Gem prices", "type: lore", body),
            );
        };
        save(GEMS);
        for n in 1..count {
            let text = GEMS.replace("gems", &format!("gem{n}"));
            put(dir.path(), &format!("Notes/Price {n}.md"), &text);
        }
        let stone = Uuid::new_v4();
        put(dir.path(), STONE, &sunstone_text(stone, "rare"));
        let mut index = load(&campaign);
        counts();
        let original = index.loot_sources();
        let cold = counts();
        assert_eq!(cold, (index.items.len(), count + 1));
        assert_eq!(original.tables.len(), count);
        assert!(original.items.iter().any(|i| i.name == "Sunstone"));
        let prose = format!("{GEMS}\nKeep the gems in a box.\n");
        let edit = prose.replace("Opal", "Amber");
        let work = [(&prose, "Opal"), (&edit, "Amber")].map(|(text, word)| {
            save(text);
            index = index.followed(&[path.to_owned()].into()).unwrap();
            let followed = counts();
            let sources = index.loot_sources();
            let request = counts();
            assert_eq!(sources.table("gems").unwrap().linked_words(2), Some(word));
            assert_eq!(
                original.table("gems").unwrap().linked_words(2),
                Some("Opal")
            );
            (
                followed,
                request,
                Arc::ptr_eq(&original.items, &sources.items),
            )
        });
        assert!(
            index.loot_sources() == load(&campaign).loot_sources(),
            "all {count} tables"
        );
        let previous = index.loot_sources();
        let marked = GEMS.replace("gems", "stone");
        let revised = marked.replace("Opal", "Pearl");
        let mut kept = previous.clone();
        for (rarity, words, result) in [
            ("rare", format!("Gold.\n\n{marked}"), "Opal"),
            ("rare", format!("Silver.\n\n{revised}"), "Pearl"),
            ("uncommon", format!("Silver.\n\n{revised}"), "Pearl"),
        ] {
            put(dir.path(), STONE, &sunstone_with(stone, rarity, &words));
            counts();
            let next = index.followed(&[STONE.to_owned()].into()).unwrap();
            let follow = counts();
            let sources = next.loot_sources();
            let request = counts();
            eprintln!(
                "{count} marked notes, item {rarity} and {result}, candidates and bodies on follow {follow:?}, request {request:?}"
            );
            item_work.push((follow, request));
            assert_eq!(sources.table("stone").unwrap().linked_words(2), Some(result));
            assert_eq!(sources.table("gems").unwrap().linked_words(2), Some("Amber"));
            assert!(previous.table("stone").is_none());
            assert!(Arc::ptr_eq(&index.loot_sources(), &kept));
            if result == "Pearl" && rarity == "rare" {
                assert_eq!(kept.table("stone").unwrap().linked_words(2), Some("Opal"));
            }
            kept = sources;
            index = next;
        }
        assert!(kept == load(&campaign).loot_sources(), "item with a table");
        eprintln!(
            "{count} marked notes, candidates and bodies at load {cold:?}, \
             then follow, request and shared items for prose and cell {work:?}"
        );
        work
    });
    assert_eq!(item_work.len(), 6);
    for (follow, request) in item_work {
        assert_eq!(request, (0, 0), "one private item must not rescan loot");
        assert!(
            follow.0 <= 1 && follow.1 <= 2,
            "one changed item: {follow:?}"
        );
    }
    for (follow, request, shared) in work.into_iter().flatten() {
        assert_eq!(request, (0, 0), "one table edit must not rescan loot");
        assert!(
            shared && follow.0 == 0 && follow.1 <= 2,
            "one changed file: {follow:?}"
        );
    }
}

#[test]
fn a_followed_change_gives_the_index_that_a_load_gives() {
    use splat::content::work::folders_walked;

    let [mill, ferry, rook, raid, played, pier] = std::array::from_fn(|_| Uuid::new_v4());
    let (shelf, modules) = package();
    let key = "fen_book:creatures/bog-beast";
    let beast = creature("Bog Beast", &format!("splat_key: {key}\n"));
    put(shelf.path(), "Creatures/Bog Beast.md", &beast);
    let scout = new_world("Esker", "  type: npc\n  part_of: ['[[Oren Vale]]']", "");
    let scout_path = "NPCs/Esker.md";
    put(
        shelf.path(),
        scout_path,
        &scout.replace("Oren Vale", "Old Watch"),
    );
    let mill =
        |body: &str| world_file(mill, "Old Mill", "  type: location\n  status: Ruined", body);
    let rook = |name: &str, fields: &str| {
        let fields = format!("  type: npc\n{fields}");
        world_file(rook, name, &fields, "Rook keeps the mill.\n")
    };
    let raid = |fields: &str| {
        let fields = format!("  type: event\n  in: '[[Lost Pier]]'\n{fields}");
        let words = "Smugglers raid the [[Old Mill]] and the Ferry.\n";
        world_file(raid, "Raid", &fields, words)
    };
    let ferry = |body: &str| world_file(ferry, "Ferry", "  type: location", body);
    let pier = |name: &str| world_file(pier, name, "  type: location\n  aliases: [Quay]", "Wet.\n");
    let harbour = |front: &str, body: &str| format!("---\n{front}---\n# Harbour\n\n{body}");
    let docks = "Boats. Rook drinks here.\n\n## Docks\n\nWet.\n";
    fn sunstone_in(loot: &splat_campaign::loot::Sources) -> &splat_campaign::loot::Item {
        loot.items
            .iter()
            .find(|item| item.name == "Sunstone")
            .unwrap()
    }
    let stone = STONE;
    let id = Uuid::new_v4();
    let sunstone = |rarity: &str| sunstone_text(id, rarity);
    let good = GEMS;
    let bad = good.replace("| 2 | Opal |\n", "");
    let storm = "  type: event\n  when: 5 years ago\n  in: '[[Drowned Road]]'";
    let (dir, campaign) = campaign_with(&[
        (
            "Sessions/Session 1.md",
            &session(played, "Crossing", "[[Rook]] left."),
        ),
        ("Locations/Old Mill.md", &mill("Crates. See [[Ferry]].\n")),
        ("Locations/Ferry.md", &ferry("A boat crosses here.\n")),
        (
            "NPCs/Rook.md",
            &rook("Rook", "  status: Missing\n  in: '[[Old Mill]]'"),
        ),
        (stone, &sunstone("rare")),
        ("Events/Raid.md", &raid("  when: 3 years ago")),
        (
            "Events/Storm.md",
            &new_world("Storm", storm, "A storm floods the road.\n"),
        ),
        ("Notes/Harbour.md", &harbour("tags: [harbour]\n", docks)),
        (
            "Notes/Open.md",
            "- [ ] Who paid [[Nobody Here]]?\n- [x] Is it cold?\n- It rained 3 days ago.\n",
        ),
        (
            "Locations/Hall.md",
            &new_world("Hall", "  type: location", "## Guards\n"),
        ),
    ]);
    crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
    let lost = pier("Lost Pier");
    // Rows with one name are one step. No text removes the file.
    let (play, old, at) = (
        "Sessions/Session 1.md",
        "Locations/Old Mill.md",
        "NPCs/Rook.md",
    );
    let (raids, port, ferries) = ("Events/Raid.md", "Notes/Harbour.md", "Locations/Ferry.md");
    let (wet, far) = ("Locations/Lost Pier.md", "Piers/Far Pier.md");
    let (moved, asked) = ("Piers/Lost Pier.md", "Notes/Open.md");
    let (ago, gone) = ("  when: 9 years ago", String::new);
    let found = "  status: Found\n  in: '[[Old Mill]]'";
    let retyped = |kind: &str| {
        let body = rook("Rook", found).replace("type: npc", &format!("type: {kind}"));
        format!("{body}\n## Reminders\n\n- [[Old Mill]]: Check the mill.\n")
    };
    let prompted = "  when: 3 years ago\n  participants: ['[[Rook]]']\n  relationships: ['Prompted [[Storm]]']";
    let joined = "  when: 3 years ago\n  participants: ['[[Harbour]]']";
    let boats = "Boats.\n\n## Market\n\nFish.\n";
    let placed = "  in: '[[Ferry]]'\n  part_of: ['[[Raid]]', '[[Nobody]]']";
    let stats = format!("  stat_block: {{key: '{key}'}}");
    let looped = ferry("").replace("type: location", "type: location\nsplat_in: '[[Ferry]]'");
    let told = |title: &str, words: &str| session(played, title, words);
    let (many, one) = ("tags: [harbour, smugglers]\n", "tags: [harbour]\n");
    let bay = |name: &str| format!("# {name}\n\nNear the [[Ferry]] and Rook.\n");
    let twin = |at: u128| world_file(Uuid::from_u128(7), &format!("Twin {at}"), "", "One id.\n");
    let wrong = "---\nsplat_schema: 2\nsplat_id: [\n---\n".into();
    let steps = [
        (
            "a package group appears",
            "Notes/Oren Vale.md",
            "# Oren Vale\n".into(),
        ),
        ("words", play, told("Crossing", "- [ ] Find [[Lost Pier]].")),
        ("a title", play, told("Departure", "[[Rook]] left.")),
        (
            "a question",
            old,
            mill("Barrels.\n\n- [ ] Who owns them?\n"),
        ),
        (
            "links",
            old,
            mill("Barrels. Ask [[Rook]], see [[Ferry]].\n"),
        ),
        (
            "links on another line",
            old,
            mill("Barrels. Ask [[Rook]], see [[Ferry]].\n\nTell [[Rook]] about [[Ferry]].\n"),
        ),
        (
            "a heading",
            old,
            mill("Barrels.\n\n## Cellar\n\nAsk [[Rook]].\n"),
        ),
        ("a status", at, rook("Rook", found)),
        ("type location", at, retyped("location")),
        ("type district", at, retyped("district")),
        ("type faction", at, retyped("faction")),
        ("type organization", at, retyped("organization")),
        ("type storyline", at, retyped("storyline")),
        ("type npc", at, rook("Rook", found)),
        ("relations", raids, raid(prompted)),
        ("other relations", raids, raid(joined)),
        ("a date", raids, raid(ago)),
        ("a loose date", raids, raid("  when: long ago")),
        ("a tag", port, harbour(many, docks)),
        ("a table", port, harbour(one, good)),
        ("a duplicate", old, mill(&format!("{bad}\n{good}"))),
        (
            "a hidden edit",
            port,
            harbour(one, &good.replace("Opal", "Amber")),
        ),
        ("the first table goes", old, mill("Barrels.\n")),
        ("the last table goes", port, harbour(one, docks)),
        ("two tables", port, harbour(one, good)),
        ("two tables", old, mill(&good.replace("gems", "coins"))),
        ("swap keys", old, mill(&good.replace("Opal", "Quartz"))),
        (
            "swap keys",
            port,
            harbour(one, &good.replace("gems", "coins")),
        ),
        ("both go", port, harbour(one, docks)),
        ("both go", old, mill("Barrels.\n")),
        ("an item", stone, sunstone("uncommon")),
        ("an item alias", at, rook("Rook", "aliases: [Sunstone]")),
        ("the alias goes", at, rook("Rook", found)),
        ("a plain heading", port, harbour(one, boats)),
        ("a plain alias", port, harbour("aliases: [Port]\n", docks)),
        ("wrong properties", port, harbour("tags: [harbour\n", docks)),
        ("right again", port, harbour(one, docks)),
        ("an empty note", ferries, ferry("")),
        ("a wanted note", wet, lost.clone()),
        ("a name", wet, pier("Far Pier")),
        ("the name again", wet, lost.clone()),
        ("a move", wet, gone()),
        ("a move", moved, lost.clone()),
        ("a rename", moved, gone()),
        ("a rename", far, pier("Far Pier")),
        (
            "a rename",
            raids,
            raid(ago).replace("Lost Pier", "Far Pier"),
        ),
        ("a second copy", "Copy.md", pier("Far Pier")),
        ("the first copy goes", far, gone()),
        ("the note goes", "Copy.md", gone()),
        ("the note comes back", moved, lost),
        ("a new note", "Bay.md", bay("Bay")),
        (
            "a missing link resolves",
            "Notes/Nobody Here.md",
            "# Nobody Here\n".into(),
        ),
        (
            "a note before the others",
            "Notes/Ash 10.md",
            "# Ash 10\n".into(),
        ),
        ("a note in the middle", "Notes/Ash 2.md", "# Ash 2\n".into()),
        (
            "a name collision",
            "Notes/Sunstone.md",
            "# Sunstone\n".into(),
        ),
        ("remove the collision", "Notes/Sunstone.md", gone()),
        ("an alias collision", "Notes/Quay.md", "# Quay\n".into()),
        (
            "a place appears",
            "Notes/Drowned Road.md",
            "# Drowned Road\n".into(),
        ),
        ("a plain table", "Notes/Prices.md", good.into()),
        (
            "a plain note with properties",
            "Notes/Jetty.md",
            "---\naliases: [Ramp]\n---\n# Jetty\n".into(),
        ),
        ("a move and an edit", "Bay.md", gone()),
        ("a move and an edit", "Cove.md", bay("Cove")),
        (
            "a move and an edit",
            old,
            mill("See [[Bay]] and [[Cove]].\n\n- [ ] Who left?\n"),
        ),
        ("after a rename", "Notes/Zurra.md", "# Zurra\n".into()),
        ("undo the addition", "Notes/Zurra.md", gone()),
        ("make it again", "Notes/Zurra.md", "# Zurra\n".into()),
        (
            "a plain fault before moving",
            "Cove.md",
            format!("---\ntags: [coast\n---\n{}", bay("Cove")),
        ),
        ("a move with corrected properties", "Cove.md", gone()),
        ("a move with corrected properties", "Beach.md", bay("Beach")),
        ("two new files with one id", "Twin 1.md", twin(1)),
        ("two new files with one id", "Twin 2.md", twin(2)),
        (
            "status beside copies",
            at,
            rook("Rook", &found.replace("Found", "Missing")),
        ),
        (
            "links to copies",
            old,
            mill("Ask [[Twin 1]] and [[Twin 2.md]].\n"),
        ),
        (
            "plain note beside copies",
            port,
            harbour(one, "Ask [[Twin 2]].\n"),
        ),
        ("alias beside copies", at, rook("Rook", "aliases: [Corvid]")),
        (
            "edit a copy",
            "Twin 1.md",
            twin(1).replace("One id.", "Two files."),
        ),
        ("one of the two goes", "Twin 2.md", gone()),
        ("a full name", at, rook("Rook Ambry", found)),
        ("a place", at, rook("Rook Ambry", placed)),
        ("a place loop", ferries, looped),
        ("a stat block", at, rook("Rook Ambry", &stats)),
        ("a name of the book", at, rook("Wolf", "")),
        ("a wrong file", ferries, wrong),
        ("edit beside a wrong file", old, mill("Ask [[Ferry]].\n")),
        ("a right file", ferries, ferry("Back again.\n")),
        (
            "new names",
            asked,
            "[[Zyrrith]] and [[Notes/Vesna]].\n".into(),
        ),
        ("one name goes", asked, "[[Zyrrith]] paid.\n".into()),
    ];
    let words = "rook|mill|pier|quay|harbour|smugglers|docks|crossing|in:\"Old Mill\"|mentions:Ferry|type:npc|found|wolf|barrels|port|zyrrith|vesna|ash|nobody|zurra|mentions:\"Nobody Here\"";
    let words: Vec<_> = words.split('|').collect();
    let cold = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    put(dir.path(), stone, &sunstone("uncommon"));
    let with_item = cold.followed(&[stone.to_owned()].into()).unwrap();
    put(dir.path(), stone, &sunstone("rare"));
    put(dir.path(), port, &harbour(one, good));
    let with_table = cold.followed(&[port.to_owned()].into()).unwrap();
    assert!(with_table.loot_sources().table("gems").is_some());
    let rarity = |index: &ContentIndex| {
        let sources = index.loot_sources();
        sunstone_in(&sources)
            .facts
            .values(creature_filter::Facet::Rarity)
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(rarity(&with_item), "Uncommon");
    assert_eq!(rarity(&cold), "Rare");
    assert!(cold.loot_sources().table("gems").is_none());
    put(dir.path(), port, &harbour(one, docks));
    let mut index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    // Changing a package field cannot select that note for this campaign.
    index.link_words();
    assert_eq!(leads(&index, "Esker", None), "no Esker");
    put(shelf.path(), scout_path, &scout);
    let owner = crate::library::OwnerKey::Package(modules[0].id);
    index = index
        .follow_files(&[(owner, scout_path.to_owned())].into())
        .unwrap();
    assert_eq!(leads(&index, "Esker", None), "no Esker");
    for files in steps.chunk_by(|a, b| a.0 == b.0) {
        let what = files[0].0;
        for (_, path, text) in files {
            match text.is_empty() {
                true => std::fs::remove_file(dir.path().join(path)).unwrap(),
                false => put(dir.path(), path, text),
            }
        }
        // The answers that a page asked for follow the change too.
        index.note_faults();
        index.link_words();
        let changed = files.iter().map(|file| file.1.to_owned()).collect();
        let before = facts(&index, &words);
        let loot = index.loot_sources();
        let walks = folders_walked();
        let next = index.followed(&changed).unwrap();
        match what {
            "status beside copies"
            | "links to copies"
            | "plain note beside copies"
            | "edit beside a wrong file" => {
                assert_eq!(folders_walked(), walks, "{what}: no folder scan");
                assert_eq!(next.last_full_read, index.last_full_read, "{what}");
                let at = index.at_path(files[0].1).unwrap();
                assert_eq!(
                    next.changed_since(index.generation()),
                    Some([at].as_slice()),
                    "{what}"
                );
                if what == "edit beside a wrong file" {
                    assert!(next.broken_world.iter().any(|(path, _)| path == ferries));
                } else {
                    let first = index.duplicate_world.keys().next().unwrap();
                    let kept = next.duplicate_world.keys().next().unwrap();
                    assert!(
                        std::ptr::eq(first, kept),
                        "{what}: share the list of copies"
                    );
                }
            }
            "two new files with one id"
            | "alias beside copies"
            | "edit a copy"
            | "one of the two goes"
            | "a wrong file"
            | "a right file" => {
                assert!(folders_walked() > walks, "{what}: read all files");
                assert_ne!(next.last_full_read, index.last_full_read, "{what}");
            }
            _ => {}
        }
        assert_eq!(before, facts(&index, &words), "{what}: the old index stays");
        let fresh = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        assert_eq!(next.broken_world, fresh.broken_world, "{what}");
        assert!(
            next.files_seen == fresh.files_seen,
            "{what}: the stamps follow"
        );
        if what == "a missing link resolves" {
            let id = world::note_id("Notes/Nobody Here.md");
            assert_eq!(paths(&next, next.mentions_of(id)), [asked]);
            let wanted = (std::cmp::Reverse(1), "Nobody Here".to_owned());
            assert!(index.world_checks.requests().contains_key(&wanted));
            assert!(!next.world_checks.requests().contains_key(&wanted));
        }
        if what == "a package group appears" {
            let id = world::note_id("Notes/Oren Vale.md");
            assert_eq!(names(&fresh, fresh.members(id).to_vec()), ["Esker"]);
            assert_eq!(names(&next, next.members(id).to_vec()), ["Esker"]);
            let at = next
                .at_location(Folder::Package(modules[0].id), scout_path)
                .unwrap();
            assert_eq!(
                next.groups_of(&next.items[at].entry),
                [("Oren Vale".into(), next.position(id))]
            );
            // A campaign rename must not edit the package note.
            assert!(index.linking_candidates("oren vale").is_empty());
        }
        let order = |index: &ContentIndex| {
            let mut rows = vec![None; index.items.len()];
            for (at, item) in index.items.iter().enumerate() {
                let rank = index.place_in_order(at) as usize;
                assert!(rows[rank].replace(item.entry.path.clone()).is_none());
            }
            rows
        };
        assert_eq!(order(&next), order(&fresh), "{what}: order of all names");
        let sources = next.loot_sources();
        if matches!(
            what,
            "a table"
                | "a duplicate"
                | "a hidden edit"
                | "the first table goes"
                | "the last table goes"
                | "two tables"
                | "swap keys"
                | "both go"
                | "a plain table"
        ) {
            assert!(
                Arc::ptr_eq(&sources.items, &loot.items),
                "{what}: keep the item choices"
            );
        }
        let added = next.added_since(index.generation());
        match what {
            "a new note"
            | "a missing link resolves"
            | "a note before the others"
            | "a note in the middle"
            | "after a rename"
            | "make it again" => {
                let at = added.expect("an unambiguous plain note follows the other positions");
                assert_eq!(next.items[at].entry.path, files[0].1);
                assert_eq!(at, index.items.len());
                assert!(Arc::ptr_eq(&index.mention_matcher, &next.mention_matcher));
                assert!(Arc::ptr_eq(&sources, &loot));
                let names = next.changed_links(index.link_generation).unwrap();
                assert!(names.contains(&next.items[at].lower));
                assert!(names.contains(&next.items[at].entry.id.to_string()));
            }
            "a plain table" => {
                assert_eq!(added, next.at_path("Notes/Prices.md"));
                assert_eq!(sources.table("gems").unwrap().path, "Notes/Prices.md");
                assert!(!Arc::ptr_eq(&sources, &loot));
            }
            _ => assert_eq!(added, None, "{what}: no single plain addition"),
        }
        assert_eq!(
            sources,
            fresh.loot_sources(),
            "{what}: loot follows the file"
        );
        if what == "a wanted note" {
            let op = filters::Op::Mentions;
            let pier = next.at_path(wet).unwrap();
            for words in ["quay", "locations/lost pier.md"] {
                assert!(index.filter_options(op, words).is_empty());
                let found = next.filter_options(op, words);
                assert_eq!(found.len(), 1);
                assert_eq!(found.position(&next, pier), Some(0));
                let row = op.rows(&next, &found, 0..1, words).pop().unwrap();
                assert_eq!(row.value, "Lost Pier");
            }
        }
        match what {
            "words" | "a question" | "a status" | "a tag" => {
                assert!(
                    Arc::ptr_eq(&sources, &loot),
                    "{what}: keep the loot sources"
                );
            }
            "a table" | "the first table goes" => {
                assert_eq!(sources.table("gems").unwrap().path, port);
                assert!(sources.roll("gems").is_ok());
                let word = if what == "a table" { "Opal" } else { "Amber" };
                assert_eq!(sources.table("gems").unwrap().linked_words(2), Some(word));
            }
            "a duplicate" | "a hidden edit" => {
                assert_eq!(sources.table("gems").unwrap().path, old);
                assert!(sources.roll("gems").is_err());
            }
            "a name collision" => assert_ne!(sunstone_in(&loot).link, sunstone_in(&sources).link),
            "an alias collision" => assert_eq!(next.named_items("quay").count(), 2),
            "a place appears" => {
                let at = next.at_path("Events/Storm.md").unwrap();
                let place = next.at_path("Notes/Drowned Road.md").unwrap();
                assert_eq!(next.place_of(next.items[at].entry.id), Some(place));
            }
            "the last table goes" | "both go" => assert!(sources.table("gems").is_none()),
            "swap keys" => {
                assert_eq!(sources.tables[0].key, "coins");
                assert_eq!(sources.tables[0].path, port);
                assert_eq!(sources.tables[1].linked_words(2), Some("Quartz"));
                assert_eq!(loot.table("gems").unwrap().linked_words(2), Some("Opal"));
            }
            "an item" => assert_ne!(sunstone_in(&sources).facts, sunstone_in(&loot).facts),
            "an item alias" | "the alias goes" => {
                assert_ne!(sunstone_in(&sources).link, sunstone_in(&loot).link)
            }
            _ => {}
        }
        if what.starts_with("type ") || matches!(what, "a date" | "a loose date") {
            assert!(
                Arc::ptr_eq(&index.tables, &next.tables),
                "{what}: the names stay"
            );
            assert!(
                Arc::ptr_eq(&index.mention_matcher, &next.mention_matcher),
                "{what}: the matcher stays"
            );
            assert_eq!(
                next.changed_since(index.generation()),
                None,
                "{what}: regroup the list"
            );
            assert!(Arc::ptr_eq(&sources, &loot), "{what}: loot stays");
        }
        let (followed, loaded) = (facts(&next, &words), facts(&fresh, &words));
        for (key, expected) in &loaded {
            assert_eq!(followed.get(key), Some(expected), "{what}: {key}");
        }
        assert_eq!(followed.len(), loaded.len(), "{what}");
        for name in ["rook", "lost pier", "far pier", "ferry"] {
            let mut found = paths(&next, next.linking_candidates(name));
            let mut expected = paths(&fresh, fresh.linking_candidates(name));
            found.sort();
            expected.sort();
            assert_eq!(found, expected, "{what}: the notes that name {name}");
        }
        index = next;
    }
    // A name in a link is a known word before it has a note, and while a note links it.
    let known = ["zyrrith", "vesna"].map(|name| index.spelling.contains(name));
    assert_eq!(known, [true, false]);
    // A file of a package follows too, and only that file.
    let mill = index.at_path("Locations/Old Mill.md").unwrap();
    put(
        shelf.path(),
        "Creatures/Bog Beast.md",
        &format!("{beast}\nIt smells of zylvark.\n"),
    );
    let next = Arc::new(index).checked().unwrap();
    assert_eq!(names(&next, next.search("zylvark")), ["Bog Beast"]);
    assert_eq!(next.items[mill].entry.path, "Locations/Old Mill.md");
    // The manifest can move, go missing and come back under a new name.
    use splat_campaign::trackers::RuleSource;
    let manifest = dir.path().join("Campaign.md");
    let saved = std::fs::read_to_string(&manifest).unwrap();
    std::fs::remove_file(manifest).unwrap();
    let missing = next.followed(&["Campaign.md".into()].into()).unwrap();
    assert!(missing.manifest(&campaign).unwrap_err().contains("missing"));
    put(dir.path(), "Adventure.md", &saved);
    let moved = missing.followed(&["Adventure.md".into()].into()).unwrap();
    assert_eq!(moved.manifest(&campaign).unwrap(), "Adventure.md");
    let other = Campaign::local(campaign.id, "Elsewhere", shelf.path());
    assert!(moved.manifest(&other).is_err());
    let other = Campaign::local(Uuid::new_v4(), "Another campaign", dir.path());
    assert!(moved.manifest(&other).is_err());
    std::fs::rename(
        dir.path().join("Adventure.md"),
        dir.path().join("Campaign.md"),
    )
    .unwrap();
    // A load reads no symbolic link, so a file that becomes one is gone.
    #[cfg(unix)]
    {
        let (file, moved) = ("Creatures/Bog Beast.md", dir.path().join(".moved"));
        std::fs::rename(shelf.path().join(file), &moved).unwrap();
        std::os::unix::fs::symlink(moved, shelf.path().join(file)).unwrap();
        let next = next.checked().unwrap();
        assert!(next.search("zylvark").is_empty());
        let fresh = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        assert_eq!(facts(&next, &words), facts(&fresh, &words));
    }
    // A template repair while Splat keeps focus also clears that file from Lookup's faults.
    let template = "Sessions/Templates/NPC.md";
    let other = "Places/Quay.md";
    for path in [template, other] {
        splat_campaign::file_batch::outside::create(dir.path().join(path), [0xff]).unwrap();
    }
    let broken = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    let faults = |index: &ContentIndex| {
        [template, other].map(|path| {
            (
                index.broken_world.iter().any(|(p, _)| p == path),
                index.errors.iter().any(|message| message.contains(path)),
            )
        })
    };
    assert_eq!(faults(&broken), [(true, true); 2], "both unreadable files");
    std::fs::write(dir.path().join(template), "## Their secret\n").unwrap();
    let templates = [crate::session_notes::TEMPLATES.into()].into();
    let repaired = broken.followed(&templates).unwrap();
    assert_eq!(
        faults(&repaired),
        [(false, false), (true, true)],
        "only Quay is unreadable"
    );
    assert!(repaired.template_hints.previews["npc"].is_ok());
    std::fs::write(dir.path().join(template), [0xff]).unwrap();
    let again = repaired.followed(&templates).unwrap();
    assert_eq!(faults(&again), [(true, true); 2]);
    assert_eq!(again.errors, broken.errors);
    // Malformed properties affect the catalogue even with a readable template preview.
    let bad = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
    std::fs::write(dir.path().join(template), bad).unwrap();
    let malformed = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    assert!(malformed.template_hints.previews["npc"].is_ok());
    assert_eq!(faults(&malformed), [(true, true); 2]);
    let preview_npc = |index: &ContentIndex| world::npc_destination(index, "Rowan");
    let problem = preview_npc(&malformed).unwrap_err();
    assert!(problem.contains("NPC.md") && problem.contains("properties"));
    // A Save from an older preview sees the same fault even before the next scan.
    let stale = world::create_placed(
        &campaign,
        Some(&repaired),
        None,
        "Rowan",
        &world::WorldType::NPC,
        "",
    );
    let mut refusal = stale.err();
    assert!(matches!(&refusal, Some(world::CreateError::Template(_, why)) if why == &problem));
    assert!(world::destination(&malformed, "Tower", &world::WorldType::LOCATION).is_ok());
    std::fs::write(dir.path().join(template), "## Their secret\n").unwrap();
    let fixed = malformed.followed(&templates).unwrap();
    world::CreateError::follow(&mut refusal, &fixed);
    assert!(refusal.is_none());
    assert!(preview_npc(&fixed).is_ok());
    assert_eq!(
        faults(&fixed),
        [(false, false), (true, true)],
        "repaired properties"
    );
    std::fs::write(dir.path().join(template), bad).unwrap();
    let broken = fixed.followed(&templates).unwrap();
    assert_eq!(faults(&broken), [(true, true); 2]);
    // The same repair outside the campaign never needs another catalogue read.
    let away = tempfile::tempdir().unwrap();
    let file = away.path().join("Templates/NPC.md");
    splat_campaign::file_batch::outside::create(&file, [0xff]).unwrap();
    let field = crate::session_notes::FOLDER_FIELD;
    let text = splat::content::formats::patch_model(
        &saved,
        &[(field, Some(away.path().to_str().unwrap().into()))],
    )
    .unwrap();
    put(dir.path(), "Campaign.md", &text);
    let external = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    assert!(external.template_hints.previews["npc"].is_err());
    std::fs::write(&file, "## The quay\n").unwrap();
    let followed = external.followed(&templates).unwrap();
    assert!(followed.template_hints.previews["npc"].is_ok());
    assert_eq!(followed.last_full_read, external.last_full_read);
    assert_eq!(followed.errors, external.errors);
    std::fs::write(&file, "---\nsplat_id: copied\n---\n").unwrap();
    let copied = followed.followed(&templates).unwrap();
    assert!(preview_npc(&copied).unwrap_err().contains("splat_id"));
    std::fs::write(
        &file,
        "---\nowner: {{title}}, {{campaign}}\n---\n## The quay\n",
    )
    .unwrap();
    let usable = copied.followed(&templates).unwrap();
    assert!(preview_npc(&usable).is_ok());
    assert_eq!(usable.last_full_read, followed.last_full_read);

    // Losing the configured folder is not the same as having no template for this type.
    let parked = tempfile::tempdir().unwrap();
    let moved = parked.path().join("Away");
    std::fs::rename(away.path(), &moved).unwrap();
    let missing = load(&campaign);
    let npc = &world::WorldType::NPC;
    let path = away.path().to_str().unwrap();
    let preview = |index: &ContentIndex| world::destination(index, "Rowan", npc);
    assert!(
        preview(&missing).is_err_and(|why| why.contains(path)),
        "name the missing folder at load"
    );
    let checked = Arc::new(followed).checked().unwrap();
    assert!(
        preview(&checked).is_err_and(|why| why.contains(path)),
        "name it on the next scan"
    );
    let make = || world::create_placed(&campaign, None, None, "Rowan", npc, "");
    assert!(
        make().is_err_and(|why| why.message().contains(path)),
        "no local substitute"
    );
    assert!(!dir.path().join("NPCs/Rowan.md").exists());
    let plain = &world::WorldType::NONE;
    let made = world::create_placed(&campaign, Some(&missing), None, "Tide", plain, "").unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(made.relative)).unwrap(),
        "# Tide\n"
    );
    assert_eq!(missing.timeline_folder, None);
    // A write must not use a reading that the folder came too late for. The sync brings the settings
    // first, and the folder during the reading that follows them.
    put(dir.path(), "Campaign.md", &format!("{text}\nA new line.\n"));
    let found = missing.changed_on_disk(None).0;
    assert!(matches!(found, Changed::Notes(_)), "{found:?}");
    let [from, to] = [moved.clone(), away.path().to_owned()];
    load::WHILE_READING.set(Some(Box::new(move || std::fs::rename(from, to).unwrap())));
    let late = Arc::new(missing).checked().unwrap();
    assert_eq!(late.timeline_folder.as_deref(), Some(away.path()));
    // The same while Splat follows a change to one note.
    std::fs::rename(away.path(), &moved).unwrap();
    let parted = load(&campaign);
    put(dir.path(), "Tide.md", "# Tide\n\nIt is high.\n");
    let Changed::Notes(files) = parted.changed_on_disk(None).0 else {
        panic!("one note changed");
    };
    std::fs::rename(&moved, away.path()).unwrap();
    let followed = parted.follow_files(&files).unwrap();
    assert_eq!(followed.timeline_folder.as_deref(), Some(away.path()));
    std::fs::rename(away.path(), &moved).unwrap();
    let missing = load(&campaign);
    std::fs::rename(&moved, away.path()).unwrap();
    // The folder can come in the middle of a reading, between its look for the folder and for the
    // templates.
    let mut between = missing.clone();
    let back = Arc::new(missing).checked().unwrap();
    between.template_hints = back.template_hints.clone();
    for index in [Arc::clone(&back), Arc::new(between).checked().unwrap()] {
        assert_eq!(index.timeline_folder.as_deref(), Some(away.path()));
        assert!(Arc::ptr_eq(&index.checked().unwrap(), &index), "once");
    }
    assert_eq!(preview(&back).unwrap(), "NPCs/Rowan.md");
    assert!(make().unwrap().text().contains("## The quay"));
    let invalid = splat::content::formats::patch_model(&saved, &[(field, Some(7.into()))]).unwrap();
    put(dir.path(), "Campaign.md", &invalid);
    let wrong = load(&campaign);
    let problem = "session folder must be text";
    assert!(world::destination(&wrong, "Sorrel", npc).is_err_and(|why| why.contains(problem)));
    assert!(
        world::create_made(&campaign, "Sorrel", npc, "").is_err_and(|why| why.contains(problem))
    );
    assert!(!dir.path().join("NPCs/Sorrel.md").exists());
    // With no settings file there is no session folder to wait for.
    std::fs::remove_file(dir.path().join("Campaign.md")).unwrap();
    let none = Arc::new(load(&campaign));
    assert!(Arc::ptr_eq(&none.checked().unwrap(), &none));

    // A new Library NPC needs only its campaign creature, even with a built-in namesake.
    let path = "Creatures/Aboleth.md";
    let (_dir, campaign) = campaign_with(&[(path, &creature("Aboleth", ""))]);
    crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
    let before = load(&campaign);
    let source = before.at_path(path).unwrap();
    let made = world::make_npc_note(&campaign, Some(&before), &before.items[source].entry).unwrap();
    let next = before.followed(&[made.relative].into()).unwrap();
    assert_eq!(
        next.last_full_read, before.last_full_read,
        "the NPC needs no full read"
    );
    let npc = &next.items[next.position(made.id).unwrap()].entry;
    assert_eq!(next.world_target(npc, "creature"), Some(source));
    let built_in = next
        .titled("aboleth")
        .find(|&at| next.items[at].is_builtin())
        .unwrap();
    assert_eq!(next.items[built_in].source_label(), Some(BUILTIN_SHORT));
    let words = ["aboleth", "type:npc"];
    assert_eq!(facts(&next, &words), facts(&load(&campaign), &words));

    // A replaced root cannot supply a template, even one that appeared after the preview.
    let root = &campaign.path;
    let own = std::fs::read_to_string(root.join("Campaign.md")).unwrap();
    let other = own.replace(&campaign.id.to_string(), &Uuid::new_v4().to_string());
    let npc = &world::WorldType::NPC;
    assert!(!world::uses_template(&next, npc));
    put(root, template, "## Someone else’s secret\n");
    let promised = load(&campaign);
    assert!(world::uses_template(&promised, npc));
    let create = |index| world::create_placed(&campaign, index, None, "Fern", npc, "");
    put(root, "Campaign.md", "");
    assert!(create(Some(&next)).is_err(), "empty settings need repair");
    put(root, "Campaign.md", &other);
    assert!(create(None).is_err(), "no permission from an unseen folder");
    assert!(create(Some(&promised)).is_err(), "no silent substitution");
    assert!(!root.join("NPCs/Fern.md").exists());
    let starter = create(Some(&next));
    assert!(
        starter.is_ok(),
        "an explicit note needs no foreign template"
    );
    let text = std::fs::read_to_string(root.join("NPCs/Fern.md"));
    assert!(text.is_ok_and(|s| s.contains("## Secrets") && !s.contains("Someone else’s secret")));
    assert_eq!(
        std::fs::read_to_string(root.join("Campaign.md")).unwrap(),
        other
    );

    // Losing a setting already read is different from opening a folder of ordinary notes.
    let configured = splat::content::formats::patch_model(
        &own,
        &[(field, Some(away.path().to_str().unwrap().into()))],
    )
    .unwrap();
    put(root, "Campaign.md", &configured);
    let external = Arc::new(load(&campaign));
    assert!(world::uses_template(&external, npc));
    std::fs::remove_file(root.join("Campaign.md")).unwrap();
    let make =
        |index: &ContentIndex| world::create_placed(&campaign, Some(index), None, "Brynn", npc, "");
    assert!(
        make(&external).is_err_and(|why| why.message().contains("Campaign.md")),
        "do not switch folders when the settings disappear"
    );
    let absent = external.checked().unwrap();
    let unavailable = |index: &ContentIndex| {
        world::destination(index, "Bay", npc).is_err_and(|why| why.contains("Campaign.md"))
    };
    assert!(unavailable(&absent), "keep the settings error on refresh");
    let again = ContentIndex::load_after(&[], Some(&campaign), Some(&absent)).unwrap();
    assert!(unavailable(&again), "a second refresh still needs settings");
    assert!(!root.join("NPCs/Brynn.md").exists());
    put(root, "Campaign.md", &configured);
    let restored = absent.checked().unwrap();
    assert!(make(&restored).is_ok_and(|note| note.text().contains("## The quay")));
}

#[test]
fn one_letter_a_word_and_a_typo_find_names_before_texts() {
    let hidden = "The gate.\n\n<!-- vesperbell -->\n%% vesperbell %%\n";
    let alias = "  type: location\n  aliases: [Iron Door]";
    let (_dir, campaign) = campaign_with(&[
        (
            "Creatures/Ashwolf.md",
            &format!("{}\nThe 川 beast.\n", creature("Ashwolf", "")),
        ),
        ("Bad Wolf.md", "# Bad Wolf\n\nA story.\n"),
        ("Werewolf Lore.md", "# Werewolf Lore\n\nSilver.\n"),
        ("Harbor.md", "# Harbor\n\nThe smugglers hide here.\n"),
        ("Smuggler Den.md", "# Smuggler Den\n\nA quiet room.\n"),
        ("Market.md", "# Market\n\nSmuglers sell here.\n"),
        ("Bell.md", hidden),
        ("Keep.md", &new_world("Keep", alias, "Locked.\n")),
        (
            "Gull.md",
            "---\naliases: Lighthouse\ntags: [saltwatch]\n---\n# Gull\n",
        ),
        ("Azure 2.md", "# Azure 2\n\nOn the 川.\n"),
        ("Azure 10.md", "# Azure 10\n"),
    ]);
    let index = load(&campaign);
    let own = |words: &str| {
        let found = index.search(words).into_iter();
        names(&index, found.filter(|&at| index.items[at].is_private()))
    };
    for (words, expected) in [
        ("smugglers", &["Smuggler Den", "Harbor"][..]),
        // A fault in the text counts when nothing fits as typed.
        ("smugglrs", &["Smuggler Den", "Harbor", "Market"]),
        ("hide smugglers", &["Harbor"]),
        ("vesperbell", &[]),
        ("iron door", &["Keep"]),
        ("saltwatch", &["Gull"]),
        ("azure", &["Azure 2", "Azure 10"]),
        // One character of another script can be a word.
        ("川", &["Ashwolf", "Azure 2"]),
    ] {
        assert_eq!(own(words), expected, "{words}");
    }
    let first = |words: &str| names(&index, index.search(words).into_iter().take(1)).join("");
    for (words, expected) in [
        ("fireball", "Fireball"),
        ("wolf", "Wolf"),
        ("firebal", "Fireball"),
        ("powdered rhubarb leaf", "Acid Arrow"),
        ("healing potion", "Potion of Healing"),
        ("potoin of healng", "Potion of Healing"),
    ] {
        assert!(
            first(words).starts_with(expected),
            "{words}: {}",
            first(words)
        );
    }
    let wolves = names(&index, index.search("wolf"));
    let place = |name: &str| wolves.iter().position(|other| other == name).unwrap();
    let order = [
        "Wolf",
        "Ashwolf",
        "Bad Wolf",
        "Dire Wolf",
        "Werewolf",
        "Winter Wolf",
        "Werewolf Lore",
    ];
    assert!(order.map(place).is_sorted(), "{wolves:?}");
    assert_eq!(
        names(&index, index.world_files("川").positions()),
        ["Azure 2"]
    );
    // One letter finds names, and not every text that has it.
    let found = names(&index, index.search("z"));
    assert!(!found.is_empty() && found.iter().all(|name| name.to_lowercase().contains('z')));
    let every = index.search_best("fire", usize::MAX);
    assert_eq!(index.search_best("fire", 4), every[..4]);
    let line = |words: &str| {
        let mut lookup = lookup_in(index.clone(), &campaign);
        lookup.set_query(words);
        lookup.result_row(0).unwrap().line.unwrap()
    };
    let leaf = line("powdered rhubarb leaf");
    assert!(leaf.contains("powdered rhubarb leaf"), "{leaf}");
    // A match in the title needs no line, so the row says what the spell is. A fact shows itself.
    let title = line("fireball");
    assert!(title.starts_with("A bright streak flashes"), "{title}");
    assert_eq!(line("fireball evocation"), "Level 7 Evocation");
}

/// Lookup finds by the same table as the Library. The person comes before the sessions that name
/// them, and the canvas finds the notes in the same order.
#[test]
fn the_words_of_a_dm_find_what_the_dm_means() {
    use crate::test_support::searches;
    let dir = tempfile::tempdir().unwrap();
    searches::write_campaign(dir.path());
    let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
    let mut lookup = lookup_in(load(&campaign), &campaign);
    let titles = |lookup: &mut Lookup, words: &str| -> Vec<_> {
        lookup.set_query(words);
        lookup.here.seen.show_all = true;
        let rows = (0..lookup.result_count()).filter_map(|row| lookup.result_row(row));
        rows.map(|row| row.title).collect()
    };
    searches::check('K', |words| titles(&mut lookup, words));
    let index = lookup.index().unwrap().clone();
    searches::check('W', |words| {
        names(&index, index.world_files(words).positions())
    });

    let said = "The abbess said that a piercing cold keeps the drowned in the crypt.";
    let night = |at: u128| written(at, &format!("Session {at}"), said);
    lookup.set_written((1..=3).rev().map(night).collect());
    let who = "Sister Maelis Thorne";
    let nights = ["Session 3", "Session 2", "Session 1"];
    let first = [who, nights[0], nights[1], nights[2]];
    for words in ["abbess", "what did the abbess say"] {
        assert_eq!(titles(&mut lookup, words), first, "{words}");
    }
    // The words of the DM come before the text of a book, and before a fact that only starts so.
    for words in ["pierc", "abbess crypt"] {
        assert_eq!(titles(&mut lookup, words)[..3], nights, "{words}");
    }

    // A word and a number stand apart, but the name of a number and the number do not. The row shows
    // the line that has all the words, with the number whole.
    let coins = "Silver coins lay on a CR 1/4 crab.\n\nFog.\n\nThe silver key opened the gate.\n\n\
        The ogre is CR 1.\n\nThe needle trap has DC 15.\n\n\
        > - [x] Read the *sealed* letter\n\n1345. The siege began\n\n## Harbour bell\n\n| Toll | 3 gulls |\n| --- | --- |";
    lookup.set_written(vec![
        written(15, "Trap 15 (DC 16)", "Reeds, 1 DC 150 trap."),
        written(9, "Session 9: Island", "Reeds."),
        written(3, "Session 3: The Lantern", coins),
    ]);
    let traps = titles(&mut lookup, "dc 15");
    // Both have `DC 15` in the text.
    assert_eq!(traps[..2], ["The Long Causeway", "Session 3: The Lantern"]);
    assert!(!traps.contains(&"Trap 15 (DC 16)".to_owned()));
    assert_eq!(
        titles(&mut lookup, "lantern 3")[0],
        "Session 3: The Lantern"
    );
    for (words, line) in [
        ("silver key", "The silver key opened the gate."),
        ("cr 1", "The ogre is CR 1."),
        ("dc 15", "The needle trap has DC 15."),
        // The words of a line, without the marks of the file.
        ("sealed letter", "Read the sealed letter"),
        ("1345", "1345. The siege began"),
        ("harbour bell", "Harbour bell"),
        ("3 gulls", "Toll · 3 gulls"),
    ] {
        let titles = titles(&mut lookup, words);
        let row = titles
            .iter()
            .position(|title| title.starts_with("Session 3"));
        let row = lookup.result_row(row.unwrap()).unwrap();
        assert_eq!(row.line.as_deref(), Some(line), "{words}");
    }

    // Each kind of the results has the count that its press then shows.
    let fair = Written {
        place: WrittenIn::Event("fair".into()),
        ..written(9, "Winter fair", "A cold night in the port.")
    };
    lookup.set_written((1..=3).map(night).chain([fair]).collect());
    lookup.set_query("cold");
    let kinds = lookup.kinds().to_vec();
    let has = |kind| kinds.iter().any(|(of, _)| *of == kind);
    assert!(has(filters::Kind::Session) && has(filters::Kind::Event) && kinds.len() > 5);
    for (kind, count) in kinds {
        lookup.set_query("cold");
        lookup.show_kind(kind);
        assert_eq!(lookup.match_count(), count, "{kind:?}");
        assert!(lookup.kinds().is_empty(), "{kind:?} is chosen");
    }
}

/// The text of one entry, with the words that all the entries have.
struct Alone<'a>(&'a matching::SearchIndex, &'a matching::fts::Vocabulary);

impl matching::shelf::Texts for Alone<'_> {
    fn holding(
        &self,
        forms: &[matching::shelf::Form],
        of: Option<&matching::shelf::RoaringBitmap>,
    ) -> matching::shelf::RoaringBitmap {
        self.0.holding(forms, of)
    }

    fn vocabulary(&self, read: &mut dyn FnMut(&matching::fts::Vocabulary)) {
        read(self.1);
    }
}

/// The line and the text of each entry that a search reads.
fn read_alone(index: &ContentIndex) -> Vec<(usize, [String; 2])> {
    let items = index.items.iter().enumerate();
    let items = items.filter(|(_, item)| item.searched());
    let read = items.map(|(at, item)| {
        let own = item.is_note() || item.in_world();
        let prose = || crate::body_search::prose(&item.entry).to_lowercase();
        let text = if own {
            without_ids(&item.lower_body).into_owned()
        } else {
            prose()
        };
        let mut line = Vec::new();
        shelf_words(item, index.facets[at].as_ref(), &mut |words| {
            line.push(words.to_owned());
        });
        (at, [line.join("\n"), text])
    });
    read.collect()
}

/// The same search with each entry in an index of its own, so no other entry can change its answer.
fn found_alone(index: &ContentIndex, texts: &[(usize, [String; 2])], query: &str) -> Vec<usize> {
    use matching::asked::{Part, stem};
    let asked = Asked::read(query);
    let known: BTreeSet<&str> = texts
        .iter()
        .flat_map(|(_, texts)| texts.iter().flat_map(|text| matching::words(text)))
        .collect();
    // How many letters only one of the words has. One change makes two of them at most.
    let apart = |a: &str, b: &str| {
        let mut rest: Vec<_> = b.chars().collect();
        let new = a.chars().filter(|c| {
            let same = rest.iter().position(|other| other == c);
            same.map(|at| rest.swap_remove(at)).is_none()
        });
        new.count() + rest.len()
    };
    let parts = asked.parts.iter().map(|part| match part {
        Part::Word(words) | Part::Together(words) | Part::Number(.., words) => {
            let changes = match words.chars().count() {
                0..=3 => 0,
                4..=7 => 2,
                _ => 4,
            };
            let near = |known: &&&str| changes > 0 && apart(known, words) <= changes;
            let near = known.iter().filter(near).map(|near| stem(near));
            let stems: HashSet<_> = near.chain([stem(words)]).collect();
            let forms = known.iter().filter(|known| stems.contains(stem(known)));
            forms.copied().chain([&**words]).collect::<Vec<_>>()
        }
    });
    let parts: Vec<_> = parts.collect();
    let mut words = matching::fts::Vocabulary::default();
    words.add(parts.iter().flatten().copied());
    let one = |text: &str| matching::SearchIndex::new(1, |_, add| add(text));
    let read = texts.iter().filter(|(_, texts)| {
        let has = |word: &&str| texts.iter().any(|text| text.contains(word));
        parts.iter().all(|part| part.iter().any(has))
    });
    let read = read.map(|(at, [line, text])| {
        let shelf = Shelf {
            lines: one(line),
            ..Default::default()
        };
        let text = one(text);
        let answer = shelf.look(asked.clone(), &Alone(&text, &words), None);
        (*at, shelf, text, answer)
    });
    let read: Vec<_> = read.collect();
    let none = read.iter().all(|(.., answer)| answer.typed.is_empty());
    let found = read
        .into_iter()
        .filter_map(|(at, shelf, text, mut answer)| {
            shelf.look_close(&mut answer, &Alone(&text, &words), None, none);
            let item = &index.items[at];
            let rank = |_| shelf.rank(&answer, 0, item.entry.kind == "creature");
            Some((answer.found().next().map(rank)?, item.origin, at))
        });
    let mut found: Vec<_> = found.collect();
    found.sort_unstable_by_key(|&(rank, origin, at)| (rank, origin, index.place_in_order(at)));
    found.into_iter().map(|(.., at)| at).collect()
}

/// The word index never changes what is found, or its order. Each query is read against every entry
/// alone too, and against the words of the notes without an index.
#[test]
fn the_indexed_search_finds_what_reading_every_item_finds() {
    let all: Vec<_> =
        "harbor|smugglers|mill|of|wolf|werewolf|river-gate|(old)|fire|Æther|café|x-ray"
            .split('|')
            .collect();
    let mut seed = 1016u64;
    let mut pick = |count: usize| {
        let mut words = Vec::new();
        for _ in 0..count {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            words.push(all[(seed >> 33) as usize % all.len()]);
        }
        words.join(" ")
    };
    let notes: Vec<(String, String)> = (0..60)
        .map(|at| {
            (
                format!("{at}.md"),
                format!("# {} {at}\n\n{}.\n", pick(2), pick(12)),
            )
        })
        .collect();
    let notes: Vec<_> = notes
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let (_dir, campaign) = campaign_with(&notes);
    let index = load(&campaign);
    let own = |query: &str| {
        let mut found = index.search(query);
        found.retain(|&at| index.items[at].is_private());
        found
    };
    for words in ["size:medium", "cr:1-3 size:medium", "class:wizard level:1"] {
        let facts = Asked::read(words).facts;
        let rows = index.tables.searched.iter().map(|at| at as usize);
        let expected: Vec<_> = rows
            .filter(|&at| facts.accepts_facts(index.facets[at].as_ref()))
            .collect();
        assert!(!expected.is_empty(), "{words}");
        matching::POSTINGS_READ.set(0);
        creature_filter::FACT_VISITS.set(0);
        let mut found = index.search(words);
        found.sort_unstable();
        assert_eq!(found, expected, "{words}");
        assert_eq!(
            (
                matching::POSTINGS_READ.get(),
                creature_filter::FACT_VISITS.get()
            ),
            (0, 0),
            "positions and facts read for {words}"
        );
    }
    let texts = read_alone(&index);
    let faults = "smuglers|wintr wolf|potoin of healng|cafe|spells";
    for query in faults.split('|') {
        let (found, every) = (index.search(query), found_alone(&index, &texts, query));
        assert_eq!(found, every, "{query}");
        assert!(!every.is_empty(), "{query}");
    }
    let queries = "wolf|olf|wolf harbor|the|(old|river-|x-ray|æther|zzzz|12|harbor 12|fi";
    let mut queries: Vec<_> = queries.split('|').map(str::to_owned).collect();
    queries.extend((0..12).map(|_| pick(2).to_lowercase()));
    let mut found_some = 0;
    for query in queries {
        let mut words: Vec<_> = query.split(' ').collect();
        if words.iter().any(|word| *word != "of") {
            words.retain(|word| *word != "of");
        }
        // Any place in the name or the path, and the start of a word in the text. All that the DM
        // typed can be anywhere.
        let in_text = |text: &str, word: &str| {
            let mut places = text.match_indices(word);
            places.any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
        };
        let fits = |&at: &usize| {
            let item = &index.items[at];
            let line = format!("{}\n{}", item.lower, item.entry.path.to_lowercase());
            let has = |word: &&str| line.contains(*word) || in_text(&item.lower_body, word);
            item.is_private() && (words.iter().all(has) || item.lower_body.contains(&query))
        };
        let named = |&at: &usize| {
            let name = &index.items[at].lower;
            words.iter().all(|word| name.contains(word))
        };
        let mut found = own(&query);
        assert!(
            found.is_sorted_by_key(|at| !named(at)),
            "{query}: names first"
        );
        found.sort_unstable();
        let every: Vec<_> = (0..index.items.len()).filter(fits).collect();
        assert_eq!(
            names(&index, found),
            names(&index, every.clone()),
            "{query}"
        );
        found_some += usize::from(!every.is_empty());
        let (found, every) = (index.search(&query), found_alone(&index, &texts, &query));
        assert_eq!(found, every, "{query}");
    }
    assert!(found_some > 15, "{found_some} searches find a note");
    for (fault, right) in [
        ("smuglers", "smugglers"),
        ("hrabor", "harbor"),
        ("cafe", "café"),
    ] {
        assert_eq!(
            names(&index, own(fault)),
            names(&index, own(right)),
            "{fault}"
        );
    }
}

#[test]
fn a_heading_opens_its_note_there_whatever_the_note_is() {
    let (dir, campaign) = campaign_with(&[
        (
            "Sessions/Session 1.md",
            &session(
                Uuid::new_v4(),
                "Crossing",
                "Fog.\n\n## Lantern bridge\n\nDark.",
            ),
        ),
        (
            "Keep.md",
            &new_world(
                "Keep",
                "  type: location",
                "Stone.\n\n## Floodgate\n\nRust.\n",
            ),
        ),
        (
            "Gate.md",
            "# Gate\n\n## Room #3\n\nA.\n\n## Twice\n\nB.\n\n## Twice\n\n![image](map.png)\n\nC.\n",
        ),
        ("Rules/Tide.md", "# Tide\n\n## Low water\n\nWalk.\n"),
        (
            "Toll.md",
            "# Toll\n\nNorth gate, as in [[Session 1]].\n\nHarbour\n-------\nSouth gate.\n\nThe ford is safe.\n\n## Jetty\n\n\
             Slipway\n-------\n\nEast gate.\n\n\
             ## Pier\n\n%% Mine.\n\n## Not here\n%%\nLast.\n",
        ),
        (
            "Quay.md",
            "# Quay\n\n## Steps\n\nWet.\n\n> ## Crane\n> Rust.\n\n- ## Winch\n\n  Rope.\n",
        ),
        (
            "Bell.md",
            "# Bell\n\n## Rope\n\n## Watch\n\n## Watch\n\n### Night\n\nD.\n",
        ),
        (
            "Fens.md",
            "# Fens\n\n## CR 1/4 beasts\n\nRats.\n\n## Ogres (CR 1)\n\nTwo.\n",
        ),
    ]);
    let index = load(&campaign);
    for (words, path, heading, line) in [
        (
            "lantern bridge",
            "Sessions/Session 1.md",
            "Lantern bridge",
            "Dark.",
        ),
        ("floodgate", "Keep.md", "Floodgate", "Rust."),
        ("flodgate", "Keep.md", "Floodgate", "Rust."),
        ("room #3", "Gate.md", "Room #3", "A."),
        ("low water", "Rules/Tide.md", "Low water", "Walk."),
        // The number is whole in the heading.
        ("cr 1", "Fens.md", "Ogres (CR 1)", "Two."),
        // A heading with a line under it in place of a number sign, with and without an empty line.
        ("harbour", "Toll.md", "Harbour", "South gate."),
        ("jetty", "Toll.md", "Jetty", ""),
        ("slipway", "Toll.md", "Slipway", "East gate."),
        ("pier", "Toll.md", "Pier", "Last."),
        // A heading in a quote or an item has no section.
        ("crane", "Quay.md", "Crane", ""),
        ("winch", "Quay.md", "Winch", ""),
    ] {
        let mut lookup = lookup_in(index.clone(), &campaign);
        lookup.set_query(words);
        let row = lookup.result_row(0).unwrap();
        assert_eq!(row.title, heading);
        assert_eq!(row.detail, format!("Heading in {path}"));
        assert_eq!(row.line.as_deref().unwrap_or_default(), line, "{words}");
        let open = lookup.reading_file().unwrap();
        assert_eq!(
            (open.path.as_str(), open.heading.as_deref()),
            (path, Some(heading))
        );
        assert_eq!(
            row.file,
            Some(open),
            "the row's acts use the place that opens"
        );
        // The link that the row copies leads back to the heading.
        let at = index.at_path(path).unwrap();
        let link = index.link_to_section(at, Some(heading));
        let mut lookup = lookup_in(index.clone(), &campaign);
        let link = link.trim_matches(['[', ']']);
        let to = card::Destination::from_note(Some(&index), link, None);
        assert!(lookup.open_destination(&to), "{link}");
        let open = lookup.reading_file().unwrap();
        assert_eq!(
            (open.path.as_str(), open.heading.as_deref()),
            (path, Some(heading)),
            "{link}"
        );
    }
    // Two sections with one name open by their place, and have no link of their own. Each says its
    // own first words, also words under a heading in it.
    for (words, lines) in [
        ("twice", [Some("B."), Some("C.")]),
        ("watch", [None, Some("D.")]),
    ] {
        let mut lookup = lookup_in(index.clone(), &campaign);
        lookup.set_query(words);
        for (row, line) in lines.into_iter().enumerate() {
            lookup.preview_result(lookup.results(), row);
            let shown = lookup.result_row(row).unwrap();
            assert!(shown.file.is_none());
            assert_eq!(shown.line.as_deref(), line, "{words} {row}");
            assert!(
                matches!(&lookup.here.seen.target, Some(Passage::Section { index, .. }) if *index == row + 1)
            );
        }
    }

    // A series of new files arrives in reverse order. A snapshot already
    // showing their headings must keep the same rows when another arrives.
    let add = |index: &ContentIndex, n: usize| {
        let path = format!("Watchtower {n:02}.md");
        put(
            dir.path(),
            &path,
            "## Sealmark\n\nOne.\n\n## Sealmark\n\nTwo.\n",
        );
        let next = index.followed(&[path].into()).unwrap();
        assert_eq!(
            next.added_since(index.generation()),
            Some(index.items.len())
        );
        next
    };
    let old = (1..=40).rev().fold(index, |index, n| add(&index, n));
    let files = old.world_files("watchtower");
    let next = add(&old, 0);
    assert_eq!(files.len(), 40);
    assert_eq!(files.get(0), Some(old.at_path("Watchtower 01.md").unwrap()));
    for (index, start) in [(old, 1), (next, 0)] {
        let mut lookup = lookup_in(index, &campaign);
        lookup.set_query("sealmark");
        for n in start..=40 {
            let path = format!("Watchtower {n:02}.md");
            let at = lookup.index.as_ref().unwrap().at_path(&path).unwrap();
            for slot in [0, 1] {
                let row = (n - start) * 2 + slot;
                let (matches, hit) = lookup.hit(row).unwrap();
                assert_eq!(hit, Hit::Heading(at, slot));
                assert_eq!(matches.hits.row_of(hit), Some(row));
            }
        }
    }
}

/// The second line is what the reader shows: no comment, and no word of Splat's own fields.
#[test]
fn each_kind_of_result_has_a_second_line() {
    let written_as = |kind: &str, name: &str, fields: &str, body: &str| {
        let id = Uuid::new_v4();
        let fields = format!("splat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n{fields}\n");
        splat::content::formats::fixture("Fixture.md", &fields, &format!("\n{body}\n")).unwrap()
    };
    let shield =
        "splat_item: {category: armor, armor: {base_ac: '14'}, mass: {value: 3, unit: lb}}";
    let pack = "splat_item: {key: 'my_homebrew:items/backpack'}";
    let secret = "~~~\nBook data.\n~~~\n\nVisible clue %%secret name%%\n\n%%\nMore secrets.\n%%";
    let (_dir, campaign) = campaign_with(&[
        (
            "Rules/Gate.md",
            &written_as("rule", "Moon Gate", "splat_rule: {}", secret),
        ),
        (
            "Items/Shield.md",
            &written_as("item", "Moon Shield", shield, "Bright."),
        ),
        (
            "Items/Pack.md",
            &written_as("container", "Moon Pack", pack, "A starting setup."),
        ),
        (
            "NPCs/Warden.md",
            &new_world("Moon Warden", "  type: npc", "Keeps the gate.\n\nOld.\n"),
        ),
        ("Tide.md", "# Moon Tide\n\n%%hidden%%\n\nHigh at dusk.\n"),
        (
            "Crew.md",
            "# Moon Crew\n\n[[eb98fadc-a570-8714-b91f-76ce340e3ed1]]\n\nThree sailors.\n",
        ),
        (
            "Sessions/Session 1.md",
            &session(
                Uuid::from_u128(1),
                "Moon Landing",
                "The pier.\n\n## Moon Landing\n\n## Moon Landing party",
            ),
        ),
    ]);
    let mut lookup = lookup_in(load(&campaign), &campaign);
    let landing = "%%\nThe Moon Landing is a zarquon.\n%%\n\n## Start\n\nThe pier.";
    let eclipse = Written {
        detail: "Timeline · 1 hour · The pier".into(),
        place: WrittenIn::Event("eclipse".into()),
        ..written(2, "Moon Eclipse", "The pier\n\nAll lamps fail.")
    };
    lookup.set_written(vec![written(1, "Moon Landing", landing), eclipse]);
    lookup.set_query("zarquon");
    let found = (0..lookup.result_count()).filter_map(|row| lookup.result_row(row));
    assert!(
        !found
            .map(|row| row.title)
            .any(|title| title == "Moon Landing")
    );
    // The id of a link is no word of the note.
    let mut titles = |words: &str| -> Vec<_> {
        lookup.set_query(words);
        lookup.here.seen.show_all = true;
        let rows = (0..lookup.result_count()).filter_map(|row| lookup.result_row(row));
        rows.map(|row| row.title).collect()
    };
    assert!(!titles("fadc").contains(&"Moon Crew".to_owned()));
    // The heading with the title of its session has no row beside that of the session.
    let landing = titles("moon landing");
    assert_eq!(landing[..2], ["Moon Landing", "Moon Landing party"]);
    assert!(!landing[2..].contains(&landing[0]));
    for (title, line) in [
        ("Moon Crew", "Three sailors."),
        ("Moon Eclipse", "All lamps fail."),
        ("Moon Gate", "Visible clue"),
        ("Moon Landing", "The pier."),
        ("Moon Pack", "A starting setup."),
        ("Moon Shield", "Armor · AC 14 · Weight 3 lb"),
        ("Moon Tide", "High at dusk."),
        ("Moon Warden", "Keeps the gate."),
    ] {
        lookup.set_query(title);
        let row = lookup.result_row(0).unwrap();
        assert_eq!(
            (row.title.as_str(), row.line.as_deref()),
            (title, Some(line))
        );
        assert!(!row.detail.contains(line), "{title}: {}", row.detail);
    }
    // The facts of an event say its place, so a match there adds nothing.
    lookup.set_query("pier");
    let mut rows = (0..lookup.result_count()).filter_map(|row| lookup.result_row(row));
    let eclipse = rows.find(|row| row.title == "Moon Eclipse").unwrap();
    assert_eq!(eclipse.line.as_deref(), Some("All lamps fail."));
    // The tables of a book keep their data in comments, which no row shows.
    lookup.set_query("Barbarian Progression");
    let row = lookup.result_row(0).unwrap();
    assert_eq!(row.title, "Barbarian Progression");
    assert_eq!(row.line.unwrap_or_default(), "");
    // The card of a link has the same facts.
    let index = lookup.index().unwrap();
    let shield = index.at_path("Items/Shield.md").unwrap();
    let Some(card::Card::Object(card)) = index.card(&index.object_at(shield, None)) else {
        panic!("the card of the shield");
    };
    let facts = card
        .facts()
        .iter()
        .map(|(label, value)| format!("{label} {value}"));
    let said = std::iter::once(card.kind.clone())
        .chain(facts)
        .collect::<Vec<_>>();
    assert_eq!(said.join(" · "), "Armor · AC 14 · Weight 3 lb");

    // Either session title hides the same heading. An event title does not.
    let same = written(3, "MOON LANDING", "");
    let other = written(1, "Harbour", "");
    let event = Written {
        place: WrittenIn::Event("landing".into()),
        ..written(4, "Moon Landing", "")
    };
    lookup.set_written(vec![written(1, "Moon Landing", ""), same, event]);
    let headings = |lookup: &mut Lookup, query: &str| {
        lookup.search_for(query);
        let found = lookup.matches().unwrap();
        (0..found.hits.len())
            .filter_map(|row| match found.hit(row).unwrap() {
                Hit::Heading(_, n) => Some(n),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(headings(&mut lookup, "moon landing"), [2]);
    assert!(lookup.replace_written(vec![other]));
    let one_left = headings(&mut lookup, "moon landing");
    assert!(lookup.replace_written(vec![written(3, "Harbour", "")]));
    assert_eq!(headings(&mut lookup, "moon landing"), [1, 2]);
    let before = lookup.matches().unwrap().source.clone();

    // A file edit moves the heading to another slot before its written title changes.
    let path = "Sessions/Session 1.md";
    let text = session(
        Uuid::from_u128(1),
        "Moon Landing",
        "## Harbour\n\n## Moon Landing",
    );
    splat_campaign::file_batch::outside::write(campaign.path.join(path), &text).unwrap();
    let next = lookup
        .index()
        .unwrap()
        .followed(&[path.to_owned()].into())
        .unwrap();
    lookup.take_index(next);
    assert!(headings(&mut lookup, "harbour").is_empty());
    assert_eq!(headings(&mut lookup, "moon landing"), [2]);
    assert!(lookup.replace_written(vec![written(1, "Moon Landing", "")]));
    assert!(headings(&mut lookup, "moon landing").is_empty());
    let earlier = before.find("moon landing".into());
    let at = earlier.source.index.at_path(path).unwrap();
    assert!(earlier.hits.row_of(Hit::Heading(at, 1)).is_some());
    assert_eq!(one_left, [2], "one session still has this title");
}

#[test]
fn session_links_show_the_relative_file_only_for_namesakes() {
    let harbor = || session(Uuid::new_v4(), "Harbor", "Boats.");
    let (_dir, campaign) = campaign_with(&[
        ("Sessions/Harbor.md", &harbor()),
        ("Sessions/South/Harbor.md", &harbor()),
        (
            "Sessions/Watch.md",
            &session(Uuid::new_v4(), "Watch", "Dusk."),
        ),
    ]);
    let index = load(&campaign);
    for (file, label) in [
        ("Harbor.md", "Session 1: Harbor (Harbor.md)"),
        ("South/Harbor.md", "Session 1: Harbor (South/Harbor.md)"),
        ("Watch.md", "Session 1: Watch"),
    ] {
        let target = format!("Sessions/{file}");
        let WikiLink::Link { words, .. } = index.wiki_link(&target, false, None) else {
            panic!("missing link to {target}");
        };
        assert_eq!(words, label);
        assert_eq!(leads(&index, &target, None), target);
    }
}

/// Where a link leads, in words: a path with its heading, or what else it is.
fn leads(index: &ContentIndex, words: &str, from: Option<&NoteFile>) -> String {
    let at = |heading: Option<String>| heading.map_or(String::new(), |words| format!("#{words}"));
    match index.resolve_link(words, from) {
        Go::Item(to, heading) => format!("{}{}", index.items[to].entry.path, at(heading)),
        Go::Own(heading) => format!("own{}", at(heading)),
        Go::Many(found, heading) => format!("{} notes{}", found.len(), at(heading)),
        Go::Missing(words) => format!("no {words}"),
        Go::Timeline(id) => format!("event {id}"),
        Go::Canvas(name) => format!("canvas {name}"),
    }
}

#[test]
fn a_link_leads_to_the_one_note_that_it_names() {
    let headings = "# Verori\n\n## Culture\n\n## Fire | Ice\n\n## [Secret] door\n\n## Bell ^ref\n\n## Rest:  Day\u{a0}2\n";
    let docks = "  type: location\n  aliases: [Docks, Écho Quay]";
    let plain = load(&campaign_with(&[]).1);
    let at = plain.search("wolf")[0];
    let wolf = plain.items[at].entry.clone();
    let key = wolf.key.clone().unwrap();
    let copy = creature("Wolf", &format!("splat_origin: {{key: '{key}'}}\n"));
    let (dir, campaign) = campaign_with(&[
        ("Powers/Verori.md", headings),
        ("A/Twin.md", "One\n"),
        ("B/Twin.md", "Two\n"),
        ("Barge.md", "Top\n"),
        ("Boats/Barge.md", "Low\n"),
        ("NPCs/Rook.md", "Upper\n"),
        ("NPCs/rook.md", "Lower\n"),
        ("Room.md", "A room.\n\n## 3\n"),
        ("Canvases/Low water.canvas", "{}"),
        ("Bestiary.html.md", "# Bestiary.html\n"),
        ("Canvases/Low #1.canvas", "{}"),
        ("Room #3.md", "The third room.\n"),
        ("Harbour.md", &new_world("Harbour", docks, "")),
        (
            "Gull Tower.md",
            "---\naliases: Lighthouse\n---\n# Gull Tower\n",
        ),
        ("Beasts/Grey Wolf.md", &copy),
        (
            "Broken.md",
            "---\naliases: Lighthouse\ntags: harbor: north\n---\nKept words.\n",
        ),
    ]);
    let index = load(&campaign);
    let from = NoteFile::new(Uuid::nil(), "Powers/Verori.md");
    assert!(!WikiLink::attachment(
        "Bestiary.html",
        Some(&index),
        Some(&from)
    ));
    assert!(WikiLink::attachment(
        "Guide.html",
        Some(&index),
        Some(&from)
    ));
    for (words, expected) in [
        ("Bestiary.html", "Bestiary.html.md"),
        ("Verori#Culture", "Powers/Verori.md#Culture"),
        ("powers/verori", "Powers/Verori.md"),
        ("Twin", "2 notes"),
        ("Twin#3", "2 notes#3"),
        ("A/Twin", "A/Twin.md"),
        ("NPCs/Rook", "2 notes"),
        ("npcs/ROOK", "2 notes"),
        ("Room #3", "Room #3.md"),
        ("Room#3", "Room.md#3"),
        ("docks", "Harbour.md"),
        ("écho QUAY", "Harbour.md"),
        ("lighthouse", "Gull Tower.md"),
        ("Verori|these words", "Powers/Verori.md"),
        ("Culture", "no Culture"),
        ("Ver", "no Ver"),
        ("Timeline#^t-1", "event t-1"),
        ("#Culture", "own#Culture"),
        ("low water.canvas#Pier", "canvas Low water"),
        ("canvases/Low water.canvas", "canvas Low water"),
        ("../Canvases/Low water.canvas", "canvas Low water"),
        ("A/Low water.canvas", "no A/Low water.canvas"),
        ("../Low water.canvas", "no ../Low water.canvas"),
        ("Low water", "no Low water"),
        // A campaign's copy wins over the entry that it was made from.
        ("Wolf", "Beasts/Grey Wolf.md"),
        ("Grey Wolf", "Beasts/Grey Wolf.md"),
        (&key, &wolf.path),
        (&wolf.id.to_string(), &wolf.path),
    ] {
        assert_eq!(leads(&index, words, Some(&from)), *expected, "[[{words}]]");
        // A press opens the same note as the rule names.
        let mut lookup = lookup_in(index.clone(), &campaign);
        let opened = lookup.open_destination(&index.note_link(words, Some(&from)));
        let path = lookup.reading_file().map(|file| file.path);
        let one = expected.split_once(".md");
        let one = one.map(|(name, _)| format!("{name}.md"));
        if !words.starts_with('#') {
            assert_eq!(
                (path.as_deref(), opened),
                (one.as_deref(), !expected.starts_with("no")),
                "{words}"
            );
        }
    }
    // A path names one file, also when two notes have its name.
    let by_path = |target: &str, from: &NoteFile| {
        let link = card::PendingLink {
            target: target.into(),
            relative: true,
            from: Some(from.clone()),
        };
        match link.resolve(&index) {
            card::Destination::Object { path, .. } => path,
            card::Destination::Canvas(name) => format!("canvas {name}"),
            other => format!("{other:?}"),
        }
    };
    // A canvas too. The path stays exact when another folder differs only by its capitals.
    for (path, leads_to) in [
        ("../Barge.md", "Barge.md"),
        ("../NPCs/rook.md", "NPCs/rook.md"),
        ("../NPCs/Rook", "NPCs/Rook.md"),
        ("../canvases/Low%20water.canvas", "canvas Low water"),
        ("Low%20water.canvas#Pier", "canvas Low water"),
    ] {
        assert_eq!(by_path(path, &from), leads_to);
        // The reader goes by the words that it keeps for the link.
        let link = index.relative_link(path, Some(&from)).unwrap();
        let words = link.target(&index).unwrap();
        assert_eq!(leads(&index, &words, Some(&from)), leads_to);
    }
    // A path to another folder leads to no canvas, although a canvas has the name.
    for path in ["Gone.canvas", "../Low water.canvas"] {
        let gone = index.relative_link(&path.replace(' ', "%20"), Some(&from));
        assert_eq!(
            gone,
            Some(RelativeLink::Missing(path.into(), String::new()))
        );
    }
    // The folder of the sessions is beside the campaign.
    let root = dir.path();
    let session = NoteFile::session(root, &root.with_file_name("Played/1.md"));
    let up = format!("../{}/A/Twin", root.file_name().unwrap().to_str().unwrap());
    assert_eq!(by_path(&format!("{up}.md"), &session), "A/Twin.md");
    assert_eq!(leads(&index, &up, Some(&session)), "A/Twin.md");
    let gone = "../Played/A/Twin";
    assert_eq!(leads(&index, gone, Some(&session)), format!("no {gone}"));
    // An entry of a package leads to its package, though the campaign has a file at that path.
    let (shelf, modules) = package();
    for (path, name) in [("Barge.md", "Barge"), ("Rules/Dock.md", "Dock")] {
        put(shelf.path(), path, &creature(name, ""));
    }
    let shelved = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    let in_package = |path: &str| shelved.at_location(Folder::Package(modules[0].id), path);
    let (dock, barge) = (in_package("Rules/Dock.md"), in_package("Barge.md"));
    let dock = NoteFile::of(&shelved.items[dock.unwrap()].entry);
    let id = shelved.items[barge.unwrap()].entry.id.to_string();
    // From its folder, in other capitals, and from the top of its package.
    for path in ["../Barge.md", "../barge.md", "Barge.md"] {
        let link = shelved.relative_link(path, Some(&dock)).unwrap();
        assert_eq!(link.target(&shelved), Ok(id.clone()), "{path}");
    }
    for path in ["../Barge", "../barge"] {
        let wiki = shelved.resolve_link(path, Some(&dock));
        assert!(matches!(wiki, Go::Item(at, _) if Some(at) == barge));
    }
    // A file that only the campaign has.
    let link = shelved.relative_link("A/Twin.md", Some(&dock));
    let twin = shelved.at_path("A/Twin.md").unwrap();
    assert_eq!(link, Some(RelativeLink::Note(twin, String::new())));
    let canvases = |index: &ContentIndex, words: &str| {
        index
            .canvases_named(words)
            .map(|(_, at)| index.canvases()[at].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(canvases(&index, "low"), ["Low water"]);
    assert_eq!(canvases(&index, ".canvas"), ["Low water"]);
    // A canvas that comes or goes changes its links, also when another app does it.
    put(root, "Canvases/Neap.canvas", "{}");
    std::fs::remove_file(root.join("Canvases/Low water.canvas")).unwrap();
    assert_eq!(leads(&index, "Neap.canvas", None), "no Neap.canvas");
    let now = Arc::new(index.clone()).checked().unwrap();
    assert_eq!(leads(&now, "Neap.canvas", None), "canvas Neap");
    let gone = leads(&now, "Low water.canvas", None);
    assert_eq!(gone, "no Low water.canvas");
    assert!(now.link_generation > index.link_generation);
    assert_eq!(canvases(&now, ".canvas"), ["Neap"]);
    assert_eq!(canvases(&index, ".canvas"), ["Low water"]);
    // Bold words are a whole name. With two notes of that name they are a search.
    let mut lookup = lookup_in(index.clone(), &campaign);
    lookup.open_words("Room #3");
    assert_eq!(lookup.reading_file().unwrap().path, "Room #3.md");
    lookup.open_words("Twin");
    let titles = [0, 1].map(|row| lookup.result_row(row).unwrap().title);
    assert_eq!(
        (lookup.query(), titles),
        ("Twin", ["Twin"; 2].map(Into::into))
    );
    let broken = index.at_path("Broken.md").unwrap();
    assert!(index.items[broken].entry.body.contains("Kept words."));
    let fault = "Broken.md: The properties at the top of this note cannot be read (line 3).";
    assert!(index.errors.iter().any(|error| error.starts_with(fault)));
    let links = "[[Gone]] and [[Twin]] and [[A/Twin]]";
    assert_eq!(
        index.broken_link_count(links, &from),
        1,
        "a choice is not broken"
    );
    let verori = index.at_path("Powers/Verori.md").unwrap();
    assert_eq!(index.link_to(verori), "[[Verori]]");
    assert_eq!(
        index.link_to(index.at_path("A/Twin.md").unwrap()),
        "[[A/Twin|Twin]]"
    );
    // A heading with marks that a link cannot hold is named without them, and reads back.
    for (heading, _) in index.items[verori].headings() {
        let link = index.link_to_section(verori, Some(heading));
        let target = link.trim_matches(['[', ']']).split('|').next().unwrap();
        let Go::Item(at, Some(words)) = index.resolve_link(target, None) else {
            panic!("{link}");
        };
        assert_eq!(
            (at, LinkHeading::of_link(&words)),
            (verori, LinkHeading::heading(heading))
        );
    }
    for words in ["verori", "twin", "wolf", "fireball", "goblin"] {
        for at in index.search(words).into_iter().take(5) {
            let link = index.link_to(at);
            let target = link.trim_matches(['[', ']']).split('|').next().unwrap();
            assert_eq!(
                leads(&index, target, None),
                index.items[at].entry.path,
                "{link}"
            );
        }
    }
    // A stat block leads to one creature, the same for World and for the encounters. The names
    // and aliases of plain notes and second copies count.
    let stem = |name: &str| {
        let [stem, _] = plain.items[plain.search(name)[0]].file_keys();
        stem
    };
    let (hidden, book) = (stem("aboleth"), stem("owlbear"));
    put(dir.path(), "Beasts/Real.md", &creature("Signal", ""));
    put(dir.path(), &format!("Notes/{hidden}.md"), "No stats.\n");
    let twin = new_world("Lamp", "  aliases: [Wick]", "");
    put(dir.path(), "Lamp.md", &twin);
    put(dir.path(), "Lamp 2.md", &twin);
    let session = "session_id: 00000000-0000-4000-8000-000000000001\n";
    for (path, front, name) in [("Lit.md", "", "Torch"), ("Played.md", session, "Ember")] {
        let text = format!("---\n{front}aliases: [{name}]\n---\n");
        put(dir.path(), path, &text);
    }
    for name in ["Torch", "Wick", "Ember"] {
        let path = format!("Beasts/{name}.md");
        put(dir.path(), &path, &creature(name, ""));
    }
    let cast = [
        ("[[Torch]]".into(), None),
        ("Torch".into(), Some("Torch")),
        ("[[Wick]]".into(), None),
        ("[[Ember]]".into(), Some("Ember")),
        ("[[Signal]]".into(), None),
        ("[[Verori]]".into(), None),
        (format!("[[{hidden}]]"), None),
        ("[[Real]]".into(), Some("Signal")),
        ("Signal".into(), Some("Signal")),
        (format!("[[{book}]]"), Some("Owlbear")),
    ];
    for (n, (link, _)) in cast.iter().enumerate() {
        let npc = new_world(&format!("'{n}'"), &format!("  stat_block: '{link}'"), "");
        put(dir.path(), &format!("Cast/{n}.md"), &npc);
    }
    let index = load(&campaign);
    let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
    let walks = splat::content::work::folders_walked();
    let blocks = world_stat_blocks(&catalogue, &campaign);
    assert_eq!(
        splat::content::work::folders_walked(),
        walks,
        "stat block links use the campaign folder already read"
    );
    assert_eq!(blocks.len(), cast.len());
    for (npc, _, id) in blocks {
        let (link, expected) = &cast[npc.entry.name.parse::<usize>().unwrap()];
        let world = index.world_target(&npc.entry, "creature");
        let found = [id.and_then(|id| index.position(id)), world];
        let found = found.map(|at| Some(index.items[at?].entry.name.as_str()));
        assert_eq!(found, [*expected; 2], "{link}");
    }
}

#[test]
fn a_campaign_package_shares_the_campaign_repair() {
    let manifest = crate::library::note_text("Private", "package", Some("private"));
    let id = Uuid::new_v4();
    let words = world_file(id, "Watch", "type: npc", "Keep these words.");
    let middle = "Campaign Package/B.md";
    for (first, last) in [("A.md", "NPCs/C.md"), ("NPCs/A.md", "NPCs/C.md")] {
        let (dir, campaign) = campaign_with(&[
            ("Campaign Package/Package.md", &manifest),
            (first, &words),
            (middle, &words),
            (last, &words),
        ]);
        let index = load(&campaign);
        let copies = index.world_copies(id).unwrap();
        assert_eq!(copies.len(), 3, "{first}");
        let at = index.at_path(first).unwrap();
        let choices = world::reader::separations(&index.items[at], &index);
        assert_eq!(choices.len(), 3);
        for (copy, _, help) in &choices {
            assert_eq!(copy.count(), 3);
            assert_eq!(help, "2 files will still share the ID.");
        }
        let change = |path: &str| {
            let copy = copies.iter().find(|copy| copy.path() == path).unwrap();
            world::new_identity(&world::texts::Texts::default(), &campaign, copy, &[])
        };
        let changed = words.replace("Watch", "Gate");
        put(dir.path(), middle, &changed);
        assert!(change(first).is_err_and(|why| why.contains(middle)));
        let read = |path: &str| std::fs::read_to_string(dir.path().join(path)).unwrap();
        assert_eq!(read(first), words);
        assert_eq!(read(middle), changed);
        put(dir.path(), middle, &words);
        let selected = if first == "A.md" { first } else { middle };
        change(selected).unwrap();
        assert_ne!(crate::content_workspace::note_id(&read(selected)), Some(id));
        assert!(read(selected).contains("Keep these words."));
        assert_eq!(load(&campaign).world_copies(id).unwrap().len(), 2);
        assert_eq!(read(last), words);
    }
}

#[test]
fn registered_package_copies_count_but_wait_for_library() {
    let (shelf, modules) = package();
    let id = Uuid::new_v4();
    let text = world_file(id, "Watch", "type: npc", "");
    let (dir, campaign) = campaign_with(&[("Watch.md", &text)]);
    put(shelf.path(), "Watch.md", &text);
    put(shelf.path(), "More/Watch.md", &text);
    for count in [3, 2] {
        let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
        let at = index
            .at_location(Folder::Campaign, "Watch.md")
            .expect("campaign copy");
        let item = &index.items[at];
        let group = index.duplicate_copies(item).unwrap();
        assert_eq!(group[0].count(), count);
        assert!(world::reader::separations(item, &index).is_empty());
        let refused = world::new_identity(
            &world::texts::Texts::default(),
            &campaign,
            &group[0],
            &modules,
        );
        assert!(refused.is_err_and(|why| why.contains("Library")));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Watch.md")).unwrap(),
            text
        );
        if count == 3 {
            std::fs::remove_file(shelf.path().join("More/Watch.md")).unwrap();
        }
    }
}

/// An act keeps its file and heading, and finds that file again or says why not.
#[test]
fn a_row_acts_on_its_own_file_or_says_why_not() {
    let shelves = [package(), package()];
    let guard = creature("Guard", "");
    let mut modules = Vec::new();
    for (shelf, module) in &shelves {
        put(shelf.path(), "Creatures/Guard.md", &guard);
        modules.extend(module.iter().cloned());
    }
    let id = crate::content_workspace::note_id(&guard).unwrap();
    let keep = new_world("Keep", "  type: location", "Stone walls.\n");
    let gate = "# Gate\n\n## Floodgate\n\nRust.\n";
    let (dir, campaign) = campaign_with(&[
        ("Keep.md", &keep),
        ("Keep copy.md", &keep),
        ("Road.md", "Past the Keep.\n"),
        ("Gate.md", gate),
    ]);
    let index = ContentIndex::load(&modules, Some(&campaign)).unwrap();
    let copies = modules.iter().map(|module| EntryFile {
        folder: Folder::Package(module.id),
        path: "Creatures/Guard.md".into(),
        id,
        heading: None,
    });
    let found: Vec<_> = copies.map(|file| index.at_entry_file(&file)).collect();
    assert_eq!(found.iter().filter(|found| found.is_ok()).count(), 1);
    let refused = found.into_iter().find_map(Result::err).unwrap();
    assert!(refused.starts_with("Another file claims"), "{refused}");
    for path in ["Keep.md", "Keep copy.md"] {
        let at = index.at_path(path).unwrap();
        let file = index.entry_file(at).unwrap();
        assert_eq!(
            index.at_entry_file(&file),
            Ok(at),
            "each copy is its own file"
        );
        assert_eq!(index.at_file(file.id, path), Some(at));
        assert_eq!(index.at_file(file.id, "Elsewhere.md"), None);
        assert_eq!(index.duplicate_copies(&index.items[at]).unwrap().len(), 2);
        assert_eq!(paths(&index, index.mentions_of(file.id)), ["Road.md"]);
    }
    let mut section = index.entry_file(index.at_path("Gate.md").unwrap()).unwrap();
    section.heading = Some("Gone".into());
    assert!(index.at_entry_file(&section).unwrap_err().contains("Gone"));
    section.heading = Some("Floodgate".into());
    let other = EntryFile {
        id,
        ..section.clone()
    };
    assert!(
        index.at_entry_file(&other).is_err(),
        "a path does not stand for another note"
    );

    let mut lookup = lookup_in(index, &campaign);
    lookup.set_query("floodgate");
    let open = lookup.entry_to_open().unwrap();
    assert_eq!(
        (open.file, open.passage),
        (section, Some(Passage::Heading("Floodgate".into())))
    );
    // A link should reveal the exact heading again after the index changes.
    let at = lookup.index().unwrap().at_path("Gate.md").unwrap();
    let before = lookup.visit().unwrap();
    let row = lookup.here.highlight.unwrap();
    let link = lookup.reader.go(at, Some("Floodgate".into())).unwrap();
    lookup.follow_nav(link);
    lookup.open_results();
    let marked = |lookup: &Lookup| {
        assert_eq!(lookup.here.highlight, Some(row), "the linked heading");
        let file = lookup.result_row(row).unwrap().file.unwrap();
        assert_eq!(file.heading.as_deref(), Some("Floodgate"));
        assert!(!lookup.has_found_row(), "a link did not accept the search");
    };
    marked(&lookup);
    lookup.take_index(ContentIndex::load(&modules, Some(&campaign)).unwrap());
    lookup.refresh_matches();
    marked(&lookup);
    lookup.go(Step::Back);
    assert_eq!(
        lookup.visit(),
        Some(before),
        "expansion did not add a visit"
    );
    lookup.refresh_matches();
    // The heading goes. The note stays open, and the next press names the note alone.
    put(dir.path(), "Gate.md", "# Gate\n\nThe floodgate rusts.\n");
    let changed = BTreeSet::from(["Gate.md".to_owned()]);
    let next = lookup.index.as_ref().unwrap().followed(&changed).unwrap();
    lookup.take_index(next);
    lookup.refresh_matches();
    assert_eq!((lookup.match_count(), lookup.here.highlight), (1, None));
    let open = lookup.entry_to_open().unwrap();
    assert_eq!(
        (open.file.path.as_str(), open.file.heading),
        ("Gate.md", None)
    );
    // A result of the list before the change opens nothing.
    lookup.set_query("keep");
    let old = lookup.results();
    lookup.set_query("rust");
    let shown = lookup.showing();
    assert!(!lookup.open_result(old, 0));
    assert_eq!(lookup.showing(), shown);
}

#[test]
fn a_common_place_search_reads_only_the_requested_rows() {
    use crate::content::work::{EntryWork, entry_work_done};
    use matching::{POSTINGS_READ, order::PARTS_READ, shelf::RoaringBitmap};
    let work = [200usize, 2_000].map(|size| {
        let (dir, campaign) = campaign_with(&[]);
        let name = |n: usize| {
            let site = match n % 10 {
                0 => "Atoll",
                1 => "Mire",
                2..=5 => "East Moor",
                _ => "West Mire",
            };
            format!("{site} {n}")
        };
        for n in 0..size {
            let mut fields = String::from("type: location");
            if !n.is_multiple_of(10) {
                let offset = match n % 10 {
                    1 => 0,
                    2..=5 => 1,
                    _ => 2,
                };
                fields += &format!("\nin: '[[{}]]'", name(n / 10 * 10 + offset));
            }
            let title = name(n);
            let text = new_world(&title, &fields, &format!("# {title}\n\nBy the water.\n"));
            put(dir.path(), &format!("Sites/{title}.md"), &text);

            // Dates alternate between the two names, in reverse numeric order.
            let site = if n.is_multiple_of(2) { "Mire" } else { "Moor" };
            let beacon = if n.is_multiple_of(50) { " Beacon" } else { "" };
            let title = format!("{site} Fair {n}{beacon}");
            let fields = format!("type: event\nwhen: {} days ago", n + 1);
            let event = world_file(Uuid::from_u128(n as u128 + 1), &title, &fields, "");
            put(dir.path(), &format!("History/{title}.md"), &event);
        }
        let index = load(&campaign);
        let filter = creature_filter::Filter::default();
        // History is ordered by date even when its hits are sparse. The first
        // matching date can be at the far end of the group.
        let history = (2, HISTORY.to_owned());
        let check_dates = |rows: &WorldRows, step: usize| {
            let count = size / step;
            assert_eq!(rows.len(), count);
            let spans = rows.span_count();
            assert!(
                (1..=32).contains(&spans),
                "kept {spans} spans for {count} dates"
            );
            let at = |n: usize| index.position(Uuid::from_u128(n as u128 + 1)).unwrap();
            for row in [0, count / 2, count - 1] {
                let note = at((count - 1 - row) * step);
                assert_eq!(rows.get(row), Some((note, 0)));
                assert_eq!(rows.row_of(&index, note), Some(row));
            }
            let choice = |n| number(at(n));
            assert_eq!(
                rows.first_in(&RoaringBitmap::from_iter([choice(0)])),
                Some(count - 1)
            );
            assert_eq!(
                rows.first_in(&RoaringBitmap::from_iter([choice(0), choice(step)])),
                Some(count - 2)
            );
            if step > 1 {
                assert_eq!(rows.first_in(&RoaringBitmap::from_iter([choice(1)])), None);
                assert_eq!(rows.row_of(&index, at(1)), None);
            }
            let place = index.at_path("Sites/Atoll 0.md").unwrap();
            assert_eq!(
                rows.first_in(&RoaringBitmap::from_iter([number(place)])),
                None
            );
            assert_eq!(rows.first_in(&RoaringBitmap::new()), None);
            assert_eq!(rows.row_of(&index, place), None);
            assert_eq!(rows.get(count), None);
            let reads = PARTS_READ.get();
            assert!(
                reads <= 512,
                "visited {reads} parts for forward, reverse and first matches in {size} dates"
            );
        };
        let (sparse, _) = index.world_found("mire beacon", &filter);
        PARTS_READ.set(0);
        check_dates(&index.world_list(&sparse, false)[&history], 50);
        // Atoll drops out first. The second letter hides East Moor as well.
        [("m", 9), ("mi", 5)].map(|(words, per_island)| {
            let count = size / 10 * per_island;
            let before = entry_work_done();
            POSTINGS_READ.set(0);
            let (found, answer) = index.world_found(words, &filter);
            PARTS_READ.set(0);
            let groups = index.world_list(&found, false);
            let best = index.world_best(answer.as_ref(), found).unwrap();
            let rows = &groups[&(1, "Locations".to_owned())];
            assert_eq!(rows.len(), count);
            assert_eq!(rows.first_in(&best), Some(0));
            for row in (0..36).chain([count / 2, count - 1]) {
                let (at, depth) = rows.get(row).unwrap();
                assert_eq!(rows.row_of(&index, at), Some(row));
                let expected = if words == "mi" {
                    let root_count = size / 10;
                    if row < root_count {
                        (1 + row * 10, 0)
                    } else {
                        let n = row - root_count;
                        (n / 4 * 10 + 6 + n % 4, 0)
                    }
                } else {
                    let offset = [1, 2, 6, 7, 8, 9, 3, 4, 5][row % 9];
                    let depth = [0, 1, 2, 2, 2, 2, 1, 1, 1][row % 9];
                    (row / 9 * 10 + offset, depth)
                };
                assert_eq!(
                    (&index.items[at].entry.name, depth),
                    (&name(expected.0), expected.1)
                );
            }
            let work = |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
            let cost = (
                work(EntryWork::Rank),
                work(EntryWork::SearchRow),
                POSTINGS_READ.get(),
            );
            check_dates(&groups[&history], if words == "mi" { 2 } else { 1 });
            cost
        })
    });
    assert!(
        work.iter().flatten().all(|&(rank, rows, postings)| {
            rank <= 128 && (38..=128).contains(&rows) && postings <= 128
        }),
        "ranks, rows and postings at 200 and 2,000 notes {work:?}"
    );
}

#[test]
fn filtered_places_follow_the_shown_parents_in_name_order() {
    use matching::shelf::RoaringBitmap;
    let (dir, campaign) = campaign_with(&[]);
    let sites = [
        ("Bay", "Pool"),
        ("Cave 10", "Bay"),
        ("Cave 2", "Bay"),
        ("Cove", "Gone"),
        ("Dock", "Cave 2"),
        ("Isle", "Isle"),
        ("Jetty", "Bay"),
        ("Pool", "Reef"),
        ("Reef", "Pool"),
    ];
    let write = |i: usize, title: &str, parent: &str, fields: &str, text: &str| {
        let fields = format!("in: '[[{parent}]]'\n{fields}");
        let note = world_file(Uuid::from_u128(i as u128 + 1), title, &fields, text);
        let path = format!("{}.md", sites[i].0);
        put(dir.path(), &path, &note);
        path
    };
    let location = "type: location";
    for (i, &(title, parent)) in sites.iter().enumerate() {
        write(i, title, parent, location, "");
    }
    let initial = load(&campaign);
    let position =
        |index: &ContentIndex, i: usize| index.position(Uuid::from_u128(i as u128 + 1)).unwrap();
    let positions = |index: &ContentIndex| {
        (0..sites.len())
            .map(|i| position(index, i))
            .collect::<Vec<_>>()
    };
    let id = |i| initial.items[position(&initial, i)].entry.id;
    assert!(!initial.in_place_loop(id(0)));
    assert!(initial.in_place_loop(id(5)));
    assert_eq!(
        initial.place_loop_words(id(5)).as_deref(),
        Some("Isle is in Isle. Change one of them.")
    );
    assert_eq!(
        initial.place_loop_words(id(7)).as_deref(),
        Some("Pool is in Reef, and Reef is in Pool. Change one of them.")
    );
    let key = (1, "Locations".to_owned());
    let listed = |index: &ContentIndex| {
        let found = index.world_found("", &creature_filter::Filter::default()).0;
        index.world_list(&found, false).remove(&key).unwrap()
    };
    let old = listed(&initial);
    let expected = [
        (3, 0),
        (5, 0),
        (7, 0),
        (0, 1),
        (2, 2),
        (4, 3),
        (1, 2),
        (6, 2),
        (8, 0),
    ];
    let original = || {
        assert_eq!(old.len(), expected.len());
        for (row, (i, depth)) in expected.into_iter().enumerate() {
            assert_eq!(old.get(row), Some((position(&initial, i), depth)));
        }
    };
    original();
    let compare = |index: &ContentIndex| {
        let mut sites = positions(index);
        sites.retain(|&at| index.world_group_key(at) == key);
        index.sort_positions(&mut sites);
        for mask in 1usize..(1 << sites.len()) {
            let subset: Vec<_> = sites
                .iter()
                .enumerate()
                .filter_map(|(i, &at)| (mask & (1 << i) != 0).then_some(at))
                .collect();
            let want = index.location_tree(&subset);
            let found: RoaringBitmap = subset.iter().copied().map(number).collect();
            let rows = index.world_list(&found, false).remove(&key).unwrap();
            assert_eq!(rows.len(), subset.len());
            assert_eq!(rows.get(rows.len()), None);
            for (row, &(at, depth)) in want.iter().enumerate() {
                assert_eq!(rows.get(row), Some((at, depth)));
                assert_eq!(rows.row_of(index, at), Some(row));
                assert_eq!(
                    rows.first_in(&RoaringBitmap::from_iter([number(at)])),
                    Some(row)
                );
            }
            for at in &sites {
                if !found.contains(number(*at)) {
                    assert_eq!(rows.row_of(index, *at), None);
                }
            }
            let best: RoaringBitmap = sites.iter().step_by(2).copied().map(number).collect();
            let first = want.iter().position(|&(at, _)| best.contains(number(at)));
            assert_eq!(rows.first_in(&best), first);
        }
    };
    compare(&initial);
    let mut index = initial.clone();
    for (title, parent, fields, text, same_links) in [
        ("Bay", "Pool", location, "A harbour.", true),
        ("Bay", "Pool", "type: npc", "", true),
        ("Bay", "Pool", "type: location\nwhen: 2026-01-01", "", true),
        ("Bay", "Reef", location, "", false),
        ("West Bay", "Reef", location, "", false),
    ] {
        let path = write(0, title, parent, fields, text);
        let next = index.followed(&[path].into()).unwrap();
        assert_eq!(Arc::ptr_eq(&index.parents, &next.parents), same_links);
        if !text.is_empty() {
            assert!(old.keeps_order(&listed(&next)));
        }
        compare(&next);
        original();
        let names = |index: &ContentIndex| {
            let rows = listed(index);
            (0..rows.len())
                .map(|row| {
                    let (at, depth) = rows.get(row).unwrap();
                    (index.items[at].entry.name.clone(), depth)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&next), names(&load(&campaign)));
        index = next;
    }
}

#[test]
fn places_groups_and_events_connect_from_both_ends() {
    let city = Uuid::new_v4();
    let zarel = "  type: npc\n  in: '[[The Arena]]'\n  part_of: ['[[Guild]]', '[[Nobody]]']";
    let zarel = new_world(
        "Zarel",
        zarel,
        "Tiefling. The Games-Master.\n\n- **Look:** Gilded [[Horn Rings|horn rings]].\n\nSee [[Horn Rings]].\n\nMember of [[Guild]].\n\nA member of the [[Guild]].\n\nOwes [[Guild]] money.\n",
    );
    let massacre = "  type: event\n  when: about 120 years ago\n  participants: ['[[Rook]]', '[[Rook|The guard]]']";
    let revolt = "  type: war\n  when: 90 years ago";
    let rook = "  type: NPC\n  occupation: Lamplighter\n  relationships: ['Mentor of [[Zarel]]', 'Guards [[Guild]]']";
    let ixdoash = "  type: location\n  aliases: [Old Port, Dock]";
    let arena = "  type: location\n  in: '[[Ixdoash]]'\n  aliases: [Dock]";
    let loops = [("Ring", "Rung"), ("Rung", "Ring")].map(|(name, other)| {
        new_world(name, &format!("  type: location\n  in: '[[{other}]]'"), "")
    });
    let (dir, campaign) = campaign_with(&[
        ("NPCs/Zarel.md", &zarel),
        (
            "NPCs/Rook.md",
            &new_world("Rook", rook, "Keeps the gate.\n\nMember of [[Guild]].\n"),
        ),
        (
            "Lore/Rings.md",
            &new_world("Horn Rings", "  type: lore", "Rings on horns.\n"),
        ),
        (
            "Lore/Rings of brass.md",
            &new_world(
                "Horn Rings of Brass",
                "  type: lore",
                "# Horn Rings of Brass\n\nCopies.\n",
            ),
        ),
        (
            "Factions/Guild.md",
            &new_world(
                "Guild",
                "  type: faction\n  leader: '[[Zarel]]'",
                "Organizers.\n",
            ),
        ),
        (
            "Places/Ixdoash.md",
            &world_file(city, "Ixdoash", ixdoash, ""),
        ),
        (
            "Places/The Arena.md",
            &new_world(
                "The Arena",
                arena,
                "- A list first.\n\nPart of the [[Ixdoash]].\n\nLocated in [[Ixdoash]].\n\nIt feeds [[Ixdoash]].\n",
            ),
        ),
        ("Places/Ring.md", &loops[0]),
        ("Places/Rung.md", &loops[1]),
        (
            "Watch/Night.md",
            &new_world("Night Watch", "  type: City Guard", "Lamps.\n"),
        ),
        (
            "Watch/Bell.md",
            &new_world("Bell Watch", "  type: city  guard", "Bells.\n"),
        ),
        (
            "History/Massacre.md",
            &new_world("Massacre", massacre, "Soldiers fired at [[The Arena]].\n"),
        ),
        (
            "History/Revolt.md",
            &new_world("Revolt", revolt, "The Arena fell.\n"),
        ),
        ("Beasts/Mimic.md", &creature("Dock", "")),
        ("Setting.md", "```\n[[Horn Rings]]\n```\n"),
        ("Rumours.md", "Talk of a Horn Ringsmith.\n"),
    ]);
    let index = load(&campaign);
    assert!(index.errors.is_empty(), "{:?}", index.errors);
    let named = |name: &str| index.items.iter().position(|item| item.entry.name == name);
    let at = |name: &str| named(name).unwrap();
    let id = |name: &str| index.items[at(name)].entry.id;
    let row = |mention: &Mention| {
        let from = &index.items[mention.source];
        (
            from.entry.name.as_str(),
            mention.line.map(|line| from.lines[line].words()),
        )
    };
    let about: Vec<_> = index.lines_about(id("Horn Rings")).map(row).collect();
    let look = Some("Look: Gilded horn rings.".to_owned());
    let expected = [
        ("Setting", None),
        ("Zarel", look),
        ("Zarel", Some("See Horn Rings.".into())),
    ];
    assert_eq!(about, expected);
    assert_eq!(
        index.items[at("Zarel")].summary(),
        "Tiefling. The Games-Master."
    );
    assert_eq!(
        names(&index, index.members(id("Guild")).to_vec()),
        ["Zarel"]
    );
    let contents = |nested| {
        index
            .contents(city, nested)
            .into_iter()
            .map(|at| at as usize)
    };
    assert_eq!(names(&index, contents(true)).len(), 2);
    assert_eq!(names(&index, contents(false)), ["The Arena"]);
    let groups = index.groups_of(&index.items[at("Zarel")].entry);
    let expected = [
        ("Guild".to_owned(), Some(at("Guild"))),
        ("Nobody".to_owned(), None),
    ];
    assert_eq!(groups, expected);
    // The Members list says that Zarel is in the Guild. Rook has another tie to it, which does not.
    let facts = world::related::related_facts(&index.items[at("Guild")], &index);
    let from = facts.from.iter().flat_map(|group| &group.pages);
    let said: Vec<_> = from
        .flat_map(|(source, _, lines)| {
            let name = &*index.items[*source].entry.name;
            lines.iter().map(move |line| (name, &*line.0))
        })
        .collect();
    let expected = [("Rook", "Member of Guild."), ("Zarel", "Owes Guild money.")];
    assert_eq!(said, expected);
    let relations = |name: &str| {
        let facts = world::related::related_facts(&index.items[at(name)], &index);
        let facts = facts.relationships.into_iter();
        facts
            .map(|page| format!("{}: {}", page.name, page.detail))
            .collect::<Vec<_>>()
    };
    let facts = world::related::related_facts(&index.items[at("Ixdoash")], &index);
    let said = facts.from.iter().flat_map(|group| &group.pages);
    let said = said.flat_map(|(_, _, lines)| lines.iter().map(|(words, _)| words.as_str()));
    assert_eq!(
        said.collect::<Vec<_>>(),
        ["It feeds Ixdoash."],
        "the place stands under Here, and a line that says only so does not come again"
    );
    assert_eq!(
        relations("Zarel"),
        ["Guild: Leads", "Rook: Rook · Mentor of Zarel"]
    );
    assert_eq!(
        relations("Rook"),
        [
            "Guild: Rook · Guards Guild",
            "Massacre: Participated in",
            "Zarel: Rook · Mentor of Zarel"
        ]
    );
    assert_eq!(
        names(&index, index.history_of(id("The Arena"))),
        ["Massacre", "Revolt"]
    );
    let warning = "Ring is in Rung, and Rung is in Ring. Change one of them.";
    assert_eq!(index.place_loop_words(id("Ring")).as_deref(), Some(warning));
    let groups = index.world_groups(index.world_pages().iter().copied());
    let listed = |order: u8, name: &str| {
        let rows = &groups[&(order, name.to_owned())];
        rows.iter()
            .map(|&(at, depth)| (index.items[at].entry.name.as_str(), depth))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(0, "NPCs"), [("Rook", 0), ("Zarel", 0)]);
    let places = [("Ixdoash", 0), ("The Arena", 1), ("Ring", 0), ("Rung", 0)];
    assert_eq!(listed(1, "Locations"), places);
    assert_eq!(
        listed(2, "City guards"),
        [("Bell Watch", 0), ("Night Watch", 0)]
    );
    assert_eq!(listed(2, HISTORY), [("Massacre", 0), ("Revolt", 0)]);
    assert!(
        listed(3, "").contains(&("Rumours", 0)),
        "the campaign's own folder has no name"
    );

    for (words, expected) in [
        ("mentions:\"Horn Rings\"", &["Setting", "Zarel"][..]),
        ("type:\"CITY guard\"", &["Bell Watch", "Night Watch"]),
        ("in:\"Old Port\" TYPE:Npc GILDED", &["Zarel"]),
        ("in:Ixdoash type:npc type:location", &[]),
        ("in:Dock", &[]),
        ("in:\"Old Port", &[]),
        ("type:", &[]),
        ("type:location dock", &["Ixdoash", "The Arena"]),
        ("lamplighter", &["Rook"]),
        ("mentor", &["Rook"]),
    ] {
        let found = index
            .search(words)
            .into_iter()
            .filter(|&at| index.items[at].is_private());
        let mut found = names(&index, found);
        found.sort();
        assert_eq!(found, expected, "{words}");
    }
    assert_eq!(index.place_named("old port").unwrap().id, city);
    assert!(index.place_named("dock").is_none() && index.place_named("zarel").is_none());
    let folder = index.type_folder(&WorldType::LOCATION);
    assert_eq!(folder.as_deref(), Some("Places"));

    // Two places have the alias, so the DM chooses, also beside a creature of that name.
    // A filter is no name for a new note.
    let mut lookup = lookup_in(index, &campaign);
    for words in ["dock", "type:location dock"] {
        lookup.set_query(words);
        assert_eq!(
            (lookup.showing(), lookup.here.highlight),
            (Showing::Nothing, None),
            "{words}"
        );
    }
    assert!(!lookup.accept_search() && lookup.results_shown());
    for row in [0, 1].map(|row| lookup.result_row(row).unwrap()) {
        assert!(
            row.detail.starts_with(&format!("Places/{}.md", row.title)),
            "{}",
            row.detail
        );
        assert_eq!(row.line.as_deref(), Some("Alias · Dock"));
    }
    assert_eq!(lookup.new_name(), None);
    for (words, name) in [
        ("old port", None),
        ("  toll   at the mill ", Some("Toll at the mill")),
        ("old McTavish", Some("old McTavish")),
        ("frightened", None),
    ] {
        lookup.set_query(words);
        assert_eq!(lookup.new_name().as_deref(), name, "{words}");
    }

    // A date shared by several files sorts by title, then file number.
    // A loose date goes last. An undated note stays out of both lists.
    for (path, title, date) in [
        ("Bell", "Alarm", "when: 90 years ago"),
        ("Horn", "alarm", "when: 90 years ago"),
        ("Smoke", "Ash", "when: one summer"),
        ("Tower", "Tower", ""),
    ] {
        let text = new_world(title, &format!("type: lore\n{date}"), "[[The Arena]]\n");
        put(dir.path(), &format!("History/{path}.md"), &text);
    }
    let index = load(&campaign);
    let event = |name| index.at_path(&format!("History/{name}.md")).unwrap();
    let mut tied = [event("Bell"), event("Horn")];
    tied.sort();
    let expected = [
        event("Massacre"),
        tied[0],
        tied[1],
        event("Revolt"),
        event("Smoke"),
    ];
    let arena = index.at_path("Places/The Arena.md").unwrap();
    assert_eq!(index.history_of(index.items[arena].entry.id), expected);
    let groups = index.world_list(&index.tables.world_set, false);
    let dates = &groups[&(2, HISTORY.to_owned())];
    assert!(dates.all_rows().map(|(at, _)| at).eq(expected));
}

#[test]
fn common_session_headings_need_only_the_shown_rows() {
    use crate::content::work::{EntryWork, entry_work_done};

    let costs = [150, 1_500].map(|size| {
        let root = std::path::Path::new("Campaign");
        let folder = root.join("Sessions");
        let body = "## What happened\n\nWe arrived.\n\n## Next time\n";
        let mut notes = Vec::new();
        let items = (1..=size).map(|n| {
            let id = Uuid::from_u128(n as u128);
            let path = folder.join(format!("Session {n} - Landing.md"));
            let title = format!("Session {n}: Landing");
            let text = format!(
                "---\nsession_id: {id}\nsession_title: Landing\nsession_number: {n}\n---\n\n# {title}\n\n{body}"
            );
            let note = world::plain_note(root, &folder, &path, None, || Some(text)).unwrap();
            assert_eq!(note.role, Role::Session);
            notes.push(written(n as u128, &title, body));
            Arc::new(note_item(note, &Default::default(), &Default::default()))
        });
        let mut index = ContentIndex {
            items: items.collect(),
            ..Default::default()
        };
        assert_eq!(index.items[0].headings()[0].0, "Session 1: Landing");
        index.tables = Arc::new(load::Tables::of(&index, None));
        index.index_words();
        let mut lookup = Lookup::default();
        lookup.set_written(notes);
        lookup.take_index(index);
        lookup.set_query("dragon");
        let queries = [
            "wha", "what", "what h", "what ha", "what hap", "what happ", "what happe",
            "what happen", "what happene", "what happened", "what happened?", "what hapened",
            "next time", "sess",
        ];
        queries.map(|words| {
            OUTLINES_READ.set(0);
            let before = entry_work_done()[EntryWork::Rank as usize];
            if words == "what" {
                let mut changed = lookup.written_at(1).unwrap().clone();
                changed.text = format!("{body}We left.").into();
                assert!(lookup.replace_written(vec![changed]));
            }
            lookup.set_query(words);
            let found = lookup.matches().unwrap();
            let title = words == "sess";
            assert_eq!(found.hits.len(), if title { size } else { 2 * size });
            let (heading, name) = if words == "next time" {
                (2, "Next time")
            } else {
                (1, "What happened")
            };
            let check = |row, hit| {
                assert_eq!(found.hit(row), Some(hit), "{words}, row {row}");
                assert_eq!(found.hits.row_of(hit), Some(row), "{words}, row {row}");
            };
            for at in 0..size {
                if !title {
                    check(at, Hit::Heading(at, heading));
                }
                check(if title { at } else { size + at }, Hit::Written(at));
            }
            let reads = OUTLINES_READ.get();
            let ranks = entry_work_done()[EntryWork::Rank as usize] - before;
            eprintln!("{size} sessions, {words} read {reads} outlines and ranked {ranks} rows");
            if !title {
                let open = lookup.reading_file().unwrap();
                assert_eq!(open.path, "Sessions/Session 1 - Landing.md", "{words}");
                assert_eq!(open.heading.as_deref(), Some(name), "{words}");
            }
            (reads, ranks)
        })
    });
    assert!(
        costs
            .iter()
            .flatten()
            .all(|&(read, ranks)| read <= RESULTS_LISTED && ranks == 0),
        "outlines read and individual ranks at 150 and 1,500 sessions: {costs:?}"
    );
}

#[test]
fn a_common_name_needs_only_the_shown_rows_in_lookup() {
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::matching::POSTINGS_READ;
    // One note in twenty is long. Some Sessions and World notes exceed 18 KiB.
    let detail = (0..512)
        .map(|n| format!("crossing{n} "))
        .collect::<String>();
    let journal = (0..1_200)
        .map(|n| format!("rivercrossing{n} "))
        .collect::<String>();
    let extra = |at: usize| {
        if at.is_multiple_of(100) {
            journal.as_str()
        } else if at.is_multiple_of(20) {
            detail.as_str()
        } else {
            ""
        }
    };
    let costs = [5_000, 20_000].map(|size| {
        let items = (0..size).map(|at| {
            let name = format!("Mimic meeting {at}");
            let body = format!(
                "## Meeting [Moon] {at}\n\n## Mooring\n\n{}The {name} was here with the party.\n",
                extra(at)
            );
            let entry = world::note_entry(&format!("{name}.md"), &name, body.clone());
            Arc::new(Item {
                note: Some((Role::World, None)),
                ..Item::plain(entry, String::new(), body.to_lowercase())
            })
        });
        let mut index = ContentIndex {
            items: items.collect(),
            ..Default::default()
        };
        index.tables = Arc::new(load::Tables::of(&index, None));
        index.index_words();
        let written = (0..size / 10).map(|at| {
            written(
                at as u128,
                &format!("Mimic meeting {at}"),
                &format!("{}The party came.", extra(at)),
            )
        });
        let mut lookup = Lookup {
            open: true,
            index: Some(Arc::new(index)),
            ..Default::default()
        };
        lookup.set_written(written.collect());
        lookup.set_query("dragon");
        let typed = ["m", "mi", "mimic", "mimic m", "mimic me"].map(|words| {
            POSTINGS_READ.set(0);
            let before = entry_work_done();
            let started = std::time::Instant::now();
            lookup.set_query(words);
            let notes = size + size / 10;
            let headings = if words == "m" { 2 * size } else { 0 };
            assert_eq!(lookup.match_count(), notes + headings);
            if headings > 0 {
                for row in [0, 1, size, headings - 1] {
                    let opens = lookup.result_opens(notes + row).unwrap().0;
                    assert_eq!(opens, Showing::Entry(row / 2));
                }
            }
            assert!(
                lookup
                    .kinds()
                    .contains(&(filters::Kind::Session, size / 10))
            );
            assert!(
                lookup
                    .kinds()
                    .contains(&(filters::Kind::Entry(presentation::Section::World), size))
            );
            for row in (0..8).chain(size - 8..size) {
                assert_eq!(lookup.result_opens(row).unwrap().0, Showing::Entry(row));
            }
            assert_eq!(lookup.result_opens(size).unwrap().0, Showing::Written(0));
            assert_eq!(lookup.result_row(0).unwrap().title, "Mimic meeting 0");
            let selected = entry_work_done()[EntryWork::SearchRow as usize];
            assert_eq!(lookup.result_row(0).unwrap().title, "Mimic meeting 0");
            assert_eq!(lookup.result_opens(size).unwrap().0, Showing::Written(0));
            if headings > 0 {
                assert_eq!(lookup.result_opens(notes + 1).unwrap().0, Showing::Entry(0));
            }
            assert_eq!(
                entry_work_done()[EntryWork::SearchRow as usize],
                selected,
                "drawing the same results again must reuse the selected hits"
            );
            let index = lookup.index.as_ref().unwrap();
            assert_eq!(index.search_best(words, 4), [0, 1, 2, 3]);
            let (found, answer) = index.world_found(words, &Default::default());
            assert_eq!(found.len(), size as u64);
            assert!(index.world_named(&found, words));
            assert_eq!(
                index.world_best(answer.as_ref(), found.clone()),
                Some(found)
            );
            let elapsed = started.elapsed();
            let work = |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
            let cost = (
                work(EntryWork::Rank),
                work(EntryWork::SearchRow),
                POSTINGS_READ.get(),
            );
            eprintln!("Lookup {size} {words}: {cost:?} in {elapsed:?}");

            POSTINGS_READ.set(0);
            let rows = entry_work_done()[EntryWork::SearchRow as usize];
            let named = index.named_with(words, &[8], 9);
            assert_eq!(named, [8, 0, 1, 2, 3, 4, 5, 6, 7]);
            let rows = entry_work_done()[EntryWork::SearchRow as usize] - rows;
            let visits = POSTINGS_READ.get();
            assert!(
                rows <= 9 && visits <= 16,
                "{rows} rows and {visits} positions to find nine links in {size} notes"
            );

            // Placing a note on the Canvas needs a count and the requested page.
            let rows = entry_work_done()[EntryWork::SearchRow as usize];
            let files = index.world_files(words);
            assert_eq!(files.len(), size);
            for at in [0, size - 1] {
                assert_eq!(files.get(at), Some(at));
                assert_eq!(files.row_of(at), Some(at));
            }
            let reads = entry_work_done()[EntryWork::SearchRow as usize] - rows;
            let before = entry_work_done()[EntryWork::SearchRow as usize];
            let pinned = index.pin_candidates(words).take(9);
            assert!(pinned.eq(0..9));
            let pins = entry_work_done()[EntryWork::SearchRow as usize] - before;
            assert_eq!(
                (reads, pins),
                (2, 9),
                "two canvas rows and nine pin suggestions in {size} files"
            );
            cost
        });
        // A corrected heading with a bracketed label fits the whole name.
        // It precedes the longer titles of its note and the written sessions.
        let corrected = ["meetign", "meetign m"].map(|words| {
            POSTINGS_READ.set(0);
            let before = entry_work_done();
            let started = std::time::Instant::now();
            lookup.set_query(words);
            assert_eq!(lookup.match_count(), 2 * size + size / 10);
            for row in (0..4).chain(size - 4..size) {
                assert_eq!(lookup.hit(row).unwrap().1, Hit::Heading(row, 0));
                assert_eq!(lookup.hit(row + size).unwrap().1, Hit::Entry(row));
            }
            assert_eq!(lookup.hit(2 * size).unwrap().1, Hit::Written(0));
            let index = lookup.index.as_ref().unwrap();
            let (found, answer) = index.world_found(words, &Default::default());
            assert_eq!(found.len(), size as u64);
            assert!(!index.world_named(&found, words));
            assert_eq!(
                index.world_best(answer.as_ref(), found.clone()),
                Some(found)
            );
            let elapsed = started.elapsed();
            let work = |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
            let cost = (
                work(EntryWork::Rank),
                work(EntryWork::SearchRow),
                POSTINGS_READ.get(),
            );
            eprintln!("Lookup {size} {words}: {cost:?} in {elapsed:?}");
            cost
        });

        // These words occur only in prose or in the second heading. An
        // entry, a heading and a written session have different positions.
        let prose = ["par", "party", "moori"].map(|words| {
            POSTINGS_READ.set(0);
            let before = entry_work_done();
            lookup.set_query(words);
            let heading = words == "moori";
            let count = if heading { 2 * size } else { size + size / 10 };
            assert_eq!(lookup.match_count(), count);
            for row in 0..5 {
                assert!(!lookup.result_row(row).unwrap().title.is_empty());
            }
            let index = lookup.index.as_ref().unwrap();
            let (found, answer) = index.world_found(words, &Default::default());
            assert_eq!(found.len(), size as u64);
            assert_eq!(
                index.world_best(answer.as_ref(), found.clone()),
                Some(found)
            );
            let work = |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
            let cost = (
                work(EntryWork::Rank),
                work(EntryWork::SearchRow),
                POSTINGS_READ.get(),
            );
            eprintln!("Lookup body {size} {words}: {cost:?}");
            for row in 0..count {
                let (matches, hit) = lookup.hit(row).unwrap();
                let expected = match (heading, row < size) {
                    (true, true) => Hit::Heading(row, 1),
                    (true, false) => Hit::Entry(row - size),
                    (false, true) => Hit::Entry(row),
                    (false, false) => Hit::Written(row - size),
                };
                assert_eq!(hit, expected);
                assert_eq!(matches.hits.row_of(hit), Some(row));
            }
            cost
        });
        [typed.as_slice(), corrected.as_slice(), prose.as_slice()].concat()
    });
    assert!(
        costs
            .iter()
            .flatten()
            .all(|&(ranks, rows, places)| ranks <= 32 && (1..=32).contains(&rows) && places <= 64),
        "ranks, rows and visits at 5,000 and 20,000 notes with long bodies: {costs:?}"
    );
}

#[test]
fn short_notes_keep_their_word_lists_ahead_of_long_notes() {
    use crate::matching::{
        BodyIndex, POSTINGS_READ,
        shelf::{Form, RoaringBitmap, Texts},
    };

    // The first 70 notes alone would fill the dictionary with 70,000
    // spellings. The 2,000 short notes must still share one word list.
    let texts = BodyIndex::new(2_070, |at, add| {
        if at < 70 {
            let words = (0..1_000)
                .map(|n| format!("lanterncrossing{} ", 1_000 * at + n))
                .collect::<String>();
            add(&(words + "windward riverbank"));
        } else {
            add(&format!("harbor{at} dawnward"));
            if at < 1_070 {
                add(&format!("river{}", at % 256));
            }
        }
    });
    let visits = |form: Form, rows: std::ops::Range<u32>| {
        POSTINGS_READ.set(0);
        let found = texts.holding(&[form], None);
        assert_eq!(found, rows.collect::<RoaringBitmap>());
        POSTINGS_READ.get()
    };
    assert_eq!(visits(Form::Word("dawnward".into()), 70..2_070), 1);
    // After the 2,257 short spellings, 63 long notes fit. Check one
    // word list and the seven remaining notes.
    assert_eq!(visits(Form::Word("windward".into()), 0..70), 1 + 7);

    // Thousands of different markers in only 70 notes. Checking
    // those notes costs less than combining 63,000 word lists.
    assert_eq!(visits(Form::Start("lan".into()), 0..70), 70);

    // The long notes add a 257th spelling to the 256 in the short
    // notes. Only the seven skipped notes need a text check.
    for form in [Form::Start("ri".into()), Form::Text("river".into())] {
        assert_eq!(visits(form.clone(), 0..1_070), 257 + 7);

        // Of the 1,001 notes left by a filter, only one can match.
        let left = (1_069..2_070).collect();
        POSTINGS_READ.set(0);
        let found = texts.holding(&[form], Some(&left));
        assert_eq!(found, RoaringBitmap::from_iter([1_069]));
        assert_eq!(POSTINGS_READ.get(), 1);
    }
}

#[test]
fn edits_across_body_index_limits_keep_every_match_and_the_previous_text() {
    use crate::matching::POSTINGS_READ;
    use crate::matching::shelf::{Form, RoaringBitmap, Texts};

    let long = |bytes: usize| {
        let text = "fog ".repeat((bytes - 6) / 4);
        format!("{text:width$}beacon", width = bytes - 6)
    };
    let varied = |count: usize| {
        (0..count)
            .map(|at| format!("term{at} "))
            .collect::<String>()
    };
    let at_limit = "a".repeat(64);
    let longer_word = "b".repeat(65);
    let longer = long(12_289).replacen("fog", "new", 1);
    let over_bytes = long(24_577).replacen("fog", "far", 1);
    let mut rows = vec![
        "CAFÉ: an O’Brien — café. River-gate by the river, 12 and 120.".to_owned(),
        "party party. Beacon! Côté, cafe\u{301}, 北海道.".to_owned(),
        format!("{at_limit} party"),
        format!("{longer_word} party"),
        varied(256),
        varied(257),
        long(4096),
        long(65_536),
        "kit kit".to_owned(),
        long(4097),
        varied(768),
        varied(769),
        long(12_288),
        longer.clone(),
        long(24_576),
        over_bytes.clone(),
        varied(1_536),
        varied(1_537),
    ];
    // Many different words can have the same prefix.
    rows.extend((0..300).map(|at| format!("harbor{at}")));
    let check = |texts: &dyn Texts, rows: &[String]| {
        let odd: RoaringBitmap = (1..rows.len() as u32).step_by(2).collect();
        let mut cases = vec![
            vec![Form::Word("kit".into()), Form::Start("par".into())],
            vec![Form::Word("kit".into()), Form::Text("the river".into())],
        ];
        for word in [
            "CAFÉ",
            "café",
            "af",
            "cafe\u{301}",
            "北海",
            "O’Brien",
            "gate",
            "river-gate",
            "the river",
            "12",
            "term25",
            "term255",
            "term256",
            "term767",
            "term768",
            "term1535",
            "term1536",
            "far",
            &at_limit,
            &longer_word,
            "harbor",
            "party",
            "eacon",
            "beacon",
            "kit",
            "fog",
            "new",
        ] {
            cases.extend([
                vec![Form::Text(word.into())],
                vec![Form::Start(word.into())],
                vec![Form::Word(word.into())],
            ]);
        }
        for forms in cases {
            let matches = |(at, text): (usize, &String)| {
                forms
                    .iter()
                    .any(|form| form.is_in(text))
                    .then_some(at as u32)
            };
            let all: RoaringBitmap = rows.iter().enumerate().filter_map(matches).collect();
            assert_eq!(texts.holding(&forms, None), all, "{forms:?}");
            assert_eq!(texts.holding(&forms, Some(&odd)), &all & &odd, "{forms:?}");
        }
    };
    let mut texts = ContentIndex::default().texts;
    for (at, text) in rows.iter().enumerate() {
        texts.replace(at, |add| add(text));
    }
    let old = (texts.clone(), rows.clone());
    for (at, text) in [
        (0, long(65_536)),
        (1, "party".to_owned()),
        (3, "café river-gate".to_owned()),
        (4, varied(257)),
        (5, varied(256)),
        (6, "kit".to_owned()),
        (7, String::new()),
        (8, "new kit".to_owned()),
        (9, long(4096)),
        (10, varied(769)),
        (11, varied(768)),
        (12, longer),
        (13, long(12_288)),
        (14, over_bytes),
        (15, long(24_576)),
        (16, varied(1_537)),
        (17, varied(1_536)),
    ] {
        texts.replace(at, |add| add(&text));
        rows[at] = text;
    }
    check(&texts, &rows);
    check(&old.0, &old.1);

    // At either limit all the notes share one word list. Beyond it the
    // exact search checks every eligible note, right up to the last word.
    let all: RoaringBitmap = (0..32u32).collect();
    let even: RoaringBitmap = all.iter().step_by(2).collect();
    let check_work = |texts: &dyn Texts, indexed: bool| {
        for form in [Form::Start("bea".into()), Form::Text("beacon".into())] {
            for (of, expected) in [(None, &all), (Some(&even), &even)] {
                POSTINGS_READ.set(0);
                assert_eq!(texts.holding(std::slice::from_ref(&form), of), *expected);
                let visits = if indexed { 1 } else { expected.len() as usize };
                assert_eq!(
                    POSTINGS_READ.get(),
                    visits,
                    "{form:?}, indexed {indexed}, {} eligible",
                    expected.len()
                );
            }
        }
    };
    for (first, second, both_indexed) in [
        (long(4097), long(65_536), false),
        (long(12_288), long(12_289), true),
        (long(24_576), long(24_577), false),
        (varied(767) + "beacon", varied(768) + "beacon", true),
        (varied(1_535) + "beacon", varied(1_536) + "beacon", false),
    ] {
        let mut texts = ContentIndex::default().texts;
        for at in all.iter() {
            texts.replace(at as usize, |add| add(&first));
        }
        let mut was_indexed = true;
        for (text, indexed) in [(&second, both_indexed), (&first, true)] {
            let old = texts.clone();
            for at in all.iter() {
                texts.replace(at as usize, |add| add(text));
            }
            check_work(&texts, indexed);
            check_work(&old, was_indexed);
            was_indexed = indexed;
        }
    }
}

#[test]
fn choosing_a_stat_block_reads_only_the_requested_rows() {
    use crate::content::work::{EntryWork, entry_work_done};
    for size in [2_500, 10_000] {
        let items = (0..size).map(|n| {
            let name = format!("Watch Guard {n}");
            let mut entry = world::note_entry(&format!("{name}.md"), &name, String::new());
            entry.kind = "creature".into();
            Arc::new(Item::plain(entry, String::new(), String::new()))
        });
        let mut index = ContentIndex {
            items: items.collect(),
            ..Default::default()
        };
        index.tables = Arc::new(load::Tables::of(&index, None));
        index.index_words();
        let skip = index.items[1].entry.id;
        for words in ["w", "wa", "watch"] {
            let before = entry_work_done()[EntryWork::SearchRow as usize];
            let rows = index.creatures_matching(words, &[skip]);
            assert_eq!(rows.len(), size - 1);
            assert_eq!(rows.row_of(1), None);
            for (row, at) in [(0, 0), (1, 2), (size - 2, size - 1)] {
                assert_eq!(rows.get(row), Some(at));
                assert_eq!(rows.row_of(at), Some(row));
            }
            let reads = entry_work_done()[EntryWork::SearchRow as usize] - before;
            assert_eq!(reads, 3, "three stat blocks in {size} creatures");
        }
    }
}

fn written(at: u128, title: &str, text: &str) -> Written {
    Written {
        title: title.into(),
        detail: "Session".into(),
        text: text.into(),
        place: WrittenIn::Session(Uuid::from_u128(at)),
    }
}

fn card(campaign: &Campaign, name: &str) -> GeneratedCard {
    GeneratedCard {
        campaign: campaign.id,
        place: None,
        npc: Generated {
            name: name.into(),
            attributes: Default::default(),
        },
        sources: Vec::new(),
        problems: Vec::new(),
    }
}

#[test]
fn back_and_forward_return_to_what_was_on_screen() {
    let (_dir, campaign) = campaign_with(&[("Qorvax.md", "The city.\n"), ("Bay.md", "Wet.\n")]);
    let mut lookup = lookup_in(load(&campaign), &campaign);
    let place = |lookup: &Lookup| match lookup.showing() {
        Showing::Entry(at) => lookup.index.as_ref().unwrap().items[at].entry.name.clone(),
        Showing::Written(at) => lookup.written_at(at).unwrap().title.clone(),
        Showing::Generated => format!("NPC {}", lookup.generated().unwrap().name),
        other => format!("{other:?}"),
    };
    let notes = || {
        vec![
            written(1, "Qorvax Landing", "The pier."),
            written(2, "Veldrin", "A tower."),
        ]
    };
    lookup.set_written(notes());
    let index = lookup.index().unwrap();
    let [bay, qorvax] = ["Bay.md", "Qorvax.md"].map(|path| index.at_path(path).unwrap());
    lookup.open_position(bay);
    let saved = lookup.recent_to_keep();
    lookup.set_query("qorvax");
    assert_eq!(place(&lookup), "Qorvax");
    assert_eq!(lookup.recent_to_keep(), saved, "a preview is not a visit");
    lookup.set_query("veldrin");
    assert!(lookup.accept_search());
    assert_eq!(lookup.recent().len(), 1);
    assert_eq!(lookup.recent()[0].1, "Bay");
    lookup.open_position(bay);
    lookup.open_position(qorvax);
    // The letters of one search are one step, also when its first match is open already.
    for words in ["qorvax", "qorvax l", "qorvax landing"] {
        lookup.set_query(words);
    }
    assert_eq!(place(&lookup), "Qorvax Landing");
    lookup.go(Step::Back);
    assert_eq!(
        (place(&lookup).as_str(), lookup.query()),
        ("Qorvax", "qorvax")
    );
    lookup.go(Step::Forward);
    assert_eq!(
        (place(&lookup).as_str(), lookup.query()),
        ("Qorvax Landing", "qorvax landing")
    );
    // A link that searches is a step of its own, and the first search comes back whole.
    lookup.search_for("bay");
    lookup.go(Step::Back);
    lookup.refresh_matches();
    assert_eq!(
        (
            place(&lookup).as_str(),
            lookup.query(),
            lookup.here.highlight
        ),
        ("Qorvax Landing", "qorvax landing", Some(0))
    );
    // Each step has the words that stood beside it, also when a link opened its entry.
    lookup.set_query("bay");
    lookup.open_position(qorvax);
    lookup.set_query("veldrin");
    for (entry, row) in [("Qorvax", None), ("Bay", Some(0))] {
        lookup.go(Step::Back);
        lookup.refresh_matches();
        let seen = (place(&lookup), lookup.query(), lookup.here.highlight);
        assert_eq!(seen, (entry.to_owned(), "bay", row));
    }
    lookup.set_query("qorvax landing");
    // An empty field ends the search, so the next one is a step of its own.
    lookup.set_query("");
    lookup.set_query("veldrin");
    lookup.take_keyboard();
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Qorvax Landing");
    lookup.go(Step::Forward);
    lookup.refresh_matches();
    assert!(lookup.results_shown() && lookup.result_row(0).unwrap().selected);
    // The same note stays open when the notes are read again in another order.
    lookup.set_written(notes().into_iter().rev().collect());
    assert_eq!(place(&lookup), "Veldrin");
    lookup.keep_generated(card(&campaign, "Tally"));
    lookup.open_position(bay);
    assert!(lookup.npc.is_some(), "an entry over the card keeps the NPC");
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "NPC Tally");
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Veldrin");
    lookup.go(Step::Forward);
    lookup.discard_generated();
    lookup.go(Step::Forward);
    assert_eq!(place(&lookup), "Bay");
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Veldrin", "Back passes a card that is gone");
    assert!(lookup.acts.of("npc").unwrap().words.contains("Tally"));
    lookup.open_position(qorvax);
    assert!(
        !lookup.can_step(Step::Forward),
        "another entry ends the way forward"
    );
    let recent: Vec<_> = lookup.recent().into_iter().map(|row| row.1).collect();
    assert_eq!(recent, ["Veldrin", "Bay", "Qorvax Landing"]);
    let saved = lookup.recent_to_keep();
    let mut reopened = lookup_in(load(&campaign), &campaign);
    reopened.set_written(notes());
    reopened.restore_recent(&saved);
    let recent: Vec<_> = reopened.recent().into_iter().map(|row| row.1).collect();
    assert_eq!(recent, ["Qorvax", "Veldrin", "Bay", "Qorvax Landing"]);
    // A choice of two notes is no place. Back takes it away.
    let index = lookup.index().unwrap();
    let twins = [bay, qorvax].map(|at| NoteFile::of(&index.items[at].entry));
    lookup.reader.choose_link(&index, &twins, "Twin", None);
    assert_eq!(lookup.showing(), Showing::Choice);
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Qorvax");
    // The whole list comes back too, and not its first rows.
    lookup.set_query("fire");
    lookup.here.seen.show_all = true;
    let count = lookup.result_count();
    lookup.open_position(bay);
    lookup.go(Step::Back);
    lookup.refresh_matches();
    assert!(count > RESULTS_LISTED);
    assert_eq!(lookup.result_count(), count);

    // A later card must not take the place of a discarded card in Back or Forward.
    lookup.set_query("");
    lookup.open_position(qorvax);
    lookup.keep_generated(card(&campaign, "Nell"));
    lookup.search_for("bay");
    assert!(lookup.accept_search());
    lookup.show_generated();
    assert_eq!(place(&lookup), "NPC Nell");
    lookup.discard_generated();
    lookup.set_query("");
    lookup.keep_generated(card(&campaign, "Orla"));
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Bay");
    // The visits to Bay with and without the search can both stand in the trail.
    if lookup.query().is_empty() {
        lookup.go(Step::Back);
        assert_eq!((place(&lookup).as_str(), lookup.query()), ("Bay", "bay"));
    }
    lookup.go(Step::Back);
    assert_eq!(place(&lookup), "Qorvax", "Nell is gone");
    assert_eq!(lookup.generated().unwrap().name, "Orla");
    lookup.go(Step::Forward);
    assert_eq!(place(&lookup), "Bay");
}

#[test]
fn a_moved_note_has_one_place_in_recent() {
    let npc = new_world("Harper", "type: npc", "Keeps the bridge.");
    let wolf = creature("Ash Wolf", "");
    let (dir, campaign) = campaign_with(&[
        ("Harper.md", &npc),
        ("Bay.md", "Wet."),
        ("Pier.md", "Busy."),
        ("Wolf.md", &wolf),
        ("Wolf copy.md", &wolf),
    ]);
    let mut lookup = lookup_in(load(&campaign), &campaign);
    let open = |lookup: &mut Lookup, path: &str| {
        let at = lookup.index().unwrap().at_path(path).unwrap();
        lookup.open_position(at);
    };
    for path in ["Bay.md", "Pier.md", "Wolf.md", "Wolf copy.md", "Harper.md"] {
        open(&mut lookup, path);
    }
    let old = lookup.recent_to_keep();
    let id = lookup.current_id().unwrap();
    std::fs::create_dir_all(dir.path().join("NPCs")).unwrap();
    let moved = "NPCs/Harper.md";
    std::fs::rename(dir.path().join("Harper.md"), dir.path().join(moved)).unwrap();
    lookup.take_index(load(&campaign));
    let recent = |lookup: &Lookup| {
        lookup
            .recent()
            .into_iter()
            .map(|(place, ..)| {
                let Shown::Entry(file) = place else {
                    panic!("a file visit")
                };
                file.path
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lookup.current_id(), Some(id));
    assert_eq!(
        recent(&lookup),
        ["Wolf copy.md", "Wolf.md", "Pier.md", "Bay.md"]
    );
    // The UI state can also contain a visit from before the move.
    lookup.restore_recent(&old);
    open(&mut lookup, "Pier.md");
    lookup.search_for("Harper");
    assert!(lookup.accept_search());
    open(&mut lookup, "Pier.md");
    assert_eq!(
        recent(&lookup),
        [moved, "Wolf copy.md", "Wolf.md", "Bay.md"]
    );
    let saved = lookup.recent_to_keep();
    assert_eq!(saved[&campaign.id].len(), 5);
    assert_eq!(saved[&campaign.id][1], Kept::Entry(id, moved.into()));
    let mut reopened = lookup_in(load(&campaign), &campaign);
    reopened.restore_recent(&saved);
    assert_eq!(
        recent(&reopened),
        ["Pier.md", moved, "Wolf copy.md", "Wolf.md", "Bay.md"]
    );
}

/// More notes than one frame may read, so each answer comes later.
#[test]
fn a_late_answer_opens_only_what_the_dm_still_asks_for() {
    let (_dir, campaign) = campaign_with(&[("Old Mill.md", "Spokes.\n"), ("Bay.md", "Wet.\n")]);
    let mut lookup = lookup_in(load(&campaign), &campaign);
    let index = lookup.index().unwrap();
    let [mill, bay] = ["Old Mill.md", "Bay.md"].map(|path| index.at_path(path).unwrap());
    lookup.load.background = Some(StateContext::new());
    let many = (0..5_000).map(|at| written(at, &format!("Wheel {at}"), "A cart."));
    lookup.set_written(many.collect());
    let answer = |lookup: &mut Lookup| {
        let mut turns = 0;
        while let Search::Pending(found) = &lookup.here.search {
            let found = found.recv().unwrap();
            lookup.keep_matches(found);
            turns += 1;
        }
        turns
    };
    lookup.set_query("wheel");
    assert!(
        lookup.search_pending() && !lookup.results_shown(),
        "no answer is not no result"
    );
    lookup.set_query("old mill");
    assert_eq!(answer(&mut lookup), 1);
    assert_eq!(
        lookup.showing(),
        Showing::Entry(mill),
        "the first search was dropped"
    );
    // Enter waits for the answer. Escape, other words and a close end the wait.
    for (end, focus) in [
        ("", SearchFocus::Reader),
        ("escape", SearchFocus::Keep),
        ("words", SearchFocus::Keep),
        ("close", SearchFocus::Keep),
    ] {
        lookup.open = true;
        lookup.open_position(bay);
        lookup.set_query("");
        lookup.set_query("wheel 7");
        assert!(!lookup.accept_search());
        match end {
            "escape" => assert!(lookup.cancel_accept()),
            "words" => lookup.set_query("wheel 8"),
            "close" => lookup.close(),
            _ => {}
        }
        answer(&mut lookup);
        assert_eq!(std::mem::take(&mut lookup.focus_search), focus, "{end}");
        assert_eq!(
            lookup.showing() == Showing::Entry(bay),
            end == "close",
            "{end}"
        );
    }
    // The notes are read again during the search: it is asked again, of the new notes.
    lookup.open = true;
    lookup.set_query("old mill");
    let mut changed = written(0, "Old Mill", "Gone.");
    changed.detail = "Now".into();
    assert!(lookup.replace_written(vec![changed]));
    answer(&mut lookup);
    let mut rows = (0..lookup.result_count()).filter_map(|row| lookup.result_row(row));
    assert!(rows.any(|row| row.detail == "Now"));
    lookup.set_query("wheel");
    lookup.open_position(bay);
    answer(&mut lookup);
    assert_eq!(
        lookup.showing(),
        Showing::Entry(bay),
        "an entry opened meanwhile stays"
    );
    lookup.set_query("wheel 9");
    lookup.set_query("");
    assert!(!lookup.search_pending() && lookup.showing() == Showing::Entry(bay));
    lookup.set_query("wheel 9");
    answer(&mut lookup);
    let best = lookup.showing();
    assert!(matches!(best, Showing::Written(_)));
    lookup.open_position(bay);
    lookup.search_for("wheel 9");
    answer(&mut lookup);
    assert_eq!(lookup.showing(), best, "the words beside a linked entry");
    lookup.close_results();
    lookup.set_written(Vec::new());
    lookup.refresh_matches();
    assert!(lookup.results_shown(), "the open note is gone");
}

fn settled_index(
    lookup: &mut Lookup,
    ctx: &StateContext,
    campaigns: &Campaigns,
) -> Arc<ContentIndex> {
    lookup.poll(ctx, campaigns);
    while lookup.wait_for_load() {
        lookup.poll(ctx, campaigns);
    }
    assert!(!lookup.updating_index());
    lookup.index().unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn one_sync_change_checks_only_the_changed_file() {
    let visited = [16, 512].map(|count| {
        let (dir, campaign) = campaign_with(&[]);
        for at in 0..count {
            put(dir.path(), &format!("Places/Place {at}.md"), "Still water.");
        }
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        campaigns.open_for_test(&campaign);
        let ctx = StateContext::new();
        let mut lookup = Lookup::default();
        let index = settled_index(&mut lookup, &ctx, &campaigns);
        assert_eq!(index.files_seen.len(), count + 1, "notes and Campaign.md");
        let note = "Places/Place 1.md";
        let temp = "Places/sync.tmp";
        put(dir.path(), temp, "A silvery kingfisher.");
        std::fs::rename(dir.path().join(temp), dir.path().join(note)).unwrap();
        *crate::stamp::VISITED.lock().unwrap() = Some((dir.path().to_owned(), BTreeSet::new()));
        lookup.check_files();
        let index = settled_index(&mut lookup, &ctx, &campaigns);
        let (_, files) = crate::stamp::VISITED.lock().unwrap().take().unwrap();
        assert_eq!(paths(&index, index.search("kingfisher")), [note]);
        assert!(files.contains(std::path::Path::new(note)));
        let reload = lookup.files_changed;
        if count == 16 {
            // A full request overtakes the file read. Its outside notice must survive.
            put(dir.path(), note, "A still bay.");
            lookup.files_changed = false;
            lookup.check_files();
            lookup.poll(&ctx, &campaigns);
            assert!(lookup.wait_for_load());
            lookup.poll(&ctx, &campaigns);
            assert!(lookup.updating_index());
            lookup.refresh();
            settled_index(&mut lookup, &ctx, &campaigns);
            assert!(lookup.files_changed);
            // An explicit request from another reader is independent of the result.
            put(dir.path(), note, "A quiet bay.");
            lookup.check_files();
            settled_index(&mut lookup, &ctx, &campaigns);
            assert!(lookup.files_changed);
            // The watcher lost its coverage. Even one apparently safe change is broad.
            lookup.load.disk = Disk::default();
            let mut check = |text: &str, broad: bool| {
                put(dir.path(), note, text);
                lookup.files_changed = false;
                lookup.check_files();
                if !broad {
                    lookup.poll(&ctx, &campaigns);
                    assert!(lookup.wait_for_load());
                    assert!(
                        matches!(lookup.poll(&ctx, &campaigns), ReaderCheck::Drafts),
                        "check drafts immediately after {text}"
                    );
                }
                settled_index(&mut lookup, &ctx, &campaigns);
                assert_eq!(
                    lookup.files_changed, broad,
                    "reload all readers after {text}"
                );
            };
            check("A bay after a full stamp walk.", true);
            put(dir.path(), "Places/Place 2.md", "A heron.");
            check("Two files changed.", true);
            check("---\ntags: [river]\n---\nA property changed.", false);
            check("---\naliases: [Pier]\n---\nA new alias.", true);
            check("---\naliases: [\n---\nA broken property.", true);
            check("The property was repaired.", true);
            let typed = new_world("Place 1", "type: location", "A typed note.");
            check(&typed, true);
            check(&format!("{typed} New words in the Library too."), false);
            let with = |field| {
                typed.replace(
                    "splat_type: location",
                    &format!("splat_type: location\n{field}"),
                )
            };
            check(&with("splat_status: abandoned"), false);
            check(&with("aliases: [Marsh]"), true);
            check(&typed, true);
            check(&typed.replace("Place 1", "Marsh"), true);
            check(&typed, true);
            check(&with("splat_stat_block: '[[Marsh Beast]]'"), true);
            check(&typed, true);
            check(&with("splat_status: [abandoned]"), true);
            check(&typed, true);
            check(&with("splat_when: 3 days ago"), false);
            check(&typed, false);
            check(
                &typed.replace("splat_type: location", "splat_requires: [missing]"),
                true,
            );
        }
        assert!(!reload, "a plain note kept its identity");
        files.len()
    });
    assert_eq!(
        visited,
        [1, 1],
        "files checked after one sync change in 16 and 512 notes"
    );

    // The kernel accepts a watch here but cannot report changes to these files.
    let proc = Campaign::local(Uuid::nil(), "Probe", "/proc/sys/fs/inotify");
    let mut watches = watch::Watches::start(&[], Some(&proc));
    assert!(
        watches.paths(&proc.path).is_none(),
        "a folder without reliable events needs a full check"
    );
}

#[test]
fn sync_follows_new_folders_moves_partial_writes_and_deletes() {
    use std::io::Write;
    let (dir, campaign) = campaign_with(&[("Pier.md", "Waiting.")]);
    let settings = tempfile::tempdir().unwrap();
    let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
    campaigns.open_for_test(&campaign);
    let (shelf, modules) = package();
    campaigns.register_module(modules[0].clone()).unwrap();
    let beast = creature("Bog Beast", "splat_key: fen_book:creatures/bog-beast\n");
    put(shelf.path(), "Beast.md", &beast);
    // The package is missing when the window opens.
    let spare = tempfile::tempdir().unwrap();
    let away = spare.path().join("Away");
    std::fs::rename(shelf.path(), &away).unwrap();
    let ctx = StateContext::new();
    let mut lookup = Lookup::default();
    settled_index(&mut lookup, &ctx, &campaigns);
    let mut check = || {
        lookup.check_files();
        settled_index(&mut lookup, &ctx, &campaigns)
    };
    let mut partial = std::fs::File::create(dir.path().join("New.md")).unwrap();
    partial.write_all(b"On Mistmere.").unwrap();
    let index = check();
    assert_eq!(paths(&index, index.search("mistmere")), ["New.md"]);
    partial.write_all(b" Captain Xyrwen.").unwrap();
    drop(partial);
    std::fs::rename(&away, shelf.path()).unwrap();
    let index = check();
    assert_eq!(paths(&index, index.search("xyrwen")), ["New.md"]);
    assert!(index.items.iter().any(|item| item.entry.path == "Beast.md"));
    put(shelf.path(), "Beast.md", &format!("{beast}\nA zylvark.\n"));
    let index = check();
    assert_eq!(paths(&index, index.search("zylvark")), ["Beast.md"]);
    put(dir.path(), "Bay/Coves/Island.md", "Vysendra.");
    let index = check();
    assert_eq!(
        paths(&index, index.search("vysendra")),
        ["Bay/Coves/Island.md"]
    );
    std::fs::rename(dir.path().join("New.md"), dir.path().join("Bay/After.md")).unwrap();
    let index = check();
    assert_eq!(paths(&index, index.search("xyrwen")), ["Bay/After.md"]);
    std::fs::rename(dir.path().join("Bay"), dir.path().join("Gulf")).unwrap();
    let index = check();
    assert_eq!(
        paths(&index, index.search("vysendra")),
        ["Gulf/Coves/Island.md"]
    );
    std::fs::remove_file(dir.path().join("Gulf/After.md")).unwrap();
    assert!(check().search("xyrwen").is_empty());
    put(dir.path(), "Gulf/Coves/Island.md", "Crusoe.");
    let index = check();
    assert_eq!(
        paths(&index, index.search("crusoe")),
        ["Gulf/Coves/Island.md"]
    );
    // A sync can replace the whole registered folder, including its watch.
    std::fs::rename(dir.path(), spare.path().join("Before")).unwrap();
    put(dir.path(), "Pier.md", "Glowing Emberfell.");
    let index = check();
    assert_eq!(paths(&index, index.search("emberfell")), ["Pier.md"]);
    assert!(index.search("crusoe").is_empty());
    put(dir.path(), "Pier.md", "East Shadowmere.");
    let index = check();
    assert_eq!(paths(&index, index.search("shadowmere")), ["Pier.md"]);

    // A refresh retires live handles. A switch can also retire a queued reply.
    // Closing one inotify instance per folder can stall the window in either case.
    #[cfg(target_os = "linux")]
    {
        let (_other, next) = campaign_with(&[]);
        let closed_here = [false, true].map(|switch| {
            let Disk::Ready(watches) = &mut lookup.load.disk else {
                panic!("the last read finished")
            };
            assert!(watches.paths(dir.path()).is_some());
            assert!(watches.paths(shelf.path()).is_some());
            let (sent, retired) = mpsc::channel();
            watches.retired = Some(sent);
            if switch {
                lookup.check_files();
                lookup.poll(&ctx, &campaigns);
                assert!(lookup.wait_for_load());
                campaigns.open_for_test(&next);
            } else {
                lookup.refresh();
            }
            settled_index(&mut lookup, &ctx, &campaigns);
            retired.try_recv().unwrap() == std::thread::current().id()
        });
        assert_eq!(
            closed_here,
            [false, false],
            "refresh and switch retired watches on the window thread"
        );
    }
}

#[test]
fn a_write_during_a_read_lands_in_the_next_index() {
    let ids: [Uuid; 8] = std::array::from_fn(|_| Uuid::new_v4());
    let file = |at: usize, words: &str| {
        let (name, words) = (format!("Place {at}"), format!("{words}\n"));
        world_file(ids[at], &name, "  type: location", &words)
    };
    let path = |at: usize| format!("Places/Place {at}.md");
    let notes: Vec<_> = (0..5).map(|at| (path(at), file(at, "Quiet."))).collect();
    let notes: Vec<_> = notes
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let (dir, campaign) = campaign_with(&notes);
    let settings = tempfile::tempdir().unwrap();
    let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
    campaigns.open_for_test(&campaign);
    let ctx = StateContext::new();
    let settle = |lookup: &mut Lookup| settled_index(lookup, &ctx, &campaigns);
    let new = || Lookup {
        campaign: Some(campaign.clone()),
        ..Lookup::default()
    };
    // Before the first index, only the last link opens. A search or a close ends the wait.
    let link = |words: &str| card::Destination::from_note(None, words, None);
    let mut lookup = new();
    lookup.open_destination(&link("Place 1"));
    lookup.open_destination(&link("Place 2"));
    settle(&mut lookup);
    assert_eq!(lookup.current_id(), Some(ids[2]));
    for (end, opens) in [("words", Some(ids[3])), ("close", None)] {
        let mut lookup = new();
        lookup.open_destination(&link("Place 1"));
        match end {
            "words" => lookup.set_query("Place 3"),
            _ => lookup.close(),
        }
        settle(&mut lookup);
        let shown = (lookup.current_id(), lookup.drawn());
        assert_eq!(shown, (opens, end == "words"));
    }
    let mut missing = new();
    missing.open_destination(&link("Place"));
    settle(&mut missing);
    // No near name opens.
    assert_eq!((missing.current_id(), missing.query()), (None, "Place"));

    // Keep back the answer of a read, so a write after it is newer than what it read.
    let hold = |lookup: &mut Lookup| {
        lookup.poll(&ctx, &campaigns);
        let (send, held) = mpsc::channel();
        let Disk::Loading { answer, .. } = &mut lookup.load.disk else {
            panic!("a read runs")
        };
        let answer = std::mem::replace(answer, held);
        let result = answer.recv().unwrap();
        move || send.send(result).unwrap()
    };
    let write = |at: usize, words: &str| put(dir.path(), &path(at), &file(at, words));
    let save = |lookup: &mut Lookup, at: usize, words: &str| {
        write(at, words);
        lookup.files_written(Changed::note(campaign.id, &path(at)));
    };
    let finds = |lookup: &Lookup, words: &str| {
        let index = lookup.index().unwrap();
        paths(&index, index.search(words))
    };
    save(&mut lookup, 0, "Loudly xanthic.");
    let land = hold(&mut lookup);
    save(&mut lookup, 1, "Brightly xanthic.");
    lookup.poll(&ctx, &campaigns);
    write(3, "Windy xanthic, far away.");
    land();
    settle(&mut lookup);
    assert_eq!(
        finds(&lookup, "xanthic"),
        [path(0), path(1)],
        "each save landed"
    );
    lookup.check_files();
    settle(&mut lookup);
    assert_eq!(
        finds(&lookup, "xanthic"),
        [path(0), path(1), path(3)],
        "and the outside edit"
    );
    lookup.refresh();
    let land = hold(&mut lookup);
    save(&mut lookup, 2, "Cold xanthic.");
    land();
    settle(&mut lookup);
    assert_eq!(
        finds(&lookup, "xanthic").len(),
        4,
        "a save during a full load landed"
    );
    // A second check can arrive before the first one's answer is applied.
    write(1, "Northern Yarrowmere.");
    lookup.check_files();
    lookup.poll(&ctx, &campaigns);
    assert!(lookup.wait_for_load());
    write(2, "Southern Yarrowmere.");
    lookup.check_files();
    settle(&mut lookup);
    assert_eq!(finds(&lookup, "yarrowmere"), [path(1), path(2)]);

    // A sync and its check can arrive before the first load returns.
    let mut opening = new();
    let land = hold(&mut opening);
    write(4, "Freezing xanthic.");
    opening.check_files();
    opening.poll(&ctx, &campaigns);
    land();
    settle(&mut opening);
    assert_eq!(
        finds(&opening, "xanthic"),
        [path(0), path(3), path(4)],
        "the sync during the first load landed"
    );

    // A folder without watch coverage needs a scan. Hold its answer while
    // the DM saves a new note, then changes another before the first lands.
    let scan = |lookup: &mut Lookup| {
        lookup.load.disk = Disk::default();
        lookup.files_changed = false;
        lookup.check_files();
        lookup.poll(&ctx, &campaigns);
        let Disk::Checking { answer, .. } = &mut lookup.load.disk else {
            panic!("a scan runs")
        };
        let (send, held) = mpsc::channel();
        let result = std::mem::replace(answer, held).recv().unwrap();
        move || send.send(result).unwrap()
    };
    write(3, "Western Hazelmoor.");
    write(1, "Old Hazelmoor.");
    let land = scan(&mut opening);
    save(&mut opening, 5, "New Hearthglen.");
    opening.open_id(ids[5]);
    opening.poll(&ctx, &campaigns);
    assert_eq!(
        opening.load.next,
        Changed::Nothing,
        "a new save queued behind the folder scan"
    );
    assert!(opening.updating_index());
    save(&mut opening, 1, "South Cranevale.");
    assert!(opening.wait_for_load());
    opening.poll(&ctx, &campaigns);
    assert_eq!(finds(&opening, "hearthglen"), [path(5)]);
    assert!(matches!(opening.index_read(), IndexRead::Reading));
    assert!(opening.updating_index());
    assert!(opening.wait_for_load());
    opening.poll(&ctx, &campaigns);
    assert_eq!(finds(&opening, "cranevale"), [path(1)]);
    assert_eq!(opening.current_id(), Some(ids[5]), "the save can open now");
    assert!(finds(&opening, "hazelmoor").is_empty());
    assert!(!opening.updating_index());
    assert!(matches!(opening.index_read(), IndexRead::Reading));
    write(1, "East Foxden.");
    land();
    settle(&mut opening);
    assert!(opening.files_changed);
    assert_eq!(finds(&opening, "hazelmoor"), [path(3)]);
    assert_eq!(finds(&opening, "foxden"), [path(1)]);
    assert_eq!(finds(&opening, "hearthglen"), [path(5)]);

    // A fresh request after the scan must still see a later outside edit.
    let land = scan(&mut opening);
    save(&mut opening, 4, "West Fairbank.");
    opening.poll(&ctx, &campaigns);
    write(3, "East Fairbank.");
    opening.check_files();
    land();
    settle(&mut opening);
    assert_eq!(finds(&opening, "fairbank"), [path(3), path(4)]);

    // A full refresh supersedes the read of a save even during a scan.
    let land = scan(&mut opening);
    save(&mut opening, 0, "Upper Redbridge.");
    opening.poll(&ctx, &campaigns);
    assert!(opening.wait_for_load());
    write(0, "Lower Bluebridge.");
    opening.refresh();
    opening.poll(&ctx, &campaigns);
    assert!(
        finds(&opening, "redbridge").is_empty(),
        "a refresh was already queued"
    );
    land();
    settle(&mut opening);
    assert_eq!(finds(&opening, "bluebridge"), [path(0)]);

    // Losing the check's reply needs a full read, including the outside edit.
    write(2, "West Meadowgate.");
    let lost = scan(&mut opening);
    save(&mut opening, 0, "East Meadowgate.");
    opening.poll(&ctx, &campaigns);
    drop(lost);
    settle(&mut opening);
    assert!(opening.files_changed);
    assert_eq!(finds(&opening, "meadowgate"), [path(0), path(2)]);

    // An unrelated save can finish before the scan finds the requested note.
    write(6, "From sync.");
    let land = scan(&mut opening);
    opening.open_id(ids[6]);
    save(&mut opening, 0, "New Alderport.");
    opening.poll(&ctx, &campaigns);
    assert!(opening.wait_for_load());
    opening.poll(&ctx, &campaigns);
    assert_eq!(finds(&opening, "alderport"), [path(0)]);
    assert_eq!(opening.current_id(), Some(ids[5]));
    land();
    settle(&mut opening);
    assert_eq!(opening.current_id(), Some(ids[6]), "lost the sync request");

    // If neither read found the note, a later save must not open it.
    let land = scan(&mut opening);
    opening.open_id(ids[7]);
    save(&mut opening, 1, "Old Alderport.");
    opening.poll(&ctx, &campaigns);
    assert!(opening.wait_for_load());
    opening.poll(&ctx, &campaigns);
    land();
    settle(&mut opening);
    save(&mut opening, 7, "Another note.");
    settle(&mut opening);
    assert_eq!(opening.current_id(), Some(ids[6]), "an expired request");
}

#[test]
fn an_unsaved_npc_survives_a_restart_in_its_own_campaign() {
    let table = "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | World Name |\n";
    let session = session(Uuid::new_v4(), "One", &table.replace("World", "Session"));
    let notes = [
        ("Sessions/Session 1.md", session.as_str()),
        ("NPC Tables.md", table),
    ];
    let (dir, campaign) = campaign_with(&notes);
    let mut first = lookup_in(load(&campaign), &campaign);
    first.generate();
    let made = first.generated().unwrap().clone();
    assert_eq!(made.name, "World Name", "a session note gives no names");
    let source = |lookup: &Lookup| lookup.generated_card().unwrap().sources[0].clone();
    assert_eq!(source(&first), "npc-name: NPC Tables.md");
    first.edit_generated(|card| card.npc.name = "Tally".into());
    let held = first.generated_card().cloned();
    let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
    first.recover(&mut drafts);
    drafts.restart();
    // Another campaign neither shows the NPC nor drops it.
    let (_other, stranger) = campaign_with(&[]);
    let mut other = lookup_in(load(&stranger), &stranger);
    other.recover(&mut drafts);
    assert!(other.npc.is_none());
    let mut second = lookup_in(load(&campaign), &campaign);
    second.acts.campaign(Some(campaign.id));
    second.recover(&mut drafts);
    assert_eq!(second.generated_card(), held.as_ref());
    assert!(second.generated_on_screen());
    // A roll again, and its Undo, take the NPC and its sources together.
    std::fs::rename(dir.path().join("NPC Tables.md"), dir.path().join("New.md")).unwrap();
    second.index = Some(Arc::new(load(&campaign)));
    for action in [Reroll::Part(Part::Name), Reroll::All] {
        second.reroll_generated(action);
        assert_eq!(source(&second), "npc-name: New.md");
        second.undo_reroll_generated();
        assert_eq!(second.generated_card(), held.as_ref());
    }
    second.discard_generated();
    second.recover(&mut drafts);
    assert!(drafts.is_empty());
    let discarded = second.acts.of("npc").unwrap().id;
    crate::design::acts::undo(&mut second, |lookup| &mut lookup.acts, discarded);
    assert_eq!(second.generated_card(), held.as_ref());
    // A failed save keeps the NPC, and says why.
    second.edit_generated(|card| card.npc.name = "???".into());
    second.save_generated(&mut Default::default());
    assert!(second.npc.is_some() && second.here.create_error.is_some());
}

#[test]
fn a_world_note_that_requires_an_entry_by_name_can_be_renamed() {
    let needs = "type: location\nrequires: ['[[Ash Hound]]']";
    let path = "Creatures/Ash Hound.md";
    let dog = creature("Ash Hound", "");
    let (dir, campaign) = campaign_with(&[
        (path, &dog),
        ("Kennel.md", &new_world("Kennel", needs, "Loud at night.\n")),
    ]);
    let index = load(&campaign);
    let kennel = &index.items[index.at_path("Kennel.md").unwrap()];
    assert!(world::files::Note::of(&index, kennel.entry.id).is_some());

    let id = kennel.entry.id;
    let hound = index.items[index.at_path(path).unwrap()].entry.id;
    let (shelf, modules) = package();
    let key = "fen_book:creatures/guard";
    let guard_file = creature("Guard Dog", &format!("splat_key: {key}\n"));
    put(shelf.path(), "Guard Dog.md", &guard_file);
    crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
    let load = || ContentIndex::load(&modules, Some(&campaign)).unwrap();
    let index = load();
    let guard = index.items[index.files_with_key(key)[0]].entry.id;
    assert!(!index.usable.as_ref().unwrap().contains(&guard));
    let note = |requires: &str, body| {
        let fields = format!("type: location\nrequires: {requires}");
        world_file(id, "Kennel", &fields, body)
    };
    let check_file = |before: &ContentIndex, file: &str, text: &str, full: bool| {
        use splat::content::work::folders_walked;
        let words = ["kennel", "dog", "quiet", "hound"];
        let kept = facts(before, &words);
        put(dir.path(), file, text);
        let walks = folders_walked();
        let after = before.followed(&[file.into()].into()).unwrap();
        let walked = folders_walked() - walks;
        let fresh = load();
        assert_eq!(facts(&after, &words), facts(&fresh, &words), "{text}");
        assert_eq!(after.usable, fresh.usable, "{text}");
        assert!(after.files_seen == fresh.files_seen, "{text}");
        assert_eq!(facts(before, &words), kept, "the previous read stays");
        let reloaded = after.last_full_read != before.last_full_read;
        assert_eq!(reloaded, full, "{text}");
        assert_eq!(walked, if full { 2 } else { 0 }, "{text}");
        after
    };

    let check =
        |before: &ContentIndex, text: &str, full| check_file(before, "Kennel.md", text, full);
    // World resolves a bare name. A mapped link keeps its stored ID even if the name differs.
    let by_name = note("['[[Ash Hound]]']", "Quiet now.");
    let named = check(&index, &by_name, true);
    let mapped = format!("['[[Ash Hound]] %% splat id={guard} %%']");
    let linked = check(&named, &note(&mapped, "The dog sleeps."), true);
    let needs = |index: &ContentIndex| {
        let entry = &index.items[index.position(id).unwrap()].entry;
        splat::content::required_references(entry)
            .or_stop()
            .unwrap()
    };
    assert_eq!(needs(&named), [Reference::Id(hound)]);
    assert_eq!(needs(&linked), [Reference::Id(guard)]);
    check(&linked, &note(&mapped, "Quiet again."), true);
    let same = note(&format!("[{hound}]"), "Loud at night.");
    check(&named, &same, true);
    let literal = format!("[{hound}, {key}]");
    let ready = check(&linked, &note(&literal, "Loud at night."), true);
    assert_eq!(
        needs(&ready),
        [Reference::Id(hound), Reference::Key(key.into())]
    );
    assert!(ready.usable.as_ref().unwrap().contains(&guard));
    for changed in ["[42]", "['[[Lost dog]]']", "[fen_book:creatures/lost]"] {
        let wrong = check(&ready, &note(changed, "Loud at night."), true);
        check(&wrong, &note(changed, "Quiet again."), true);
    }
    check(&ready, &same, true);
    let quiet = note(&literal, "Quiet. See [[Ash Hound]].");
    check(&ready, &quiet.replace("Kennel", "Yard"), true);
    check(&ready, &quiet.replace("location", "[wrong]"), true);

    // A batch that also changes a target still takes a full read.
    put(dir.path(), "Kennel.md", &quiet);
    put(dir.path(), path, &format!("{dog}\nSleeps here."));
    let files = ["Kennel.md".into(), path.into()].into();
    let both = ready.followed(&files).unwrap();
    let fresh = load();
    assert_ne!(both.last_full_read, ready.last_full_read);
    assert_eq!(facts(&both, &[]), facts(&fresh, &[]));
    assert_eq!(both.usable, fresh.usable);

    // The catalogue was healthy, but a later edit left the target with a fault.
    let fault = dog.replacen("---\n", "---\nsplat_sources: [42]\n", 1);
    put(dir.path(), path, &fault);
    let flagged = both.followed(&[path.into()].into()).unwrap();
    assert!(
        !flagged.items[flagged.position(hound).unwrap()]
            .entry
            .flags
            .is_empty()
    );
    check(&flagged, &note(&literal, "Quiet again."), true);
    put(dir.path(), path, &dog);

    // Two more claims from a different owner leave only the package file in Lookup.
    let copies = ["Copy.md", "Third.md"];
    for name in copies {
        put(dir.path(), name, &guard_file);
    }
    let conflict = load();
    assert_eq!(conflict.files_with_id(guard).len(), 1);
    assert_eq!(
        conflict.items[conflict.position(guard).unwrap()].folder,
        Folder::Package(modules[0].id)
    );
    check(&conflict, &note(&literal, "The dog sleeps."), true);
    for name in copies {
        assert!(conflict.errors.iter().any(|error| error.contains(name)));
        std::fs::remove_file(dir.path().join(name)).unwrap();
    }

    // Two files now claim the same key.
    let twin = creature("Other dog", &format!("splat_key: {key}\n"));
    put(shelf.path(), "Other dog.md", &twin);
    let ambiguous = load();
    assert_eq!(ambiguous.files_with_key(key).len(), 2);
    assert!(!ambiguous.usable.as_ref().unwrap().contains(&guard));
    check(&ambiguous, &note(&literal, "Quiet again."), true);
    std::fs::remove_file(shelf.path().join("Other dog.md")).unwrap();

    let edited = check(&load(), &quiet, false);
    check(&edited, &note(&literal, "The dog sleeps."), false);

    // A private item also keeps the literal ID and package key. A subsequent fault
    // on the required creature invalidates the catalogue's earlier answer.
    let stone = "Items/Hound Stone.md";
    let stone_id = Uuid::new_v4();
    let item = |rarity: &str| {
        let fields = format!(
            "splat_id: {stone_id}\nsplat_kind: item\nsplat_name: Hound Stone\n\
             splat_item: {{category: wondrous_item, rarity: {rarity}}}\nsplat_requires: {literal}\n"
        );
        splat::content::formats::fixture(stone, &fields, "").unwrap()
    };
    put(dir.path(), stone, &item("rare"));
    let valid = load();
    put(dir.path(), path, &fault);
    let broken = valid.followed(&[path.into()].into()).unwrap();
    assert_eq!(broken.last_full_read, valid.last_full_read);
    check_file(&broken, stone, &item("uncommon"), true);
    put(dir.path(), path, &dog);
    check_file(&load(), stone, &item("rare"), false);
}
